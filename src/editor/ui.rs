use bevy::{
    input::{
        ButtonState,
        keyboard::KeyboardInput,
        mouse::{AccumulatedMouseScroll, MouseScrollUnit},
    },
    input_focus::{
        FocusedInput, InputFocus,
        tab_navigation::{TabGroup, TabIndex},
    },
    picking::{events::PointerClick, hover::Hovered, pointer::PointerButton},
    prelude::*,
    text::{EditableText, TextReadWriteMode},
    ui::{ComputedNode, InteractionDisabled, Pressed, UiGlobalTransform},
    ui_widgets::{Activate, Button, TextInput},
    window::PrimaryWindow,
};

use super::Room;
use crate::{project::LensKind, ui_theme::*};

use super::{
    Action, Editor, Field, Reset, Selection, Tool,
    browser::{self, Browser},
    starfield, viewport,
};

#[cfg(test)]
#[path = "asset_activation_tests.rs"]
mod asset_activation_tests;
#[path = "asset_loading.rs"]
pub(crate) mod asset_loading;
#[path = "browser_context.rs"]
mod browser_context;
#[path = "button_fx.rs"]
pub(crate) mod button_fx;
#[path = "camera_preview.rs"]
mod camera_preview;
#[path = "confirmation.rs"]
mod confirmation;
#[path = "control_hints.rs"]
mod control_hints;
#[path = "inspector.rs"]
mod inspector;
#[path = "inspector_transform.rs"]
mod inspector_transform;
#[path = "play_ui.rs"]
mod play_ui;
pub(super) use inspector::{InspectorAction, refresh as refresh_inspector};
pub(super) use inspector_transform::refresh_panel as refresh_scene_transform;
#[cfg(test)]
pub(in crate::editor) use inspector_transform::Panel as SceneTransformPanel;
pub(in crate::editor) use inspector_transform::{
    HitAreas as TransformPanelAreas, covers as transform_panel_covers,
};
pub(super) use inspector_transform::TransformProperty;
#[path = "scene_hierarchy_ui.rs"]
mod scene_hierarchy_ui;
pub(super) use scene_hierarchy_ui::animate_folders as animate_scene_folders;
#[path = "scene_tree_drag.rs"]
pub(super) mod scene_tree_drag;
pub(super) use play_ui::update as refresh_play;
#[path = "drawer.rs"]
mod drawer;
#[path = "icons.rs"]
pub(crate) mod icons;
#[path = "image_viewer.rs"]
pub(super) mod image_viewer;
#[path = "model_viewer.rs"]
pub(in crate::editor) mod model_viewer;
pub(super) use model_viewer::editing::State as ModelEditingState;
pub(super) use model_viewer::{ModelViewAction, ModelViewerPlugin};
#[path = "navigation_gizmo.rs"]
pub(super) mod navigation_gizmo;
pub(super) use navigation_gizmo::NavigationGizmoPlugin;
#[path = "environment_library.rs"]
pub(super) mod environment_library;
#[path = "hdri_library.rs"]
mod hdri_library;
#[path = "lighting_ui.rs"]
mod lighting_ui;
pub(super) use hdri_library::{HdriAction, HdriLibrary, HdriLibraryPlugin};
#[path = "generation_ui.rs"]
pub(super) mod generation;
pub(super) use generation::{GenerationAction, GenerationPlugin};
#[path = "narrative_ui.rs"]
pub(super) mod narrative;
#[path = "numeric_input.rs"]
mod numeric_input;
#[path = "orbital.rs"]
pub(crate) mod orbital;
#[path = "scene_tabs.rs"]
mod scene_tabs;
pub(super) use narrative::{NarrativeAction, NarrativePlugin};
#[path = "scene_objects_ui.rs"]
mod scene_objects;
#[path = "sidebar_resize.rs"]
mod sidebar_resize;
#[path = "tool_icons.rs"]
mod tool_icons;
pub(super) use asset_loading::AssetLoadingPlugin;
pub(super) use browser_context::{
    BrowserContext, BrowserDeletionPlugin, BrowserPrimitivePlugin, input as browser_context_input,
    refresh as refresh_browser_context, update as browser_context_actions,
};
pub(super) use button_fx::ButtonFxPlugin;
pub(super) use camera_preview::PreviewCamera;
pub(super) use camera_preview::{rect as camera_preview_rect, update as update_camera_preview};
pub(super) use confirmation::update as update_confirmation;
pub(super) use control_hints::update as update_control_hints;
pub(super) use drawer::{
    AssetDrag, DrawerMotion, DrawerSize, GridWindow, PreviewCard, actions as browser_actions,
    animate as animate_drawer, drag_assets, drag_visuals, refresh as refresh_browser,
    resize_drawer, search as search_browser, update_files as update_browser_files, update_grid,
};
pub(super) use icons::SvgIconsPlugin;
pub(super) use image_viewer::edit::color_drop::{ColorDropPlugin, input as color_drop_input};
pub(super) use image_viewer::edit::layers::ui::drag_ui::fx::LayerDragFxPlugin;
pub(super) use image_viewer::edit::layers::ui::drag_ui::{
    LayerDrag, input as drag_photo_layers, visuals as refresh_photo_layer_drag,
};
pub(super) use image_viewer::edit::layers::ui::flyout_fx::LayerFlyoutFxPlugin;
pub(super) use image_viewer::edit::layers::ui::{
    input as photo_layers_input, refresh as refresh_photo_layers, sync_form as refresh_layer_form,
};
pub(super) use image_viewer::edit::selection_ui::ImageSelectionPlugin;
pub(super) use image_viewer::edit::{
    color_input as photo_color_input, color_pointer as photo_editor_input,
    refresh as refresh_photo_editor, refresh_color_picker as refresh_photo_color_picker,
};
pub(super) use image_viewer::{
    ImageAction, ImageCanvasPlugin, ImageViewer, cleanup_cursor as cleanup_image_cursor,
    cursor as image_viewer_cursor, edit::EditAction as ImageEditAction,
    refresh as refresh_image_viewer, resize_panel as resize_photo_editor, update as view_images,
};
pub(super) use lighting_ui::{
    LightingUi, edit_controls as edit_lighting_controls, edit_name as edit_light_name,
    refresh as refresh_lighting, refresh_controls as refresh_lighting_controls,
};
pub(super) use numeric_input::lock_text as lock_numeric_text;
pub(super) use numeric_input::{
    Number, Scrub as NumberScrub, scrub_cursor as number_scrub_cursor, scrub_input as scrub_numbers,
};
pub(super) use numeric_input::{NumericInput, update as update_numeric_input};
pub(super) use scene_objects::{ObjectAction as SceneObjectAction, SceneObjectsPlugin};
pub(super) use sidebar_resize::{
    SidebarLayout, layout as layout_sidebar, resize as resize_sidebar,
};

pub(super) const TOP: f32 = 94.0;
pub(super) const IMAGE_TOP: f32 = 52.0;
pub(super) const SIDE: f32 = 316.0;
pub(super) const DRAWER: f32 = 350.0;
pub(super) const FOOT: f32 = 34.0;
const OUTLINE_DISCLOSURE_WIDTH: f32 = 18.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
    Regular,
    Primary,
    Outline,
    Asset,
    Tool,
    Tab,
    TabClose,
}

#[derive(Component)]
pub(super) struct Control {
    pub(super) action: Action,
    look: Look,
}

#[derive(Component)]
pub(super) struct Scroller;

#[derive(Component)]
pub(super) struct HorizontalScroller;

#[derive(Resource)]
pub(super) struct Interface {
    font: Handle<Font>,
    root: Entity,
    paint_library: Entity,
    tabs: Entity,
    toolbar: Entity,
    tool_bar: Entity,
    body: Entity,
    side: Entity,
    pub(super) viewport: Entity,
    scene_image: Entity,
    scene_badge: Entity,
    empty_scene: Entity,
    outliner: Entity,
    tree_chevron: Entity,
    inspector: Entity,
    scene_properties: Entity,
    dirty: Entity,
    selected: Entity,
    kind: Entity,
    hierarchy_info: scene_hierarchy_ui::Inspector,
    perspective: Entity,
    lens_label: Entity,
    rotation_scope: Entity,
    scale_scope: Entity,
    camera_scope: Entity,
    space_label: Entity,
    field_error: Entity,
    navigation_hint: Entity,
}

#[derive(Default)]
pub(super) struct OutlineState {
    graph: std::sync::Weak<crate::hierarchy::SceneHierarchy>,
    graph_signature: u64,
    tree: Option<u64>,
    inspector: Option<(Option<Selection>, bool)>,
}

impl OutlineState {
    fn tree_signature(&mut self, editor: &Editor, room: Option<Room>, scan: u64) -> u64 {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut hash = DefaultHasher::new();
        (room, editor.viewing_model).hash(&mut hash);
        let Some(room) = room else {
            return hash.finish();
        };
        (editor.hierarchy_parenting, scan).hash(&mut hash);
        if let Some(graph) = &editor.edits.hierarchy {
            if self.graph.as_ptr() != std::sync::Arc::as_ptr(graph) {
                let mut structure = DefaultHasher::new();
                for n in &graph.nodes {
                    (
                        n.key,
                        &n.entity.id,
                        &n.entity.name,
                        &n.entity.parent,
                        &n.entity.model,
                        &n.camera,
                        &n.instance,
                        n.entity.components.contains_key("light"),
                        graph.overridden(n.key),
                    )
                        .hash(&mut structure);
                }
                self.graph_signature = structure.finish();
                self.graph = std::sync::Arc::downgrade(graph);
            }
            self.graph_signature.hash(&mut hash);
        }
        for object in &editor.imported {
            object.name.hash(&mut hash);
        }
        for model in &editor.edits.models {
            (model.id, &model.asset).hash(&mut hash);
        }
        for light in &editor.edits.lights {
            (
                light.id,
                &light.name,
                light.enabled,
                std::mem::discriminant(&light.kind),
            )
                .hash(&mut hash);
        }
        for camera in &editor.definition().cameras {
            (&camera.id, &camera.label).hash(&mut hash);
        }
        editor.edits.model_names.hash(&mut hash);
        editor.edits.node_names.hash(&mut hash);
        editor.edits.deleted_nodes.hash(&mut hash);
        for key in &editor.hierarchy_collapsed {
            key.hash(&mut hash);
        }
        if let Some(hidden) = editor.hidden_objects.get(&room) {
            for key in hidden {
                key.hash(&mut hash);
            }
        }
        hash.finish()
    }
}

pub(super) fn viewport_rect(window: &Window, sidebar: &SidebarLayout) -> Rect {
    Rect::from_corners(
        Vec2::new(0.0, TOP),
        Vec2::new(
            window.width() - sidebar.width(window.width()),
            window.height() - FOOT,
        ),
    )
}

pub(super) fn scene_input_rect(
    window: &Window,
    drawer: &DrawerMotion,
    sidebar: &SidebarLayout,
) -> Rect {
    if drawer.resizing || sidebar.resizing() {
        return Rect::from_corners(Vec2::splat(-1.0), Vec2::splat(-1.0));
    }
    let mut rect = viewport_rect(window, sidebar);
    rect.max.y -= drawer.visible_height;
    rect
}

fn node(commands: &mut Commands, parent: Entity, node: Node) -> Entity {
    commands.spawn((node, ChildOf(parent))).id()
}

fn font(handle: &Handle<Font>, size: f32) -> TextFont {
    TextFont::from_font_size(size).with_font(handle.clone())
}

impl Interface {
    pub(super) fn text_font(&self, size: f32) -> TextFont {
        font(&self.font, size)
    }
}

fn text(
    commands: &mut Commands,
    parent: Entity,
    handle: &Handle<Font>,
    label: impl Into<String>,
    size: f32,
    color: Color,
) -> Entity {
    commands
        .spawn((
            Text::new(label),
            font(handle, size),
            TextColor(color),
            TextLayout::no_wrap(),
            Pickable::IGNORE,
            ChildOf(parent),
        ))
        .id()
}

fn row(gap: f32) -> Node {
    Node {
        align_items: AlignItems::Center,
        column_gap: px(gap),
        ..default()
    }
}

fn column(gap: f32) -> Node {
    Node {
        flex_direction: FlexDirection::Column,
        row_gap: px(gap),
        ..default()
    }
}

fn group(commands: &mut Commands, parent: Entity) -> Entity {
    surface(
        commands,
        parent,
        Node {
            padding: UiRect::all(px(3)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(9)),
            flex_shrink: 0.0,
            ..row(2.0)
        },
        WELL,
    )
}

fn inspector_section(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    title: &str,
    hint: &str,
) -> Entity {
    let section = inspector::section(commands, parent, font, title, "uv", true);
    control_hints::attach(commands, section.title, hint);
    section.body
}

fn control(
    commands: &mut Commands,
    parent: Entity,
    action: Action,
    look: Look,
    node: Node,
) -> Entity {
    let mut entity = commands.spawn((
        Button,
        TabIndex(0),
        Hovered::default(),
        Control { action, look },
        node,
        BackgroundColor(Color::NONE),
        BackgroundGradient::default(),
        BorderColor::all(EDGE),
        ChildOf(parent),
    ));
    entity.observe(activate_control::<Activate, false>);
    if browser_open_action(action) {
        // File entries opt into double-click activation. Tabs, breadcrumbs and
        // context-menu commands keep the regular Button activation behavior.
        entity
            .observe(activate_control::<AssetActivate, true>)
            .observe(asset_pointer_click)
            .observe(asset_keypress);
        if matches!(look, Look::Asset) {
            entity.insert(AssetOpen);
        }
    }
    entity.id()
}

fn button(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    label: impl Into<String>,
    action: Action,
    look: Look,
) -> Entity {
    let outline = matches!(look, Look::Outline);
    let entity = control(
        commands,
        parent,
        action,
        look,
        Node {
            width: if outline { percent(100) } else { Val::Auto },
            height: px(if outline { 27 } else { 29 }),
            padding: UiRect::horizontal(px(9)),
            flex_shrink: 0.0,
            border_radius: BorderRadius::all(px(6)),
            border: UiRect::all(px(1)),
            overflow: Overflow::clip(),
            ..row(4.0)
        },
    );
    let label = label.into();
    commands
        .entity(entity)
        .insert(AccessibleLabel(label.clone()));
    text(commands, entity, font, label, 13.0, TEXT);
    entity
}

pub(super) fn setup(
    mut commands: Commands,
    mut fonts: ResMut<Assets<Font>>,
    mut images: ResMut<Assets<Image>>,
    scene_surface: Res<viewport::Surface>,
    mut transform_handless: ResMut<Assets<viewport::HandleMaterial>>,
    stars: Res<starfield::Starfield>,
    editor: Res<Editor>,
) {
    let font = fonts.add(Font::from_bytes(
        include_bytes!("../../assets/font/LiberationSans.ttf").to_vec(),
    ));
    let root = commands
        .spawn((
            Node {
                width: percent(100),
                height: percent(100),
                overflow: Overflow::clip(),
                ..column(0.0)
            },
            Pickable::IGNORE,
            TabGroup::default(),
        ))
        .id();
    let toolbar = surface(
        &mut commands,
        root,
        Node {
            position_type: PositionType::Absolute,
            top: px(0),
            left: px(0),
            right: px(0),
            height: px(TOP),
            padding: UiRect::axes(px(12), px(5)),
            border: UiRect::bottom(px(1)),
            ..column(3.0)
        },
        CHROME,
    );
    horizon(&mut commands, toolbar);
    starfield::background(&mut commands, toolbar, &stars.chrome);
    let project_bar = node(
        &mut commands,
        toolbar,
        Node {
            height: px(41),
            flex_shrink: 0.0,
            ..row(10.0)
        },
    );
    let brand = node(
        &mut commands,
        project_bar,
        Node {
            width: px(190),
            min_width: px(0),
            flex_shrink: 0.0,
            overflow: Overflow::clip(),
            ..row(8.0)
        },
    );
    crate::window_chrome::drag_region(&mut commands, project_bar);
    orbital::brand(&mut commands, brand);
    let name = node(
        &mut commands,
        brand,
        Node {
            min_width: px(0),
            overflow: Overflow::clip(),
            ..column(0.0)
        },
    );
    text(
        &mut commands,
        name,
        &font,
        &editor.project.title,
        16.0,
        TEXT,
    );
    text(&mut commands, name, &font, "РЕДАКТОР СЦЕН", 9.0, MUTED);

    let tabs = scene_tabs::setup(&mut commands, project_bar);
    crate::window_chrome::controls(&mut commands, project_bar);
    crate::window_chrome::resize_edges(&mut commands, root);
    let tool_bar = node(
        &mut commands,
        toolbar,
        Node {
            min_height: px(36),
            ..row(12.0)
        },
    );
    tool_icons::setup(&mut commands, tool_bar);
    model_viewer::editing::controls::geometry_toolbar(&mut commands, tool_bar);
    let tools = group(&mut commands, tool_bar);
    icons::button(
        &mut commands,
        tools,
        icons::Glyph::Box,
        "Использовать локальное пространство",
        Action::LocalSpace,
        Look::Regular,
    );
    icons::button(
        &mut commands,
        tools,
        icons::Glyph::Magnet,
        "Привязка",
        Action::Snap,
        Look::Regular,
    );
    let navigation_hint = text(
        &mut commands,
        tool_bar,
        &font,
        "",
        12.0,
        MUTED,
    );
    commands.entity(navigation_hint).insert(Node {
        display: Display::None,
        min_width: px(0),
        flex_shrink: 1.0,
        overflow: Overflow::clip(),
        ..default()
    });
    play_ui::setup(&mut commands, tool_bar, root, &font);

    let body = node(
        &mut commands,
        root,
        Node {
            position_type: PositionType::Absolute,
            top: px(TOP),
            bottom: px(FOOT),
            left: px(0),
            right: px(0),
            min_height: px(0),
            ..default()
        },
    );
    let viewport = node(
        &mut commands,
        body,
        Node {
            flex_grow: 1.0,
            min_width: px(0),
            ..default()
        },
    );
    commands.entity(viewport).insert(Pickable::IGNORE);
    let scene_image = commands
        .spawn((
            ImageNode::new(scene_surface.0.clone()),
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            Pickable::IGNORE,
            ChildOf(viewport),
        ))
        .id();
    viewport::spawn_overlay(&mut commands, &mut transform_handless, viewport);
    let badge = surface(
        &mut commands,
        viewport,
        Node {
            position_type: PositionType::Absolute,
            top: px(14),
            left: px(14),
            padding: UiRect::axes(px(12), px(7)),
            border: UiRect::all(px(1)),
            border_radius: BorderRadius::all(px(9)),
            ..default()
        },
        Color::srgba(0.043, 0.049, 0.066, 0.94),
    );
    commands.entity(badge).insert(Pickable::IGNORE);
    let perspective = text(
        &mut commands,
        badge,
        &font,
        "Перспектива · Свет сцены",
        12.0,
        TEXT,
    );

    camera_preview::setup(&mut commands, &mut images, viewport, &font);
    let empty_scene = scene_tabs::empty_workspace(&mut commands, viewport, &font, &stars);

    let side = surface(
        &mut commands,
        body,
        Node {
            width: px(SIDE),
            min_height: px(0),
            flex_shrink: 0.0,
            border: UiRect::left(px(1)),
            padding: UiRect::left(px(sidebar_resize::GRIP)),
            ..column(0.0)
        },
        PANEL,
    );
    sidebar_resize::width_grip(&mut commands, side);
    starfield::background(&mut commands, side, &stars.chrome);
    let header = surface(
        &mut commands,
        side,
        Node {
            height: px(37),
            flex_shrink: 0.0,
            padding: UiRect::horizontal(px(13)),
            border: UiRect::bottom(px(1)),
            ..row(0.0)
        },
        CHROME,
    );
    let tree_toggle = control(
        &mut commands,
        header,
        Action::ToggleSceneTree,
        Look::Regular,
        Node {
            height: percent(100),
            flex_grow: 1.0,
            min_width: px(0),
            padding: UiRect::horizontal(px(4)),
            border_radius: BorderRadius::all(px(4)),
            overflow: Overflow::clip(),
            ..row(6.0)
        },
    );
    commands
        .entity(tree_toggle)
        .insert(AccessibleLabel("Дерево сцены".into()));
    let tree_chevron = icons::themed(&mut commands, tree_toggle, icons::Glyph::ChevronDown, 12.0);
    text(
        &mut commands,
        tree_toggle,
        &font,
        "Дерево сцены",
        14.0,
        TEXT,
    );
    scene_tree_drag::mark(&mut commands, tree_toggle, None);
    horizon(&mut commands, header);
    let outliner = node(
        &mut commands,
        side,
        Node {
            flex_grow: 1.0,
            min_height: px(0),
            overflow: Overflow::scroll_y(),
            padding: UiRect::axes(px(6), px(5)),
            ..column(2.0)
        },
    );
    commands.entity(outliner).insert((
        Scroller,
        sidebar_resize::SceneTree,
        AccessibleLabel("Список объектов сцены".into()),
    ));
    scene_tree_drag::setup(&mut commands, root, &font);
    sidebar_resize::height_grip(&mut commands, side);

    let inspector_shell = surface(
        &mut commands,
        side,
        Node {
            height: px(300),
            flex_shrink: 0.0,
            overflow: Overflow::clip(),
            border: UiRect::top(px(1)),
            ..column(0.0)
        },
        CHROME,
    );
    sidebar_resize::inspector(&mut commands, inspector_shell);
    starfield::background(&mut commands, inspector_shell, &stars.chrome);
    let inspector::Shell {
        content: inspector,
        name: selected,
        kind,
    } = inspector::setup(&mut commands, inspector_shell, &font);
    let scene_properties = node(&mut commands, inspector, column(6.0));
    lighting_ui::setup(
        &mut commands,
        header,
        scene_properties,
        root,
        &font,
        &mut images,
    );
    let transform_ui = inspector_transform::setup(&mut commands, viewport, scene_properties, &font);

    let hierarchy_info =
        scene_hierarchy_ui::setup_inspector(&mut commands, scene_properties, &font);
    let field_error = text(&mut commands, scene_properties, &font, "", 11.0, ERROR);
    commands.entity(field_error).insert((
        TextLayout::default(),
        Node {
            display: Display::None,
            ..default()
        },
    ));

    let checker = image_viewer::checker_texture(&mut images);
    drawer::setup(&mut commands, root, &font, &stars, &checker);
    image_viewer::setup(&mut commands, viewport, root, &font, &checker, &mut transform_handless);
    browser_context::setup(&mut commands, root, &font);
    narrative::setup(&mut commands, root, &font, &stars, &mut fonts);
    generation::setup(&mut commands, root, &font, &checker);

    let footer = surface(
        &mut commands,
        root,
        Node {
            position_type: PositionType::Absolute,
            bottom: px(0),
            left: px(0),
            right: px(0),
            height: px(FOOT),
            padding: UiRect::horizontal(px(8)),
            border: UiRect::top(px(1)),
            overflow: Overflow::clip(),
            ..row(8.0)
        },
        CHROME,
    );
    commands.entity(footer).insert(ZIndex(20));
    drawer::footer_toggle(&mut commands, footer, &font);
    generation::footer(&mut commands, footer, &font);
    let paint_library = control(&mut commands, footer, Action::TogglePaintLibrary, Look::Regular, Node {
        display: Display::None,
        height: percent(100),
        padding: UiRect::horizontal(px(10)),
        flex_shrink: 0.0,
        ..row(8.0)
    });
    commands.entity(paint_library).insert(AccessibleLabel("Библиотека".into()));
    icons::themed(&mut commands, paint_library, icons::Glyph::Layers, 16.0);
    text(&mut commands, paint_library, &font, "Библиотека", 13.0, TEXT);
    node(
        &mut commands,
        footer,
        Node {
            flex_grow: 1.0,
            min_width: px(0),
            overflow: Overflow::clip(),
            ..row(0.0)
        },
    );
    generation::service_footer(&mut commands, footer, &font);
    let dirty = text(&mut commands, footer, &font, "●", 11.0, GREEN);
    control_hints::setup(&mut commands, root, &font);
    confirmation::setup(&mut commands, root, &font);
    commands.insert_resource(Interface {
        font,
        root,
        paint_library,
        tabs,
        toolbar,
        tool_bar,
        body,
        side,
        viewport,
        scene_image,
        scene_badge: badge,
        empty_scene,
        outliner,
        tree_chevron,
        inspector,
        scene_properties,
        dirty,
        selected,
        kind,
        hierarchy_info,
        perspective,
        lens_label: transform_ui.lens_label,
        rotation_scope: transform_ui.rotation_scope,
        scale_scope: transform_ui.scale_scope,
        camera_scope: transform_ui.camera_scope,
        space_label: transform_ui.space_label,
        field_error,
        navigation_hint,
    });
}

fn outline_entry(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    label: &str,
    selection: Selection,
    kind: Option<crate::lighting::LightKind>,
    enabled: bool,
    node_icon: icons::Glyph,
    draggable: bool,
) -> Entity {
    let entry = button(
        commands,
        parent,
        font,
        label,
        Action::Select(selection),
        Look::Outline,
    );
    commands
        .entity(entry)
        .entry::<Node>()
        .and_modify(|mut node| node.padding.left = px(26));
    let color = if enabled { AMBER } else { MUTED };
    let glyph = match selection {
        Selection::Node(_) => node_icon,
        Selection::Environment => icons::Glyph::Globe,
        Selection::Camera(_) => icons::Glyph::Camera,
        Selection::Imported(_) | Selection::Model(_) => icons::Glyph::Box,
        Selection::Light(_) => match kind {
            Some(crate::lighting::LightKind::Directional) => icons::Glyph::Sun,
            Some(crate::lighting::LightKind::Spot) => icons::Glyph::Spotlight,
            Some(crate::lighting::LightKind::Rect) => icons::Glyph::Rectangle,
            _ => icons::Glyph::Lightbulb,
        },
    };
    let tint = if matches!(selection, Selection::Light(_) | Selection::Environment) {
        color
    } else {
        TEXT
    };
    let icon = icons::spawn(commands, entry, glyph, 14.0, tint);
    if draggable {
        scene_tree_drag::mark(commands, entry, Some((selection, glyph)));
    }
    commands
        .entity(icon)
        .entry::<Node>()
        .and_modify(|mut node| {
            node.position_type = PositionType::Absolute;
            node.left = px(8);
            node.top = px(6);
        });
    entry
}

fn object_outline_entry(
    commands: &mut Commands,
    parent: Entity,
    font: &Handle<Font>,
    editor: &Editor,
    target: Selection,
) {
    let hidden = editor.object_hidden(target);
    let label = editor.label(target);
    let container = node(
        commands,
        parent,
        Node {
            width: percent(100),
            height: px(28),
            padding: UiRect::left(px(OUTLINE_DISCLOSURE_WIDTH)),
            flex_shrink: 0.0,
            ..row(0.0)
        },
    );
    let name = node(
        commands,
        container,
        Node {
            flex_grow: 1.0,
            flex_basis: px(0),
            min_width: px(0),
            overflow: Overflow::clip(),
            ..default()
        },
    );
    let light = match target {
        Selection::Light(id) => editor.light(id),
        _ => None,
    };
    let draggable = editor.has_scene()
        && editor.definition().is_native()
        && matches!(
            target,
            Selection::Model(_) | Selection::Light(_) | Selection::Camera(_)
        );
    let item = outline_entry(
        commands,
        name,
        font,
        &label,
        target,
        light.map(|light| light.kind),
        !hidden && light.is_none_or(|light| light.enabled),
        match target {
            Selection::Node(key)
                if editor
                    .edits
                    .hierarchy
                    .as_ref()
                    .is_some_and(|h| h.fog_volume(key).is_some()) =>
            {
                icons::Glyph::Fog
            }
            _ => icons::Glyph::Folder,
        },
        draggable,
    );
    commands.entity(item).observe(scene_objects::pointer_menu);
    open_scene_model_button(commands, container, editor, target);
    let eye = control(
        commands,
        container,
        Action::ToggleVisibility(target),
        Look::Regular,
        Node {
            width: px(28),
            height: px(28),
            flex_shrink: 0.0,
            align_items: AlignItems::Center,
            justify_content: JustifyContent::Center,
            ..default()
        },
    );
    commands.entity(eye).insert(AccessibleLabel(format!(
        "{}: {label}",
        if hidden {
            "Показать объект"
        } else {
            "Скрыть объект"
        }
    )));
    icons::spawn(
        commands,
        eye,
        if hidden {
            icons::Glyph::EyeOff
        } else {
            icons::Glyph::Eye
        },
        16.0,
        if hidden { MUTED } else { TEXT },
    );
}

fn open_scene_model_button(
    commands: &mut Commands,
    parent: Entity,
    editor: &Editor,
    target: Selection,
) {
    let Selection::Model(id) = target else {
        return;
    };
    let Some(index) = editor.model(id).and_then(|model| {
        editor.project.catalog.iter().position(|item| item.asset == model.asset)
    }) else {
        return;
    };
    let label = "Открыть 3D-модель во вкладке";
    let button = icons::button(
        commands,
        parent,
        icons::Glyph::OpenInTab,
        label,
        Action::ViewModel(index),
        Look::Regular,
    );
    control_hints::attach(commands, button, label);
}

fn available(editor: &Editor, browser: &Browser, action: Action) -> bool {
    if matches!(action, Action::Play) && editor.play.running() {
        return true;
    }
    if editor.scene_object_popup && !matches!(action, Action::SceneObject(_)) {
        return false;
    }
    if editor.pending.is_some() {
        return match action {
            Action::SaveAndContinue => {
                editor.ready
                    || matches!(
                        editor.pending,
                        Some(
                            crate::editor::PendingAction::CloseNarrative(_)
                                | crate::editor::PendingAction::ExitNarrative(_)
                                | crate::editor::PendingAction::CloseModelTab(_)
                                | crate::editor::PendingAction::CloseModelEditor(_)
                        )
                    )
            }
            Action::DiscardAndContinue | Action::CancelPending => true,
            _ => false,
        };
    }
    if editor.hdri_library_open {
        return matches!(
            action,
            Action::HdriLibrary(_) | Action::UseDownloadedHdri(_)
        );
    }
    if editor.generation.active && !Editor::model_tab_action(action) {
        return false;
    }
    if let Action::Generation(action) = action {
        return generation::available(editor, action);
    }
    if editor.narrative.active.is_some() && !Editor::model_tab_action(action) {
        return false;
    }
    if let Action::Narrative(narrative) = action {
        return (!editor.browser_popup || matches!(narrative, NarrativeAction::Create(_)))
            && narrative::available(editor, narrative);
    }
    if editor.viewing_image.is_some() && !Editor::model_tab_action(action) {
        return false;
    }
    if editor.viewing_model.is_some() && model_viewer::editing::toolbar_action(action).is_some() {
        return !editor.browser_popup;
    }
    if editor.viewing_model.is_some() && !Editor::model_tab_action(action) {
        return false;
    }
    if editor.browser_popup {
        return matches!(
            action,
            Action::BrowserNewFolder
                | Action::BrowserNewImage
                | Action::BrowserNewFog
                | Action::BrowserCreateImage
                | Action::BrowserNewScene
                | Action::BrowserImportModel
                | Action::BrowserCreateScene
                | Action::BrowserDialogueMenu
                | Action::BrowserPrimitiveMenu
                | Action::BrowserCreatePrimitive(_)
                | Action::BrowserPrimitiveCap(_)
                | Action::BrowserConfirmPrimitive
                | Action::BrowserCreateFolder
                | Action::BrowserCancelPopup
                | Action::BrowserDeleteFile
                | Action::BrowserOpenEntry
                | Action::BrowserRevealEntry
                | Action::BrowserInstanceScene
                | Action::BrowserRenameFile
                | Action::BrowserConfirmRename
                | Action::BrowserDuplicateFile
                | Action::BrowserRecoverModel
                | Action::BrowserRestoreFile
        );
    }
    match action {
        Action::Hierarchy(action) => super::scene_hierarchy::available(editor, action),
        Action::ImageEdit(_) => editor.viewing_image.is_some(),
        Action::EditBrowserImage(file, revision) => {
            editor.drawer
                && revision == browser.scan_revision
                && browser
                    .files
                    .get(file)
                    .is_some_and(|file| file.kind == browser::FileKind::Image)
        }
        Action::ImageView(ImageAction::Previous) => {
            editor.viewing_image.is_some()
                && image_viewer::neighbor(editor, browser, false).is_some()
        }
        Action::ImageView(ImageAction::Next) => {
            editor.viewing_image.is_some()
                && image_viewer::neighbor(editor, browser, true).is_some()
        }
        Action::ImageView(_) => editor.viewing_image.is_some(),
        Action::OpenImageTab(id) | Action::CloseImageTab(id) => editor.image_tab(id).is_some(),
        Action::HdriLibrary(HdriAction::Open) | Action::UseDownloadedHdri(_) => {
            editor.has_scene() && editor.ready
        }
        Action::HdriLibrary(_) => false,
        Action::ModelView(_) => editor.viewing_model.is_some(),
        Action::CloseModelTab(index) => editor.model_tabs.contains(&index),
        Action::ViewModel(index) => index < editor.project.catalog.len(),
        Action::BrowserCreateFolder
        | Action::BrowserCreateImage
        | Action::BrowserCreateScene
        | Action::BrowserConfirmPrimitive
        | Action::BrowserPrimitiveCap(_)
        | Action::BrowserCancelPopup => false,
        Action::BrowserNewFolder
        | Action::BrowserNewImage
        | Action::BrowserNewFog
        | Action::BrowserNewScene
        | Action::BrowserImportModel
        | Action::BrowserOpenEntry
        | Action::BrowserRevealEntry
        | Action::BrowserInstanceScene
        | Action::BrowserRenameFile
        | Action::BrowserConfirmRename
        | Action::BrowserDuplicateFile
        | Action::BrowserRecoverModel
        | Action::BrowserDialogueMenu
        | Action::BrowserPrimitiveMenu
        | Action::BrowserCreatePrimitive(_) => editor.drawer,
        Action::SaveAndContinue | Action::DiscardAndContinue | Action::CancelPending => false,
        Action::Open(room) => room < editor.project.scenes.len(),
        Action::CloseTab(room) => editor.open_tabs.contains(&room),
        Action::Tool(tool) => {
            editor.has_scene()
                && editor.ready
                && (tool == Tool::Universal
                    || match editor.selection {
                        Some(Selection::Environment) => false,
                        Some(target @ Selection::Light(_)) => {
                            (0..3).any(|axis| viewport::allowed(editor, target, tool, axis))
                        }
                        _ => true,
                    })
        }
        Action::Select(_) => editor.has_scene() && editor.ready,
        Action::ToggleVisibility(target) => {
            editor.has_scene() && editor.ready && editor.can_toggle_visibility(target)
        }
        Action::LocalSpace | Action::Snap => editor.has_scene() && editor.ready,
        Action::EnvironmentLibrary(action) => environment_library::available(editor, action),
        Action::SceneShading(_) => super::scene_shading::available(editor),
        Action::ToggleImpostorParallax => editor.viewing_model.is_some() || super::scene_shading::available(editor),
        Action::Lighting(_) | Action::SceneAddMenu | Action::LightMenu => {
            editor.has_scene() && editor.ready
        }
        Action::BrowseBack => browser.can_go_back(),
        Action::BrowseForward => browser.can_go_forward(),
        Action::BrowseUp => browser.current != 0,
        Action::Save => editor.has_scene() && editor.ready,
        Action::Play => editor.has_scene() && editor.ready,
        Action::Undo => {
            editor.has_scene() && (!editor.undo.is_empty() || editor.camera_navigation.is_some())
        }
        Action::Redo => editor.has_scene() && !editor.redo.is_empty(),
        #[cfg(test)]
        Action::Add(_) => editor.has_scene() && editor.ready,
        Action::Pilot => {
            editor.has_scene()
                && editor.ready
                && matches!(editor.selection, Some(Selection::Camera(_)))
        }
        Action::Align => {
            editor.has_scene()
                && matches!(editor.selection, Some(Selection::Camera(_)))
                && !editor.pilot
        }
        Action::Focus => editor.has_scene() && editor.ready,
        Action::Reset(_) => editor.has_scene() && editor.ready && editor.selection.is_some(),
        Action::RevertProperty(property) => {
            editor.has_scene() && editor.ready && property.can_revert(editor)
        }
        Action::Inspector(InspectorAction::ToggleTransform) => {
            inspector_transform::panel_available(editor)
        }
        Action::Delete => editor.has_scene() && editor.deletable_targets(),
        Action::Duplicate => editor.has_scene() && editor.batch_editable(),
        Action::SceneObject(action) => scene_objects::available(editor, action),
        _ => true,
    }
}

pub(super) fn input(
    editor: Res<Editor>,
    drawer: Res<DrawerMotion>,
    window: Single<&Window, With<PrimaryWindow>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut focus: ResMut<InputFocus>,
    lighting: Option<Res<LightingUi>>,
    transform_panel: TransformPanelAreas,
) {
    if editor.scene_object_popup {
        return;
    }
    if editor.pending.is_some()
        || editor.browser_popup
        || editor.asset_viewer_open()
        || lighting
            .as_ref()
            .is_some_and(|lighting| lighting.blocks_scene_input())
    {
        return;
    }
    if mouse.any_just_pressed([MouseButton::Left, MouseButton::Right, MouseButton::Middle])
        && window.cursor_position().is_some_and(|cursor| {
            scene_input_rect(&window, &drawer, &editor.sidebar).contains(cursor)
                && !transform_panel_covers(&transform_panel, cursor)
        })
    {
        focus.clear();
    }
}

#[derive(EntityEvent)]
struct AssetActivate {
    entity: Entity,
}

#[derive(Component)]
pub(super) struct AssetOpen;

fn browser_open_action(action: Action) -> bool {
    matches!(
        action,
        Action::Browse(_)
            | Action::ViewImage(_)
            | Action::ViewModel(_)
            | Action::Open(_)
            | Action::BrowseFile(_)
            | Action::Narrative(NarrativeAction::File(_))
    )
}

fn asset_pointer_click(
    mut click: On<PointerClick>,
    controls: Query<(&Control, Option<&drawer::FileCard>), With<AssetOpen>>,
    editor: Res<Editor>,
    browser: Res<Browser>,
    drag: Res<AssetDrag>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut browser_ui: Option<ResMut<drawer::BrowserUi>>,
    mut focus: ResMut<InputFocus>,
    mut commands: Commands,
) {
    let Ok((control, card)) = controls.get(click.entity) else {
        return;
    };
    click.propagate(false);
    if click.button != PointerButton::Primary
        || drag.suppress_activation_at(window.cursor_position())
        || !available(&editor, &browser, control.action)
        || card.is_some_and(|card| card.1 != browser.scan_revision)
    {
        return;
    }
    if let Some(ui) = browser_ui.as_mut() {
        let entry = card.map(|card| card.0).or_else(|| match control.action {
            Action::Browse(folder) => Some(browser::Entry::Folder(folder)),
            Action::ViewModel(model) => Some(browser::Entry::Model(model)),
            Action::ViewImage(file) => Some(browser::Entry::Image(file)),
            Action::BrowseFile(file) | Action::Narrative(NarrativeAction::File(file)) => {
                Some(browser::Entry::File(file))
            }
            _ => None,
        });
        ui.select(entry);
    }
    focus.set(click.entity, bevy::input_focus::FocusCause::Pressed);
    if click.count == 2 {
        commands.trigger(AssetActivate {
            entity: click.entity,
        });
    }
}

fn asset_keypress(
    mut event: On<FocusedInput<KeyboardInput>>,
    entries: Query<(), With<AssetOpen>>,
    mut commands: Commands,
) {
    if !entries.contains(event.focused_entity) {
        return;
    }
    let input = &event.input;
    if !input.repeat
        && input.state == ButtonState::Pressed
        && matches!(input.key_code, KeyCode::Enter | KeyCode::Space)
    {
        event.propagate(false);
        commands.trigger(AssetActivate {
            entity: event.focused_entity,
        });
    }
}

fn activate_control<E: EntityEvent, const EXPLICIT: bool>(
    activate: On<E>,
    editor: Res<Editor>,
    browser: Res<Browser>,
    drag: Res<AssetDrag>,
    window: Single<&Window, With<PrimaryWindow>>,
    controls: Query<&Control>,
    entries: Query<(), With<AssetOpen>>,
    mut effects: Query<&mut button_fx::Effect>,
    mut focus: ResMut<InputFocus>,
    mut messages: MessageWriter<Action>,
    mouse: Option<Res<ButtonInput<MouseButton>>>,
    color_drop: Option<Res<image_viewer::edit::color_drop::ColorDrop>>,
    tree_drag: Option<Res<scene_tree_drag::TreeDrag>>,
    paint_panes: (Query<&ChildOf>, Query<&model_viewer::paint::PanelBody>),
) {
    // Bevy's Button emits Activate for secondary clicks as well. Reserve those
    // for context menus even when press and release arrive in the same frame.
    if mouse.as_ref().is_some_and(|mouse| {
        mouse.any_pressed([MouseButton::Right, MouseButton::Middle])
            || mouse.any_just_released([MouseButton::Right, MouseButton::Middle])
    }) {
        return;
    }
    let entity = activate.event_target();
    if tree_drag.is_some_and(|drag| drag.suppresses(window.cursor_position())) {
        return;
    }
    if color_drop
        .as_ref()
        .is_some_and(|drag| drag.suppresses(entity))
    {
        return;
    }
    if !EXPLICIT && entries.contains(entity) {
        return;
    }
    if !drag.suppress_activation_at(window.cursor_position())
        && let Ok(control) = controls.get(entity)
        && available(&editor, &browser, control.action)
    {
        if let Ok(mut effect) = effects.get_mut(entity) {
            effect.activate();
        }
        if !matches!(
            control.action,
            Action::SaveAndContinue | Action::DiscardAndContinue | Action::CancelPending
        ) {
            focus.clear();
        }
        if let Action::ModelView(ModelViewAction::Paint(action)) = control.action
            && !matches!(action, model_viewer::paint::PaintAction::Panel(_))
            && let Some(panel) = paint_panes
                .0
                .iter_ancestors(entity)
                .find_map(|parent| paint_panes.1.get(parent).ok())
        {
            messages.write(Action::ModelView(ModelViewAction::Paint(
                model_viewer::paint::PaintAction::Panel(panel.0),
            )));
        }
        messages.write(control.action);
    }
}

pub(super) fn shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut focus: ResMut<InputFocus>,
    numbers: Query<(), (With<Field>, With<TextInput>)>,
    inputs: Query<(), With<TextInput>>,
    mut actions: MessageWriter<Action>,
    editor: Res<Editor>,
    drag: Option<Res<AssetDrag>>,
    layer_drag: Option<Res<LayerDrag>>,
    lighting: Option<Res<LightingUi>>,
    browser_context: Option<Res<BrowserContext>>,
    image_viewer: Option<Res<ImageViewer>>,
    (model_edit, model_paint, graph_stage, windows): (
        Option<Res<model_viewer::editing::State>>,
        Option<Res<model_viewer::paint::PaintState>>,
        Query<(&ComputedNode, &UiGlobalTransform), With<model_viewer::paint::GraphCanvasStage>>,
        Query<&Window, With<PrimaryWindow>>,
    ),
    sliders: Query<(), With<bevy::ui_widgets::Slider>>,
    (pointer, scrub, tree_drag, model_object_menus): (
        Option<Res<viewport::PointerState>>,
        Option<Res<NumberScrub>>,
        Option<Res<scene_tree_drag::TreeDrag>>,
        Query<(), With<model_viewer::editing::controls::object_menu::ObjectMenu>>,
    ),
) {
    if editor.scene_object_popup || !model_object_menus.is_empty() {
        return;
    }
    if layer_drag.as_ref().is_some_and(|drag| drag.capturing())
        || tree_drag.is_some_and(|drag| drag.suppresses(None))
    {
        return;
    }
    if image_viewer
        .as_ref()
        .is_some_and(|viewer| viewer.edit.color_dragging)
    {
        return;
    }
    if scrub.as_ref().is_some_and(|scrub| scrub.capturing())
        || pointer.as_ref().is_some_and(|pointer| pointer.selecting())
        || model_edit
            .as_ref()
            .is_some_and(|model| model.box_start.is_some())
    {
        return;
    }
    if keys.any_just_pressed([
        KeyCode::ArrowLeft,
        KeyCode::ArrowRight,
        KeyCode::ArrowUp,
        KeyCode::ArrowDown,
    ]) && focus.get().is_some_and(|entity| sliders.contains(entity))
    {
        return;
    }
    if editor.hdri_library_open && editor.pending.is_none() {
        if keys.just_pressed(KeyCode::Escape) {
            actions.write(Action::HdriLibrary(HdriAction::Close));
        } else if keys.just_pressed(KeyCode::Enter)
            && focus.get().is_some_and(|entity| inputs.contains(entity))
        {
            actions.write(Action::HdriLibrary(HdriAction::Search));
        }
        return;
    }
    if editor.browser_popup && editor.pending.is_none() {
        browser_context::shortcuts(&keys, browser_context.as_deref(), &mut actions);
        return;
    }
    if editor.generation.active && editor.pending.is_none() {
        if keys.just_pressed(KeyCode::Escape)
            && drag.as_ref().is_some_and(|drag| drag.cancelled_this_frame)
        {
            return;
        }
        generation::shortcuts(
            &keys,
            focus.get().is_some_and(|e| inputs.contains(e)),
            &mut actions,
        );
        return;
    }
    if editor.narrative.active.is_some() && editor.pending.is_none() {
        narrative::shortcuts(
            &keys,
            focus.get().is_some_and(|e| inputs.contains(e)),
            &mut actions,
        );
        return;
    }
    if editor.viewing_model.is_some() && editor.viewing_image.is_none() && editor.pending.is_none()
    {
        if mouse.pressed(MouseButton::Right) {
            return;
        }
        let command = keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ]);
        if focus.get().is_some_and(|entity| inputs.contains(entity)) {
            return;
        }
        if keys.just_pressed(KeyCode::Tab)
            && model_edit.as_ref().is_some_and(|state| {
                state.mode(editor.viewing_model) == crate::editor::model_document::Mode::Paint
            })
            && model_paint.as_ref().is_some_and(|state| state.graph_shortcuts_active(editor.viewing_model))
            && let (Ok((stage, transform)), Ok(window)) = (graph_stage.single(), windows.single())
            && let Some(cursor) = window.cursor_position()
            && stage.size().min_element() > 0.
            && Rect::from_center_size(transform.affine().translation * stage.inverse_scale_factor(),
                stage.size() * stage.inverse_scale_factor()).contains(cursor)
        {
            return;
        }
        if model_viewer::editing::shortcuts(
            &keys,
            model_edit.as_deref(),
            editor.viewing_model,
            model_paint
                .as_deref()
                .filter(|_| !mouse.any_pressed([MouseButton::Left, MouseButton::Middle])),
            &mut actions,
        ) {
            return;
        }
        if command && keys.just_pressed(KeyCode::KeyW) {
            actions.write(Action::ModelView(ModelViewAction::Close));
        }
        if keys.just_pressed(KeyCode::F5) {
            actions.write(Action::ModelView(ModelViewAction::Retry));
        }
        if command && keys.just_pressed(KeyCode::Space) {
            actions.write(Action::Drawer);
        }
        if command && keys.just_pressed(KeyCode::KeyO) {
            actions.write(Action::OpenBrowser);
        }
        return;
    }
    if editor.viewing_image.is_some() && editor.pending.is_none() {
        if image_viewer
            .as_ref()
            .is_some_and(|viewer| viewer.edit.color_picker.is_some())
        {
            if keys.just_pressed(KeyCode::Escape) {
                actions.write(Action::ImageEdit(ImageEditAction::ColorCancel));
            }
            return;
        }
        if image_viewer
            .as_ref()
            .is_some_and(|viewer| viewer.edit.layers.form.is_some() || viewer.edit.layers.menu)
        {
            return;
        }
        if image_viewer
            .as_ref()
            .is_some_and(|viewer| viewer.resizing_panel())
        {
            return;
        }
        if keys.just_pressed(KeyCode::Escape)
            && image_viewer
                .as_ref()
                .is_some_and(|viewer| viewer.edit.resizing_brush())
        {
            return;
        }
        if keys.just_pressed(KeyCode::Escape)
            && image_viewer
                .as_ref()
                .is_some_and(|viewer| viewer.edit.size_menu)
        {
            return;
        }
        let command = keys.any_pressed([
            KeyCode::ControlLeft,
            KeyCode::ControlRight,
            KeyCode::SuperLeft,
            KeyCode::SuperRight,
        ]);
        if command && keys.just_pressed(KeyCode::KeyW) {
            actions.write(Action::CloseImageTab(editor.viewing_image.unwrap()));
            return;
        }
        if command && keys.just_pressed(KeyCode::KeyS) {
            actions.write(Action::ImageEdit(ImageEditAction::Save));
            return;
        }
        if command && keys.just_pressed(KeyCode::Space) {
            actions.write(Action::Drawer);
            return;
        }
        if command && keys.just_pressed(KeyCode::KeyO) {
            actions.write(Action::OpenBrowser);
            return;
        }
        if command
            && editor.drawer
            && keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight])
            && keys.just_pressed(KeyCode::KeyN)
        {
            actions.write(Action::BrowserNewFolder);
            return;
        }
        if focus.get().is_some_and(|entity| inputs.contains(entity)) {
            if keys.just_pressed(KeyCode::Escape) {
                focus.clear();
            }
            return;
        }
        if keys.just_pressed(KeyCode::Escape) {
            if image_viewer
                .as_ref()
                .is_some_and(|viewer| viewer.edit.gradient_dragging())
            {
                actions.write(Action::ImageEdit(ImageEditAction::CancelGesture));
            } else if let Some(viewer) = image_viewer
                .as_ref()
                .filter(|viewer| viewer.edit.paint_menu)
            {
                actions.write(Action::ImageEdit(
                    if viewer
                        .edit
                        .active(ImageEditAction::EraserMenu, editor.viewing_image)
                    {
                        ImageEditAction::EraserMenu
                    } else {
                        ImageEditAction::PaintMenu
                    },
                ));
            } else if image_viewer.as_ref().is_some_and(|viewer| viewer.edit.menu) {
                actions.write(Action::ImageEdit(ImageEditAction::Menu));
            } else if editor.drawer {
                actions.write(Action::Drawer);
            } else {
                focus.clear();
            }
            return;
        }
        if !image_viewer::edit::shortcuts(&keys, image_viewer.as_deref(), &mut actions) {
            image_viewer::shortcuts(&keys, &mut actions);
        }
        return;
    }
    if lighting
        .as_ref()
        .is_some_and(|lighting| lighting.is_menu_open())
        || (keys.just_pressed(KeyCode::Escape)
            && (editor.sidebar.resizing()
                || lighting
                    .as_ref()
                    .is_some_and(|lighting| lighting.is_control_active())))
    {
        return;
    }
    let command = keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);
    if editor.pending.is_some() {
        if keys.just_pressed(KeyCode::Escape) {
            actions.write(Action::CancelPending);
        } else if command && keys.just_pressed(KeyCode::KeyS) {
            actions.write(Action::SaveAndContinue);
        }
        return;
    }
    if editor.drawer
        && command
        && keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight])
        && keys.just_pressed(KeyCode::KeyN)
    {
        actions.write(Action::BrowserNewFolder);
        return;
    }
    if keys.just_pressed(KeyCode::Escape)
        && drag.as_ref().is_some_and(|drag| drag.cancelled_this_frame)
    {
        return;
    }
    if command && keys.just_pressed(KeyCode::Space) {
        focus.clear();
        actions.write(Action::Drawer);
        return;
    }
    if command && keys.just_pressed(KeyCode::KeyO) {
        focus.clear();
        actions.write(Action::OpenBrowser);
        return;
    }
    if command && keys.just_pressed(KeyCode::KeyW) && editor.has_scene() {
        focus.clear();
        actions.write(Action::CloseTab(editor.room));
        return;
    }
    if command && keys.just_pressed(KeyCode::KeyS) {
        focus.clear();
        actions.write(Action::Save);
        return;
    }
    if keys.just_pressed(KeyCode::F5)
        && (editor.play.running() || (editor.has_scene() && editor.ready))
    {
        focus.clear();
        actions.write(Action::Play);
        return;
    }
    if focus.get().is_some_and(|entity| numbers.contains(entity)) {
        return;
    }
    // Typing a model name must not trigger scene tools or Delete.
    if focus.get().is_some_and(|entity| inputs.contains(entity)) {
        if keys.just_pressed(KeyCode::Escape) {
            focus.clear();
            if editor.drawer {
                actions.write(Action::Drawer);
            }
        }
        return;
    }
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    if keys.just_pressed(KeyCode::Escape) {
        if editor.drawer {
            actions.write(Action::Drawer);
        } else if editor.pilot {
            actions.write(Action::Pilot);
        }
        return;
    }
    if command {
        for (key, action) in [
            (
                KeyCode::KeyZ,
                if shift { Action::Redo } else { Action::Undo },
            ),
            (KeyCode::KeyY, Action::Redo),
            (KeyCode::KeyD, Action::Duplicate),
        ] {
            if keys.just_pressed(key) {
                actions.write(action);
            }
        }
    } else if !editor.pilot && !mouse.pressed(MouseButton::Right) {
        if !shift
            && !keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight])
            && keys.just_pressed(KeyCode::KeyN)
            && inspector_transform::panel_available(&editor)
        {
            actions.write(Action::Inspector(InspectorAction::ToggleTransform));
            return;
        }
        if keys.just_pressed(KeyCode::F2)
            && let Some(target) = editor
                .selection
                .filter(|&target| editor.object_editable(target))
        {
            actions.write(Action::SceneObject(SceneObjectAction::Rename(target)));
            return;
        }
        if keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) {
            for (key, reset) in [
                (KeyCode::KeyQ, Reset::All),
                (KeyCode::KeyW, Reset::Position),
                (KeyCode::KeyE, Reset::Rotation),
                (KeyCode::KeyR, Reset::Scale),
            ] {
                if keys.just_pressed(key) {
                    actions.write(Action::Reset(reset));
                }
            }
            return;
        }
        for (key, action) in [
            (KeyCode::KeyQ, Action::Tool(Tool::Universal)),
            (KeyCode::KeyW, Action::Tool(Tool::Move)),
            (KeyCode::KeyE, Action::Tool(Tool::Rotate)),
            (KeyCode::KeyR, Action::Tool(Tool::Scale)),
            (KeyCode::NumpadDecimal, Action::Focus),
            (KeyCode::Delete, Action::Delete),
        ] {
            if keys.just_pressed(key) {
                actions.write(action);
            }
        }
    }
}

pub(super) fn scroll(
    editor: Res<Editor>,
    viewer: Option<Res<ImageViewer>>,
    window: Single<&Window, With<PrimaryWindow>>,
    drawer: Res<DrawerMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    lighting: Option<Res<LightingUi>>,
    mut areas: Query<
        (
            &ComputedNode,
            &UiGlobalTransform,
            &mut ScrollPosition,
            Has<drawer::DrawerScroll>,
            Has<HorizontalScroller>,
            Has<image_viewer::edit::ColorPickerScroll>,
            Has<image_viewer::edit::layers::ui::LayerScroll>,
            Has<environment_library::Options>,
            Option<&bevy::ui::CalculatedClip>,
        ),
        With<Scroller>,
    >,
) {
    if lighting
        .as_ref()
        .is_some_and(|lighting| lighting.is_menu_open())
    {
        return;
    }
    if editor.pending.is_some()
        || editor.hdri_library_open
        || editor.browser_popup
        || scroll.delta == Vec2::ZERO
    {
        return;
    }
    let Some(cursor) = window
        .cursor_position()
        .map(|pos| pos * window.scale_factor())
    else {
        return;
    };
    let color_picker = viewer
        .as_ref()
        .is_some_and(|viewer| viewer.edit.color_picker.is_some());
    if !color_picker && cursor.y / window.scale_factor() >= window.height() - FOOT {
        return;
    }
    let over_drawer = drawer.visible_height > 0.0
        && cursor.y / window.scale_factor() >= window.height() - FOOT - drawer.visible_height;
    let layer_popup = viewer
        .as_ref()
        .is_some_and(|v| v.edit.layers.menu || v.edit.layers.form.is_some());
    let layer_area = if color_picker {
        None
    } else {
        areas
            .iter()
            .filter(|(computed, transform, _, _, _, _, layer, options, clip)| {
                (*layer || *options)
                    && clip.is_none_or(|clip| clip.contains_point(cursor))
                    && computed.size().min_element() > 0.0
                    && !(cursor - transform.affine().translation)
                        .abs()
                        .cmpgt(computed.size() * 0.5)
                        .any()
            })
            .map(|(computed, _, _, _, _, _, _, _, _)| computed.size().x * computed.size().y)
            .min_by(f32::total_cmp)
    };
    for (
        computed,
        transform,
        mut offset,
        drawer_scroll,
        horizontal,
        picker_scroll,
        layer_scroll,
        options,
        clip,
    ) in &mut areas
    {
        if !color_picker
            && (layer_area.is_some_and(|area| {
                !(layer_scroll || options) || computed.size().x * computed.size().y != area
            }) || layer_popup && !layer_scroll)
        {
            continue;
        }
        if color_picker != picker_scroll || (!color_picker && over_drawer != drawer_scroll) {
            continue;
        }
        let center = transform.affine().translation;
        if computed.size().min_element() <= 0.0
            || clip.is_some_and(|clip| !clip.contains_point(cursor))
            || (cursor - center).abs().cmpgt(computed.size() * 0.5).any()
        {
            continue;
        }
        let amount = if scroll.unit == MouseScrollUnit::Line {
            33.0
        } else {
            1.0
        };
        if horizontal {
            let delta = if scroll.delta.x != 0.0 {
                scroll.delta.x
            } else {
                scroll.delta.y
            };
            let max = ((computed.content_size().x - computed.size().x)
                * computed.inverse_scale_factor())
            .max(0.0);
            offset.x = (offset.x - delta * amount).clamp(0.0, max);
        } else {
            let max = ((computed.content_size().y - computed.size().y)
                * computed.inverse_scale_factor())
            .max(0.0);
            offset.y = (offset.y - scroll.delta.y * amount).clamp(0.0, max);
        }
    }
}

pub(super) fn refresh(
    mut commands: Commands,
    editor: Res<Editor>,
    interface: Res<Interface>,
    browser: Res<Browser>,
    (image_viewer, model_edit): (
        Option<Res<ImageViewer>>,
        Option<Res<model_viewer::editing::State>>,
    ),
    (focus, focus_visible): (Res<InputFocus>, Res<bevy::input_focus::InputFocusVisible>),
    (browser_ui, browser_context): (Res<drawer::BrowserUi>, Res<BrowserContext>),
    numeric: Res<NumericInput>,
    (lighting, environments, scene_shading): (
        Res<LightingUi>,
        Res<environment_library::Library>,
        Option<Res<super::scene_shading::Shading>>,
    ),
    (mut outline, mut tabs, mut inspector_selection): (
        Local<OutlineState>,
        Local<scene_tabs::Tabs>,
        Local<Option<(Option<Room>, Option<Selection>, Option<usize>)>>,
    ),
    mut scroll_positions: Query<&mut ScrollPosition>,
    mut labels: Query<(&mut Text, &mut TextColor)>,
    mut panes: Query<&mut Node, Without<Control>>,
    mut buttons: Query<(
        Entity,
        &Control,
        &Hovered,
        Has<Pressed>,
        Has<InteractionDisabled>,
        Has<AssetOpen>,
        &ComputedNode,
        &Children,
        Option<&TabIndex>,
        &mut BackgroundColor,
        &mut BackgroundGradient,
        &mut BorderColor,
        &mut Node,
    )>,
    mut fields: Query<
        (
            Entity,
            &Field,
            &mut EditableText,
            &mut BorderColor,
            &mut TextReadWriteMode,
            &ComputedNode,
            &mut TabIndex,
        ),
        Without<Control>,
    >,
    mut other_inputs: Query<
        (&ComputedNode, &mut TabIndex, &mut TextReadWriteMode),
        (With<TextInput>, Without<Field>, Without<Control>),
    >,
) {
    let model_edit = model_edit
        .as_deref()
        .filter(|_| editor.viewing_model.is_some() && editor.viewing_image.is_none());
    icons::set_glyph(
        &mut commands,
        interface.tree_chevron,
        if editor.sidebar.tree_collapsed() {
            icons::Glyph::ChevronRight
        } else {
            icons::Glyph::ChevronDown
        },
    );
    scene_tabs::refresh(
        &mut commands,
        &editor,
        &numeric,
        &interface,
        &mut tabs,
        &mut labels,
        focus.get().filter(|_| focus_visible.0),
        |entity| {
            buttons
                .get(entity)
                .is_ok_and(|(_, _, hovered, pressed, ..)| hovered.0 || pressed)
        },
    );
    let room =
        (editor.has_scene() && editor.viewing_model.is_none() && editor.viewing_image.is_none())
            .then_some(editor.room);
    let selected_document = (room, editor.selection, editor.viewing_model);
    if *inspector_selection != Some(selected_document) {
        if let Ok(mut scroll) = scroll_positions.get_mut(interface.inspector) {
            scroll.y = 0.0;
        }
        *inspector_selection = Some(selected_document);
    }
    let signature = outline.tree_signature(&editor, room, browser.scan_revision);
    let tree_changed = outline.tree != Some(signature);
    if tree_changed {
        outline.tree = Some(signature);
        commands
            .entity(interface.outliner)
            .despawn_related::<Children>();
        let heading = |commands: &mut Commands, label| {
            let section = node(
                commands,
                interface.outliner,
                Node {
                    height: px(25),
                    padding: UiRect::horizontal(px(8)),
                    flex_shrink: 0.0,
                    ..row(0.0)
                },
            );
            text(commands, section, &interface.font, label, 11.0, MUTED);
        };
        if editor.viewing_model.is_some() {
            // The model document supplies its own object list after this refresh.
        } else if editor.has_scene() {
            scene_hierarchy_ui::tree(&mut commands, interface.outliner, &interface.font, &editor);
        } else {
            heading(&mut commands, "НЕТ ОТКРЫТОЙ СЦЕНЫ");
        }
    }
    let inspector = (editor.selection, editor.multiple_selected());
    if tree_changed || outline.inspector != Some(inspector) {
        outline.inspector = Some(inspector);
        scene_hierarchy_ui::inspector(
            &mut commands,
            &interface.hierarchy_info,
            &interface.font,
            &editor,
        );
    }

    let mut set_label = |entity, content: &str, color| {
        if let Ok((mut text, mut tint)) = labels.get_mut(entity) {
            if text.0 != content {
                text.0 = content.to_owned();
            }
            tint.set_if_neq(TextColor(color));
        }
    };
    let navigation_hint = if editor.viewing_image.is_some() {
        if image_viewer
            .as_ref()
            .is_some_and(|viewer| viewer.edit.editing(editor.viewing_image))
        {
            "Редактирование изображения · Пробел — панорама · Ctrl+S — сохранить"
        } else {
            "Просмотр изображения · Колесо — масштаб · Перетаскивание — панорама"
        }
    } else if let Some(model) = editor
        .viewing_model
        .and_then(|i| editor.project.catalog.get(i))
    {
        use crate::data::ModelFormat;
        match ModelFormat::from_path(&model.asset) {
            Some(ModelFormat::Fbx) => "Просмотр FBX · ПКМ + WASD — полёт · Alt+ЛКМ — орбита",
            _ => "Модель · ПКМ + WASD — полёт · Alt+ЛКМ — орбита · Tab — режим",
        }
    } else if !editor.has_scene() {
        "Откройте сцену в файловом менеджере"
    } else if editor.pilot {
        "ПКМ + WASD / Q E · Shift — быстрее · Esc — выйти"
    } else if editor.selection.is_some() {
        "Num . — фокус · Alt + ЛКМ — орбита · СКМ — панорама"
    } else {
        ""
    };
    set_label(interface.navigation_hint, navigation_hint, MUTED);
    set_label(
        interface.field_error,
        numeric.error_message().unwrap_or_default(),
        ERROR,
    );
    set_label(
        interface.dirty,
        if let Some(doc) = editor.narrative.current() {
            if doc.dirty() {
                "● Изменено"
            } else {
                "● Сохранено"
            }
        } else if editor.generation.active
            || !editor.has_scene()
            || editor.viewing_model.is_some()
            || editor.viewing_image.is_some()
        {
            ""
        } else if editor.dirty()
            || numeric.has_changes(&editor)
            || lighting.name_has_changes(&editor)
        {
            "● Изменено"
        } else {
            "● Сохранено"
        },
        if editor.narrative.current().map_or_else(
            || editor.dirty() || numeric.has_changes(&editor) || lighting.name_has_changes(&editor),
            |doc| doc.dirty(),
        ) {
            AMBER
        } else {
            GREEN
        },
    );
    let inspecting_scene = editor.has_scene() && !editor.asset_viewer_open();
    let multi = editor.multiple_selected();
    let camera =
        inspecting_scene && !multi && matches!(editor.selection, Some(Selection::Camera(_)));
    let filling = camera
        && matches!(editor.selection, Some(Selection::Camera(shot)) if editor.definition().cameras[shot].projection == LensKind::Orthographic);
    let perspective = if editor.pilot {
        editor.selection.map_or(String::new(), |target| {
            format!("Камера · {} · 16:9", editor.label(target))
        })
    } else {
        use model_viewer::shading::Mode;
        let view = if editor.view_orthographic {
            "Ортографический вид"
        } else {
            "Перспектива"
        };
        let mode = scene_shading.as_ref().map_or(Mode::Rendered, |shading| shading.mode);
        let shading = match mode {
            Mode::Wire => "Каркас",
            Mode::Solid => "Студийный свет",
            Mode::Material => "Материалы",
            Mode::Rendered => "Свет сцены",
        };
        format!("{view} · {shading}")
    };
    set_label(interface.perspective, &perspective, TEXT);
    set_label(
        interface.space_label,
        if editor.local_space {
            "Родитель"
        } else {
            "Мир"
        },
        TEXT,
    );
    set_label(
        interface.lens_label,
        if filling {
            "Высота, м"
        } else {
            "Обзор, °"
        },
        MUTED,
    );
    if let Some(model) = editor
        .viewing_model
        .and_then(|index| editor.project.catalog.get(index))
    {
        set_label(interface.selected, &model.label, TEXT);
        set_label(interface.kind, "Просмотр 3D-модели", MUTED);
    } else if !editor.has_scene() {
        set_label(interface.selected, "Сцена не открыта", MUTED);
        set_label(interface.kind, "Откройте файл сцены внизу", MUTED);
    } else if let Some(target) = editor.selection {
        let selected = editor.selected_targets();
        let title = if selected.len() > 1 {
            format!("Выбрано объектов · {}", selected.len())
        } else {
            editor.label(target)
        };
        set_label(interface.selected, &title, TEXT);
        let kind = match target {
            Selection::Node(key) => {
                if editor
                    .edits
                    .hierarchy
                    .as_ref()
                    .and_then(|h| h.node(key))
                    .is_some_and(|node| node.instance.is_some())
                {
                    "Вложенная сцена"
                } else {
                    "Узел сцены"
                }
            }
            Selection::Camera(_) => "Камера",
            Selection::Imported(_) => "Импортированный объект",
            Selection::Model(_) => "3D-модель",
            Selection::Light(_) => "Источник света",
            Selection::Environment => "",
        };
        let kind = if selected.len() > 1 {
            "Общие координаты · тире при различиях"
        } else {
            kind
        };
        set_label(interface.kind, kind, MUTED);
    } else {
        set_label(interface.selected, "Выберите объект или камеру", MUTED);
        set_label(interface.kind, "В 3D-виде или в дереве сцены", MUTED);
    }
    use crate::editor::model_document::Mode;
    let model_mode = model_edit.map(|state| state.mode(editor.viewing_model));
    let painting = model_mode == Some(Mode::Paint);
    let compact_model_tools = painting || model_mode == Some(Mode::Uv);
    let show_tools = !compact_model_tools
        && !editor.generation.active
        && editor.viewing_image.is_none()
        && editor.narrative.active.is_none();
    let top = if show_tools { TOP } else { IMAGE_TOP };
    if let Ok(mut toolbar) = panes.get_mut(interface.toolbar) {
        toolbar.height = px(top);
    }
    if let Ok(mut body) = panes.get_mut(interface.body) {
        body.top = px(top);
    }
    for (entity, shown) in [
        (interface.tool_bar, show_tools),
        (
            interface.scene_image,
            !editor.generation.active
                && editor.has_scene()
                && editor.viewing_model.is_none()
                && editor.viewing_image.is_none(),
        ),
        (
            interface.scene_badge,
            !editor.generation.active
                && editor.has_scene()
                && editor.viewing_model.is_none()
                && editor.viewing_image.is_none(),
        ),
        (
            interface.empty_scene,
            !editor.generation.active
                && !editor.has_scene()
                && editor.viewing_model.is_none()
                && editor.viewing_image.is_none(),
        ),
        (interface.scene_properties, inspecting_scene),
        (interface.camera_scope, camera),
        (interface.field_error, numeric.error_message().is_some()),
        (interface.navigation_hint, !navigation_hint.is_empty()),
        (interface.rotation_scope, editor.inspector_targets(Field::Rotation(0)).all(|target| !matches!(target,
            Selection::Light(id) if editor.light(id).is_some_and(|light| light.kind == crate::lighting::LightKind::Point)))),
        (interface.scale_scope, editor.inspector_targets(Field::Scale(0)).all(|target| !matches!(target,
            Selection::Light(_) | Selection::Camera(_)))),
    ] {
        if let Ok(mut pane) = panes.get_mut(entity) {
            let display = if shown { Display::Flex } else { Display::None };
            if pane.display != display {
                pane.display = display;
            }
        }
    }
    for (
        entity,
        control,
        hovered,
        pressed,
        disabled,
        asset_open,
        computed,
        children,
        tab_index,
        mut tint,
        mut background,
        mut border,
        mut node,
    ) in &mut buttons
    {
        let model_action = editor
            .viewing_model
            .filter(|_| editor.viewing_image.is_none())
            .and_then(|_| model_viewer::editing::toolbar_action(control.action));
        if let Action::Tool(tool) = control.action {
            commands.entity(entity).try_insert(AccessibleLabel(
                tool_icons::label(tool, model_action.is_some()).into(),
            ));
        }
        let active = if let Some(action) = model_action {
            model_edit.is_some_and(|state| state.active(action, editor.viewing_model))
        } else {
            match control.action {
                Action::Generation(action) => generation::active(&editor, action),
                Action::Open(room) if matches!(control.look, Look::Asset) => {
                    matches!(browser_ui.selected_entry, Some(browser::Entry::Scene { room: selected, .. }) if selected == room)
                }
                Action::Open(room) | Action::CloseTab(room) => {
                    !editor.generation.active
                        && editor.viewing_model.is_none()
                        && editor.narrative.active.is_none()
                        && editor.viewing_image.is_none()
                        && editor.has_scene()
                        && editor.room == room
                }
                Action::Select(target) => editor.is_selected(target),
                Action::Tool(tool) => editor.tool == tool,
                Action::LocalSpace => editor.local_space,
                Action::Snap => editor.snap,
                Action::Drawer => editor.drawer,
                Action::Browse(index) if asset_open => {
                    browser_ui.selected_entry == Some(browser::Entry::Folder(index))
                        || (!matches!(control.look, Look::Asset)
                            && !matches!(
                                browser_ui.selected_entry,
                                Some(browser::Entry::Folder(_))
                            )
                            && browser.current == index)
                }
                Action::Browse(index) => browser.current == index,
                Action::BrowseFile(index) => browser_ui.selected == Some(index),
                Action::Narrative(NarrativeAction::File(index)) => {
                    browser_ui.selected == Some(index)
                }
                Action::ViewImage(index) => browser_ui.selected == Some(index),
                Action::OpenImageTab(id) | Action::CloseImageTab(id) => {
                    editor.viewing_image == Some(id)
                }
                Action::ImageEdit(action) => image_viewer
                    .as_ref()
                    .is_some_and(|viewer| viewer.edit.active(action, editor.viewing_image)),
                Action::ImageView(ImageAction::Fit) => {
                    image_viewer.as_ref().is_some_and(|viewer| viewer.is_fit())
                }
                Action::ImageView(ImageAction::ActualSize) => image_viewer
                    .as_ref()
                    .is_some_and(|viewer| viewer.is_actual_size()),
                Action::ViewModel(index) if matches!(control.look, Look::Tab) => {
                    editor.viewing_model == Some(index)
                }
                Action::ViewModel(index) => browser_ui.selected_model == Some(index),
                Action::Pilot => editor.pilot,
                _ => false,
            }
        };
        let visible = match control.action {
            Action::RevertProperty(property) => property.can_revert(&editor),
            Action::ModelView(ModelViewAction::Edit(
                model_viewer::editing::EditAction::RevertTransform(property),
            )) => model_edit.is_some_and(|state| {
                state
                    .transform_to_revert(editor.viewing_model, property)
                    .is_some()
            }),
            Action::BrowseClear => !browser.search.is_empty(),
            Action::TogglePaintLibrary => painting && editor.viewing_image.is_none(),
            Action::Pilot | Action::Align => camera,
            Action::Play => play_ui::visible(&editor),
            Action::Delete => editor.deletable_targets(),
            Action::Duplicate => editor.batch_editable(),
            _ => true,
        };
        let display = if visible {
            Display::Flex
        } else {
            Display::None
        };
        if node.display != display {
            node.display = display;
        }
        let enabled = available(&editor, &browser, control.action)
            && model_action.is_none_or(|action| {
                model_edit.is_some_and(|state| state.available(action, editor.viewing_model))
            })
            && match control.action {
                Action::EnvironmentLibrary(action) => environments.enabled(&editor, action),
                Action::ImageEdit(action) => image_viewer
                    .as_ref()
                    .is_some_and(|viewer| viewer.edit.available(action, editor.viewing_image)),
                _ => true,
            };
        if enabled == disabled {
            if enabled {
                commands.entity(entity).try_remove::<InteractionDisabled>();
            } else {
                commands
                    .entity(entity)
                    .try_insert(InteractionDisabled)
                    .try_remove::<Pressed>();
            }
        }
        let tab = if enabled && visible && computed.size().min_element() > 0.0 {
            0
        } else {
            -1
        };
        if tab_index.is_none_or(|index| index.0 != tab) {
            // Tabs and the outliner can queue a rebuild earlier in this refresh.
            commands.entity(entity).try_insert(TabIndex(tab));
        }
        let photo_tool =
            matches!(control.look, Look::Tool) && matches!(control.action, Action::ImageEdit(_));
        let layer_row_control = matches!(
            control.action,
            Action::ImageEdit(ImageEditAction::SelectLayer(_))
                | Action::ImageEdit(ImageEditAction::Layers(
                    image_viewer::edit::layers::LayerAction::ToggleLock(_)
                        | image_viewer::edit::layers::LayerAction::Blend(_)
                ))
        );
        // Menus block activation without making the selected file/object look deselected.
        let preserve_selection = (asset_open && browser_context.is_menu())
            || (editor.scene_object_popup && active && matches!(control.look, Look::Outline));
        let visual_enabled = enabled || preserve_selection;
        let photo_options = photo_tool
            && matches!(
                control.action,
                Action::ImageEdit(ImageEditAction::PaintMenu | ImageEditAction::EraserMenu)
                    | Action::ImageEdit(ImageEditAction::Selection(
                        image_viewer::edit::selection::SelectionAction::Menu
                    ))
            );
        border.set_if_neq(BorderColor::all(if preserve_selection && active {
            FOCUS
        } else if enabled
            && focus.get() == Some(entity)
            && !matches!(control.look, Look::Tab | Look::TabClose)
        {
            FOCUS
        } else if enabled && active && photo_tool && !photo_options {
            FOCUS
        } else {
            Color::NONE
        }));
        for child in children.iter() {
            if let Ok((_, mut color)) = labels.get_mut(child) {
                color.set_if_neq(TextColor(if !visual_enabled {
                    DISABLED_TEXT
                } else if matches!(control.look, Look::Primary) {
                    ON_ACCENT
                } else if matches!(control.look, Look::Tab) {
                    if active || hovered.0 {
                        scene_tabs::LABEL
                    } else {
                        scene_tabs::INACTIVE_LABEL
                    }
                } else {
                    TEXT
                }));
            }
        }
        let color = if !visual_enabled || photo_options {
            Color::NONE
        } else if matches!(control.action, Action::EditBrowserImage(..)) {
            if hovered.0 || pressed { HOVER } else { PANEL }
        } else if layer_row_control {
            if hovered.0 || pressed {
                HOVER
            } else {
                Color::NONE
            }
        } else if matches!(control.look, Look::Tab) {
            Color::NONE
        } else if matches!(control.look, Look::TabClose) {
            if hovered.0 || pressed {
                scene_tabs::CLOSE_HOVER
            } else {
                Color::NONE
            }
        } else if matches!(control.look, Look::Tool) {
            if active {
                if photo_tool { ACTIVE } else { ACCENT }
            } else if hovered.0 || pressed {
                tool_icons::HOVER
            } else {
                tool_icons::IDLE
            }
        } else if matches!(control.look, Look::Primary) {
            if hovered.0 { FOCUS } else { ACCENT }
        } else if active {
            ACTIVE
        } else if hovered.0 || pressed {
            HOVER
        } else if matches!(control.look, Look::Asset) {
            CHROME
        } else {
            Color::NONE
        };
        tint.set_if_neq(BackgroundColor(color));
        let fill = if photo_tool || layer_row_control {
            BackgroundGradient::default()
        } else if enabled
            && (matches!(control.look, Look::Primary)
                || (active && matches!(control.look, Look::Tool)))
        {
            primary_gradient(hovered.0 || pressed)
        } else if visual_enabled
            && active
            && !hovered.0
            && !pressed
            && !matches!(control.look, Look::Tab | Look::TabClose)
        {
            active_gradient()
        } else {
            BackgroundGradient::default()
        };
        background.set_if_neq(fill);
    }
    for (entity, &field, mut text, mut border, mut mode, computed, mut tab_index) in &mut fields {
        let allowed = editor.ready
            && !editor.asset_viewer_open()
            && editor.pending.is_none()
            && editor.inspector_field_allowed(field);
        let tab = if allowed && computed.size().min_element() > 0.0 {
            0
        } else {
            -1
        };
        if tab_index.0 != tab {
            tab_index.0 = tab;
        }
        let focused = focus.get() == Some(entity) && allowed;
        border.set_if_neq(BorderColor::all(if numeric.invalid(entity) {
            ERROR
        } else if focused {
            FOCUS
        } else if allowed {
            EDGE
        } else {
            WELL
        }));
        mode.set_if_neq(if allowed {
            TextReadWriteMode::Editable
        } else {
            TextReadWriteMode::ReadOnly
        });
        if !focused && !numeric.preserve_text(entity) {
            let display = numeric_input::display_value(&editor, field);
            if text.value().to_string() != display {
                text.editor_mut().set_text(&display);
            }
        }
    }
    for (computed, mut tab_index, mut mode) in &mut other_inputs {
        let allowed = editor.pending.is_none() && computed.size().min_element() > 0.0;
        let tab = if allowed { 0 } else { -1 };
        if tab_index.0 != tab {
            tab_index.0 = tab;
        }
        mode.set_if_neq(if allowed {
            TextReadWriteMode::Editable
        } else {
            TextReadWriteMode::ReadOnly
        });
    }
}
