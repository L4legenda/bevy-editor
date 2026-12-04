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
    /// Shows or hides the animation panel.
    Panel,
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
    /// The animation panel is open; it starts closed.
    pub panel: bool,
}

struct Slot {
    /// Stable identity in the strip, so its tile keeps its motion when frames move.
    id: u64,
    /// None for the frame shown in the live document.
    parked: Option<FrameState>,
    thumb: Option<(u64, Handle<Image>)>,
    composite: Option<(u64, Rgba8Image)>,
}

impl Default for Slot {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            parked: None,
            thumb: None,
            composite: None,
        }
    }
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
    fn tiles(&self) -> impl Iterator<Item = (u64, Option<&Handle<Image>>)> {
        self.slots
            .iter()
            .map(|slot| (slot.id, slot.thumb.as_ref().map(|(_, handle)| handle)))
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
            ..default()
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
        AnimationAction::Panel => state.animation.panel,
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
        AnimationAction::Panel => {
            state.animation.panel ^= true;
            state.animation.menu = false;
            if !state.animation.panel
                && let Some(session) = state.sessions.get_mut(&id)
            {
                session.frames.playing = false;
            }
            return;
        }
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
    let blocked = state.gesture.is_some()
        || state.busy()
        || editor.pending.is_some()
        || !state.animation.panel;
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

#[path = "image_animation_fx.rs"]
mod fx;

const MARKER_WIDTH: f32 = 20.0;

/// What the panel shows this frame, for the effects to animate toward.
#[derive(Clone, Copy, Default)]
struct View {
    shown: bool,
    menu: bool,
    current: usize,
    playing: bool,
    fps: u32,
}

/// One frame's tile in the strip.
struct Tile {
    id: u64,
    button: Entity,
    image: Entity,
    thumb: Option<Handle<Image>>,
    scale: f32,
    glow: f32,
    born: f32,
}

#[derive(Resource)]
struct Interface {
    toggle: Entity,
    bar: Entity,
    panel: Entity,
    play_icon: Entity,
    play_label: Entity,
    menu: Entity,
    strip: Entity,
    marker: Entity,
    playing: Option<bool>,
    /// The tab and slot ids the tiles were built for.
    built: Option<(usize, Vec<u64>)>,
    tiles: Vec<Tile>,
    view: View,
    motion: fx::Motion,
}

fn header_button(commands: &mut Commands, parent: Entity, action: AnimationAction) -> Entity {
    control(
        commands,
        parent,
        Action::ImageEdit(EditAction::Animation(action)),
        Look::Tool,
        Node {
            height: px(30),
            padding: UiRect::horizontal(px(11)),
            flex_shrink: 0.0,
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(8)),
            ..row(6.0)
        },
    )
}

pub(super) fn setup(commands: &mut Commands, toolbar: Entity, canvas: Entity, font: &Handle<Font>) {
    let action = |a| Action::ImageEdit(EditAction::Animation(a));
    // Right of the mode selector, which is the toolbar's first child.
    let toggle = control(
        commands,
        toolbar,
        action(AnimationAction::Panel),
        Look::Tool,
        Node {
            display: Display::None,
            height: px(32),
            padding: UiRect::horizontal(px(10)),
            flex_shrink: 0.0,
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(6)),
            ..row(6.0)
        },
    );
    commands
        .entity(toggle)
        .insert((CanvasControl, AccessibleLabel("Панель анимации".into())));
    icons::themed(commands, toggle, icons::Glyph::Play, 12.0);
    text(commands, toggle, font, "Анимация", 13.0, TEXT);
    commands.entity(toolbar).insert_children(1, &[toggle]);

    let bar = node(
        commands,
        canvas,
        Node {
            position_type: PositionType::Absolute,
            display: Display::None,
            left: px(0),
            right: px(0),
            bottom: px(16),
            justify_content: JustifyContent::Center,
            ..row(0.0)
        },
    );
    commands
        .entity(bar)
        .insert((Pickable::IGNORE, ZIndex(14), UiTransform::default()));
    let panel = node(
        commands,
        bar,
        Node {
            width: px(520),
            max_width: percent(92),
            padding: UiRect::new(px(10), px(10), px(9), px(10)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(16)),
            ..column(8.0)
        },
    );
    commands.entity(panel).insert((
        CanvasControl,
        BorderColor::all(Color::NONE),
        BoxShadow(vec![ShadowStyle {
            color: Color::NONE,
            x_offset: px(0),
            y_offset: px(10),
            spread_radius: px(0),
            blur_radius: px(28),
        }]),
        AccessibleLabel("Анимация".into()),
    ));
    fx::shade(commands, panel, fx::Surface::Panel);
    let header = node(
        commands,
        panel,
        Node {
            width: percent(100),
            justify_content: JustifyContent::SpaceBetween,
            ..row(6.0)
        },
    );
    let play = header_button(commands, header, AnimationAction::Play);
    commands
        .entity(play)
        .insert(AccessibleLabel("Воспроизвести анимацию".into()));
    let play_icon = icons::themed(commands, play, icons::Glyph::Play, 13.0);
    commands.entity(play_icon).insert(UiTransform::default());
    let play_label = text(commands, play, font, "Воспроизвести", 13.0, TEXT);
    let actions = node(commands, header, row(6.0));
    let options = node(commands, actions, Node::default());
    let settings = header_button(commands, options, AnimationAction::Options);
    commands
        .entity(settings)
        .insert(AccessibleLabel("Параметры анимации".into()));
    text(commands, settings, font, "Параметры", 13.0, TEXT);
    let menu = node(
        commands,
        options,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            right: px(0),
            bottom: px(40),
            width: px(240),
            padding: UiRect::all(px(10)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(12)),
            ..column(7.0)
        },
    );
    commands.entity(menu).insert((
        CanvasControl,
        ZIndex(20),
        BorderColor::all(Color::NONE),
        UiTransform::default(),
        BoxShadow(vec![ShadowStyle {
            color: Color::srgba(0.0, 0.0, 0.0, 0.5),
            x_offset: px(0),
            y_offset: px(8),
            spread_radius: px(0),
            blur_radius: px(22),
        }]),
    ));
    fx::shade(commands, menu, fx::Surface::Panel);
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
    commands.spawn((
        Node {
            width: percent(100),
            height: px(1),
            margin: UiRect::vertical(px(2)),
            ..default()
        },
        BackgroundColor(EDGE.with_alpha(0.7)),
        ChildOf(menu),
    ));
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
                height: px(30),
                padding: UiRect::horizontal(px(8)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(7)),
                ..row(8.0)
            },
        );
        commands.entity(entry).insert(AccessibleLabel(label.into()));
        icons::themed(commands, entry, glyph, 14.0);
        text(commands, entry, font, label, 13.0, TEXT);
    }
    let add = header_button(commands, actions, AnimationAction::AddFrame);
    commands
        .entity(add)
        .insert(AccessibleLabel("Добавить кадр".into()));
    icons::themed(commands, add, icons::Glyph::Plus, 13.0);
    text(commands, add, font, "Добавить кадр", 13.0, TEXT);
    let film = node(
        commands,
        panel,
        Node {
            width: percent(100),
            height: px(84),
            padding: UiRect::axes(px(12), px(16)),
            border_radius: BorderRadius::all(px(10)),
            overflow: Overflow::scroll_x(),
            ..row(0.0)
        },
    );
    commands.entity(film).insert((Scroller, HorizontalScroller));
    fx::shade(commands, film, fx::Surface::Film);
    // Auto margins center a short strip and still scroll from the first frame.
    let strip = node(
        commands,
        film,
        Node {
            margin: UiRect::horizontal(Val::Auto),
            padding: UiRect::new(px(4), px(4), px(0), px(8)),
            align_items: AlignItems::Start,
            ..row(8.0)
        },
    );
    let marker = marker(commands, strip);
    commands.insert_resource(Interface {
        toggle,
        bar,
        panel,
        play_icon,
        play_label,
        menu,
        strip,
        marker,
        playing: None,
        built: None,
        tiles: Vec::new(),
        view: View::default(),
        motion: fx::Motion::default(),
    });
}

/// The glowing bar under the current frame.
fn marker(commands: &mut Commands, strip: Entity) -> Entity {
    commands
        .spawn((
            Node {
                position_type: PositionType::Absolute,
                bottom: px(0),
                left: px(0),
                width: px(MARKER_WIDTH),
                height: px(3),
                border_radius: BorderRadius::all(px(2)),
                ..default()
            },
            BackgroundColor(ACCENT),
            BoxShadow(vec![ShadowStyle {
                color: ACCENT.with_alpha(0.7),
                x_offset: px(0),
                y_offset: px(0),
                spread_radius: px(1),
                blur_radius: px(8),
            }]),
            Pickable::IGNORE,
            ChildOf(strip),
        ))
        .id()
}

fn thumb_node(thumb: Option<&Handle<Image>>) -> (ImageNode, Node) {
    (
        ImageNode::new(thumb.cloned().unwrap_or_default()),
        Node {
            width: if thumb.is_some() { Val::Auto } else { px(30) },
            height: px(THUMB_HEIGHT as f32),
            border_radius: BorderRadius::all(px(4)),
            ..default()
        },
    )
}

/// Rebuilds the tiles when frames are added, removed or the tab changes. Tiles of frames that
/// stay keep their motion; new frames pop in.
fn rebuild(commands: &mut Commands, ui: &mut Interface, tab: usize, tiles: &[(u64, Option<&Handle<Image>>)]) {
    let same_tab = ui.built.as_ref().is_some_and(|(built, _)| *built == tab);
    let previous: std::collections::HashMap<u64, (f32, f32)> = ui
        .tiles
        .drain(..)
        .map(|tile| (tile.id, (tile.scale, tile.glow)))
        .collect();
    commands.entity(ui.strip).despawn_children();
    ui.marker = marker(commands, ui.strip);
    for (index, (id, thumb)) in tiles.iter().enumerate() {
        let button = control(
            commands,
            ui.strip,
            Action::ImageEdit(EditAction::Animation(AnimationAction::Select(index))),
            Look::Tool,
            Node {
                height: px(THUMB_HEIGHT as f32 + 6.0),
                min_width: px(26),
                padding: UiRect::all(px(2)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(7)),
                justify_content: JustifyContent::Center,
                ..row(0.0)
            },
        );
        commands.entity(button).insert((
            AccessibleLabel(format!("Кадр {}", index + 1)),
            UiTransform::default(),
            BoxShadow(vec![ShadowStyle {
                color: Color::NONE,
                x_offset: px(0),
                y_offset: px(0),
                spread_radius: px(0),
                blur_radius: px(12),
            }]),
        ));
        let image = commands
            .spawn((thumb_node(*thumb), Pickable::IGNORE, ChildOf(button)))
            .id();
        let kept = previous.get(id).filter(|_| same_tab);
        ui.tiles.push(Tile {
            id: *id,
            button,
            image,
            thumb: thumb.cloned(),
            scale: kept.map_or(1.0, |k| k.0),
            glow: kept.map_or(0.0, |k| k.1),
            born: if kept.is_some() || !same_tab { 1.0 } else { 0.0 },
        });
    }
    if !same_tab {
        ui.motion.forget_marker();
    }
    ui.built = Some((tab, tiles.iter().map(|(id, _)| *id).collect()));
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
    mut image_nodes: Query<&mut ImageNode>,
) {
    let Some(mut ui) = interface else { return };
    let ui = &mut *ui;
    let id = editor.viewing_image;
    let viewer = &mut *viewer;
    let model_posing = viewer.edit.model_posing;
    let canvas = viewer.image.clone();
    let tab_matches = viewer.tab == id;
    let state = &mut viewer.edit;
    let editing = id
        .and_then(|id| state.sessions.get(&id))
        .is_some_and(|session| session.editing);
    if let Ok(mut toggle) = nodes.get_mut(ui.toggle) {
        let display = if editing { Display::Flex } else { Display::None };
        if toggle.display != display {
            toggle.display = display;
        }
    }
    let panel = state.animation.panel;
    let menu = state.animation.menu;
    let session = id
        .and_then(|id| state.sessions.get_mut(&id))
        .filter(|session| session.editing && !model_posing && panel);
    ui.view.shown = session.is_some();
    ui.view.menu = menu;
    let Some(session) = session else {
        state.animation.menu = false;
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
    let tab = id.unwrap_or_default();
    let tiles: Vec<_> = frames.tiles().collect();
    let ids_match = ui.built.as_ref().is_some_and(|(built, ids)| {
        *built == tab && ids.len() == tiles.len() && ids.iter().zip(&tiles).all(|(a, (b, _))| a == b)
    });
    if !ids_match {
        rebuild(&mut commands, ui, tab, &tiles);
    } else {
        // Thumbnails change in place, so drawing never restarts the tiles' motion.
        for (tile, (_, thumb)) in ui.tiles.iter_mut().zip(&tiles) {
            if tile.thumb.as_ref() != *thumb {
                tile.thumb = thumb.cloned();
                let (image, node) = thumb_node(*thumb);
                if let Ok(mut existing) = image_nodes.get_mut(tile.image) {
                    *existing = image;
                }
                if let Ok(mut existing) = nodes.get_mut(tile.image) {
                    *existing = node;
                }
            }
        }
    }
    let playing = frames.playing;
    ui.view.current = frames.current;
    ui.view.playing = playing;
    ui.view.fps = frames.fps;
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
        fx::install(app);
        app.add_systems(
            Update,
            (
                tick.before(super::super::update),
                refresh.after(super::super::update).before(super::super::refresh),
            ),
        );
    }
}
