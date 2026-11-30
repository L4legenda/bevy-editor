//! Inspector pane of the «Кости» mode: commands, presets, the active bone and
//! the bone hierarchy.
use super::*;
use crate::editor::model_document::armature::{Display as BoneDisplay, Preset};
use bones::BoneAction;

pub(super) struct Pane {
    pub root: Entity,
    pub list: Entity,
    pub info: Entity,
    pub stamp: Option<(usize, u64)>,
}

fn wrap(commands: &mut Commands, parent: Entity) -> Entity {
    node(
        commands,
        parent,
        Node {
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(3),
            ..row(3.0)
        },
    )
}

fn buttons(commands: &mut Commands, parent: Entity, font: &Handle<Font>, items: &[(&str, EditAction, &str)]) {
    let group = wrap(commands, parent);
    for &(label, action, hint) in items {
        let item = node(commands, group, row(0.0));
        inspector::searchable(commands, item, label);
        let button = control(commands, item, font, label, action);
        if !hint.is_empty() {
            control_hints::attach(commands, button, hint);
        }
    }
}

pub(super) fn setup(commands: &mut Commands, inspector_root: Entity, font: &Handle<Font>) -> Pane {
    let root = node(
        commands,
        inspector_root,
        Node {
            display: Display::None,
            width: percent(100),
            row_gap: px(6),
            ..column(6.0)
        },
    );
    let skeleton = inspector::section(commands, root, font, "Скелет", "кости скелет armature bones rig", true).body;
    let bone = |action| EditAction::Bones(action);
    buttons(commands, skeleton, font, &[
        ("Добавить кость · Shift+A", bone(BoneAction::Add), "Новая кость в центре вида, направлена вверх."),
        ("Выдавить · E", bone(BoneAction::Extrude), "Новая кость растёт из выделенного конца; двигайте мышь и щёлкните, чтобы применить."),
        ("Удалить · X", bone(BoneAction::Delete), "Удалить выделенные кости; дочерние переходят к ближайшему родителю."),
    ]);
    text(commands, skeleton, font, "СИММЕТРИЯ", 11.0, MUTED);
    buttons(commands, skeleton, font, &[
        ("Зеркало X", bone(BoneAction::Mirror), "Правка кости .L сразу меняет кость .R (и наоборот)."),
        ("Симметризовать", bone(BoneAction::Symmetrize), "Скопировать выделенные кости .L/.R на другую сторону."),
        ("Имена .L/.R по стороне", bone(BoneAction::AutoName), "Добавить суффикс .L или .R по стороне модели, на которой лежит кость."),
    ]);
    text(commands, skeleton, font, "ОТОБРАЖЕНИЕ", 11.0, MUTED);
    buttons(commands, skeleton, font, &[
        ("Октаэдры", bone(BoneAction::Display(BoneDisplay::Octahedral)), ""),
        ("Линии", bone(BoneAction::Display(BoneDisplay::Stick)), ""),
    ]);

    let presets = inspector::section(commands, root, font, "Пресеты", "пресет metarig rigify человек животное", true).body;
    let hint = "Заменить скелет шаблоном в духе Rigify metarig по габаритам выбранной модели (без модели — в начале координат).";
    let items: Vec<(&str, EditAction, &str)> = Preset::ALL
        .iter()
        .map(|&preset| (preset.label(), bone(BoneAction::Preset(preset)), hint))
        .collect();
    buttons(commands, presets, font, &items);

    let active = inspector::section(commands, root, font, "Активная кость", "кость имя родитель голова хвост", true).body;
    let info = text(commands, active, font, "Кость не выбрана", 12.0, MUTED);
    commands.entity(info).insert(TextLayout::default());
    entry(commands, active, font, Field::BoneName, "Имя");
    for (label, field) in [
        ("Голова · м", Field::BoneHead as fn(usize) -> Field),
        ("Хвост · м", Field::BoneTail),
    ] {
        let pane = node(commands, active, column(2.0));
        inspector::searchable(commands, pane, label);
        text(commands, pane, font, label, 12.0, TEXT);
        let line = inspector::vector_row(commands, pane);
        for (axis, name) in ["X", "Y", "Z"].into_iter().enumerate() {
            let cell = inspector::axis_cell(commands, line, font, axis);
            entry_input(commands, cell, font, field(axis), name);
        }
    }
    text(commands, active, font, "РОДИТЕЛЬ", 11.0, MUTED);
    buttons(commands, active, font, &[
        ("Родитель · Ctrl+P", bone(BoneAction::Parent { connected: false }), "Выделенные кости станут дочерними для активной (выбранной последней), сохраняя положение."),
        ("Подключить · Ctrl+Shift+P", bone(BoneAction::Parent { connected: true }), "Как «Родитель», но голова дочерней кости встаёт в хвост родителя."),
        ("Подключена", bone(BoneAction::ToggleConnected), "Подключённая кость начинается в хвосте родителя; свободная — где угодно."),
        ("Снять родителя · Alt+P", bone(BoneAction::ClearParent), ""),
    ]);

    let document = inspector::section(commands, root, font, "Документ", "сохранить отмена повтор выделение", false).body;
    buttons(commands, document, font, &[
        ("Сохранить", EditAction::Save, ""),
        ("Отмена", EditAction::Undo, ""),
        ("Повтор", EditAction::Redo, ""),
        ("Все · A", bone(BoneAction::SelectAll), ""),
        ("Снять · Alt+A", bone(BoneAction::Deselect), ""),
        ("Инверсия · Ctrl+I", bone(BoneAction::Invert), ""),
        ("Рамка · B", EditAction::BoxSelect, ""),
    ]);

    let hierarchy = inspector::section(commands, root, font, "Иерархия костей", "иерархия дерево hierarchy outliner", true).body;
    let list = node(commands, hierarchy, column(2.0));
    Pane { root, list, info, stamp: None }
}

pub(super) fn refresh(
    commands: &mut Commands,
    pane: &mut Pane,
    font: &Handle<Font>,
    doc: Option<(usize, &Document)>,
    showing: bool,
    nodes: &mut Query<&mut Node>,
    labels: &mut Query<(&mut Text, &mut TextColor)>,
) {
    let doc = doc.filter(|(_, doc)| showing && doc.mode == Mode::Armature);
    if let Ok(mut node) = nodes.get_mut(pane.root) {
        node.display = if doc.is_some() { Display::Flex } else { Display::None };
    }
    let Some((index, doc)) = doc else {
        if pane.stamp.take().is_some() {
            commands.entity(pane.list).despawn_children();
        }
        return;
    };
    let armature = &doc.armature;
    if let Ok((mut text, _)) = labels.get_mut(pane.info) {
        let active = doc.bones.active.filter(|&bone| bone < armature.bones.len());
        text.0 = match active {
            Some(bone) => {
                let data = &armature.bones[bone];
                let parent = data.parent.map_or("нет".to_string(), |p| armature.bones[p].name.clone());
                let mirror = armature.mirror_index(bone)
                    .map_or(String::new(), |other| format!("\nПара: {}", armature.bones[other].name));
                format!(
                    "{} · {}\nРодитель: {parent} · {}\nДлина {:.3} м{mirror}",
                    data.name,
                    armature.label(bone),
                    if data.connected { "подключена" } else { "свободная" },
                    data.length(),
                )
            }
            None if armature.is_empty() => "Скелет пуст: добавьте кость (Shift+A) или выберите пресет".into(),
            None => "Кость не выбрана · щёлкните кость или сустав во вьюпорте".into(),
        };
    }
    let stamp = Some((index, doc.ui_revision));
    if pane.stamp == stamp {
        return;
    }
    pane.stamp = stamp;
    commands.entity(pane.list).despawn_children();
    if armature.is_empty() {
        text(commands, pane.list, font, "Нет костей", 12.0, MUTED);
        return;
    }
    for (bone, depth) in armature.hierarchy() {
        let data = &armature.bones[bone];
        let marker = if data.parent.is_none() {
            "◆ "
        } else if data.connected {
            "└ "
        } else {
            "┄ "
        };
        let label = format!("{marker}{} · {}", data.name, armature.label(bone));
        let item = node(
            commands,
            pane.list,
            Node {
                padding: UiRect::left(px((depth.min(12) * 10) as f32)),
                ..row(0.0)
            },
        );
        inspector::searchable(commands, item, &format!("{} {}", data.name, armature.label(bone)));
        control(commands, item, font, &label, EditAction::Bones(BoneAction::Select(bone)));
    }
}
