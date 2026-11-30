use super::*;
use bevy::{render::render_resource::TextureFormat, ui::InteractionDisabled};

#[derive(Component)]
pub(super) struct UvButton(pub UvAction);
#[derive(Component)]
pub(super) struct UvCanvas;
#[derive(Resource)]
pub(super) struct UvUi {
    pub pane: Entity,
    pub canvas: Entity,
    pub image: Handle<Image>,
    pub inspector: Entity,
    toolbar: Entity,
    decision: Entity,
    accept: Entity,
    stats: Entity,
    status: Entity,
    empty: Entity,
    caption: Entity,
    progress: Entity,
    fill: Entity,
    activity: Entity,
    resolution: Entity,
    padding: Entity,
    detect_udim: Entity,
    import_settings: [Entity; 5],
    auto: Entity,
    cancel: Entity,
    selection: Entity,
    select_all: Entity,
    selection_tools: [Entity; 4],
    axis: Vec<Entity>,
    hud: Entity,
    stats_chip: Entity,
    warning: Entity,
    zoom: Entity,
    toast: Entity,
    toast_text: Entity,
    context: Entity,
    keys: Vec<(Entity, Entity, Entity)>,
}

const KEY_HINTS: usize = 7;

/// Marks floating panels drawn over the UV canvas; clicks on them never reach the map.
#[derive(Component)]
pub(super) struct UvOverlay;
fn control(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    label: &str,
    action: UvAction,
    primary: bool,
) -> Entity {
    let e = button(
        commands,
        parent,
        font,
        label,
        Action::ModelView(ModelViewAction::Uv(action)),
        if primary {
            Look::Primary
        } else {
            Look::Regular
        },
    );
    commands
        .entity(e)
        .insert((UvButton(action), AccessibleLabel(format!("UV: {label}"))));
    e
}
fn icon_control(
    commands: &mut Commands,
    parent: Entity,
    glyph: icons::Glyph,
    label: &str,
    action: UvAction,
    hint: &str,
) -> Entity {
    let e = icons::button(
        commands,
        parent,
        glyph,
        label,
        Action::ModelView(ModelViewAction::Uv(action)),
        Look::Regular,
    );
    commands
        .entity(e)
        .insert((UvButton(action), AccessibleLabel(format!("UV: {label}"))));
    control_hints::attach(commands, e, hint);
    e
}
fn group(commands: &mut Commands, parent: Entity) -> Entity {
    node(
        commands,
        parent,
        Node {
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(4),
            align_items: AlignItems::Center,
            ..row(3.)
        },
    )
}
fn overlay(commands: &mut Commands, parent: Entity, node: Node) -> Entity {
    let e = surface(
        commands,
        parent,
        Node {
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(8)),
            ..node
        },
        Color::srgba(0.03, 0.037, 0.05, 0.94),
    );
    commands.entity(e).insert((
        UvOverlay,
        BorderColor::all(EDGE),
        BoxShadow(vec![ShadowStyle {
            color: Color::srgba(0., 0., 0., 0.45),
            x_offset: px(0),
            y_offset: px(4),
            blur_radius: px(14),
            spread_radius: px(0),
        }]),
    ));
    e
}
/// Full-width absolute strip that centers its single floating child.
fn centered(commands: &mut Commands, parent: Entity, place: Node) -> Entity {
    let e = node(
        commands,
        parent,
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            justify_content: JustifyContent::Center,
            display: Display::None,
            ..place
        },
    );
    commands.entity(e).insert(Pickable::IGNORE);
    e
}
fn segmented(commands: &mut Commands, parent: Entity) -> Entity {
    let e = surface(
        commands,
        parent,
        Node {
            padding: UiRect::all(px(2)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(8)),
            margin: UiRect::left(px(4)),
            ..row(2.)
        },
        WELL,
    );
    commands.entity(e).insert(BorderColor::all(EDGE));
    e
}
fn spacer(commands: &mut Commands, parent: Entity) {
    node(commands, parent, Node { flex_grow: 1., ..default() });
}
fn divider(commands: &mut Commands, parent: Entity) {
    let e = surface(
        commands,
        parent,
        Node {
            width: px(1),
            height: px(20),
            margin: UiRect::horizontal(px(3)),
            ..default()
        },
        EDGE,
    );
    commands.entity(e).insert(Pickable::IGNORE);
}
fn wrapping(commands: &mut Commands, parent: Entity) -> Entity {
    node(
        commands,
        parent,
        Node {
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(5),
            ..row(5.)
        },
    )
}
fn paragraph(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    label: &str,
    size: f32,
    color: Color,
) -> Entity {
    let e = text(commands, parent, font, label, size, color);
    commands.entity(e).insert(TextLayout::default());
    e
}
pub(super) fn setup(
    mut commands: Commands,
    interface: Res<Interface>,
    viewer: Res<ViewerUi>,
    mut images: ResMut<Assets<Image>>,
) {
    let toolbar = node(
        &mut commands,
        viewer.toolbar,
        Node {
            display: Display::None,
            ..row(5.)
        },
    );
    let auto = control(
        &mut commands,
        toolbar,
        &interface.font,
        "Авторазвёртка",
        UvAction::Unwrap,
        true,
    );
    let cancel = control(
        &mut commands,
        toolbar,
        &interface.font,
        "Отменить расчёт",
        UvAction::Cancel,
        false,
    );
    let pane = surface(
        &mut commands,
        viewer.content,
        Node {
            display: Display::None,
            width: percent(0),
            height: percent(100),
            min_width: px(0),
            flex_shrink: 0.,
            border: UiRect::left(px(1)),
            padding: UiRect {
                top: px(10),
                bottom: px(6),
                left: px(10),
                right: px(10),
            },
            ..column(7.)
        },
        Color::srgb(0.035, 0.045, 0.065),
    );
    commands.entity(pane).insert((
        BorderColor::all(EDGE),
        AccessibleLabel("Редактор UV-развёртки".into()),
    ));
    // Header: what is being picked, plus the two whole-map commands.
    let header = node(
        &mut commands,
        pane,
        Node {
            width: percent(100),
            align_items: AlignItems::Center,
            ..row(6.)
        },
    );
    text(&mut commands, header, &interface.font, "UV-КАРТА", 12., FOCUS);
    let modes = segmented(&mut commands, header);
    for (label, mode, hint) in [
        (
            "Острова",
            SelectMode::Islands,
            "1 · Выбирать и двигать острова. Shift добавляет, рамка по пустому месту выделяет несколько.",
        ),
        (
            "Рёбра",
            SelectMode::Edges,
            "2 · Выбирать рёбра на UV-карте или прямо на модели и резать по ним швы. Двойной щелчок — петля.",
        ),
    ] {
        let e = control(&mut commands, modes, &interface.font, label, UvAction::SelectMode(mode), false);
        control_hints::attach(&mut commands, e, hint);
    }
    spacer(&mut commands, header);
    let caption = text(&mut commands, header, &interface.font, "", 11., MUTED);
    for (label, action, hint, primary) in [
        ("До / после", UvAction::Compare, "Сравнить с UV до последней развёртки. Только просмотр.", false),
        (
            "Упаковать",
            UvAction::Pack,
            "Разложить острова по атласу без изменения их формы. Разрезы по швам становятся отдельными островами. Ctrl+Z отменяет.",
            false,
        ),
    ] {
        let e = control(&mut commands, header, &interface.font, label, action, primary);
        control_hints::attach(&mut commands, e, hint);
    }
    let decision = wrapping(&mut commands, pane);
    let accept = control(
        &mut commands,
        decision,
        &interface.font,
        "Применить UV",
        UvAction::Accept,
        true,
    );
    control(
        &mut commands,
        decision,
        &interface.font,
        "Отклонить",
        UvAction::Dismiss,
        false,
    );
    let canvas = surface(
        &mut commands,
        pane,
        Node {
            width: percent(100),
            flex_grow: 1.,
            min_height: px(80),
            overflow: Overflow::clip(),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(8)),
            ..default()
        },
        WELL,
    );
    commands.entity(canvas).insert((
        UvCanvas,
        BorderColor::all(EDGE),
        AccessibleLabel("UV-карта: выбор и перемещение островов".into()),
    ));
    let image = images.add(Image::new_target_texture(
        512,
        512,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.spawn((
        ImageNode::new(image.clone()),
        Pickable::IGNORE,
        Node {
            width: percent(100),
            height: percent(100),
            ..default()
        },
        ChildOf(canvas),
    ));
    let mut axis = Vec::new();
    for label in ["0", "0.5", "1", "0.5", "1", "U", "V"] {
        let e = text(&mut commands, canvas, &interface.font, label, 10., MUTED.with_alpha(0.75));
        commands.entity(e).insert((
            Pickable::IGNORE,
            Node {
                position_type: PositionType::Absolute,
                ..default()
            },
        ));
        axis.push(e);
    }
    // Empty state: say what is missing and offer the two ways forward right here.
    let empty = node(
        &mut commands,
        canvas,
        Node {
            position_type: PositionType::Absolute,
            left: px(0),
            right: px(0),
            top: px(0),
            bottom: px(0),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..column(6.)
        },
    );
    commands.entity(empty).insert(Pickable::IGNORE);
    let card = overlay(&mut commands, empty, Node {
        padding: UiRect::axes(px(20), px(16)),
        align_items: AlignItems::Center,
        ..column(8.)
    });
    text(&mut commands, card, &interface.font, "У объекта ещё нет UV-развёртки", 15., TEXT);
    let subtitle = paragraph(
        &mut commands,
        card,
        &interface.font,
        "Развернуть автоматически или сначала\nотметить швы по рёбрам модели",
        12.,
        MUTED,
    );
    commands.entity(subtitle).insert(TextLayout::justify(Justify::Center));
    let actions = node(&mut commands, card, row(6.));
    let e = control(&mut commands, actions, &interface.font, "Авторазвёртка", UvAction::Unwrap, true);
    control_hints::attach(&mut commands, e, "Автоматически выбрать швы и развернуть объект. Расчёт идёт в фоне.");
    let e = control(
        &mut commands,
        actions,
        &interface.font,
        "Отметить швы",
        UvAction::SelectMode(SelectMode::Edges),
        false,
    );
    control_hints::attach(&mut commands, e, "Перейти к выбору рёбер: щёлкайте по рёбрам модели и нажмите C, чтобы разрезать.");
    // Top-left: what is on the map and whether something needs attention.
    let hud = overlay(&mut commands, canvas, Node {
        position_type: PositionType::Absolute,
        left: px(8),
        top: px(8),
        padding: UiRect::axes(px(9), px(5)),
        ..row(8.)
    });
    let stats_chip = text(&mut commands, hud, &interface.font, "", 11., MUTED);
    let warning = text(&mut commands, hud, &interface.font, "", 11., ERROR);
    control_hints::attach(
        &mut commands,
        hud,
        "Заполнение — доля атласа, занятая островами. Перекрытия подсвечены красным: такие острова получат одни и те же пиксели текстуры.",
    );
    // Top-right: navigation. The zoom readout doubles as "reset to fit".
    let view = overlay(&mut commands, canvas, Node {
        position_type: PositionType::Absolute,
        right: px(8),
        top: px(8),
        padding: UiRect::all(px(3)),
        ..row(2.)
    });
    let zoom_out = control(&mut commands, view, &interface.font, "−", UvAction::ZoomOut, false);
    control_hints::attach(&mut commands, zoom_out, "Отдалить · колесо мыши");
    let zoom = control(&mut commands, view, &interface.font, "100%", UvAction::Fit, false);
    control_hints::attach(&mut commands, zoom, "F · Вписать всю UV-карту в окно");
    commands.entity(zoom).entry::<Node>().and_modify(|mut n| {
        n.min_width = px(58);
        n.justify_content = JustifyContent::Center;
    });
    let zoom_in = control(&mut commands, view, &interface.font, "+", UvAction::ZoomIn, false);
    control_hints::attach(&mut commands, zoom_in, "Приблизить · колесо мыши");
    // Top-center: transient feedback for the last command and live gesture values.
    let toast = centered(&mut commands, canvas, Node { top: px(48), ..default() });
    let bubble = overlay(&mut commands, toast, Node {
        max_width: percent(86),
        padding: UiRect::axes(px(12), px(6)),
        ..row(0.)
    });
    commands.entity(bubble).remove::<UvOverlay>().insert(Pickable::IGNORE);
    let toast_text = paragraph(&mut commands, bubble, &interface.font, "", 12., TEXT);
    // Bottom-center: commands for what is selected, shown only when they apply.
    let context = centered(&mut commands, canvas, Node { bottom: px(10), ..default() });
    let bar = overlay(&mut commands, context, Node {
        padding: UiRect::all(px(4)),
        align_items: AlignItems::Center,
        flex_shrink: 0.,
        ..row(3.)
    });
    let selection = text(&mut commands, bar, &interface.font, "", 12., FOCUS);
    commands.entity(selection).entry::<Node>().and_modify(|mut n| {
        n.margin = UiRect::horizontal(px(8));
    });
    let select_all = control(&mut commands, bar, &interface.font, "Выделить все", UvAction::SelectAll, false);
    control_hints::attach(&mut commands, select_all, "A · Выделить все острова или все рёбра — в зависимости от режима");
    let island_tools = group(&mut commands, bar);
    divider(&mut commands, island_tools);
    for (label, action, hint) in [
        ("−90°", UvAction::RotateBack, "Повернуть по часовой стрелке. R — свободный поворот за курсором"),
        ("+90°", UvAction::Rotate, "Повернуть против часовой стрелки. R — свободный поворот за курсором"),
    ] {
        let e = control(&mut commands, island_tools, &interface.font, label, action, false);
        control_hints::attach(&mut commands, e, hint);
    }
    for (glyph, label, action, hint) in [
        (icons::Glyph::FlipHorizontal, "Отразить по U", UvAction::FlipU, "Отразить по горизонтали"),
        (icons::Glyph::FlipVertical, "Отразить по V", UvAction::FlipV, "Отразить по вертикали"),
        (icons::Glyph::Rectangle, "Вписать в тайл", UvAction::FitTile, "Равномерно масштабировать выделение на весь тайл 0–1. S — свободный масштаб"),
        (icons::Glyph::Magnet, "Привязка", UvAction::Snap, "Привязка при G/R/S и перетаскивании: сетка 1/64, шаг 15°, масштаб 5%. Ctrl временно переключает"),
    ] {
        icon_control(&mut commands, island_tools, glyph, label, action, hint);
    }
    for (label, action, hint) in [
        ("−10%", UvAction::ScaleDown, "Уменьшить выделение на 10%. S — свободный масштаб за курсором"),
        ("+10%", UvAction::ScaleUp, "Увеличить выделение на 10%. S — свободный масштаб за курсором"),
    ] {
        let e = control(&mut commands, island_tools, &interface.font, label, action, false);
        control_hints::attach(&mut commands, e, hint);
    }
    let edge_tools = group(&mut commands, bar);
    divider(&mut commands, edge_tools);
    let cut = control(&mut commands, edge_tools, &interface.font, "Разрезать", UvAction::MarkSeam, true);
    control_hints::attach(
        &mut commands,
        cut,
        "C · Отметить рёбра как шов. Замкнутый разрез сразу отделяет остров — его можно перетащить. Развёртка и упаковка учитывают швы.",
    );
    for (label, action, hint) in [
        ("Убрать шов", UvAction::ClearSeam, "Shift+C · Снять отметку шва с выделенных рёбер"),
        ("Петля", UvAction::SelectLoop, "L · Продолжить выделение до петли. Двойной щелчок по ребру делает то же самое"),
    ] {
        let e = control(&mut commands, edge_tools, &interface.font, label, action, false);
        control_hints::attach(&mut commands, e, hint);
    }
    let clear_divider = surface(
        &mut commands,
        bar,
        Node { width: px(1), height: px(20), margin: UiRect::horizontal(px(3)), ..default() },
        EDGE,
    );
    let clear = icon_control(
        &mut commands,
        bar,
        icons::Glyph::Close,
        "Снять выделение",
        UvAction::Deselect,
        "Alt+A · Снять выделение",
    );
    let selection_tools = [island_tools, edge_tools, clear_divider, clear];
    // Footer: the shortcuts that apply right now, as key chips.
    let footer = node(
        &mut commands,
        pane,
        Node {
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(4),
            align_items: AlignItems::Center,
            ..row(10.)
        },
    );
    commands.entity(footer).insert(Pickable::IGNORE);
    let mut keys = Vec::new();
    for _ in 0..KEY_HINTS {
        let chip = node(&mut commands, footer, Node { align_items: AlignItems::Center, ..row(4.) });
        let key = surface(
            &mut commands,
            chip,
            Node {
                padding: UiRect::axes(px(5), px(1)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(4)),
                ..default()
            },
            Color::srgb(0.07, 0.08, 0.1),
        );
        commands.entity(key).insert(BorderColor::all(EDGE));
        let key_text = text(&mut commands, key, &interface.font, "", 10., TEXT);
        let label = text(&mut commands, chip, &interface.font, "", 11., MUTED);
        keys.push((chip, key_text, label));
    }
    let inspector = node(
        &mut commands,
        interface.inspector,
        Node {
            display: Display::None,
            width: percent(100),
            ..column(8.)
        },
    );
    let unwrap = inspector_section(
        &mut commands,
        inspector,
        &interface.font,
        "Развёртка",
        "PartUV Geometric автоматически выбирает швы и создаёт UV-острова. Нативный движок Rust + C++ входит в редактор и работает локально на CPU. Дополнительная установка не нужна.",
    );
    let unwrap = node(&mut commands, unwrap, column(5.0));
    inspector::searchable(
        &mut commands,
        unwrap,
        "развёртка авторазвёртка быстрый предпросмотр качество unwrap xatlas",
    );
    let preview_button = control(
        &mut commands,
        unwrap,
        &interface.font,
        "Быстрый предпросмотр",
        UvAction::Preview,
        false,
    );
    control_hints::attach(
        &mut commands,
        preview_button,
        "xatlas быстро строит UV. Осмотрите их и нажмите «Применить UV», чтобы добавить в историю модели.",
    );
    let choices = wrapping(&mut commands, unwrap);
    for (index, label) in ["Точнее", "Баланс", "Меньше швов"].into_iter().enumerate()
    {
        let e = control(
            &mut commands,
            choices,
            &interface.font,
            label,
            UvAction::Quality(index),
            false,
        );
        control_hints::attach(
            &mut commands,
            e,
            [
                "Меньше растяжения поверхности, больше швов. Подходит для заметных деталей и крупных планов.",
                "Баланс между растяжением и количеством швов. Рекомендуемый вариант для первой развёртки.",
                "Меньше разрезов и более крупные острова. Допускает большее растяжение поверхности.",
            ][index],
        );
    }
    let seams = inspector_section(
        &mut commands,
        inspector,
        &interface.font,
        "Подсказки для швов",
        "Авторазвёртка учитывает границы материалов, жёсткие изгибы и отмеченные области.",
    );
    let seam_tools = wrapping(&mut commands, seams);
    inspector::searchable(
        &mut commands,
        seam_tools,
        "беречь швы предложить остров очистить защиту seam",
    );
    for (label, action, hint) in [
        (
            "Беречь от швов",
            UvAction::Brush,
            "Кисть по поверхности. ЛКМ отмечает область, Shift + ЛКМ стирает. Разрезы предпочтительны по её границе.",
        ),
        (
            "Предложить остров",
            UvAction::Suggest,
            "DA Wand предложит связную область вокруг грани, по которой вы щёлкнете. Результат можно принять или отклонить.",
        ),
        (
            "Очистить защиту",
            UvAction::ClearMask,
            "Снять всю защиту швов с активного объекта.",
        ),
    ] {
        let button = control(
            &mut commands,
            seam_tools,
            &interface.font,
            label,
            action,
            false,
        );
        control_hints::attach(&mut commands, button, hint);
    }
    let atlas = inspector_section(
        &mut commands,
        inspector,
        &interface.font,
        "Упаковка",
        "Параметры следующей развёртки или упаковки. Размер задаёт целевое разрешение, отступ разделяет острова. Готовая UV-карта нормализована в диапазон 0–1.",
    );
    let size_hint = "Размер целевой текстуры: 1024², 2048² или 4096². Нажмите значение для переключения. Используется при следующей развёртке или упаковке; текстура автоматически не создаётся.";
    let options = property_row(&mut commands, atlas, &interface.font, "Размер", size_hint);
    let resolution = control(
        &mut commands,
        options,
        &interface.font,
        "2048²",
        UvAction::Resolution,
        false,
    );
    control_hints::attach(&mut commands, resolution, size_hint);
    let padding_hint = "Зазор между UV-островами в пикселях: 4, 8 или 16. Нажмите значение для переключения. Увеличьте его, если текстура растекается на соседние острова.";
    let options = property_row(
        &mut commands,
        atlas,
        &interface.font,
        "Отступ",
        padding_hint,
    );
    let padding = control(
        &mut commands,
        options,
        &interface.font,
        "8 px",
        UvAction::Padding,
        false,
    );
    control_hints::attach(&mut commands, padding, padding_hint);
    for e in [resolution, padding] {
        commands.entity(e).entry::<Node>().and_modify(|mut n| {
            n.min_width = px(82);
            n.justify_content = JustifyContent::Center;
        });
    }
    let stats = paragraph(
        &mut commands,
        atlas,
        &interface.font,
        "Выберите объект",
        12.,
        MUTED,
    );
    control_hints::attach(
        &mut commands,
        stats,
        "Число UV-островов и сумма площадей их треугольников в атласе. Это не проверка перекрытий: при наложенных островах площадь может превышать 100%. Грани за пределами 0–1 отмечаются предупреждением.",
    );
    let preview = inspector_section(
        &mut commands,
        inspector,
        &interface.font,
        "Просмотр",
        "Проверка UV на модели. Шахматная текстура и подсветка швов меняют только предпросмотр; исходные материалы сохраняются.",
    );
    let preview = wrapping(&mut commands, preview);
    inspector::searchable(
        &mut commands,
        preview,
        "шахматка швы растяжение checker seams stretch",
    );
    control(
        &mut commands,
        preview,
        &interface.font,
        "Шахматка",
        UvAction::Checker,
        false,
    );
    control(
        &mut commands,
        preview,
        &interface.font,
        "Швы",
        UvAction::Seams,
        false,
    );
    control(
        &mut commands,
        preview,
        &interface.font,
        "Растяжение",
        UvAction::Heatmap,
        false,
    );
    let changes = inspector_section(
        &mut commands,
        inspector,
        &interface.font,
        "Изменения",
        "UV изменяются в документе. Ctrl+Z отменяет последнее действие, Ctrl+Shift+Z возвращает его. Ctrl+S сохраняет основной UV-канал в исходный GLB.",
    );
    let save = wrapping(&mut commands, changes);
    inspector::searchable(
        &mut commands,
        save,
        "сохранить отменить повторить save undo redo",
    );
    for (label, action) in [
        ("Сохранить", EditAction::Save),
        ("↶", EditAction::Undo),
        ("↷", EditAction::Redo),
    ] {
        let e = if action == EditAction::Save {
            button(
                &mut commands,
                save,
                &interface.font,
                label,
                Action::ModelView(ModelViewAction::Edit(action)),
                Look::Regular,
            )
        } else {
            icons::button(
                &mut commands,
                save,
                if action == EditAction::Undo {
                    icons::Glyph::Undo
                } else {
                    icons::Glyph::Redo
                },
                if action == EditAction::Undo {
                    "Отменить"
                } else {
                    "Повторить"
                },
                Action::ModelView(ModelViewAction::Edit(action)),
                Look::Regular,
            )
        };
        commands.entity(e).insert((
            controls::EditButton(action),
            AccessibleLabel(format!(
                "UV: {}",
                match action {
                    EditAction::Undo => "Отменить",
                    EditAction::Redo => "Повторить",
                    _ => label,
                }
            )),
        ));
        control_hints::attach(
            &mut commands,
            e,
            match action {
                EditAction::Save => {
                    "Ctrl+S · Сохранить UV в исходный GLB. Геометрия, материалы и второй UV-канал сохраняются."
                }
                EditAction::Undo => {
                    "Ctrl+Z · Отменить последнее изменение UV. Вся авторазвёртка или перетаскивание острова отменяются одним шагом."
                }
                _ => "Ctrl+Shift+Z / Ctrl+Y · Вернуть отменённое изменение UV.",
            },
        );
    }
    let import = inspector_section(
        &mut commands,
        inspector,
        &interface.font,
        "Импорт модели",
        "Параметры открытия внешних моделей.",
    );
    let options = property_row(
        &mut commands,
        import,
        &interface.font,
        "Распознавать UDIM",
        UDIM_IMPORT_HINT,
    );
    let detect_udim = control(
        &mut commands,
        options,
        &interface.font,
        "Вкл.",
        UvAction::DetectUdim,
        false,
    );
    commands
        .entity(detect_udim)
        .insert(AccessibleLabel("Распознавать UDIM при импорте".into()));
    control_hints::attach(&mut commands, detect_udim, UDIM_IMPORT_HINT);
    let import_settings = super::ImportSetting::ALL.map(|setting| {
        let row = property_row(&mut commands, import, &interface.font, setting.title(), setting.hint());
        let button = control(&mut commands, row, &interface.font, "", UvAction::Import(setting), false);
        commands.entity(button).insert(AccessibleLabel(format!("{} при импорте", setting.title())));
        control_hints::attach(&mut commands, button, setting.hint());
        button
    });
    let progress = node(
        &mut commands,
        unwrap,
        Node {
            display: Display::None,
            ..column(7.)
        },
    );
    let track = surface(
        &mut commands,
        progress,
        Node {
            width: percent(100),
            height: px(5),
            overflow: Overflow::clip(),
            border_radius: BorderRadius::MAX,
            ..default()
        },
        WELL,
    );
    let fill = surface(
        &mut commands,
        track,
        Node {
            height: percent(100),
            width: percent(0),
            border_radius: BorderRadius::MAX,
            ..default()
        },
        FOCUS,
    );
    let activity = text(&mut commands, progress, &interface.font, "", 12., MUTED);
    let status = paragraph(
        &mut commands,
        changes,
        &interface.font,
        "Нет изменений",
        12.,
        MUTED,
    );
    control_hints::attach(
        &mut commands,
        status,
        "Изменения UV сохраняются только по команде Ctrl+S. Ошибки расчёта не меняют исходную модель.",
    );
    commands.insert_resource(UvUi {
        pane,
        canvas,
        image: image.clone(),
        inspector,
        toolbar,
        decision,
        accept,
        stats,
        status,
        empty,
        caption,
        progress,
        fill,
        activity,
        resolution,
        padding,
        detect_udim,
        import_settings,
        auto,
        cancel,
        selection,
        select_all,
        selection_tools,
        axis,
        hud,
        stats_chip,
        warning,
        zoom,
        toast,
        toast_text,
        context,
        keys,
    });
    view::setup(&mut commands, image);
}

fn property_row(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    title: &str,
    hint: &str,
) -> Entity {
    let line = node(
        commands,
        parent,
        Node {
            width: percent(100),
            justify_content: JustifyContent::SpaceBetween,
            ..row(8.)
        },
    );
    inspector::searchable(commands, line, title);
    let title = text(commands, line, font, title, 12., MUTED);
    control_hints::attach(commands, title, hint);
    line
}

fn label(
    entity: Entity,
    value: &str,
    children: &Query<&Children>,
    texts: &mut Query<(&mut Text, &mut TextColor)>,
) {
    if let Ok(children) = children.get(entity) {
        for child in children.iter() {
            if let Ok((mut text, _)) = texts.get_mut(child) {
                if text.0 != value {
                    text.0 = value.into();
                }
            }
        }
    }
}
pub(super) fn refresh(
    mut commands: Commands,
    editor: Res<Editor>,
    editing: Res<State>,
    uv: Res<UvState>,
    ui: Res<UvUi>,
    interface: Res<Interface>,
    viewer: Res<ViewerUi>,
    time: Res<Time>,
    mut nodes: Query<&mut Node>,
    mut texts: Query<(&mut Text, &mut TextColor)>,
    children: Query<&Children>,
    controls: Query<(Entity, &UvButton)>,
    mut backgrounds: Query<&mut BackgroundColor>,
    canvases: Query<&ComputedNode, With<UvCanvas>>,
    mut toast: Local<(String, f32)>,
) {
    let doc = editor.viewing_model.and_then(|i| editing.documents.get(&i));
    let showing = doc.is_some_and(|d| d.mode == Mode::Uv)
        && editor.pending.is_none()
        && editor.viewing_image.is_none();
    for (entity, visible) in [
        (ui.pane, showing || uv.split > 0.002),
        (ui.inspector, showing),
        (ui.toolbar, showing),
        (ui.decision, showing && uv.proposal.is_some()),
        (ui.cancel, showing && (uv.job.is_some() || uv.relocation.is_some())),
        (ui.progress, showing && uv.job.is_some()),
        (ui.empty, showing && uv.atlas.area < 1e-9 && uv.job.is_none()),
        (ui.context, showing && uv.atlas.area > 1e-9 && uv.drag.is_none() && uv.proposal.is_none() && uv.tool == Tool::Select),
        (ui.select_all, showing && !uv.has_selection()),
        (ui.hud, showing && uv.atlas.area > 1e-9),
    ] {
        if let Ok(mut node) = nodes.get_mut(entity) {
            node.display = if visible {
                Display::Flex
            } else {
                Display::None
            };
        }
    }
    if let Ok(mut pane) = nodes.get_mut(ui.pane) {
        pane.width = percent(uv.split * 49.);
    }
    if let Ok(mut toolbar) = nodes.get_mut(viewer.toolbar) {
        toolbar.right = if showing {
            percent(uv.split * 49. + 1.)
        } else {
            px(super::super::shading::TOOLBAR_RESERVE)
        };
        toolbar.padding.right = px(if showing {
            super::super::shading::TOOLBAR_RESERVE
        } else {
            0.0
        });
    }
    if !showing {
        return;
    }
    // Contextual commands: only those that apply to the current selection are shown.
    for (index, entity) in ui.selection_tools.iter().enumerate() {
        let visible = uv.has_selection()
            && match index {
                0 => uv.select_mode == SelectMode::Islands,
                1 => uv.select_mode == SelectMode::Edges,
                _ => true,
            };
        if let Ok(mut node) = nodes.get_mut(*entity) {
            node.display = if visible { Display::Flex } else { Display::None };
        }
    }
    for (entity, control) in &controls {
        let available = uv.available(control.0, editor.viewing_model, &editing);
        if available {
            commands.entity(entity).try_remove::<InteractionDisabled>();
        } else {
            commands.entity(entity).try_insert(InteractionDisabled);
        }
        if uv.active(control.0) {
            commands.entity(entity).try_insert((
                BackgroundColor(ACTIVE),
                BorderColor::all(FOCUS.with_alpha(0.65)),
            ));
        }
    }
    label(
        ui.accept,
        if matches!(
            uv.proposal.as_ref().map(|p| &p.result),
            Some(Proposed::Island(_))
        ) {
            "Принять область"
        } else {
            "Применить UV"
        },
        &children,
        &mut texts,
    );
    if let Ok((mut text, _)) = texts.get_mut(ui.stats) {
        text.0 = doc.and_then(|d| d.active()).map_or_else(
            || "Выберите объект модели".into(),
            |_o| {
                let mut stats = format!(
                    "{} островов · UV {:0.1}%{}",
                    uv.atlas.count,
                    uv.atlas.area * 100.,
                    if uv.atlas.outside > 0 {
                        format!("\nВне атласа: {} граней", uv.atlas.outside)
                    } else {
                        String::new()
                    }
                );
                if uv.heatmap
                    && let Some(r) = uv.atlas.angular_p95
                {
                    stats.push_str(&format!(
                        "\nИскажение P95 · {}\nБирюзовый 1× · жёлтый 1,5× · красный ≥2×",
                        if r.is_finite() {
                            format!("{r:.2}×")
                        } else {
                            "∞".into()
                        }
                    ));
                }
                stats
            },
        );
    }
    if let Ok((mut text, mut color)) = texts.get_mut(ui.status) {
        let content = if !uv.error.is_empty() {
            &uv.error
        } else if !uv.status.is_empty() && uv.job.is_none() {
            &uv.status
        } else if doc.is_some_and(|d| d.dirty()) {
            "Есть изменения"
        } else {
            "Нет изменений"
        };
        text.0 = content.into();
        color.0 = if !uv.error.is_empty() {
            ERROR
        } else if uv.reveal > 0.01 {
            FOCUS
        } else {
            MUTED
        };
    }
    if let Ok((mut text, _)) = texts.get_mut(ui.caption) {
        let content = if uv.comparing {
            "Исходная UV · только просмотр"
        } else if matches!(uv.proposal.as_ref().map(|p| &p.result), Some(Proposed::Layout(_))) {
            "Предпросмотр"
        } else {
            ""
        };
        if text.0 != content {
            text.0 = content.into();
        }
    }
    let selected_faces = (uv.selected.len(), uv.atlas.count);
    if let Ok((mut text, _)) = texts.get_mut(ui.stats_chip) {
        text.0 = format!(
            "{} {} · заполнение {:.0}%",
            uv.atlas.count,
            plural(uv.atlas.count, ["остров", "острова", "островов"]),
            uv.atlas.area * 100.
        );
    }
    if let Ok((mut text, _)) = texts.get_mut(ui.warning) {
        let mut issues = Vec::new();
        if !uv.atlas.overlapping.is_empty() {
            issues.push(format!("перекрытия: {}", uv.atlas.overlapping.len()));
        }
        if uv.atlas.outside > 0 {
            issues.push(format!("вне тайла: {} гр.", uv.atlas.outside));
        }
        let content = issues.join(" · ");
        if text.0 != content {
            text.0 = content;
        }
    }
    label(ui.zoom, &format!("{:.0}%", uv.zoom * 100.), &children, &mut texts);
    let _ = selected_faces;
    if let Ok(computed) = canvases.get(ui.canvas) {
        let size = computed.size() * computed.inverse_scale_factor();
        if size.min_element() > 2. {
            let height = 1.18_f32.max(1.18 / (size.x / size.y).max(0.01)) / uv.zoom;
            let screen = |p: Vec2| {
                let d = (p - uv.center) / height * size.y;
                size * 0.5 + Vec2::new(d.x, -d.y)
            };
            let tile = doc
                .and_then(|d| d.active())
                .and_then(|o| o.udim_tiles().next().filter(|_| o.materials.iter().all(|m| m.udim().is_some())))
                .map_or(Vec2::ZERO, |tile| tile.offset());
            // Ticks: U along the bottom edge of the tile, V along its left edge.
            let anchors = [
                (tile + Vec2::new(0., 0.), Vec2::new(-4., 4.)),
                (tile + Vec2::new(0.5, 0.), Vec2::new(-8., 4.)),
                (tile + Vec2::new(1., 0.), Vec2::new(-3., 4.)),
                (tile + Vec2::new(0., 0.5), Vec2::new(-24., -7.)),
                (tile + Vec2::new(0., 1.), Vec2::new(-12., -7.)),
                (tile + Vec2::new(1., 0.), Vec2::new(10., -7.)),
                (tile + Vec2::new(0., 1.), Vec2::new(-4., -22.)),
            ];
            for (entity, (at, nudge)) in ui.axis.iter().zip(anchors) {
                if let Ok(mut node) = nodes.get_mut(*entity) {
                    let p = screen(at) + nudge;
                    node.left = px(p.x);
                    node.top = px(p.y);
                }
            }
        }
    }
    // Toast: live gesture values first, then the last error or result. Results fade after a few seconds.
    let snap = if uv.snap { " · привязка" } else { "" };
    let gesture = uv.drag.as_ref().filter(|d| d.modal || d.gesture != Gesture::Move || d.changed).map(|drag| {
        match drag.gesture {
            Gesture::Move if drag.tile_delta.is_some() => {
                "Отпустите, чтобы перенести острова и их рисование на другую плитку".to_string()
            }
            Gesture::Move => {
                let d = drag.current - drag.start;
                format!("Перемещение   U {:+.3}   V {:+.3}{snap}", d.x, d.y)
            }
            Gesture::Rotate => format!("Поворот   {:+.1}°{snap}", drag.value),
            Gesture::Scale => format!("Масштаб   {:.2}×{snap}", drag.value),
        }
    });
    let tool = match uv.tool {
        Tool::Wand => Some("Щёлкните по грани модели — DA Wand предложит остров вокруг неё".to_string()),
        Tool::Brush => Some("Рисуйте по модели, чтобы беречь область от швов · Shift — стереть".to_string()),
        Tool::Select => None,
    };
    let message = if !uv.error.is_empty() {
        uv.error.clone()
    } else if uv.job.is_none() {
        uv.status.clone()
    } else {
        String::new()
    };
    if message != toast.0 {
        *toast = (message, 0.);
    } else {
        toast.1 += time.delta_secs();
    }
    let (content, error) = match (gesture, tool) {
        (Some(g), _) => (g, false),
        _ if !toast.0.is_empty() && toast.1 < 5. => (toast.0.clone(), !uv.error.is_empty()),
        (_, Some(t)) => (t, false),
        _ => (String::new(), false),
    };
    if let Ok(mut node) = nodes.get_mut(ui.toast) {
        node.display = if content.is_empty() { Display::None } else { Display::Flex };
    }
    if let Ok((mut text, mut color)) = texts.get_mut(ui.toast_text) {
        if text.0 != content {
            text.0 = content;
        }
        color.0 = if error { ERROR } else { TEXT };
    }
    let hints: &[(&str, &str)] = if uv.drag.as_ref().is_some_and(|d| d.modal) {
        &[("ЛКМ", "применить"), ("Esc", "отменить"), ("Ctrl", "привязка")]
    } else if uv.tool != Tool::Select {
        &[("ЛКМ", "по модели"), ("Esc", "выйти из инструмента")]
    } else if uv.select_mode == SelectMode::Edges {
        &[
            ("ЛКМ", "ребро"),
            ("2×ЛКМ", "петля"),
            ("C", "разрезать"),
            ("Shift+C", "убрать шов"),
            ("A", "все"),
            ("F", "вписать"),
            ("СКМ", "панорама"),
        ]
    } else {
        &[
            ("ЛКМ", "выбрать / тянуть"),
            ("Shift", "добавить"),
            ("G R S", "двигать, вращать, масштаб"),
            ("A", "все"),
            ("F", "вписать"),
            ("СКМ", "панорама"),
        ]
    };
    for (index, (chip, key, text_entity)) in ui.keys.iter().enumerate() {
        let hint = hints.get(index);
        if let Ok(mut node) = nodes.get_mut(*chip) {
            node.display = if hint.is_some() { Display::Flex } else { Display::None };
        }
        if let Some((k, l)) = hint {
            for (entity, value) in [(*key, *k), (*text_entity, *l)] {
                if let Ok((mut text, _)) = texts.get_mut(entity)
                    && text.0 != value
                {
                    text.0 = value.into();
                }
            }
        }
    }
    if let Ok((mut text, _)) = texts.get_mut(ui.selection) {
        let content = if !uv.has_selection() {
            if uv.select_mode == SelectMode::Edges {
                "Щёлкните по ребру на карте или модели".to_string()
            } else {
                "Щёлкните по острову или обведите рамкой".to_string()
            }
        } else if uv.select_mode == SelectMode::Edges {
            let marked = doc
                .and_then(|d| d.active())
                .map_or(0, |o| uv.edges.iter().filter(|e| o.geometry.uv_seams.contains(e)).count());
            let mut label = format!(
                "{} {}",
                uv.edges.len(),
                plural(uv.edges.len(), ["ребро", "ребра", "рёбер"])
            );
            if marked > 0 {
                label.push_str(&format!(" · {marked} {}", plural(marked, ["шов", "шва", "швов"])));
            }
            label
        } else {
            format!(
                "{} {}",
                uv.selected.len(),
                plural(uv.selected.len(), ["остров", "острова", "островов"])
            )
        };
        if text.0 != content {
            text.0 = content;
        }
    }
    if let Ok((mut text, _)) = texts.get_mut(ui.activity) {
        text.0 = format!("{} · {:0.0} с", uv.status, uv.elapsed);
    }
    if let Ok(mut fill) = nodes.get_mut(ui.fill) {
        fill.width = percent(if uv.progress < 0.05 {
            20.
        } else {
            uv.progress * 100.
        });
    }
    if let Ok(mut background) = backgrounds.get_mut(ui.fill) {
        background.0 = FOCUS.with_alpha(0.65 + 0.35 * (time.elapsed_secs() * 3.).sin().abs());
    }
    label(
        ui.resolution,
        &format!("{}²", uv.resolution),
        &children,
        &mut texts,
    );
    label(
        ui.padding,
        &format!("{} px", uv.padding),
        &children,
        &mut texts,
    );
    label(
        ui.detect_udim,
        if uv.detect_udim_on_import() { "Вкл." } else { "Выкл." },
        &children,
        &mut texts,
    );
    for (entity, setting) in ui.import_settings.into_iter().zip(super::ImportSetting::ALL) {
        label(entity, &uv.import_label(setting), &children, &mut texts);
    }
    label(
        ui.auto,
        if uv
            .job
            .as_ref()
            .is_some_and(|j| j.action == UvAction::Unwrap)
        {
            "Разворачиваем…"
        } else {
            "Авторазвёртка"
        },
        &children,
        &mut texts,
    );
    if let Ok((mut text, _)) = texts.get_mut(interface.kind) {
        text.0 = "UV-развёртка".into();
    }
}

fn plural(n: usize, forms: [&'static str; 3]) -> &'static str {
    match (n % 10, n % 100) {
        (1, x) if x != 11 => forms[0],
        (2..=4, x) if !(12..=14).contains(&x) => forms[1],
        _ => forms[2],
    }
}
