//! Shared viewport controls with independent scene and model modes.
use super::*;

const BUTTON_WIDTH: f32 = 30.0;
const GAP: f32 = 2.0;
const FRAME: f32 = 3.0;
pub(in crate::editor) const TOOLBAR_HEIGHT: f32 = 29.0 + 2.0 * FRAME;
pub(in crate::editor) const SCENE_TOOLBAR_WIDTH: f32 = 4.0 * BUTTON_WIDTH + 3.0 * GAP + 2.0 * FRAME;
pub(super) const TOOLBAR_RESERVE: f32 =
    5.0 * BUTTON_WIDTH + 4.0 * GAP + 2.0 * FRAME + super::navigation_gizmo::INSET + 8.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::editor) enum Mode {
    Wire,
    Solid,
    #[default]
    Material,
    Rendered,
}

impl Mode {
    pub(in crate::editor) fn preview_lighting(self) -> Option<crate::SceneLighting> {
        match self {
            Self::Rendered => None,
            Self::Solid => Some(crate::SceneLighting {
                ambient_brightness: 420.0,
                exposure_ev100: 8.0,
                scene_lights: false,
                shadows: false,
                ..default()
            }),
            Self::Material | Self::Wire => Some(crate::SceneLighting {
                ambient_brightness: 0.0,
                tonemapping: crate::ToneMap::Linear,
                scene_lights: false,
                shadows: false,
                ..default()
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::editor) enum ShadingAction {
    Set(Mode),
}

#[derive(Resource, Default)]
pub(in crate::editor) struct Shading {
    pub mode: Mode,
    pub preview_lighting: bool,
}

impl Shading {
    pub(super) fn viewport(&self, mode: crate::editor::model_document::Mode) -> (Mode, bool) {
        if mode == crate::editor::model_document::Mode::Paint {
            (Mode::Rendered, true)
        } else {
            (
                self.mode,
                self.mode == Mode::Rendered && self.preview_lighting,
            )
        }
    }

    pub fn apply(&mut self, action: ShadingAction) {
        match action {
            ShadingAction::Set(mode) => self.mode = mode,
        }
    }
}

#[derive(Component)]
pub(super) struct ShadingButton(Mode, bool);

#[derive(Component)]
pub(super) struct ShadingToolbar;

#[derive(Component)]
struct ParallaxControl {
    button: Entity,
    scene: bool,
}

pub(super) fn setup(commands: &mut Commands, canvas: Entity, font: &Handle<Font>) {
    setup_toolbar(commands, canvas, font, false);
}

pub(in crate::editor) fn setup_toolbar(
    commands: &mut Commands,
    canvas: Entity,
    font: &Handle<Font>,
    scene: bool,
) -> Entity {
    let group = surface(
        commands,
        canvas,
        Node {
            position_type: PositionType::Absolute,
            top: px(super::navigation_gizmo::INSET),
            right: px(super::navigation_gizmo::INSET),
            padding: UiRect::all(px(2)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(6)),
            flex_shrink: 0.0,
            ..row(GAP)
        },
        PANEL,
    );
    commands.entity(group).insert(ZIndex(30));
    if !scene {
        commands.entity(group).insert(ShadingToolbar);
        let xray = icons::button(
            commands,
            group,
            icons::Glyph::Xray,
            "Рентген · Alt+Z",
            Action::ModelView(ModelViewAction::Edit(editing::EditAction::Xray)),
            Look::Regular,
        );
        commands
            .entity(xray)
            .insert(editing::controls::EditButton(editing::EditAction::Xray));
    }

    for (mode, glyph, label, hint) in [
        (
            Mode::Wire,
            icons::Glyph::Globe,
            "Каркас",
            "Показать геометрию рёбрами без заливки поверхностей.",
        ),
        (
            Mode::Solid,
            icons::Glyph::ShadingSolid,
            "Сплошной режим",
            "Нейтральное покрытие и студийный свет для проверки формы.",
        ),
        (
            Mode::Material,
            icons::Glyph::ShadingMaterial,
            "Просмотр материалов",
            "Цвета и текстуры модели без освещения и окружения.",
        ),
        (
            Mode::Rendered,
            icons::Glyph::ShadingRendered,
            "Рендер сцены",
            "Материалы модели, окружение и настроенные источники света текущей сцены.",
        ),
    ] {
        let action = if scene {
            Action::SceneShading(mode)
        } else {
            Action::ModelView(ModelViewAction::Shading(ShadingAction::Set(mode)))
        };
        let entity = icons::button(commands, group, glyph, label, action, Look::Regular);
        commands.entity(entity).insert(ShadingButton(mode, scene));
        control_hints::attach(
            commands,
            entity,
            if scene && mode == Mode::Solid {
                "Нейтральное покрытие без текстур для проверки формы."
            } else {
                hint
            },
        );
    }
    let wrapper = node(
        commands,
        group,
        Node {
            display: Display::None,
            ..default()
        },
    );
    let button = crate::editor::ui::button(
        commands,
        wrapper,
        font,
        "Параллакс",
        Action::ToggleImpostorParallax,
        Look::Regular,
    );
    commands
        .entity(wrapper)
        .insert(ParallaxControl { button, scene });
    group
}

pub(super) fn register_impostor_preview(app: &mut App) {
    app.add_systems(
        Update,
        impostor_preview.after(crate::editor::handle_actions),
    );
}

fn impostor_preview(
    mut actions: MessageReader<Action>,
    editor: Res<Editor>,
    scene: Res<crate::editor::Scene>,
    viewer: Res<Viewer>,
    mut preview: ResMut<crate::runtime::impostor::ParallaxPreview>,
    depth: Query<Entity, With<crate::runtime::impostor::DepthImpostor>>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    mut controls: Query<(&ParallaxControl, &mut Node)>,
    mut labels: Query<&mut Text>,
) {
    let scene_available = crate::editor::scene_shading::available(&editor)
        && depth.iter().any(|entity| {
            parents
                .iter_ancestors(entity)
                .any(|ancestor| scene.models.values().any(|(root, _)| *root == ancestor))
        });
    let model_available = editor.viewing_model.is_some()
        && editor.viewing_model == viewer.model
        && editor.viewing_image.is_none()
        && editor.pending.is_none()
        && !editor.browser_popup
        && !editor.hdri_library_open
        && viewer.root.is_some_and(|root| {
            depth.iter().any(|entity| {
                parents
                    .iter_ancestors(entity)
                    .any(|ancestor| ancestor == root)
            })
        });
    for action in actions.read() {
        if (scene_available || model_available) && matches!(action, Action::ToggleImpostorParallax)
        {
            preview.0 = !preview.0;
        }
    }
    for (control, mut node) in &mut controls {
        let available = if control.scene {
            scene_available
        } else {
            model_available
        };
        let display = if available {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let label = if preview.0 {
            "Параллакс: вкл."
        } else {
            "Параллакс: выкл."
        };
        for child in children.iter_descendants(control.button) {
            if let Ok(mut text) = labels.get_mut(child)
                && text.0 != label
            {
                text.0 = label.into();
            }
        }
    }
}

pub(super) fn refresh(
    editor: Res<Editor>,
    editing: Res<editing::State>,
    shading: Res<Shading>,
    scene: Option<Res<crate::editor::scene_shading::Shading>>,
    mut toolbar: Query<&mut Node, With<ShadingToolbar>>,
    mut buttons: Query<(
        &ShadingButton,
        &Hovered,
        &mut BackgroundColor,
        &mut BorderColor,
    )>,
) {
    if let Ok(mut node) = toolbar.single_mut() {
        let display = if editor.viewing_image.is_none()
            && editing.mode(editor.viewing_model) != crate::editor::model_document::Mode::Paint
        {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
    }
    for (button, hovered, mut color, mut border) in &mut buttons {
        let active = if button.1 {
            scene.as_ref().is_some_and(|scene| scene.mode == button.0)
        } else {
            shading.mode == button.0
        };
        color.0 = if active {
            ACTIVE
        } else if hovered.0 {
            WELL
        } else {
            Color::NONE
        };
        *border = BorderColor::all(if active {
            FOCUS.with_alpha(0.7)
        } else {
            EDGE.with_alpha(0.3)
        });
    }
}
