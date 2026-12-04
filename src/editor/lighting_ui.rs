//! Lighting controls keep view preferences separate from undoable scene data.
use super::*;
use crate::{
    editor::{
        lighting::{EnvironmentField, LightField, LightingAction},
        scene_hierarchy::HierarchyAction,
    },
    lighting::{EnvironmentPreset, LightKind, LightPreset, LightingPreset},
};
use bevy::{input_focus::FocusCause, window::WindowCloseRequested};

#[path = "lighting_controls.rs"]
mod controls;
use controls::{color_editor, scalar};
pub(crate) use controls::{input as edit_controls, refresh as refresh_controls};

const MENU_WIDTH: f32 = 450.0;
const ADD_MENU_WIDTH: f32 = 172.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AddMenu {
    Objects,
    Lights,
}

struct NameDraft {
    room: Room,
    light: u32,
    kind: LightKind,
    original: String,
    value: String,
}

impl NameDraft {
    fn clean_name(&self) -> String {
        let value: String = self
            .value
            .chars()
            .filter(|value| !value.is_control())
            .take(128)
            .collect();
        let value = value.trim();
        if value.is_empty() {
            self.kind.label().into()
        } else {
            value.into()
        }
    }
}

#[derive(Resource)]
pub(crate) struct LightingUi {
    add: Entity,
    choices: Entity,
    folder_choice: Entity,
    light_choice: Entity,
    menu: Entity,
    menu_first: Entity,
    inspector: Entity,
    name: Entity,
    tooltip: Entity,
    tooltip_label: Entity,
    open_menu: Option<AddMenu>,
    pointer_consumed: bool,
    controls: controls::State,
    name_draft: Option<NameDraft>,
    hint_target: Option<Entity>,
    hint_elapsed: f32,
}

impl LightingUi {
    fn menu_entity(&self, menu: AddMenu) -> Entity {
        match menu {
            AddMenu::Objects => self.choices,
            AddMenu::Lights => self.menu,
        }
    }

    pub fn is_menu_open(&self) -> bool {
        self.open_menu.is_some()
    }

    pub fn blocks_scene_input(&self) -> bool {
        self.is_menu_open() || self.pointer_consumed || self.controls.active()
    }

    pub fn is_control_active(&self) -> bool {
        self.controls.active()
    }

    pub fn name_has_changes(&self, editor: &Editor) -> bool {
        self.name_draft
            .as_ref()
            .is_some_and(|draft| draft.room == editor.room && draft.clean_name() != draft.original)
    }
}

#[derive(Component)]
pub(crate) struct NameInput;

#[derive(Component)]
pub(crate) struct Help(pub(super) std::borrow::Cow<'static, str>);

#[derive(Clone, Copy, Component)]
pub(crate) enum VisibleWhen {
    Light,
    Environment,
    Hdri,
    Local,
    Radius,
    Spot,
    Rect,
    NonRect,
    Temperature,
    Fog,
    Directional,
    FogVolume,
}

#[derive(Clone, Copy, Component)]
pub(crate) enum Choice {
    Kind(LightKind),
    Environment(Option<EnvironmentPreset>),
    HdriBackground,
    Enabled,
    Temperature,
    Shadows,
    ContactShadows,
    Imported,
    GlobalShadows,
    #[cfg(target_os = "macos")]
    FullPreviewShadows,
    Fog,
    Resolution(u32),
    Menu,
    Gizmos,
}

#[derive(Clone, Copy, Component)]
pub(crate) enum DynamicLabel {
    HdriBackground,
    Enabled,
    Temperature,
    Shadows,
    ContactShadows,
    Imported,
    GlobalShadows,
    #[cfg(target_os = "macos")]
    FullPreviewShadows,
    Fog,
    ToneMap,
    Intensity,
    Gizmos,
}

#[derive(Clone, Copy, Component)]
pub(crate) enum Swatch {
    Light,
    Ambient,
    Fog,
    FogVolume,
}

fn help(commands: &mut Commands, button: Entity, label: &'static str) {
    commands.entity(button).insert(Help(label.into()));
}

fn light_button(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    label: &str,
    action: LightingAction,
    hint: &'static str,
) -> Entity {
    let button = button(
        commands,
        parent,
        font,
        label,
        Action::Lighting(action),
        Look::Regular,
    );
    help(commands, button, hint);
    button
}

fn dynamic_button(
    commands: &mut Commands,
    parent: Entity,
    font_handle: &Handle<Font>,
    label: &str,
    action: LightingAction,
    choice: Choice,
    dynamic: DynamicLabel,
    hint: &'static str,
) {
    let item = node(commands, parent, column(0.0));
    inspector::searchable(commands, item, label);
    let button = control(
        commands,
        item,
        Action::Lighting(action),
        Look::Regular,
        Node {
            height: px(29),
            padding: UiRect::horizontal(px(8)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(5)),
            overflow: Overflow::clip(),
            ..row(5.0)
        },
    );
    commands
        .entity(button)
        .insert((choice, Help(hint.into()), AccessibleLabel(hint.into())));
    let label = text(commands, button, font_handle, label, 12.0, TEXT);
    commands.entity(label).insert(dynamic);
}

fn section(commands: &mut Commands, parent: Entity, font: &Handle<Font>, title: &str) {
    let line = node(
        commands,
        parent,
        Node {
            width: percent(100),
            margin: UiRect::top(px(7)),
            height: px(21),
            flex_shrink: 0.0,
            ..row(0.0)
        },
    );
    text(commands, line, font, title, 10.0, MUTED);
}

fn fog_volume_panel(
    commands: &mut Commands,
    panel: Entity,
    font_handle: &Handle<Font>,
    images: &mut Assets<Image>,
) {
    use crate::editor::fog_volume::FogField as F;
    let scope = pane(commands, panel, VisibleWhen::FogVolume);
    let rows = |commands: &mut Commands, body, fields: &[(&str, F, &str)]| {
        for &(label, field, unit) in fields {
            scalar(commands, body, font_handle, label, Field::Fog(field), unit);
        }
    };
    let look = inspector::section(
        commands,
        scope,
        font_handle,
        "Туман",
        "fog volume туман объёмный",
        true,
    )
    .body;
    color_editor(commands, look, font_handle, Swatch::FogVolume, images);
    rows(
        commands,
        look,
        &[
            ("Плотность", F::Density, "1/м"),
            ("Высота слоя", F::Height, "× бокс"),
            ("Мягкость верха", F::Softness, "× бокс"),
            ("Размер клубов", F::NoiseScale, "м"),
            ("Детализация", F::Detail, ""),
            ("Направленность света", F::Anisotropy, ""),
            ("Фоновый свет", F::Ambient, "×"),
        ],
    );
    let motion = inspector::section(
        commands,
        scope,
        font_handle,
        "Движение тумана",
        "fog wind regrow swirl ветер",
        true,
    )
    .body;
    rows(
        commands,
        motion,
        &[
            ("Ветер X", F::WindX, "м/с"),
            ("Ветер Z", F::WindZ, "м/с"),
            ("Восстановление", F::Regrow, "с"),
            ("Затухание вихрей", F::Damping, "с"),
            ("Завихрённость", F::Swirl, ""),
        ],
    );
    let quality = inspector::section(
        commands,
        scope,
        font_handle,
        "Качество тумана",
        "fog quality resolution steps качество",
        false,
    )
    .body;
    rows(
        commands,
        quality,
        &[
            ("Сетка симуляции", F::Resolution, "клеток"),
            ("Шаги луча", F::Steps, ""),
        ],
    );
}

fn pane(commands: &mut Commands, parent: Entity, condition: VisibleWhen) -> Entity {
    let pane = node(
        commands,
        parent,
        Node {
            width: percent(100),
            ..column(5.0)
        },
    );
    commands.entity(pane).insert(condition);
    pane
}

fn wrap(commands: &mut Commands, parent: Entity, gap: f32) -> Entity {
    node(
        commands,
        parent,
        Node {
            width: percent(100),
            flex_wrap: FlexWrap::Wrap,
            row_gap: px(gap),
            ..row(gap)
        },
    )
}

fn palette(commands: &mut Commands, parent: Entity) {
    let palette = node(
        commands,
        parent,
        Node {
            width: percent(100),
            ..row(6.0)
        },
    );
    for (name, rgb) in [
        ("Белый", [255, 255, 255]),
        ("Тёплый", [255, 194, 122]),
        ("Холодный", [155, 196, 255]),
        ("Красный", [255, 72, 55]),
        ("Зелёный", [100, 255, 156]),
        ("Синий", [72, 135, 255]),
        ("Фиолетовый", [190, 105, 255]),
    ] {
        let button = control(
            commands,
            palette,
            Action::Lighting(LightingAction::SetColor(rgb)),
            Look::Regular,
            Node {
                width: px(29),
                height: px(27),
                justify_content: JustifyContent::Center,
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(5)),
                ..row(0.0)
            },
        );
        commands.entity(button).insert((
            AccessibleLabel(format!("Цвет света: {name}")),
            Help("Выбрать готовый цвет. Оттенок, насыщенность и яркость можно изменить в палитре выше.".into()),
        ));
        let chip = surface(
            commands,
            button,
            Node {
                width: px(19),
                height: px(17),
                border_radius: BorderRadius::all(px(3)),
                ..default()
            },
            Color::srgb_u8(rgb[0], rgb[1], rgb[2]),
        );
        commands.entity(chip).insert(Pickable::IGNORE);
    }
}

fn light_icon(commands: &mut Commands, parent: Entity, kind: LightKind) {
    let icon = node(
        commands,
        parent,
        Node {
            width: px(32),
            height: px(31),
            flex_shrink: 0.0,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            ..default()
        },
    );
    commands.entity(icon).insert(Pickable::IGNORE);
    let glyph = match kind {
        LightKind::Point => icons::Glyph::Lightbulb,
        LightKind::Directional => icons::Glyph::Sun,
        LightKind::Spot => icons::Glyph::Spotlight,
        LightKind::Rect => icons::Glyph::Rectangle,
    };
    icons::spawn(commands, icon, glyph, 28.0, AMBER);
}

pub(crate) fn setup(
    commands: &mut Commands,
    tree_header: Entity,
    inspector: Entity,
    root: Entity,
    font_handle: &Handle<Font>,
    images: &mut Assets<Image>,
) {
    let add = control(
        commands,
        tree_header,
        Action::SceneAddMenu,
        Look::Regular,
        Node {
            height: px(29),
            padding: UiRect::horizontal(px(8)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(5)),
            flex_shrink: 0.0,
            ..row(4.0)
        },
    );
    icons::themed(commands, add, icons::Glyph::Plus, 15.0);
    icons::themed(commands, add, icons::Glyph::ChevronDown, 11.0);
    commands
        .entity(add)
        .insert((AccessibleLabel("Добавить в сцену".into()), Choice::Menu));
    let choices = surface(
        commands,
        root,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            width: px(ADD_MENU_WIDTH),
            padding: UiRect::all(px(5)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(7)),
            overflow: Overflow::scroll_y(),
            ..column(2.0)
        },
        PANEL,
    );
    commands.entity(choices).insert((
        ZIndex(70),
        TabGroup::modal(),
        BorderColor::all(EDGE),
        AccessibleLabel("Добавление в сцену".into()),
    ));
    let mut choice = |label, glyph, action| {
        let item = button(commands, choices, font_handle, label, action, Look::Outline);
        let icon = icons::themed(commands, item, glyph, 15.0);
        commands.entity(item).insert_children(0, &[icon]);
        item
    };
    let folder_choice = choice(
        "Папка",
        icons::Glyph::Folder,
        Action::Hierarchy(HierarchyAction::AddFolder),
    );
    let light_choice = choice("Свет", icons::Glyph::Lightbulb, Action::LightMenu);
    choice(
        "Туман",
        icons::Glyph::Fog,
        Action::Hierarchy(HierarchyAction::AddFog),
    );
    let menu = surface(
        commands,
        root,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            top: px(TOP),
            left: px(12),
            width: px(MENU_WIDTH),
            padding: UiRect::all(px(12)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(9)),
            overflow: Overflow::scroll_y(),
            ..column(9.0)
        },
        PANEL,
    );
    commands.entity(menu).insert((
        ZIndex(70),
        TabGroup::modal(),
        AccessibleLabel("Добавление света и схемы освещения".into()),
    ));
    text(commands, menu, font_handle, "Добавить свет", 17.0, TEXT);
    let kinds = node(
        commands,
        menu,
        Node {
            width: percent(100),
            ..row(8.0)
        },
    );
    let mut menu_first = add;
    for (label, kind, preset, hint) in [
        (
            "Точечный",
            LightKind::Point,
            LightPreset::Bulb,
            "Лампа светит во все стороны. Интенсивность измеряется в люменах.",
        ),
        (
            "Прожектор",
            LightKind::Spot,
            LightPreset::Spot,
            "Направленный конус света. Внутренний и внешний углы регулируются в инспекторе.",
        ),
        (
            "Солнце",
            LightKind::Directional,
            LightPreset::Sun,
            "Параллельные лучи без ограничения дальности. Освещённость измеряется в люксах.",
        ),
        (
            "Панель",
            LightKind::Rect,
            LightPreset::Softbox,
            "Прямоугольный источник с шириной и высотой. Панель не отбрасывает тени.",
        ),
    ] {
        let card = control(
            commands,
            kinds,
            Action::Lighting(LightingAction::Add(preset)),
            Look::Asset,
            Node {
                width: px(99),
                height: px(80),
                flex_shrink: 0.0,
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(7)),
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..column(7.0)
            },
        );
        commands.entity(card).insert((
            AccessibleLabel(format!("Добавить: {label}")),
            Help(hint.into()),
        ));
        if kind == LightKind::Point {
            menu_first = card;
        }
        light_icon(commands, card, kind);
        text(commands, card, font_handle, label, 12.0, TEXT);
    }
    section(commands, menu, font_handle, "ГОТОВЫЕ ИСТОЧНИКИ");
    let presets = wrap(commands, menu, 5.0);
    for preset in LightPreset::ALL {
        light_button(
            commands,
            presets,
            font_handle,
            preset.label(),
            LightingAction::Add(preset),
            "Добавить один готовый источник. Его цвет, яркость и положение можно изменить в инспекторе.",
        );
    }
    section(commands, menu, font_handle, "СХЕМЫ СЦЕНЫ");
    let schemes = wrap(commands, menu, 5.0);
    for preset in LightingPreset::ALL {
        light_button(
            commands,
            schemes,
            font_handle,
            preset.label(),
            LightingAction::ApplyPreset(preset),
            "Применить готовый набор света и настройки окружения. Отмена возвращает предыдущее освещение.",
        );
    }
    let environment = button(
        commands,
        menu,
        font_handle,
        "Окружение, HDRI и экспозиция…",
        Action::Select(Selection::Environment),
        Look::Regular,
    );
    help(
        commands,
        environment,
        "Открыть настройки HDRI, отражений, фонового света, экспозиции, теней и тумана.",
    );
    dynamic_button(
        commands,
        menu,
        font_handle,
        "Значки света: вкл.",
        LightingAction::ToggleGizmos,
        Choice::Gizmos,
        DynamicLabel::Gizmos,
        "Показывать значки и контуры источников в редакторе. Это настройка интерфейса, она не меняет освещение сцены.",
    );
    text(
        commands,
        menu,
        font_handle,
        "Esc или клик снаружи — закрыть",
        11.0,
        MUTED,
    );

    let panel = node(
        commands,
        inspector,
        Node {
            display: Display::None,
            width: percent(100),
            ..column(6.0)
        },
    );
    fog_volume_panel(commands, panel, font_handle, images);
    let light_scope = pane(commands, panel, VisibleWhen::Light);
    let light = inspector::section(
        commands,
        light_scope,
        font_handle,
        "Источник света",
        "light intensity",
        true,
    )
    .body;
    let name = commands
        .spawn((
            NameInput,
            TextInput,
            EditableText::new(""),
            crate::ui_theme::text_cursor_style(),
            AccessibleLabel("Имя источника света".into()),
            font(font_handle, 13.0),
            TextColor(TEXT),
            TextLayout::no_wrap(),
            TabIndex(0),
            BackgroundColor(WELL),
            BorderColor::all(EDGE),
            ChildOf(light),
            Node {
                width: percent(100),
                height: px(29),
                flex_shrink: 0.0,
                padding: UiRect::axes(px(7), px(5)),
                border: UiRect::all(px(1)),
                border_radius: BorderRadius::all(px(5)),
                overflow: Overflow::clip(),
                ..default()
            },
        ))
        .id();
    inspector::searchable(commands, name, "имя источника name");
    let kinds = wrap(commands, light, 3.0);
    inspector::searchable(
        commands,
        kinds,
        "тип точка конус прожектор солнце панель point spot sun directional rect type",
    );
    for (label, kind) in [
        ("Точка", LightKind::Point),
        ("Конус", LightKind::Spot),
        ("Солнце", LightKind::Directional),
        ("Панель", LightKind::Rect),
    ] {
        let choice = light_button(
            commands,
            kinds,
            font_handle,
            label,
            LightingAction::SetKind(kind),
            "Изменить тип выбранного источника, сохранив его положение и имя.",
        );
        commands.entity(choice).insert(Choice::Kind(kind));
    }
    dynamic_button(
        commands,
        light,
        font_handle,
        "Свет включён",
        LightingAction::ToggleEnabled,
        Choice::Enabled,
        DynamicLabel::Enabled,
        "Включить или выключить источник, сохранив все его настройки.",
    );
    let intensity = scalar(
        commands,
        light,
        font_handle,
        "Интенсивность",
        Field::Light(LightField::Intensity),
        "лм",
    );
    commands.entity(intensity).insert(DynamicLabel::Intensity);
    let local = pane(commands, light, VisibleWhen::Local);
    scalar(
        commands,
        local,
        font_handle,
        "Дальность",
        Field::Light(LightField::Range),
        "м",
    );
    let light = inspector::section(
        commands,
        light_scope,
        font_handle,
        "Цвет",
        "color rgb kelvin",
        false,
    )
    .body;
    color_editor(commands, light, font_handle, Swatch::Light, images);
    palette(commands, light);
    dynamic_button(
        commands,
        light,
        font_handle,
        "Температура: выкл.",
        LightingAction::ToggleTemperature,
        Choice::Temperature,
        DynamicLabel::Temperature,
        "Рассчитать цвет по температуре в Кельвинах. Тёплая лампа — около 2700 K, дневной свет — 6500 K.",
    );
    let temperature = pane(commands, light, VisibleWhen::Temperature);
    scalar(
        commands,
        temperature,
        font_handle,
        "Температура",
        Field::Light(LightField::Temperature),
        "K",
    );
    let kelvin = wrap(commands, temperature, 3.0);
    inspector::searchable(commands, kelvin, "температура kelvin");
    for (label, value) in [("2700 K", 2700.0), ("4000 K", 4000.0), ("6500 K", 6500.0)] {
        light_button(
            commands,
            kelvin,
            font_handle,
            label,
            LightingAction::SetNumber(Field::Light(LightField::Temperature), value),
            "Быстро задать цветовую температуру выбранного источника.",
        );
    }
    let light = inspector::section(
        commands,
        light_scope,
        font_handle,
        "Форма и тени",
        "shape shadows",
        false,
    )
    .body;
    let radius = pane(commands, light, VisibleWhen::Radius);
    scalar(
        commands,
        radius,
        font_handle,
        "Радиус источника",
        Field::Light(LightField::Radius),
        "м",
    );
    let spot = pane(commands, light, VisibleWhen::Spot);
    scalar(
        commands,
        spot,
        font_handle,
        "Внутренний угол",
        Field::Light(LightField::InnerAngle),
        "°",
    );
    scalar(
        commands,
        spot,
        font_handle,
        "Внешний угол",
        Field::Light(LightField::OuterAngle),
        "°",
    );
    let rect = pane(commands, light, VisibleWhen::Rect);
    scalar(
        commands,
        rect,
        font_handle,
        "Ширина панели",
        Field::Light(LightField::Width),
        "м",
    );
    scalar(
        commands,
        rect,
        font_handle,
        "Высота панели",
        Field::Light(LightField::Height),
        "м",
    );
    let notice = text(
        commands,
        rect,
        font_handle,
        "Панель не отбрасывает тени",
        11.0,
        MUTED,
    );
    commands.entity(notice).insert(TextLayout::default());
    let shadows = pane(commands, light, VisibleWhen::NonRect);
    dynamic_button(
        commands,
        shadows,
        font_handle,
        "Тени включены",
        LightingAction::ToggleShadows,
        Choice::Shadows,
        DynamicLabel::Shadows,
        "Включить тени для выбранного источника. Тени требуют дополнительного времени GPU.",
    );
    let placement = wrap(commands, light, 4.0);
    inspector::searchable(commands, placement, "из вида направить положение alignment");
    light_button(
        commands,
        placement,
        font_handle,
        "Из вида",
        LightingAction::PlaceAtView,
        "Перенести источник в положение свободной камеры и скопировать её направление.",
    );
    light_button(
        commands,
        placement,
        font_handle,
        "Направить из вида",
        LightingAction::AimAtView,
        "Скопировать направление свободной камеры, сохранив позицию источника.",
    );

    let environment_scope = pane(commands, panel, VisibleWhen::Environment);
    super::environment_library::picker(
        commands,
        environment_scope,
        root,
        font_handle,
        super::environment_library::List::Scene,
    );
    let environment = inspector::section(
        commands,
        environment_scope,
        font_handle,
        "Свет окружения",
        "HDRI panorama панорама",
        true,
    )
    .body;
    let environments = super::environment_library::picker(
        commands,
        environment,
        root,
        font_handle,
        super::environment_library::List::Hdri,
    );
    for preset in std::iter::once(None).chain(EnvironmentPreset::ALL.into_iter().map(Some)) {
        let label = preset.map_or("Без панорамы", EnvironmentPreset::label);
        let choice = light_button(
            commands,
            environments,
            font_handle,
            label,
            LightingAction::SetEnvironment(preset),
            "Выбрать панораму для фона, освещения и отражений на материалах.",
        );
        commands
            .entity(choice)
            .entry::<Node>()
            .and_modify(|mut node| node.width = percent(100));
        commands.entity(choice).insert((
            Choice::Environment(preset),
            AccessibleLabel(format!("HDRI: {label}")),
        ));
    }
    let downloaded = node(
        commands,
        environments,
        Node {
            width: percent(100),
            ..column(4.0)
        },
    );
    inspector::searchable(commands, downloaded, "загруженные downloaded hdri");
    commands
        .entity(downloaded)
        .insert(super::hdri_library::DownloadedList);
    button(
        commands,
        environments,
        font_handle,
        "Скачать HDRI…",
        Action::HdriLibrary(super::HdriAction::Open),
        Look::Regular,
    );
    let hdri = pane(commands, environment, VisibleWhen::Hdri);
    dynamic_button(
        commands,
        hdri,
        font_handle,
        "Панорама на фоне: вкл.",
        LightingAction::ToggleHdriBackground,
        Choice::HdriBackground,
        DynamicLabel::HdriBackground,
        "Показывать выбранную панораму вдали. При скрытом фоне HDRI продолжает освещать сцену и отражаться в материалах.",
    );
    scalar(
        commands,
        hdri,
        font_handle,
        "Яркость",
        Field::Environment(EnvironmentField::HdriBrightness),
        "кд/м²",
    );
    scalar(
        commands,
        hdri,
        font_handle,
        "Поворот",
        Field::Environment(EnvironmentField::HdriRotation),
        "°",
    );
    let environment = inspector::section(
        commands,
        environment_scope,
        font_handle,
        "Фоновый свет",
        "ambient фон",
        false,
    )
    .body;
    color_editor(commands, environment, font_handle, Swatch::Ambient, images);
    palette(commands, environment);
    scalar(
        commands,
        environment,
        font_handle,
        "Яркость фонового света",
        Field::Environment(EnvironmentField::AmbientBrightness),
        "",
    );
    let environment = inspector::section(
        commands,
        environment_scope,
        font_handle,
        "Экспозиция и тонмаппинг",
        "camera камера exposure color",
        false,
    )
    .body;
    scalar(
        commands,
        environment,
        font_handle,
        "Экспозиция",
        Field::Environment(EnvironmentField::Exposure),
        "EV",
    );
    let exposures = wrap(commands, environment, 4.0);
    inspector::searchable(
        commands,
        exposures,
        "экспозиция presets интерьер день солнце",
    );
    for (label, value) in [("Интерьер", 8.0), ("День", 12.0), ("Солнце", 15.0)] {
        light_button(
            commands,
            exposures,
            font_handle,
            label,
            LightingAction::SetNumber(Field::Environment(EnvironmentField::Exposure), value),
            "Задать экспозицию камеры. Большее EV делает изображение темнее.",
        );
    }
    let tonemap_row = node(commands, environment, column(0.0));
    inspector::searchable(commands, tonemap_row, "тонмаппинг tone mapping agx");
    let tonemap = control(
        commands,
        tonemap_row,
        Action::Lighting(LightingAction::CycleToneMapping),
        Look::Regular,
        Node {
            width: percent(100),
            height: px(29),
            padding: UiRect::horizontal(px(8)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(5)),
            overflow: Overflow::clip(),
            ..row(0.0)
        },
    );
    help(
        commands,
        tonemap,
        "Переключить преобразование HDR-яркости в цвет изображения.",
    );
    let tonemap_caption = text(
        commands,
        tonemap,
        font_handle,
        "Тонмаппинг: AgX",
        12.0,
        TEXT,
    );
    commands
        .entity(tonemap_caption)
        .insert(DynamicLabel::ToneMap);
    let environment = inspector::section(
        commands,
        environment_scope,
        font_handle,
        "Свет сцены и туман",
        "scene fog shadows",
        false,
    )
    .body;
    dynamic_button(
        commands,
        environment,
        font_handle,
        "Свет из GLB: вкл.",
        LightingAction::ToggleImportedLights,
        Choice::Imported,
        DynamicLabel::Imported,
        "Показывать или скрывать источники, импортированные из GLB. Их исходные настройки сохраняются.",
    );
    dynamic_button(
        commands,
        environment,
        font_handle,
        "Тени сцены: вкл.",
        LightingAction::ToggleGlobalShadows,
        Choice::GlobalShadows,
        DynamicLabel::GlobalShadows,
        "Глобально включить или выключить все тени сцены.",
    );
    #[cfg(target_os = "macos")]
    dynamic_button(
        commands,
        environment,
        font_handle,
        "Тени в редакторе · Быстрые",
        LightingAction::ToggleFullPreviewShadows,
        Choice::FullPreviewShadows,
        DynamicLabel::FullPreviewShadows,
        "Быстрый просмотр оставляет карты теней у двух ближайших точечных источников. Полный показывает все тени проекта.",
    );
    dynamic_button(
        commands,
        environment,
        font_handle,
        "Туман: выкл.",
        LightingAction::ToggleFog,
        Choice::Fog,
        DynamicLabel::Fog,
        "Добавить линейный туман между начальной и конечной дистанциями.",
    );
    let fog = pane(commands, environment, VisibleWhen::Fog);
    color_editor(commands, fog, font_handle, Swatch::Fog, images);
    scalar(
        commands,
        fog,
        font_handle,
        "Начало тумана",
        Field::Environment(EnvironmentField::FogStart),
        "м",
    );
    scalar(
        commands,
        fog,
        font_handle,
        "Конец тумана",
        Field::Environment(EnvironmentField::FogEnd),
        "м",
    );

    let shadow_scope = pane(commands, light_scope, VisibleWhen::NonRect);
    let advanced_light = inspector::section(
        commands,
        shadow_scope,
        font_handle,
        "Тени · дополнительно",
        "shadow bias",
        false,
    )
    .body;
    dynamic_button(
        commands,
        advanced_light,
        font_handle,
        "Контактные тени: вкл.",
        LightingAction::ToggleContactShadows,
        Choice::ContactShadows,
        DynamicLabel::ContactShadows,
        "Дополнительные короткие тени в местах соприкосновения объектов.",
    );
    scalar(
        commands,
        advanced_light,
        font_handle,
        "Смещение глубины",
        Field::Light(LightField::ShadowDepthBias),
        "",
    );
    scalar(
        commands,
        advanced_light,
        font_handle,
        "Смещение нормали",
        Field::Light(LightField::ShadowNormalBias),
        "",
    );
    let advanced_local = pane(commands, advanced_light, VisibleWhen::Local);
    scalar(
        commands,
        advanced_local,
        font_handle,
        "Ближняя тень",
        Field::Light(LightField::ShadowNear),
        "м",
    );
    let advanced_directional = pane(commands, advanced_light, VisibleWhen::Directional);
    scalar(
        commands,
        advanced_directional,
        font_handle,
        "Дальность теней",
        Field::Light(LightField::ShadowDistance),
        "м",
    );
    let advanced_env = inspector::section(
        commands,
        environment_scope,
        font_handle,
        "Качество теней",
        "shadow resolution разрешение теней дополнительно",
        false,
    )
    .body;
    let resolutions = wrap(commands, advanced_env, 4.0);
    inspector::searchable(commands, resolutions, "разрешение 512 1024 2048 4096");
    for resolution in [512, 1024, 2048, 4096] {
        let choice = light_button(
            commands,
            resolutions,
            font_handle,
            &resolution.to_string(),
            LightingAction::SetShadowResolution(resolution),
            "Разрешение карт теней. Более высокое значение улучшает детали и увеличивает расход памяти GPU.",
        );
        commands
            .entity(choice)
            .insert(Choice::Resolution(resolution));
    }
    let reset = node(commands, advanced_env, column(0.0));
    inspector::searchable(commands, reset, "сбросить окружение reset");
    light_button(
        commands,
        reset,
        font_handle,
        "Сбросить окружение",
        LightingAction::ResetEnvironment,
        "Вернуть настройки окружения по умолчанию. Источники света остаются на месте.",
    );

    let tooltip = surface(
        commands,
        root,
        Node {
            display: Display::None,
            position_type: PositionType::Absolute,
            width: px(300),
            padding: UiRect::all(px(9)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(6)),
            ..default()
        },
        WELL,
    );
    commands
        .entity(tooltip)
        .insert((ZIndex(110), Pickable::IGNORE));
    let tooltip_label = text(commands, tooltip, font_handle, "", 12.0, TEXT);
    commands.entity(tooltip_label).insert(TextLayout::default());
    commands.insert_resource(LightingUi {
        add,
        choices,
        folder_choice,
        light_choice,
        menu,
        menu_first,
        inspector: panel,
        name,
        tooltip,
        tooltip_label,
        open_menu: None,
        pointer_consumed: false,
        controls: controls::State::default(),
        name_draft: None,
        hint_target: None,
        hint_elapsed: 0.0,
    });
}

fn contains(
    entity: Entity,
    cursor: Vec2,
    geometry: &Query<(&ComputedNode, &UiGlobalTransform)>,
) -> bool {
    geometry.get(entity).is_ok_and(|(computed, transform)| {
        computed.size().min_element() > 0.0 && computed.contains_point(*transform, cursor)
    })
}

pub(crate) fn edit_name(
    mut editor: ResMut<Editor>,
    mut ui: ResMut<LightingUi>,
    mut focus: ResMut<InputFocus>,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    scroll: Res<AccumulatedMouseScroll>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut actions: MessageReader<Action>,
    mut close: MessageReader<WindowCloseRequested>,
    mut inputs: Query<&mut EditableText, With<NameInput>>,
    geometry: Query<(&ComputedNode, &UiGlobalTransform)>,
    mut offsets: Query<&mut ScrollPosition>,
    parents: Query<&ChildOf>,
) {
    ui.pointer_consumed = false;
    let was_open = ui.open_menu;
    let mut force_commit = close.read().last().is_some();
    for action in actions.read() {
        force_commit = true;
        match *action {
            Action::SceneAddMenu => {
                ui.open_menu = ui.open_menu.is_none().then_some(AddMenu::Objects);
            }
            Action::LightMenu => {
                ui.open_menu = (ui.open_menu != Some(AddMenu::Lights)).then_some(AddMenu::Lights);
            }
            Action::Lighting(LightingAction::Add(_) | LightingAction::ApplyPreset(_))
            | Action::Hierarchy(HierarchyAction::AddFolder | HierarchyAction::AddFog)
            | Action::Select(Selection::Environment)
            | Action::Open(_)
            | Action::CloseTab(_) => {
                ui.open_menu = None;
            }
            _ => {}
        }
    }
    if ui.is_menu_open()
        && (keys.just_pressed(KeyCode::Escape)
            || editor.pending.is_some()
            || editor.asset_viewer_open()
            || editor.browser_popup
            || !editor.has_scene())
    {
        ui.open_menu = None;
        ui.pointer_consumed = true;
    }
    if let Some(menu) = ui.open_menu.map(|open| ui.menu_entity(open))
        && let Some(cursor) = window.cursor_position()
    {
        let physical = cursor * window.scale_factor();
        if mouse.any_just_pressed([MouseButton::Left, MouseButton::Right, MouseButton::Middle])
            && !contains(menu, physical, &geometry)
            && !contains(ui.add, physical, &geometry)
        {
            ui.open_menu = None;
            ui.pointer_consumed = true;
        } else if contains(menu, physical, &geometry)
            && scroll.delta.y != 0.0
            && let Ok((computed, _)) = geometry.get(menu)
            && let Ok(mut position) = offsets.get_mut(menu)
        {
            let amount = if scroll.unit == MouseScrollUnit::Line {
                33.0
            } else {
                1.0
            };
            let max = ((computed.content_size().y - computed.size().y)
                * computed.inverse_scale_factor())
            .max(0.0);
            position.y = (position.y - scroll.delta.y * amount).clamp(0.0, max);
        }
    }
    if was_open != ui.open_menu {
        if let Some(open) = ui.open_menu {
            let first = match open {
                AddMenu::Objects if editor.definition().is_native() => ui.folder_choice,
                AddMenu::Objects => ui.light_choice,
                AddMenu::Lights => ui.menu_first,
            };
            focus.set(first, FocusCause::Navigated);
        } else if let Some(previous) = was_open {
            let menu = ui.menu_entity(previous);
            if keys.just_pressed(KeyCode::Escape) && editor.pending.is_none() {
                focus.set(ui.add, FocusCause::Navigated);
            } else if focus.get().is_some_and(|entity| {
                entity == menu || parents.iter_ancestors(entity).any(|parent| parent == menu)
            }) {
                focus.clear();
            }
        }
    }
    let Ok(mut input) = inputs.get_mut(ui.name) else {
        return;
    };
    let focused = focus.get() == Some(ui.name);
    if focused
        && ui.name_draft.is_none()
        && let Some(Selection::Light(id)) = editor.selection
        && let Some(light) = editor.light(id)
    {
        ui.name_draft = Some(NameDraft {
            room: editor.room,
            light: id,
            kind: light.kind,
            original: light.name.clone(),
            value: input.value().to_string(),
        });
    }
    if let Some(draft) = &mut ui.name_draft {
        draft.value = input.value().to_string();
    }
    if keys.just_pressed(KeyCode::Escape) && ui.name_draft.is_some() {
        if let Some(draft) = ui.name_draft.take() {
            input.editor_mut().set_text(&draft.original);
        }
        focus.clear();
        return;
    }
    let enter = focused && keys.any_just_pressed([KeyCode::Enter, KeyCode::NumpadEnter]);
    if (!focused || force_commit || enter)
        && let Some(draft) = ui.name_draft.take()
    {
        if draft.room == editor.room {
            let name = draft.clean_name();
            if name != draft.original && editor.light(draft.light).is_some() {
                editor.finish_camera_navigation();
                let before = editor.edits.clone();
                if let Some(light) = editor
                    .edits
                    .lights
                    .iter_mut()
                    .find(|light| light.id == draft.light)
                {
                    light.name = name.clone();
                }
                editor.finish_edit(before);
                editor.status = format!("Источник переименован · {name}");
            }
            input.editor_mut().set_text(&name);
        }
        if enter {
            focus.clear();
        }
    }
    if !focused && ui.name_draft.is_none() {
        let name = match editor.selection {
            Some(Selection::Light(id)) => editor.light(id).map(|light| light.name.as_str()),
            _ => None,
        };
        if let Some(name) = name
            && input.value().to_string() != name
        {
            input.editor_mut().set_text(name);
        }
    }
}

pub(crate) fn refresh(
    editor: Res<Editor>,
    mut ui: ResMut<LightingUi>,
    time: Res<Time>,
    focus: Res<InputFocus>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut nodes: Query<&mut Node>,
    conditions: Query<(Entity, &VisibleWhen)>,
    mut labels: Query<(Entity, &mut Text, Option<&DynamicLabel>)>,
    mut colors: Query<
        (Option<&Choice>, Option<&Swatch>, &mut BackgroundColor),
        Or<(With<Choice>, With<Swatch>)>,
    >,
    hints: Query<(Entity, &Help, &Hovered)>,
    geometry: Query<(&ComputedNode, &UiGlobalTransform)>,
) {
    let light = match editor.selection {
        Some(Selection::Light(id)) => editor.light(id),
        _ => None,
    };
    let environment_selected =
        editor.has_scene() && editor.selection == Some(Selection::Environment);
    let environment = editor.environment();
    let fog_volume = editor.has_scene().then(|| editor.selected_fog()).flatten();
    let show = editor.has_scene()
        && !editor.multiple_selected()
        && editor.viewing_model.is_none()
        && (light.is_some() || environment_selected || fog_volume.is_some());
    if let Ok(mut panel) = nodes.get_mut(ui.inspector) {
        panel.display = if show { Display::Flex } else { Display::None };
    }
    for (open, width) in [
        (AddMenu::Objects, ADD_MENU_WIDTH),
        (AddMenu::Lights, MENU_WIDTH),
    ] {
        let Ok(mut menu) = nodes.get_mut(ui.menu_entity(open)) else {
            continue;
        };
        menu.display = if ui.open_menu == Some(open) {
            Display::Flex
        } else {
            Display::None
        };
        if let Ok((computed, transform)) = geometry.get(ui.add) {
            let size = computed.size() / window.scale_factor();
            let anchor = transform.affine().translation / window.scale_factor() - size * 0.5;
            let top = anchor.y + size.y + 6.0;
            menu.left =
                px((anchor.x + size.x - width).clamp(8.0, (window.width() - width - 8.0).max(8.0)));
            menu.top = px(top);
            menu.max_height = px((window.height() - FOOT - 12.0 - top).max(0.0));
        }
    }
    for (entity, condition) in &conditions {
        let visible = match *condition {
            VisibleWhen::Light => light.is_some(),
            VisibleWhen::Environment => environment_selected,
            VisibleWhen::Hdri => environment_selected && environment.has_hdri(),
            VisibleWhen::Local => light.is_some_and(|light| light.kind != LightKind::Directional),
            VisibleWhen::Radius => {
                light.is_some_and(|light| matches!(light.kind, LightKind::Point | LightKind::Spot))
            }
            VisibleWhen::Spot => light.is_some_and(|light| light.kind == LightKind::Spot),
            VisibleWhen::Rect => light.is_some_and(|light| light.kind == LightKind::Rect),
            VisibleWhen::NonRect => light.is_some_and(|light| light.kind != LightKind::Rect),
            VisibleWhen::Temperature => light.is_some_and(|light| light.temperature.is_some()),
            VisibleWhen::Fog => environment_selected && environment.fog.is_some(),
            VisibleWhen::Directional => {
                light.is_some_and(|light| light.kind == LightKind::Directional)
            }
            VisibleWhen::FogVolume => fog_volume.is_some(),
        };
        if let Ok(mut node) = nodes.get_mut(entity) {
            node.display = if visible {
                Display::Flex
            } else {
                Display::None
            };
        }
    }
    for (_, mut text, label) in &mut labels {
        let Some(label) = label else {
            continue;
        };
        let value = match *label {
            DynamicLabel::HdriBackground => if environment.hdri_background {
                "Панорама на фоне: вкл."
            } else {
                "Панорама на фоне: выкл."
            }
            .into(),
            DynamicLabel::Enabled => if light.is_some_and(|light| light.enabled) {
                "Свет включён"
            } else {
                "Свет выключен"
            }
            .into(),
            DynamicLabel::Temperature => {
                if light.is_some_and(|light| light.temperature.is_some()) {
                    "Температура: вкл."
                } else {
                    "Температура: выкл."
                }
                .into()
            }
            DynamicLabel::Shadows => if light.is_some_and(|light| light.shadows) {
                "Тени: вкл."
            } else {
                "Тени: выкл."
            }
            .into(),
            DynamicLabel::ContactShadows => if light.is_some_and(|light| light.contact_shadows) {
                "Контактные тени: вкл."
            } else {
                "Контактные тени: выкл."
            }
            .into(),
            DynamicLabel::Imported => if environment.scene_lights {
                "Свет из GLB: вкл."
            } else {
                "Свет из GLB: выкл."
            }
            .into(),
            #[cfg(target_os = "macos")]
            DynamicLabel::FullPreviewShadows => if editor.full_preview_shadows {
                "Тени в редакторе · Полные"
            } else {
                "Тени в редакторе · Быстрые"
            }
            .into(),
            DynamicLabel::GlobalShadows => if environment.shadows {
                "Тени сцены: вкл."
            } else {
                "Тени сцены: выкл."
            }
            .into(),
            DynamicLabel::Fog => if environment.fog.is_some() {
                "Туман: вкл."
            } else {
                "Туман: выкл."
            }
            .into(),
            DynamicLabel::ToneMap => format!("Тонмаппинг: {}", environment.tonemapping.label()),
            DynamicLabel::Gizmos => if editor.show_lights {
                "Значки света: вкл."
            } else {
                "Значки света: выкл."
            }
            .into(),
            DynamicLabel::Intensity => {
                if light.is_some_and(|light| light.kind == LightKind::Directional) {
                    "лк"
                } else {
                    "лм"
                }
                .into()
            }
        };
        if text.0 != value {
            text.0 = value;
        }
    }
    for (choice, swatch, mut color) in &mut colors {
        if let Some(choice) = choice {
            let active = match *choice {
                Choice::Kind(kind) => light.is_some_and(|light| light.kind == kind),
                Choice::Environment(preset) => {
                    environment.hdri == preset && environment.hdri_asset.is_none()
                }
                Choice::HdriBackground => environment.hdri_background,
                Choice::Enabled => light.is_some_and(|light| light.enabled),
                Choice::Temperature => light.is_some_and(|light| light.temperature.is_some()),
                Choice::Shadows => light.is_some_and(|light| light.shadows),
                Choice::ContactShadows => light.is_some_and(|light| light.contact_shadows),
                Choice::Imported => environment.scene_lights,
                #[cfg(target_os = "macos")]
                Choice::FullPreviewShadows => editor.full_preview_shadows,
                Choice::GlobalShadows => environment.shadows,
                Choice::Fog => environment.fog.is_some(),
                Choice::Resolution(value) => environment.shadow_resolution == value,
                Choice::Menu => ui.is_menu_open(),
                Choice::Gizmos => editor.show_lights,
            };
            if active {
                color.set_if_neq(BackgroundColor(ACTIVE));
            }
        } else if let Some(swatch) = swatch {
            let rgb = match *swatch {
                Swatch::Light => light.map_or([1.0; 3], |light| light.resolved_rgb()),
                Swatch::Ambient => environment.ambient_color,
                Swatch::Fog => environment.fog.as_ref().map_or([0.5; 3], |fog| fog.color),
                Swatch::FogVolume => fog_volume.as_ref().map_or([0.8; 3], |(_, fog)| fog.color),
            };
            color.set_if_neq(BackgroundColor(Color::srgb(rgb[0], rgb[1], rgb[2])));
        }
    }
    let hovered = hints
        .iter()
        .find(|(entity, _, hovered)| hovered.0 || focus.get() == Some(*entity))
        .map(|(entity, help, _)| (entity, help.0.as_ref()));
    let target = hovered.map(|(entity, _)| entity);
    if target == ui.hint_target {
        ui.hint_elapsed += time.delta_secs();
    } else {
        ui.hint_target = target;
        ui.hint_elapsed = 0.0;
    }
    let hint = hovered
        .filter(|_| ui.hint_elapsed >= 0.45 && editor.pending.is_none() && !ui.is_control_active());
    if let Ok(mut tooltip) = nodes.get_mut(ui.tooltip) {
        tooltip.display = if hint.is_some() {
            Display::Flex
        } else {
            Display::None
        };
        if let Some(cursor) = window.cursor_position() {
            tooltip.left = px((cursor.x + 14.0).clamp(8.0, (window.width() - 308.0).max(8.0)));
            tooltip.top =
                px((cursor.y + 20.0).clamp(TOP, (window.height() - FOOT - 100.0).max(TOP)));
        }
    }
    if let Some((_, hint)) = hint
        && let Ok((_, mut text, _)) = labels.get_mut(ui.tooltip_label)
        && text.0 != hint
    {
        text.0 = hint.into();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn name_app() -> (App, Entity, Entity) {
        let project = crate::project::EditorProject::load(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/legacy/project.json"),
        )
        .unwrap();
        let mut editor = Editor::new(project, crate::data::LevelEdits::default());
        editor.edits.lights.push(LightPreset::Bulb.create(1));
        editor.selection = Some(Selection::Light(1));
        editor.ready = true;
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .insert_resource(editor)
            .init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<AccumulatedMouseScroll>()
            .add_message::<Action>()
            .add_message::<WindowCloseRequested>()
            .add_systems(Update, edit_name);
        let window = app
            .world_mut()
            .spawn((
                Window {
                    resolution: (1280, 760).into(),
                    focused: true,
                    ..default()
                },
                PrimaryWindow,
            ))
            .id();
        let add = app.world_mut().spawn_empty().id();
        let menu = app.world_mut().spawn_empty().id();
        let first = app.world_mut().spawn(ChildOf(menu)).id();
        let panel = app.world_mut().spawn_empty().id();
        let name = app
            .world_mut()
            .spawn((
                NameInput,
                TextInput,
                EditableText::new(LightPreset::Bulb.label()),
            ))
            .id();
        app.insert_resource(InputFocus::from_entity(name))
            .insert_resource(LightingUi {
                add,
                choices: menu,
                folder_choice: first,
                light_choice: first,
                menu,
                menu_first: first,
                inspector: panel,
                name,
                tooltip: panel,
                tooltip_label: panel,
                open_menu: None,
                pointer_consumed: false,
                controls: controls::State::default(),
                name_draft: None,
                hint_target: None,
                hint_elapsed: 0.0,
            });
        app.update();
        (app, name, window)
    }

    #[test]
    fn name_drafts_commit_once_on_blur_enter_save_or_window_close() {
        for trigger in 0..4 {
            let (mut app, name, window) = name_app();
            app.world_mut()
                .get_mut::<EditableText>(name)
                .unwrap()
                .editor_mut()
                .set_text("  Новая лампа  ");
            app.update();
            assert!(
                app.world()
                    .resource::<LightingUi>()
                    .name_has_changes(app.world().resource::<Editor>())
            );
            assert_eq!(
                app.world().resource::<Editor>().light(1).unwrap().name,
                LightPreset::Bulb.label()
            );
            match trigger {
                0 => app.world_mut().resource_mut::<InputFocus>().clear(),
                1 => app
                    .world_mut()
                    .resource_mut::<ButtonInput<KeyCode>>()
                    .press(KeyCode::Enter),
                2 => {
                    app.world_mut().write_message(Action::Save);
                }
                _ => {
                    app.world_mut()
                        .write_message(WindowCloseRequested { window });
                }
            }
            app.update();
            assert_eq!(
                app.world().resource::<Editor>().light(1).unwrap().name,
                "Новая лампа"
            );
            assert_eq!(app.world().resource::<Editor>().undo.len(), 1);
            app.update();
            assert_eq!(app.world().resource::<Editor>().undo.len(), 1);
        }
    }

    #[test]
    fn escape_cancels_a_name_draft_and_closes_the_menu_without_clickthrough() {
        let (mut app, name, _) = name_app();
        app.world_mut()
            .get_mut::<EditableText>(name)
            .unwrap()
            .editor_mut()
            .set_text("Не сохранять");
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        assert_eq!(
            app.world().resource::<Editor>().light(1).unwrap().name,
            LightPreset::Bulb.label()
        );
        assert!(app.world().resource::<Editor>().undo.is_empty());
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .reset_all();
        app.world_mut().write_message(Action::LightMenu);
        app.update();
        assert!(app.world().resource::<LightingUi>().is_menu_open());
        let first = app.world().resource::<LightingUi>().menu_first;
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(first));
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .press(KeyCode::Escape);
        app.update();
        let ui = app.world().resource::<LightingUi>();
        assert!(!ui.is_menu_open());
        assert!(ui.blocks_scene_input());
        assert_eq!(app.world().resource::<InputFocus>().get(), Some(ui.add));
    }

    #[test]
    fn empty_or_long_names_become_valid_scene_names() {
        let mut draft = NameDraft {
            room: 0,
            light: 1,
            kind: LightKind::Rect,
            original: "Панель".into(),
            value: "\n\t  ".into(),
        };
        assert_eq!(draft.clean_name(), LightKind::Rect.label());
        draft.value = "Ж".repeat(150);
        assert_eq!(draft.clean_name().chars().count(), 128);
    }
}
