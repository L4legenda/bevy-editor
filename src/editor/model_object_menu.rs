use super::*;
use bevy::{
    input_focus::FocusCause,
    picking::{events::PointerClick, hover::Hovered, pointer::PointerButton},
    window::PrimaryWindow,
};

#[derive(Component)]
pub(in crate::editor) struct ObjectMenu {
    model: usize,
    object: usize,
    field: Option<Entity>,
    error: Option<Entity>,
    confirm: bool,
}

#[derive(Component)]
pub(in crate::editor) enum MenuItem {
    Regular,
    Delete,
    Primary,
}

fn target(editor: &Editor, state: &State, model: usize, object: usize) -> bool {
    editor.viewing_model == Some(model)
        && editor.viewing_image.is_none()
        && editor.pending.is_none()
        && !editor.browser_popup
        && state.gesture.is_none()
        && state.documents.get(&model).is_some_and(|doc| {
            matches!(doc.mode, Mode::Object | Mode::Edit)
                && doc.objects.iter().any(|entry| entry.id == object)
        })
}

pub(super) fn open(
    mut event: On<PointerClick>,
    mut commands: Commands,
    rows: Query<&EditButton>,
    menus: Query<Entity, With<ObjectMenu>>,
    editor: Res<Editor>,
    state: Res<State>,
    interface: Res<Interface>,
    window: Single<&Window, With<PrimaryWindow>>,
) {
    if event.button != PointerButton::Secondary {
        return;
    }
    let (Ok(EditButton(EditAction::SelectObject(object))), Some(model), Some(cursor)) = (
        rows.get(event.entity),
        editor.viewing_model,
        window.cursor_position(),
    ) else {
        return;
    };
    let object = *object;
    if !target(&editor, &state, model, object) {
        return;
    }
    event.propagate(false);
    for menu in &menus {
        commands.entity(menu).try_despawn();
    }
    let root = surface(
        &mut commands,
        interface.body,
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            top: px(0),
            width: percent(100),
            height: percent(100),
            ..default()
        },
        Color::NONE,
    );
    commands
        .entity(root)
        .insert((
            GlobalZIndex(90),
            ObjectMenu {
                model,
                object,
                field: None,
                error: None,
                confirm: false,
            },
        ))
        .observe(
            move |mut event: On<PointerClick>,
                  mut commands: Commands,
                  menus: Query<&ObjectMenu>,
                  mut focus: ResMut<InputFocus>| {
                event.propagate(false);
                if let Ok(menu) = menus.get(root)
                    && menu.field.is_some()
                    && focus.get() == menu.field
                {
                    focus.clear();
                }
                commands.entity(root).try_despawn();
            },
        );
    let panel = surface(
        &mut commands,
        root,
        Node {
            position_type: PositionType::Absolute,
            left: px(cursor.x.clamp(4.0, (window.width() - 208.0).max(4.0))),
            top: px((cursor.y - crate::editor::ui::TOP).clamp(
                4.0,
                (window.height() - crate::editor::ui::TOP - 112.0).max(4.0),
            )),
            width: px(200),
            padding: UiRect::all(px(6)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(7)),
            ..column(4.0)
        },
        PANEL,
    );
    commands
        .entity(panel)
        .observe(|mut event: On<PointerClick>| event.propagate(false));
    let rename = item(
        &mut commands,
        panel,
        &interface.font,
        "Переименовать…",
        MenuItem::Regular,
        Some(icons::Glyph::Pencil),
    );
    let delete = item(
        &mut commands,
        panel,
        &interface.font,
        "Удалить",
        MenuItem::Delete,
        Some(icons::Glyph::Trash),
    );
    commands.entity(rename).observe(
        move |mut event: On<PointerClick>,
              mut commands: Commands,
              interface: Res<Interface>,
              state: Res<State>,
              mut menus: Query<&mut ObjectMenu>,
              mut focus: ResMut<InputFocus>| {
            if event.button != PointerButton::Primary {
                return;
            }
            event.propagate(false);
            let Ok(mut menu) = menus.get_mut(root) else {
                return;
            };
            let Some(entry) = state
                .documents
                .get(&model)
                .and_then(|doc| doc.objects.iter().find(|entry| entry.id == object))
            else {
                return;
            };
            commands.entity(panel).try_despawn();
            commands
                .entity(root)
                .insert(BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.35)));
            let dialog = surface(
                &mut commands,
                root,
                Node {
                    width: px(320),
                    max_width: percent(95),
                    padding: UiRect::all(px(14)),
                    border: UiRect::all(px(1)),
                    border_radius: BorderRadius::all(px(8)),
                    ..column(10.0)
                },
                PANEL,
            );
            commands
                .entity(root)
                .entry::<Node>()
                .and_modify(|mut node| {
                    node.align_items = AlignItems::Center;
                    node.justify_content = JustifyContent::Center;
                });
            commands
                .entity(dialog)
                .observe(|mut event: On<PointerClick>| event.propagate(false));
            text(
                &mut commands,
                dialog,
                &interface.font,
                "Переименовать объект",
                14.0,
                TEXT,
            );
            let field = commands
                .spawn((
                    TextInput,
                    EditableText::new(&entry.name),
                    SelectAllOnFocus,
                    crate::ui_theme::text_cursor_style(),
                    AccessibleLabel("Имя объекта".into()),
                    TextFont::from_font_size(13.0).with_font(interface.font.clone()),
                    TextColor(TEXT),
                    Node {
                        height: px(29),
                        padding: UiRect::axes(px(6), px(5)),
                        border: UiRect::all(px(1)),
                        border_radius: BorderRadius::all(px(5)),
                        overflow: Overflow::clip(),
                        ..default()
                    },
                    BackgroundColor(WELL),
                    BorderColor::all(EDGE),
                    ChildOf(dialog),
                ))
                .id();
            let error = text(
                &mut commands,
                dialog,
                &interface.font,
                "Имя пустое или слишком длинное.",
                12.0,
                ERROR,
            );
            commands.entity(error).insert(Node {
                display: Display::None,
                ..default()
            });
            let buttons = node(
                &mut commands,
                dialog,
                Node {
                    justify_content: JustifyContent::End,
                    ..row(6.0)
                },
            );
            let cancel = item(
                &mut commands,
                buttons,
                &interface.font,
                "Отмена",
                MenuItem::Regular,
                None,
            );
            commands.entity(cancel).observe(
                move |mut event: On<PointerClick>,
                      mut commands: Commands,
                      mut focus: ResMut<InputFocus>| {
                    if event.button == PointerButton::Primary {
                        event.propagate(false);
                        if focus.get() == Some(field) {
                            focus.clear();
                        }
                        commands.entity(root).try_despawn();
                    }
                },
            );
            let apply = item(
                &mut commands,
                buttons,
                &interface.font,
                "Переименовать",
                MenuItem::Primary,
                None,
            );
            commands.entity(apply).observe(
                move |mut event: On<PointerClick>, mut menus: Query<&mut ObjectMenu>| {
                    if event.button == PointerButton::Primary
                        && let Ok(mut menu) = menus.get_mut(root)
                    {
                        event.propagate(false);
                        menu.confirm = true;
                    }
                },
            );
            menu.field = Some(field);
            menu.error = Some(error);
            focus.set(field, FocusCause::Auto);
        },
    );
    commands.entity(delete).observe(
        move |mut event: On<PointerClick>,
              mut commands: Commands,
              editor: Res<Editor>,
              mut state: ResMut<State>| {
            if event.button != PointerButton::Primary {
                return;
            }
            event.propagate(false);
            if target(&editor, &state, model, object)
                && let Some(doc) = state.documents.get_mut(&model)
            {
                let before = doc.snapshot();
                doc.objects.retain(|entry| entry.id != object);
                doc.selected.remove(&object);
                if doc.active == Some(object) {
                    doc.active = doc
                        .selected
                        .first()
                        .copied()
                        .or_else(|| doc.objects.first().map(|entry| entry.id));
                    doc.selected.extend(doc.active);
                    doc.selection.clear();
                }
                doc.checkpoint(before);
            }
            commands.entity(root).try_despawn();
        },
    );
}

fn item(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    label: &str,
    kind: MenuItem,
    glyph: Option<icons::Glyph>,
) -> Entity {
    let (background, foreground) = match kind {
        MenuItem::Regular => (Color::NONE, TEXT),
        MenuItem::Delete => (Color::NONE, ERROR),
        MenuItem::Primary => (ACCENT, ON_ACCENT),
    };
    let item = surface(
        commands,
        parent,
        Node {
            height: px(29),
            padding: UiRect::horizontal(px(8)),
            border_radius: BorderRadius::all(px(5)),
            ..row(7.0)
        },
        background,
    );
    commands.entity(item).insert((
        Button,
        Hovered::default(),
        kind,
        AccessibleLabel(label.into()),
    ));
    if let Some(glyph) = glyph {
        icons::themed(commands, item, glyph, 15.0);
    }
    text(commands, item, font, label, 13.0, foreground);
    item
}

pub(in crate::editor) fn update(
    mut commands: Commands,
    editor: Res<Editor>,
    mut state: ResMut<State>,
    mut menus: Query<(Entity, &mut ObjectMenu)>,
    inputs: Query<&EditableText>,
    keys: Res<ButtonInput<KeyCode>>,
    mut focus: ResMut<InputFocus>,
    mut items: Query<(&Hovered, &MenuItem, &mut BackgroundColor), Changed<Hovered>>,
    mut nodes: Query<&mut Node>,
) {
    for (hover, kind, mut fill) in &mut items {
        fill.0 = match (kind, hover.0) {
            (MenuItem::Primary, true) => FOCUS,
            (MenuItem::Primary, false) => ACCENT,
            (MenuItem::Delete, true) => Color::srgba(0.85, 0.21, 0.21, 0.18),
            (_, true) => ACTIVE,
            (_, false) => Color::NONE,
        };
    }
    for (root, mut menu) in &mut menus {
        let mut close =
            keys.just_pressed(KeyCode::Escape) || !target(&editor, &state, menu.model, menu.object);
        if !close
            && let Some(field) = menu.field
            && let Ok(input) = inputs.get(field)
        {
            if std::mem::take(&mut menu.confirm) {
                let value = input.value().to_string();
                let name = value.trim();
                if !name.is_empty()
                    && name.len() <= 256
                    && let Some(doc) = state.documents.get_mut(&menu.model)
                {
                    let before = doc.snapshot();
                    if let Some(entry) =
                        doc.objects.iter_mut().find(|entry| entry.id == menu.object)
                    {
                        entry.name = name.into();
                    }
                    doc.checkpoint(before);
                    close = true;
                } else {
                    if let Some(error) = menu.error
                        && let Ok(mut node) = nodes.get_mut(error)
                    {
                        node.display = Display::Flex;
                    }
                    focus.set(field, FocusCause::Auto);
                }
            } else if keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]) {
                menu.confirm = true;
            }
        }
        if close {
            if menu.field.is_some() && focus.get() == menu.field {
                focus.clear();
            }
            commands.entity(root).try_despawn();
        }
    }
}
