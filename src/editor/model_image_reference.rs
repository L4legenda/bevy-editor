//! A 2D aid for mesh editing. It never enters the model or scene render world.
use super::*;
use crate::editor::{browser::FileKind, image_previews, model_document::Mode};
use bevy::tasks::{IoTaskPool, Task, block_on, poll_once};
use std::path::{Path, PathBuf};

#[derive(Resource)]
pub(super) struct ReferenceUi {
    panel: Entity,
    picture: Entity,
    status: Entity,
    source: Option<(PathBuf, String)>,
    loading: Option<Task<Result<image_previews::DecodedImage, String>>>,
}

pub(super) fn setup(commands: &mut Commands, canvas: Entity, font: &Handle<Font>) {
    let panel = surface(
        commands,
        canvas,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            right: px(12),
            bottom: px(12),
            max_width: percent(45),
            padding: UiRect::all(px(5)),
            border_radius: BorderRadius::all(px(6)),
            ..column(4.0)
        },
        CHROME,
    );
    commands
        .entity(panel)
        .insert((Pickable::IGNORE, ZIndex(11)));
    let picture = commands
        .spawn((
            Node {
                display: Display::None,
                max_width: percent(100),
                ..default()
            },
            ImageNode::default(),
            Pickable::IGNORE,
            AccessibleLabel("Изображение-референс".into()),
            ChildOf(panel),
        ))
        .id();
    let status = text(commands, panel, font, "", 12.0, MUTED);
    commands.entity(status).insert(Pickable::IGNORE);
    button(
        commands,
        panel,
        font,
        "Убрать референс",
        Action::ModelView(ModelViewAction::RemoveImageReference),
        Look::Regular,
    );
    commands.insert_resource(ReferenceUi {
        panel,
        picture,
        status,
        source: None,
        loading: None,
    });
}

pub(super) fn update(
    mut actions: MessageReader<Action>,
    editor: Res<Editor>,
    browser: Res<Browser>,
    mut editing: ResMut<editing::State>,
    mut ui: ResMut<ReferenceUi>,
    mut pictures: Query<(&mut ImageNode, &mut Node)>,
    mut panels: Query<&mut Node, Without<ImageNode>>,
    mut labels: Query<(&mut Text, &mut Visibility)>,
    mut images: ResMut<Assets<Image>>,
) {
    let open = editor
        .viewing_model
        .filter(|_| editor.viewing_image.is_none() && editor.pending.is_none());
    let doc = open
        .and_then(|model| editing.documents.get_mut(&model))
        .filter(|doc| doc.mode == Mode::Edit);
    let incoming = actions.read();
    let mut reference = None;
    if let Some(doc) = doc {
        for action in incoming {
            let path = match *action {
                Action::DropModelImageReference {
                    file,
                    scan_revision,
                    model,
                } if open == Some(model) && scan_revision == browser.scan_revision => {
                    let Some(path) = browser
                        .files
                        .get(file)
                        .filter(|file| file.kind == FileKind::Image)
                        .and_then(|file| file.path.to_str())
                    else {
                        continue;
                    };
                    Some(path.replace('\\', "/"))
                }
                Action::ModelView(ModelViewAction::RemoveImageReference) => None,
                _ => continue,
            };
            if doc.image_reference != path {
                let before = doc.snapshot();
                doc.image_reference = path;
                doc.checkpoint(before);
            }
        }
        reference = doc.image_reference.as_ref();
    } else {
        incoming.for_each(drop);
    }

    let display = if reference.is_some() {
        Display::Flex
    } else {
        Display::None
    };
    if let Ok(mut panel) = panels.get_mut(ui.panel)
        && panel.display != display
    {
        panel.display = display;
    }
    let Some(path) = reference else { return };
    if !ui
        .source
        .as_ref()
        .is_some_and(|(root, old)| root == &editor.root && old == path)
    {
        ui.source = Some((editor.root.clone(), path.clone()));
        let root = editor.root.clone();
        let path = path.clone();
        ui.loading = Some(IoTaskPool::get().spawn(async move { load(&root, &path) }));
        if let Ok((mut picture, mut node)) = pictures.get_mut(ui.picture) {
            picture.image = Handle::default();
            node.display = Display::None;
        }
        if let Ok((mut label, mut visibility)) = labels.get_mut(ui.status) {
            label.0 = "Загрузка референса…".into();
            *visibility = Visibility::Inherited;
        }
    }
    let Some(result) = ui
        .loading
        .as_mut()
        .and_then(|task| block_on(poll_once(task)))
    else {
        return;
    };
    ui.loading = None;
    match result {
        Ok(decoded) => {
            if let Ok((mut picture, mut node)) = pictures.get_mut(ui.picture) {
                let size = decoded.size.as_vec2();
                node.display = Display::Flex;
                node.width = px(size.x);
                node.aspect_ratio = Some(size.x / size.y);
                picture.image = image_previews::texture(decoded, &mut images);
            }
            if let Ok((mut label, mut visibility)) = labels.get_mut(ui.status) {
                label.0.clear();
                *visibility = Visibility::Hidden;
            }
        }
        Err(_) => {
            if let Ok((mut label, _)) = labels.get_mut(ui.status) {
                label.0 = "Референс недоступен".into();
            }
        }
    }
}

fn load(root: &Path, path: &str) -> Result<image_previews::DecodedImage, String> {
    let relative = crate::asset_paths::Redirects::read(root)
        .and_then(|redirects| redirects.resolve(path))
        .map_err(|error| error.to_string())?;
    let root = root.canonicalize().map_err(|error| error.to_string())?;
    let path = root
        .join(relative)
        .canonicalize()
        .map_err(|error| error.to_string())?;
    if !path.starts_with(&root) {
        return Err("Референс находится вне ассетов проекта".into());
    }
    image_previews::decode_image(&path, UVec2::new(280, 220))
}
