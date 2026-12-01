//! Frame-by-frame animation for image tabs: a document holds a strip of frames,
//! one of which is the live, editable document. The bottom panel adds frames,
//! switches between them and plays them back.
use super::*;
use crate::editor::photo_document::{FrameState, LoadedFrames, Timing};
use photocraft_raster::Rgba8Image;

/// Frame rates offered in the panel's settings.
pub(in crate::editor) const RATES: [u32; 5] = [4, 8, 12, 18, 24];
const THUMB_HEIGHT: u32 = 40;
/// The live frame's thumbnail follows edits at most this often.
const THUMB_INTERVAL: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum AnimationAction {
    Play,
    AddFrame,
    Select(usize),
    Options,
    Duplicate,
    Delete,
    Rate(u32),
}

/// Panel state shared by every image tab.
#[derive(Default)]
pub(in crate::editor) struct Settings {
    pub menu: bool,
}

#[derive(Default)]
struct Slot {
    /// None for the frame shown in the live document.
    parked: Option<FrameState>,
    thumb: Option<(u64, Handle<Image>)>,
    composite: Option<(u64, Rgba8Image)>,
}

/// The frames of one image session.
pub(in crate::editor) struct Frames {
    slots: Vec<Slot>,
    current: usize,
    fps: u32,
    pub playing: bool,
    elapsed: f32,
    thumb_age: f32,
    /// Frames were added, removed or retimed since the last save.
    changed: bool,
    /// The first frame was deleted since the last save, so another one now leads the bundle.
    first_replaced: bool,
}

impl Default for Frames {
    fn default() -> Self {
        Self {
            slots: vec![Slot::default()],
            current: 0,
            fps: 12,
            playing: false,
            elapsed: 0.0,
            thumb_age: THUMB_INTERVAL,
            changed: false,
            first_replaced: false,
        }
    }
}

impl Frames {
    pub fn len(&self) -> usize {
        self.slots.len()
    }
    /// Keeps a full render of the live frame so playback can show it again without compositing.
    pub(super) fn remember(&mut self, revision: u64, image: &Rgba8Image) {
        if self.slots.len() > 1 {
            self.slots[self.current].composite = Some((revision, image.clone()));
        }
    }
    /// Unsaved work outside the live frame.
    pub fn dirty(&self) -> bool {
        self.changed
            || self
                .slots
                .iter()
                .any(|slot| slot.parked.as_ref().is_some_and(FrameState::dirty))
    }
    /// Every frame's document in order, the live one taken from `live`, for saving.
    pub(super) fn documents(&self, live: &photocraft_doc::Document) -> (Vec<photocraft_doc::Document>, Timing) {
        let documents = self
            .slots
            .iter()
            .map(|slot| slot.parked.as_ref().map_or(live, FrameState::document).clone())
            .collect();
        let timing = Timing {
            fps: self.fps,
            current: self.current,
        };
        (documents, timing)
    }
    /// The parked frames' revisions as a save captured them.
    pub(super) fn revisions(&self) -> Vec<Option<u64>> {
        self.slots
            .iter()
            .map(|slot| slot.parked.as_ref().map(FrameState::revision))
            .collect()
    }
    pub(super) fn mark_saved(&mut self, revisions: &[Option<u64>]) {
        if revisions.len() != self.slots.len() {
            return;
        }
        for (slot, revision) in self.slots.iter_mut().zip(revisions) {
            if let (Some(frame), Some(revision)) = (slot.parked.as_mut(), revision) {
                frame.mark_saved(*revision);
            }
        }
        self.changed = false;
        self.first_replaced = false;
    }
    /// Whether the first frame is the one last saved first, with no edits since.
    pub(super) fn first_unchanged(&self, live_dirty: bool) -> bool {
        !self.first_replaced
            && match &self.slots[0].parked {
                None => !live_dirty,
                Some(frame) => !frame.dirty(),
            }
    }
    fn thumbs(&self) -> Vec<Option<Handle<Image>>> {
        self.slots
            .iter()
            .map(|slot| slot.thumb.as_ref().map(|(_, handle)| handle.clone()))
            .collect()
    }
}

/// Shows frame `index` in the live document.
fn show(session: &mut Session, index: usize) {
    let frames = &mut session.frames;
    if index == frames.current || index >= frames.slots.len() {
        return;
    }
    let Some(incoming) = frames.slots[index].parked.take() else {
        return;
    };
    let outgoing = session.doc.swap_frame(incoming);
    frames.slots[frames.current].parked = Some(outgoing);
    frames.current = index;
    frames.thumb_age = THUMB_INTERVAL;
    session.opacity_preview = None;
    if session.doc.mask_view.is_none()
        && let Some((revision, image)) = &frames.slots[index].composite
        && *revision == session.doc.revision
    {
        session.prepared = Some((*revision, session.doc.view_revision, image.clone()));
    }
}

/// Restores the frames a bundle was saved with; the live document is the first frame.
pub(super) fn restore(session: &mut Session, loaded: LoadedFrames) {
    for document in loaded.extra {
        let frame = session.doc.parked_frame(document);
        session.frames.slots.push(Slot {
            parked: Some(frame),
            ..default()
        });
    }
    session.frames.fps = loaded.timing.fps.clamp(1, 60);
    show(session, loaded.timing.current);
}

fn insert(session: &mut Session, frame: FrameState, thumb: Option<(u64, Handle<Image>)>) {
    let index = session.frames.current + 1;
    session.frames.slots.insert(
        index,
        Slot {
            parked: Some(frame),
            thumb,
            composite: None,
        },
    );
    show(session, index);
}

pub(in crate::editor) fn available(state: &State, action: AnimationAction, id: Option<usize>) -> bool {
    let Some(session) = id.and_then(|id| state.sessions.get(&id)) else {
        return false;
    };
    if !session.editing || session.doc.editing_smart() {
        return false;
    }
    match action {
        AnimationAction::Play => session.frames.len() > 1,
        AnimationAction::Delete => session.frames.len() > 1,
        AnimationAction::AddFrame | AnimationAction::Duplicate => {
            session.frames.len() < photo_document::MAX_LAYERS
        }
        _ => true,
    }
}

pub(in crate::editor) fn active(state: &State, action: AnimationAction, id: Option<usize>) -> bool {
    let frames = id.and_then(|id| state.sessions.get(&id)).map(|s| &s.frames);
    match action {
        AnimationAction::Play => frames.is_some_and(|f| f.playing),
        AnimationAction::Select(index) => frames.is_some_and(|f| f.current == index),
        AnimationAction::Options => state.animation.menu,
        AnimationAction::Rate(fps) => frames.is_some_and(|f| f.fps == fps),
        _ => false,
    }
}

pub(super) fn dispatch(state: &mut State, id: usize, action: AnimationAction) {
    if !available(state, action, Some(id)) {
        return;
    }
    match action {
        AnimationAction::Options => {
            state.animation.menu ^= true;
            return;
        }
        AnimationAction::Rate(fps) => {
            if let Some(frames) = state.sessions.get_mut(&id).map(|s| &mut s.frames)
                && frames.fps != fps
            {
                frames.fps = fps.clamp(1, 60);
                frames.changed = true;
            }
            return;
        }
        AnimationAction::Play => {
            if let Some(session) = state.sessions.get_mut(&id) {
                session.frames.playing ^= true;
                session.frames.elapsed = 0.0;
            }
            state.gesture = None;
            return;
        }
        _ => {}
    }
    // Frame edits replace the live document: settle every in-flight edit first.
    layers::finish_preview(state, false);
    state.layers.form = None;
    state.gesture = None;
    if !matches!(action, AnimationAction::Select(_)) {
        state.animation.menu = false;
    }
    let Some(session) = state.sessions.get_mut(&id) else {
        return;
    };
    session.frames.playing = false;
    session.frames.changed |= !matches!(action, AnimationAction::Select(_));
    match action {
        AnimationAction::Select(index) => show(session, index),
        AnimationAction::AddFrame => {
            let name = format!("Кадр {}", session.frames.len() + 1);
            let frame = session.doc.blank_frame(&name);
            insert(session, frame, None);
        }
        AnimationAction::Duplicate => {
            let frame = session.doc.frame_copy();
            let thumb = session.frames.slots[session.frames.current]
                .thumb
                .as_ref()
                .map(|(_, handle)| (frame.revision(), handle.clone()));
            insert(session, frame, thumb);
        }
        AnimationAction::Delete => {
            let removed = session.frames.current;
            session.frames.first_replaced |= removed == 0;
            show(session, if removed > 0 { removed - 1 } else { 1 });
            session.frames.slots.remove(removed);
            if session.frames.current > removed {
                session.frames.current -= 1;
            }
        }
        _ => {}
    }
}

/// Advances playback of the viewed tab and stops it everywhere else.
fn tick(time: Res<Time>, editor: Res<Editor>, mut viewer: ResMut<ImageViewer>) {
    let state = &mut viewer.edit;
    let viewing = editor.viewing_image;
    let blocked = state.gesture.is_some() || state.busy() || editor.pending.is_some();
    for (id, session) in &mut state.sessions {
        let frames = &mut session.frames;
        let fps = frames.fps.max(1) as f32;
        if !frames.playing {
            continue;
        }
        if Some(*id) != viewing || blocked || !session.editing || frames.len() < 2 {
            frames.playing = false;
            continue;
        }
        frames.elapsed += time.delta_secs();
        let period = 1.0 / fps;
        if frames.elapsed >= period {
            // A long hitch skips ahead rather than racing through every missed frame.
            frames.elapsed = (frames.elapsed - period).min(period);
            let next = (frames.current + 1) % frames.len();
            show(session, next);
        }
    }
}

/// A small opaque preview of the canvas texture, composited over white.
fn thumbnail(source: &Image) -> Option<Image> {
    let data = source.data.as_ref()?;
    let (width, height) = (source.width(), source.height());
    if width == 0 || height == 0 || data.len() < (width * height * 4) as usize {
        return None;
    }
    let thumb_h = THUMB_HEIGHT;
    let thumb_w = ((width as f32 / height as f32) * thumb_h as f32)
        .round()
        .clamp(16.0, 80.0) as u32;
    let mut pixels = Vec::with_capacity((thumb_w * thumb_h * 4) as usize);
    for y in 0..thumb_h {
        let sy = ((y as f32 + 0.5) * height as f32 / thumb_h as f32) as u32;
        for x in 0..thumb_w {
            let sx = ((x as f32 + 0.5) * width as f32 / thumb_w as f32) as u32;
            let at = ((sy.min(height - 1) * width + sx.min(width - 1)) * 4) as usize;
            let alpha = u32::from(data[at + 3]);
            for channel in 0..3 {
                let value = u32::from(data[at + channel]);
                pixels.push(((value * alpha + 255 * (255 - alpha) + 127) / 255) as u8);
            }
            pixels.push(255);
        }
    }
    let mut image = image_previews::texture_image(DecodedImage {
        rgba: pixels,
        size: UVec2::new(thumb_w, thumb_h),
        original: UVec2::new(thumb_w, thumb_h),
    });
    image.sampler = ImageSampler::linear();
    Some(image)
}

#[derive(Resource)]
struct Interface {
    bar: Entity,
    play_icon: Entity,
    play_label: Entity,
    menu: Entity,
    strip: Entity,
    playing: Option<bool>,
    built: Option<(usize, Vec<Option<Handle<Image>>>, usize)>,
}

pub(super) fn setup(commands: &mut Commands, canvas: Entity, font: &Handle<Font>) {
    let action = |a| Action::ImageEdit(EditAction::Animation(a));
    let bar = node(
        commands,
        canvas,
        Node {
            position_type: PositionType::Absolute,
            display: Display::None,
            left: px(0),
            right: px(0),
            bottom: px(14),
            justify_content: JustifyContent::Center,
            ..row(0.0)
        },
    );
    commands.entity(bar).insert((Pickable::IGNORE, ZIndex(14)));
    let panel = surface(
        commands,
        bar,
        Node {
            width: px(480),
            max_width: percent(92),
            padding: UiRect::all(px(8)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(12)),
            ..column(6.0)
        },
        PANEL,
    );
    commands.entity(panel).insert((
        CanvasControl,
        BorderColor::all(EDGE),
        AccessibleLabel("Анимация".into()),
    ));
    let header = node(
        commands,
        panel,
        Node {
            width: percent(100),
            justify_content: JustifyContent::SpaceBetween,
            ..row(6.0)
        },
    );
    let play = control(
        commands,
        header,
        action(AnimationAction::Play),
        Look::Tool,
        Node {
            height: px(29),
            padding: UiRect::horizontal(px(9)),
            flex_shrink: 0.0,
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(6)),
            ..row(6.0)
        },
    );
    commands
        .entity(play)
        .insert(AccessibleLabel("Воспроизвести анимацию".into()));
    let play_icon = icons::themed(commands, play, icons::Glyph::Play, 13.0);
    let play_label = text(commands, play, font, "Воспроизвести", 13.0, TEXT);
    let actions = node(commands, header, row(4.0));
    let options = node(commands, actions, Node::default());
    button(
        commands,
        options,
        font,
        "Параметры",
        action(AnimationAction::Options),
        Look::Tool,
    );
    let menu = surface(
        commands,
        options,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            right: px(0),
            bottom: px(36),
            width: px(236),
            padding: UiRect::all(px(8)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(9)),
            ..column(6.0)
        },
        PANEL,
    );
    commands
        .entity(menu)
        .insert((CanvasControl, ZIndex(20), BorderColor::all(EDGE)));
    text(commands, menu, font, "Скорость, кадров в секунду", 11.0, MUTED);
    let rates = node(commands, menu, row(4.0));
    for fps in RATES {
        let item = button(
            commands,
            rates,
            font,
            fps.to_string(),
            action(AnimationAction::Rate(fps)),
            Look::Tool,
        );
        commands
            .entity(item)
            .insert(AccessibleLabel(format!("{fps} кадров в секунду")));
    }
    for (label, glyph, item) in [
        ("Дублировать кадр", icons::Glyph::Copy, AnimationAction::Duplicate),
        ("Удалить кадр", icons::Glyph::Trash, AnimationAction::Delete),
    ] {
        let entry = control(
            commands,
            menu,
            action(item),
            Look::Tool,
            Node {
                width: percent(100),
                height: px(29),
                padding: UiRect::horizontal(px(8)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(6)),
                ..row(8.0)
            },
        );
        commands.entity(entry).insert(AccessibleLabel(label.into()));
        icons::themed(commands, entry, glyph, 14.0);
        text(commands, entry, font, label, 13.0, TEXT);
    }
    let add = control(
        commands,
        actions,
        action(AnimationAction::AddFrame),
        Look::Tool,
        Node {
            height: px(29),
            padding: UiRect::horizontal(px(9)),
            flex_shrink: 0.0,
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(6)),
            ..row(5.0)
        },
    );
    commands
        .entity(add)
        .insert(AccessibleLabel("Добавить кадр".into()));
    icons::themed(commands, add, icons::Glyph::Plus, 13.0);
    text(commands, add, font, "Добавить кадр", 13.0, TEXT);
    let well = surface(
        commands,
        panel,
        Node {
            width: percent(100),
            height: px(60),
            padding: UiRect::axes(px(6), px(5)),
            border_radius: BorderRadius::all(px(8)),
            overflow: Overflow::scroll_x(),
            ..row(0.0)
        },
        WELL,
    );
    commands.entity(well).insert((Scroller, HorizontalScroller));
    // Auto margins center a short strip and still scroll from the first frame.
    let strip = node(
        commands,
        well,
        Node {
            margin: UiRect::horizontal(Val::Auto),
            align_items: AlignItems::Start,
            ..row(5.0)
        },
    );
    commands.insert_resource(Interface {
        bar,
        play_icon,
        play_label,
        menu,
        strip,
        playing: None,
        built: None,
    });
}

fn rebuild(commands: &mut Commands, ui: &Interface, thumbs: &[Option<Handle<Image>>], current: usize) {
    commands.entity(ui.strip).despawn_children();
    for (index, thumb) in thumbs.iter().enumerate() {
        let cell = node(
            commands,
            ui.strip,
            Node {
                align_items: AlignItems::Center,
                ..column(4.0)
            },
        );
        let tile = control(
            commands,
            cell,
            Action::ImageEdit(EditAction::Animation(AnimationAction::Select(index))),
            Look::Tool,
            Node {
                height: px(THUMB_HEIGHT as f32 + 4.0),
                min_width: px(24),
                padding: UiRect::all(px(1)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(5)),
                justify_content: JustifyContent::Center,
                ..row(0.0)
            },
        );
        commands
            .entity(tile)
            .insert(AccessibleLabel(format!("Кадр {}", index + 1)));
        match thumb {
            Some(handle) => {
                commands.spawn((
                    ImageNode::new(handle.clone()),
                    Node {
                        height: px(THUMB_HEIGHT as f32),
                        border_radius: BorderRadius::all(px(3)),
                        ..default()
                    },
                    Pickable::IGNORE,
                    ChildOf(tile),
                ));
            }
            None => {
                commands.spawn((
                    Node {
                        width: px(30),
                        height: px(THUMB_HEIGHT as f32),
                        border_radius: BorderRadius::all(px(3)),
                        ..default()
                    },
                    BackgroundColor(Color::WHITE),
                    Pickable::IGNORE,
                    ChildOf(tile),
                ));
            }
        }
        commands.spawn((
            Node {
                width: px(18),
                height: px(2),
                border_radius: BorderRadius::all(px(1)),
                ..default()
            },
            BackgroundColor(if index == current { ACCENT } else { Color::NONE }),
            Pickable::IGNORE,
            ChildOf(cell),
        ));
    }
}

fn refresh(
    mut commands: Commands,
    editor: Res<Editor>,
    time: Res<Time>,
    mut viewer: ResMut<ImageViewer>,
    interface: Option<ResMut<Interface>>,
    mut images: ResMut<Assets<Image>>,
    mut nodes: Query<&mut Node>,
    mut labels: Query<&mut Text>,
) {
    let Some(mut ui) = interface else { return };
    let id = editor.viewing_image;
    let viewer = &mut *viewer;
    let model_posing = viewer.edit.model_posing;
    let canvas = viewer.image.clone();
    let tab_matches = viewer.tab == id;
    let state = &mut viewer.edit;
    let session = id
        .and_then(|id| state.sessions.get_mut(&id))
        .filter(|session| session.editing && !model_posing);
    let shown = session.is_some();
    if let Ok(mut bar) = nodes.get_mut(ui.bar) {
        let display = if shown { Display::Flex } else { Display::None };
        if bar.display != display {
            bar.display = display;
        }
    }
    if let Ok(mut menu) = nodes.get_mut(ui.menu) {
        let display = if shown && state.animation.menu {
            Display::Flex
        } else {
            Display::None
        };
        if menu.display != display {
            menu.display = display;
        }
    }
    let Some(session) = session else {
        ui.built = None;
        state.animation.menu &= shown;
        return;
    };
    let frames = &mut session.frames;
    // Refresh the live frame's thumbnail from the canvas texture once it shows this revision.
    frames.thumb_age += time.delta_secs();
    let revision = session.doc.revision;
    let current = frames.current;
    if tab_matches
        && session.rendered.is_some_and(|(rendered, _)| rendered == revision)
        && frames.slots[current]
            .thumb
            .as_ref()
            .is_none_or(|(thumb, _)| *thumb != revision)
        && frames.thumb_age >= THUMB_INTERVAL
        && let Some(thumb) = canvas
            .as_ref()
            .and_then(|handle| images.get(handle))
            .and_then(thumbnail)
    {
        frames.thumb_age = 0.0;
        frames.slots[current].thumb = Some((revision, images.add(thumb)));
    }
    let playing = frames.playing;
    let signature = (id.unwrap_or_default(), frames.thumbs(), frames.current);
    if ui.built.as_ref() != Some(&signature) {
        rebuild(&mut commands, &ui, &signature.1, signature.2);
        ui.built = Some(signature);
    }
    if ui.playing != Some(playing) {
        ui.playing = Some(playing);
        let glyph = if playing {
            icons::Glyph::Pause
        } else {
            icons::Glyph::Play
        };
        icons::set_glyph(&mut commands, ui.play_icon, glyph);
        if let Ok(mut label) = labels.get_mut(ui.play_label) {
            label.0 = if playing { "Пауза" } else { "Воспроизвести" }.into();
        }
    }
}

pub(in crate::editor) struct AnimationPlugin;

impl Plugin for AnimationPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                tick.before(super::super::update),
                refresh.after(super::super::update).before(super::super::refresh),
            ),
        );
    }
}
