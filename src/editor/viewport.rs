use bevy::{
    anti_alias::taa::TemporalAntiAliasing,
    camera::{ImageRenderTarget, RenderTarget, ScalingMode, Viewport, visibility::RenderLayers},
    gizmos::config::{DefaultGizmoConfigGroup, GizmoConfigGroup, GizmoConfigStore},
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit},
    input_focus::InputFocus,
    pbr::{ScreenSpaceAmbientOcclusion, ScreenSpaceTransmission},
    picking::mesh_picking::ray_cast::{MeshRayCast, MeshRayCastSettings},
    prelude::*,
    render::render_resource::{Extent3d, TextureFormat},
    ui_widgets::TextInput,
    window::PrimaryWindow,
};

use crate::{data::LevelEdits as RoomEdits, project::LensKind};

use super::{Editor, Field, Scene, Selection, Shot, Tool, ui};

#[path = "transform_handles.rs"]
pub(super) mod transform_handles;
pub(super) use transform_handles::{HandleMaterial, HandlePlugin, spawn_overlay};
#[path = "scene_area.rs"]
mod area;
#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "scene_area_tests.rs"]
mod area_tests;

#[cfg(all(test, not(target_arch = "wasm32")))]
#[path = "rotation_gizmo_tests.rs"]
mod rotation_tests;

#[cfg(test)]
#[path = "transform_space_gizmo_tests.rs"]
mod space_tests;

#[cfg(test)]
#[path = "translation_gizmo_tests.rs"]
mod translation_tests;

pub(super) const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];
pub(super) const AXIS_COLORS: [Color; 3] = [
    Color::srgb(1.0, 0.28, 0.29),
    Color::srgb(0.33, 0.89, 0.49),
    Color::srgb(0.32, 0.62, 1.0),
];
const HIGHLIGHT: Color = Color::srgb(1.0, 0.81, 0.38);
const CAMERA_COLOR: Color = Color::srgba(0.49, 0.72, 1.0, 0.72);
pub(super) const EDITOR_FOV: f32 = 58.0_f32.to_radians();
const FOCUS_DURATION: f32 = 0.5;
pub(super) const CAMERA_ASPECT: f32 = 16.0 / 9.0;
pub(super) const EDITOR_GIZMO_LAYER: usize = 3;

#[derive(Component)]
pub(super) struct EditorCamera;

#[derive(Resource)]
pub(super) struct Surface(pub(super) Handle<Image>);

impl Surface {
    pub(super) fn new(images: &mut Assets<Image>) -> Self {
        Self(images.add(Image::new_target_texture(
            1,
            1,
            TextureFormat::Rgba8Unorm,
            Some(TextureFormat::Rgba8UnormSrgb),
        )))
    }
}

#[derive(Default, Reflect, GizmoConfigGroup)]
pub(super) struct TransformGizmos;

#[derive(Clone, Copy)]
enum Navigation {
    Fly,
    Pan,
    Orbit,
}

struct FocusFlight {
    room: super::Room,
    selection: Option<Selection>,
    start: Vec3,
    end: Vec3,
    start_pivot: Vec3,
    end_pivot: Vec3,
    elapsed: f32,
}

impl FocusFlight {
    fn new(editor: &Editor) -> Self {
        let pivot = editor
            .selection
            .and_then(|target| editor.pose(target))
            .map_or(Vec3::ZERO, |target| target.transform().translation);
        Self {
            room: editor.room,
            selection: editor.selection,
            start: editor.view.translation,
            end: pivot + *editor.view.back() * if editor.selection.is_some() { 3.0 } else { 8.0 },
            start_pivot: editor.pivot,
            end_pivot: pivot,
            elapsed: 0.0,
        }
    }

    fn advance(&mut self, editor: &mut Editor, delta: f32) -> bool {
        self.elapsed = (self.elapsed + delta).min(FOCUS_DURATION);
        let t = self.elapsed / FOCUS_DURATION;
        let eased = t * t * (3.0 - 2.0 * t);
        editor.view.translation = self.start.lerp(self.end, eased);
        editor.pivot = self.start_pivot.lerp(self.end_pivot, eased);
        if self.elapsed >= FOCUS_DURATION {
            editor.view.translation = self.end;
            editor.pivot = self.end_pivot;
            true
        } else {
            false
        }
    }
}

#[derive(Resource, Default)]
pub(super) struct PointerState {
    nav: Option<Navigation>,
    focus_flight: Option<FocusFlight>,
    pilot: Option<Shot>,
    pivot: Vec3,
    drag: Option<Drag>,
    hover: Option<TransformHandle>,
    area: Option<area::SceneArea>,
    group_start: Vec<(Selection, Transform)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TransformHandle {
    Axis { tool: Tool, axis: usize },
    Plane { normal: usize },
    FogFace { axis: usize, positive: bool },
    ViewTranslation,
    ViewRotation,
}

impl PointerState {
    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some() || self.area.is_some()
    }
    pub(super) fn selecting(&self) -> bool {
        self.area.is_some()
    }
    pub(super) fn cancel_selection(&mut self) {
        self.area = None;
    }
    pub(super) fn selection_rect(&self) -> Option<Rect> {
        self.area
            .as_ref()
            .filter(|a| super::area_selection::dragged(a.start, a.end))
            .map(|a| Rect::from_corners(a.start, a.end))
    }

    pub(super) fn stop_navigation(&mut self) {
        self.nav = None;
        self.focus_flight = None;
        self.pilot = None;
        self.area = None;
    }
}

struct Drag {
    selection: Selection,
    handle: TransformHandle,
    tool: Tool,
    axis: usize,
    direction: Vec3,
    frame: Quat,
    before: RoomEdits,
    start: Transform,
    cursor: Vec2,
    pixels_per_metre: Vec2,
    scale_length: f32,
    ring_start: Option<Vec3>,
    plane_start: Option<Vec3>,
}

pub(super) fn setup(mut config: ResMut<GizmoConfigStore>) {
    config
        .config_mut::<DefaultGizmoConfigGroup>()
        .0
        .render_layers = RenderLayers::layer(EDITOR_GIZMO_LAYER);
    let (config, _) = config.config_mut::<TransformGizmos>();
    config.render_layers = RenderLayers::layer(EDITOR_GIZMO_LAYER);
    config.depth_bias = -1.0;
    config.line.width = 2.5;
}

pub(super) fn spawn_camera(
    commands: &mut Commands,
    editor: &Editor,
    pose: Transform,
    surface: &Surface,
) {
    let mut camera = commands.spawn((
        EditorCamera,
        crate::hdri::OrthographicBackdrop(!editor.pilot),
        bevy::camera::ShadowLodOrigin,
        Camera3d::default(),
        RenderLayers::from_layers(&[0, EDITOR_GIZMO_LAYER]),
        pose,
        ScreenSpaceTransmission::default(),
        RenderTarget::Image(surface.0.clone().into()),
    ));
    super::lighting::apply_camera_defaults(&mut camera);
    if let Some(setup) = editor.project.camera_setup {
        let path = if editor.definition().is_native() {
            &editor.definition().file
        } else {
            &editor.definition().asset
        };
        let logical = crate::asset_paths::original_asset_path(&editor.root, path)
            .unwrap_or_else(|_| path.clone());
        setup(&mut camera, &logical);
    }
    camera.entry::<RenderLayers>().and_modify(|mut layers| {
        *layers = layers
            .clone()
            .with(EDITOR_GIZMO_LAYER)
            .with(super::selection_outline::LAYER);
    });
    // A stable image matters when tracking a small handle with the pointer.
    camera.remove::<(TemporalAntiAliasing, ScreenSpaceAmbientOcclusion)>();
}

pub(super) fn navigate(
    mut editor: ResMut<Editor>,
    mut state: ResMut<PointerState>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut camera: Query<
        (
            &mut Camera,
            &mut RenderTarget,
            &mut Transform,
            &mut Projection,
        ),
        With<EditorCamera>,
    >,
    mut images: ResMut<Assets<Image>>,
    surface: Res<Surface>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    time: Res<Time>,
    drawer: Res<ui::DrawerMotion>,
    focus: Res<InputFocus>,
    text_inputs: Query<(), With<TextInput>>,
    asset_drag: Option<Res<ui::AssetDrag>>,
    overlays: (
        Option<Res<ui::LightingUi>>,
        Option<ResMut<ui::navigation_gizmo::State>>,
        ui::TransformPanelAreas,
    ),
) {
    let (lighting, mut orientation, transform_panel) = overlays;
    let Ok((mut camera, mut target, mut pose, mut lens)) = camera.single_mut() else {
        return;
    };
    let scale = window.scale_factor();
    if camera.order != -1 {
        camera.order = -1;
    }
    let rect = ui::viewport_rect(&window, &editor.sidebar);
    let physical = (rect.size() * scale).round().max(Vec2::ONE).as_uvec2();
    let size = Extent3d {
        width: physical.x,
        height: physical.y,
        depth_or_array_layers: 1,
    };
    if images
        .get(&surface.0)
        .is_some_and(|image| image.texture_descriptor.size != size)
        && let Some(mut image) = images.get_mut(&surface.0)
    {
        image.resize(size);
    }
    if matches!(&*target, RenderTarget::Image(image) if image.scale_factor != scale) {
        *target = RenderTarget::Image(ImageRenderTarget {
            handle: surface.0.clone(),
            scale_factor: scale,
        });
    }
    let shot = editor.selection.and_then(|selection| match selection {
        Selection::Camera(shot) if editor.pilot => Some(shot),
        _ => None,
    });
    camera.viewport = shot.map(|_| frame_viewport(physical));
    if state.pilot != shot {
        editor.finish_camera_navigation();
        state.nav = None;
        state.focus_flight = None;
        state.pilot = shot;
        if let Some(shot) = shot {
            let view = editor.camera(shot).pose.transform();
            state.pivot = view.translation + *view.forward() * 3.0;
        }
    }
    let typing = focus
        .get()
        .is_some_and(|entity| text_inputs.contains(entity));
    let command = keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ]);
    let enabled = window.focused
        && !editor.asset_viewer_open()
        && !editor.browser_popup
        && !editor.scene_object_popup
        && editor.ready
        && editor.pending.is_none()
        && !typing
        && !command
        && !drawer.resizing
        && !editor.sidebar.resizing()
        && !asset_drag.as_ref().is_some_and(|drag| drag.active());
    let enabled = enabled
        && !lighting
            .as_ref()
            .is_some_and(|lighting| lighting.blocks_scene_input());
    let preview_visible =
        editor.ready && !editor.pilot && matches!(editor.selection, Some(Selection::Camera(_)));
    let gizmo_blocked = !editor.asset_viewer_open()
        && orientation.as_deref_mut().is_some_and(|gizmo| {
            let mut frame = ui::navigation_gizmo::Frame {
                workspace: ui::navigation_gizmo::Workspace::Scene(editor.room),
                view: editor.view,
                pivot: editor.pivot,
                rect,
                orthographic: editor.view_orthographic,
            };
            let blocked = gizmo.drive(
                &mut frame,
                &window,
                &mouse,
                &keys,
                enabled && shot.is_none() && !state.dragging(),
            );
            if blocked {
                state.stop_navigation();
                editor.focus = false;
                editor.view = frame.view;
                editor.view_orthographic = frame.orthographic;
            }
            blocked
        });
    let inside = enabled
        && !gizmo_blocked
        && window.cursor_position().is_some_and(|cursor| {
            ui::scene_input_rect(&window, &drawer, &editor.sidebar).contains(cursor)
                && !ui::transform_panel_covers(&transform_panel, cursor)
                && !(preview_visible
                    && ui::camera_preview_rect(&window, &editor.sidebar).contains(cursor))
        });
    let orbit_key = keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    let held = match state.nav {
        Some(Navigation::Fly) => mouse.pressed(MouseButton::Right),
        Some(Navigation::Pan) => mouse.pressed(MouseButton::Middle),
        Some(Navigation::Orbit) => mouse.pressed(MouseButton::Left),
        None => false,
    };
    if !enabled || !held {
        state.nav = None;
        editor.finish_camera_navigation();
    }
    if inside && !state.dragging() {
        if mouse.just_pressed(MouseButton::Right) {
            state.nav = Some(Navigation::Fly);
        } else if mouse.just_pressed(MouseButton::Middle) {
            state.nav = Some(Navigation::Pan);
        } else if orbit_key && mouse.just_pressed(MouseButton::Left) {
            state.nav = Some(Navigation::Orbit);
        }
    }
    let interrupted = !enabled
        || shot.is_some()
        || state.dragging()
        || state.nav.is_some()
        || keys.just_pressed(KeyCode::Escape)
        || (inside && (mouse.just_pressed(MouseButton::Left) || scroll.delta.y != 0.0));
    if std::mem::take(&mut editor.focus) && !interrupted {
        state.focus_flight = Some(FocusFlight::new(&editor));
    }
    if interrupted
        || state.focus_flight.as_ref().is_some_and(|flight| {
            flight.room != editor.room || flight.selection != editor.selection
        })
    {
        state.focus_flight = None;
    }
    if let Some(flight) = state.focus_flight.as_mut()
        && flight.advance(&mut editor, time.delta_secs())
    {
        state.focus_flight = None;
    }
    let mut placement = shot.map(|shot| editor.camera(shot));
    let mut view = placement.map_or(editor.view, |placement| placement.pose.transform());
    let start = view;
    let mut pivot = if shot.is_some() {
        state.pivot
    } else {
        editor.pivot
    };
    let mut distance = view.translation.distance(pivot).max(0.3);
    let delta = motion.delta;
    match state.nav {
        Some(Navigation::Fly) if mouse.pressed(MouseButton::Right) => {
            if delta != Vec2::ZERO {
                if shot.is_none() {
                    editor.view_orthographic = false;
                }
                let (yaw, pitch, _) = view.rotation.to_euler(EulerRot::YXZ);
                view.rotation = Quat::from_euler(
                    EulerRot::YXZ,
                    yaw - delta.x * 0.004,
                    (pitch - delta.y * 0.004).clamp(-1.53, 1.53),
                    0.0,
                );
            }
            let input = |positive, negative| {
                f32::from(keys.pressed(positive)) - f32::from(keys.pressed(negative))
            };
            let movement = *view.right() * input(KeyCode::KeyD, KeyCode::KeyA)
                + *view.forward() * input(KeyCode::KeyW, KeyCode::KeyS)
                + Vec3::Y * input(KeyCode::KeyE, KeyCode::KeyQ);
            if shot.is_none() && movement != Vec3::ZERO {
                editor.view_orthographic = false;
            }
            let speed = if keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]) {
                11.0
            } else {
                4.0
            };
            view.translation += movement.normalize_or_zero() * speed * time.delta_secs().min(0.05);
            pivot = view.translation + *view.forward() * distance;
        }
        Some(Navigation::Pan) if mouse.pressed(MouseButton::Middle) => {
            let shift = (*view.right() * -delta.x + *view.up() * delta.y) * distance * 0.0016;
            view.translation += shift;
            pivot += shift;
        }
        Some(Navigation::Orbit) if mouse.pressed(MouseButton::Left) => {
            if delta != Vec2::ZERO {
                if shot.is_none() {
                    editor.view_orthographic = false;
                }
                let direction = (view.translation - pivot).normalize_or_zero();
                let yaw = direction.x.atan2(direction.z) - delta.x * 0.006;
                let pitch = (direction.y.asin() + delta.y * 0.006).clamp(-1.5, 1.5);
                let offset = Quat::from_euler(EulerRot::YXZ, yaw, -pitch, 0.0) * Vec3::Z * distance;
                view = Transform::from_translation(pivot + offset).looking_at(pivot, Vec3::Y);
            }
        }
        _ => state.nav = None,
    }
    if inside && !state.dragging() && scroll.delta.y != 0.0 {
        let factor = if scroll.unit == MouseScrollUnit::Line {
            0.13
        } else {
            0.002
        };
        if let Some(placement) = placement.as_mut()
            && shot.is_some_and(|shot| {
                editor.definition().cameras[shot].projection == LensKind::Orthographic
            })
        {
            placement.lens = (placement.lens * (-scroll.delta.y * factor).exp()).clamp(0.05, 20.0);
        } else {
            let next = (distance * (-scroll.delta.y * factor).exp()).clamp(0.35, 80.0);
            view.translation += *view.forward() * (distance - next);
            distance = next;
            pivot = view.translation + *view.forward() * distance;
        }
    }
    if let Some(shot) = shot {
        if let Some(mut placement) = placement {
            let moved = view != start;
            let zoomed = placement.lens != editor.camera(shot).lens;
            if moved || zoomed {
                if moved {
                    placement.pose = view.into();
                }
                if placement.pose.valid() {
                    editor.begin_camera_navigation();
                    editor.set_camera(shot, placement);
                }
            }
            let placement = editor.camera(shot);
            *pose = placement.pose.transform();
            *lens = projection(editor.definition().cameras[shot].projection, placement.lens);
        }
        state.pivot = pivot;
        if state.nav.is_none() {
            editor.finish_camera_navigation();
        }
    } else {
        editor.view = view;
        editor.pivot = pivot;
        *pose = view;
        *lens = free_projection(editor.view_orthographic, distance);
    }
}

pub(super) fn frame_viewport(size: UVec2) -> Viewport {
    let size = size.max(UVec2::ONE);
    let frame = if size.x as f32 / size.y.max(1) as f32 > CAMERA_ASPECT {
        UVec2::new((size.y as f32 * CAMERA_ASPECT) as u32, size.y)
    } else {
        UVec2::new(size.x, (size.x as f32 / CAMERA_ASPECT) as u32)
    }
    .max(UVec2::ONE);
    Viewport {
        physical_position: size.saturating_sub(frame) / 2,
        physical_size: frame,
        ..default()
    }
}

pub(super) fn projection(kind: LensKind, lens: f32) -> Projection {
    if kind == LensKind::Orthographic {
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: lens,
            },
            near: 0.01,
            far: 100.0,
            ..OrthographicProjection::default_3d()
        })
    } else {
        Projection::Perspective(PerspectiveProjection {
            fov: lens.to_radians(),
            near: 0.05,
            far: 200.0,
            ..default()
        })
    }
}

/// Match the perspective framing at the orbit pivot when changing projection.
pub(super) fn free_projection(orthographic: bool, distance: f32) -> Projection {
    free_projection_with_fov(orthographic, distance, EDITOR_FOV)
}

pub(super) fn free_projection_with_fov(orthographic: bool, distance: f32, fov: f32) -> Projection {
    if orthographic {
        let height = 2.0 * distance.max(0.000001) * (fov * 0.5).tan();
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: height,
            },
            near: -200.0,
            far: 200.0,
            ..OrthographicProjection::default_3d()
        })
    } else {
        projection(LensKind::Perspective, fov.to_degrees())
    }
}

pub(super) fn length(camera: &Camera, view: &Transform, pivot: Vec3) -> f32 {
    let global = GlobalTransform::from(*view);
    if let Some(pixels) = camera
        .world_to_viewport(&global, pivot)
        .ok()
        .zip(camera.world_to_viewport(&global, pivot + *view.up()).ok())
        .map(|(a, b)| a.distance(b))
        .filter(|pixels| *pixels > 0.000001)
    {
        return (87.5 / pixels).clamp(0.06, 8.0);
    }
    let height = camera
        .logical_viewport_size()
        .map_or(500.0, |size| size.y)
        .max(1.0);
    let depth = (pivot - view.translation).dot(*view.forward()).max(0.06);
    (175.0 * depth * (EDITOR_FOV * 0.5).tan() / height).clamp(0.06, 8.0)
}

pub(super) fn allowed(editor: &Editor, selection: Selection, tool: Tool, axis: usize) -> bool {
    let field = match tool {
        Tool::Universal => {
            return tool
                .operations()
                .iter()
                .any(|&tool| allowed(editor, selection, tool, axis));
        }
        Tool::Move => Field::Position(axis),
        Tool::Rotate => Field::Rotation(axis),
        Tool::Scale => Field::Scale(axis),
    };
    if editor.selection == Some(selection) {
        editor
            .transform_targets()
            .into_iter()
            .all(|target| editor.field_allowed(target, field))
    } else {
        editor.field_allowed(selection, field)
    }
}

pub(super) fn axis_length(mode: Tool, tool: Tool, length: f32) -> f32 {
    if mode == Tool::Universal && tool == Tool::Move {
        length * 1.45
    } else {
        length
    }
}

fn direction(editor: &Editor, pose: Transform, axis: usize) -> Vec3 {
    editor.gizmo_rotation(pose) * AXES[axis]
}

fn scaled_pose(start: Transform, frame: Quat, axis: usize, factor: f32) -> Transform {
    if frame.abs_diff_eq(start.rotation, 1e-5) {
        let mut pose = start;
        pose.scale[axis] *= factor;
        return pose;
    }
    let basis = Mat4::from_quat(frame);
    let mut scale = Vec3::ONE;
    scale[axis] = factor;
    let mut pose = Transform::from_matrix(
        basis * Mat4::from_scale(scale) * basis.inverse() * start.to_matrix(),
    );
    pose.translation = start.translation;
    pose.rotation = pose.rotation.normalize();
    pose
}

fn ring_points(pivot: Vec3, axis: usize, radius: f32) -> impl Iterator<Item = Vec3> {
    let u = AXES[(axis + 1) % 3];
    let v = AXES[(axis + 2) % 3];
    (0..=96).map(move |index| {
        let (sin, cos) = (std::f32::consts::TAU * index as f32 / 96.0).sin_cos();
        pivot + (u * cos + v * sin) * radius
    })
}

const ROTATION_RADIUS_PIXELS: f32 = 88.0;
pub(super) const ROTATION_COLORS: [Color; 3] = [
    Color::srgb(1.0, 0.12, 0.30),
    Color::srgb(0.55, 0.85, 0.02),
    Color::srgb(0.03, 0.54, 1.0),
];

fn rotation_radius(camera: &Camera, view: &Transform, pivot: Vec3) -> f32 {
    let global = GlobalTransform::from(*view);
    camera
        .world_to_viewport(&global, pivot)
        .ok()
        .zip(
            camera
                .world_to_viewport(&global, pivot + *view.right())
                .ok(),
        )
        .map(|(a, b)| ROTATION_RADIUS_PIXELS / a.distance(b).max(0.001))
        .unwrap_or_else(|| length(camera, view, pivot))
}

/// The gizmo uses parallel projection at its pivot depth. Every ring shares
/// exactly the same projected center, even off-center or close to the camera.
#[cfg(test)]
fn display_ring_points(
    pivot: Vec3,
    axis: usize,
    radius: f32,
    view: &Transform,
) -> impl Iterator<Item = Vec3> {
    let forward = *view.forward();
    ring_points(pivot, axis, radius).map(move |point| {
        let offset = point - pivot;
        point - forward * offset.dot(forward)
    })
}

/// The rotation reference shows the front hemisphere of each axis circle.
/// The grey view-aligned outer ring provides the complete circular silhouette.
pub(super) fn universal_ring_segments(
    pivot: Vec3,
    axis: usize,
    radius: f32,
    view: &Transform,
    frame: Quat,
) -> impl Iterator<Item = (Vec3, Vec3)> {
    let forward = *view.forward();
    let flatten = move |point: Vec3| point - forward * (point - pivot).dot(forward);
    let mut previous = None;
    ring_points(pivot, axis, radius).filter_map(move |point| {
        let point = pivot + frame * (point - pivot);
        let start = previous.replace(point)?;
        let a = (start - pivot).dot(*view.back());
        let b = (point - pivot).dot(*view.back());
        let (a, b) = match (a >= 0.0, b >= 0.0) {
            (true, true) => (start, point),
            (false, false) => return None,
            _ => {
                let equator = start.lerp(point, a / (a - b));
                if a >= 0.0 {
                    (start, equator)
                } else {
                    (equator, point)
                }
            }
        };
        Some((flatten(a), flatten(b)))
    })
}

pub(super) fn plane_corners(pivot: Vec3, normal: usize, size: f32, frame: Quat) -> [Vec3; 4] {
    let u = frame * AXES[(normal + 1) % 3];
    let v = frame * AXES[(normal + 2) % 3];
    let center = pivot + (u + v) * size * 0.28;
    [u + v, u - v, -u - v, -u + v].map(|offset| center + offset * size * 0.065)
}

fn plane_allowed(editor: &Editor, selection: Selection, normal: usize) -> bool {
    [1, 2]
        .into_iter()
        .all(|offset| allowed(editor, selection, Tool::Move, (normal + offset) % 3))
}

fn view_translation_allowed(editor: &Editor, selection: Selection) -> bool {
    editor.tool.operations().contains(&Tool::Move)
        && (0..3).all(|axis| allowed(editor, selection, Tool::Move, axis))
}

fn view_rotation_allowed(editor: &Editor, selection: Selection) -> bool {
    (0..3).all(|axis| allowed(editor, selection, Tool::Rotate, axis))
}

fn outer_ring_radius(camera: &Camera, view: &Transform, pivot: Vec3, radius: f32) -> Option<f32> {
    let global = GlobalTransform::from(*view);
    let start = camera.world_to_viewport(&global, pivot).ok()?;
    let end = camera
        .world_to_viewport(&global, pivot + *view.right() * radius * 1.15)
        .ok()?;
    Some(start.distance(end))
}

fn plane_point(ray: Ray3d, center: Vec3, normal: Vec3) -> Option<Vec3> {
    let denominator = ray.direction.dot(normal);
    if denominator.abs() < 1e-4 {
        return None;
    }
    let point = ray.get_point((center - ray.origin).dot(normal) / denominator);
    point.is_finite().then_some(point)
}

pub(super) fn quad_contains(point: Vec2, corners: [Vec2; 4]) -> bool {
    let mut lower = f32::INFINITY;
    let mut upper = f32::NEG_INFINITY;
    let mut area = 0.0;
    for index in 0..4 {
        let a = corners[index];
        let b = corners[(index + 1) % 4];
        let side = (b - a).perp_dot(point - a);
        lower = lower.min(side);
        upper = upper.max(side);
        area += a.perp_dot(b);
    }
    area.abs() >= 6.0 && (lower >= 0.0 || upper <= 0.0)
}

fn distance_to_segment(point: Vec2, a: Vec2, b: Vec2) -> f32 {
    let segment = b - a;
    let t = ((point - a).dot(segment) / segment.length_squared().max(1e-6)).clamp(0.0, 1.0);
    point.distance(a + segment * t)
}

struct FogFace {
    handle: TransformHandle,
    center: Vec3,
    outward: Vec3,
    local: Transform,
}

/// Fog handles use the volume's exact affine, including its parent transform.
fn fog_faces(editor: &Editor, selection: Selection) -> Option<impl Iterator<Item = FogFace>> {
    let Selection::Node(key) = selection else {
        return None;
    };
    if editor.multiple_selected() || editor.object_hidden(selection) {
        return None;
    }
    let graph = editor.edits.hierarchy.as_ref()?;
    graph.fog_volume(key)?;
    let node = graph.node(key)?;
    let affine = node.affine();
    let local = node.local().transform();
    Some((0..3).flat_map(move |axis| {
        [false, true].map(move |positive| {
            let offset = face_axis(axis, positive);
            let center = affine.transform_point3(offset * 0.5);
            let outward = affine.transform_vector3(offset) / local.scale[axis].abs();
            FogFace {
                handle: TransformHandle::FogFace { axis, positive },
                center,
                outward,
                local,
            }
        })
    }))
}

fn face_axis(axis: usize, positive: bool) -> Vec3 {
    let mut offset = Vec3::ZERO;
    offset[axis] = if positive { 1.0 } else { -1.0 };
    offset
}

/// Resize one local axis about the opposite face.
fn resize_fog_face(mut pose: Transform, axis: usize, positive: bool, size: f32) -> Transform {
    let original = pose.scale[axis].abs();
    let sign = pose.scale[axis].signum();
    pose.scale[axis] = size * sign;
    pose.translation += pose.rotation * (face_axis(axis, positive) * (size - original) * sign * 0.5);
    pose
}

#[test]
fn fog_resize_keeps_the_opposite_face_fixed_under_a_scaled_parent() {
    let parent = Transform::from_xyz(3.0, 2.0, 1.0).with_scale(Vec3::new(2.0, 1.0, 0.5));
    let local = Transform::from_xyz(1.0, 2.0, 3.0)
        .with_rotation(Quat::from_rotation_y(0.6))
        .with_scale(Vec3::new(-4.0, 2.0, 6.0));
    let before = parent.compute_affine() * local.compute_affine();
    for axis in 0..3 {
        let original = local.scale[axis].abs();
        for positive in [false, true] {
            let direction = face_axis(axis, positive);
            let face = direction * 0.5;
            for delta in [-1.0, 2.0] {
                let resized = resize_fog_face(local, axis, positive, original + delta);
                let after = parent.compute_affine() * resized.compute_affine();
                assert!(before.transform_point3(-face).abs_diff_eq(after.transform_point3(-face), 1e-5));
                let expected = before.transform_point3(face)
                    + before.transform_vector3(direction * (delta / original));
                assert!(after.transform_point3(face).abs_diff_eq(expected, 1e-5));
            }
        }
    }
}

fn handle_at(
    editor: &Editor,
    selection: Selection,
    pose: Transform,
    camera: &Camera,
    view: &Transform,
    cursor: Vec2,
    rotation_radius: f32,
) -> Option<TransformHandle> {
    if editor.tool.operations().is_empty() {
        return None;
    }
    let global = GlobalTransform::from(*view);
    let project = |point| camera.world_to_viewport(&global, point).ok();
    let pivot = pose.translation;
    let frame = editor.gizmo_rotation(pose);
    let length = length(camera, view, pivot);
    let start = project(pivot)?;
    // The shared center takes priority over nearby axis shafts and planes.
    if view_translation_allowed(editor, selection) && cursor.distance(start) < 9.0 {
        return Some(TransformHandle::ViewTranslation);
    }
    if editor.tool == Tool::Move {
        for normal in (0..3).rev() {
            if !plane_allowed(editor, selection, normal) {
                continue;
            }
            let [Some(a), Some(b), Some(c), Some(d)] =
                plane_corners(pivot, normal, length, frame).map(project)
            else {
                continue;
            };
            if quad_contains(cursor, [a, b, c, d]) {
                return Some(TransformHandle::Plane { normal });
            }
        }
    }
    let mut nearest: Option<(TransformHandle, f32)> = None;
    for &tool in editor.tool.operations() {
        for axis in 0..3 {
            if !allowed(editor, selection, tool, axis) {
                continue;
            }
            let distance = if tool == Tool::Rotate {
                universal_ring_segments(pivot, axis, rotation_radius, view, frame)
                    .filter_map(|(a, b)| {
                        Some(distance_to_segment(cursor, project(a)?, project(b)?))
                    })
                    .fold(f32::INFINITY, f32::min)
            } else {
                let extent = axis_length(editor.tool, tool, length);
                let Some(end) = project(pivot + direction(editor, pose, axis) * extent) else {
                    continue;
                };
                if end.distance(start) < 13.0 {
                    continue;
                }
                distance_to_segment(cursor, start.lerp(end, 0.23), end)
            };
            if distance < 9.0 && nearest.is_none_or(|(_, best)| distance < best) {
                nearest = Some((TransformHandle::Axis { tool, axis }, distance));
            }
        }
    }
    if editor.tool.operations().contains(&Tool::Rotate)
        && view_rotation_allowed(editor, selection)
        && let Some(radius) = outer_ring_radius(camera, view, pivot, rotation_radius)
    {
        let distance = (cursor.distance(start) - radius).abs();
        if distance < 5.0 && nearest.is_none_or(|(_, best)| distance < best) {
            nearest = Some((TransformHandle::ViewRotation, distance));
        }
    }
    nearest.map(|(handle, _)| handle)
}

/// Invert the same parallel projection used for drawing, rather than using
/// a perspective ray against a ring which no longer has perspective distortion.
fn rotation_direction(
    camera: &Camera,
    view: &Transform,
    cursor: Vec2,
    center: Vec3,
    normal: Vec3,
) -> Option<Vec3> {
    let ray = camera
        .viewport_to_world(&GlobalTransform::from(*view), cursor)
        .ok()?;
    let forward = *view.forward();
    let depth = (center - ray.origin).dot(forward) / ray.direction.dot(forward);
    let plane_point = ray.get_point(depth);
    let denominator = forward.dot(normal);
    if denominator.abs() < 1e-4 {
        return None;
    }
    let distance = (center - plane_point).dot(normal) / denominator;
    (plane_point + forward * distance - center).try_normalize()
}

pub(super) fn manipulate(
    mut editor: ResMut<Editor>,
    mut pointer: ResMut<PointerState>,
    scene: Res<Scene>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Query<(&Camera, &Transform), With<EditorCamera>>,
    mouse: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    parents: Query<&ChildOf>,
    mut meshes: MeshRayCast,
    drawer: Res<ui::DrawerMotion>,
    asset_drag: Option<Res<ui::AssetDrag>>,
    lighting: Option<Res<ui::LightingUi>>,
    orientation: Option<Res<ui::navigation_gizmo::State>>,
    transform_panel: ui::TransformPanelAreas,
    bounds: (
        Query<&Children>,
        Query<&GlobalTransform>,
        Query<
            (
                &bevy::camera::primitives::Aabb,
                &GlobalTransform,
                &InheritedVisibility,
                Option<&RenderLayers>,
            ),
            With<Mesh3d>,
        >,
    ),
) {
    let Ok((camera, view)) = camera.single() else {
        return;
    };
    if pointer.area.is_none()
        && orientation
            .as_ref()
            .is_some_and(|gizmo| gizmo.blocks_input())
    {
        pointer.hover = None;
        return;
    }
    if editor.pending.is_some()
        || editor.asset_viewer_open()
        || editor.browser_popup
        || editor.scene_object_popup
        || asset_drag.as_ref().is_some_and(|drag| drag.active())
        || lighting
            .as_ref()
            .is_some_and(|lighting| lighting.blocks_scene_input())
    {
        if let Some(drag) = pointer.drag.take() {
            editor.finish_edit(drag.before);
        }
        pointer.stop_navigation();
        return;
    }
    let global = GlobalTransform::from(*view);
    let cursor = window
        .cursor_position()
        .map(|cursor| cursor - Vec2::new(0.0, ui::TOP));
    if let Some(drag) = pointer.drag.take() {
        if keys.just_pressed(KeyCode::Escape) || !window.focused {
            editor.edits = drag.before;
            editor.sync_hierarchy_metadata();
            pointer.group_start.clear();
        } else if !mouse.pressed(MouseButton::Left) {
            editor.finish_edit(drag.before);
            pointer.group_start.clear();
        } else {
            if let Some(cursor) = cursor {
                let offset = cursor - drag.cursor;
                let pixels = drag.pixels_per_metre;
                let delta = offset.dot(pixels) / pixels.length_squared().max(1e-4);
                let snap = |value: f32, step: f32| {
                    if editor.snap {
                        (value / step).round() * step
                    } else {
                        value
                    }
                };
                let mut pose = drag.start;
                let mut scale_factor = 1.0;
                match drag.tool {
                    Tool::Universal => unreachable!("dragging resolves to one transform operation"),
                    Tool::Move
                        if matches!(
                            drag.handle,
                            TransformHandle::Plane { .. } | TransformHandle::ViewTranslation
                        ) =>
                    {
                        if let Some(point) =
                            drag.plane_start
                                .zip(camera.viewport_to_world(&global, cursor).ok().and_then(
                                    |ray| plane_point(ray, pose.translation, drag.direction),
                                ))
                                .map(|(start, end)| end - start)
                        {
                            let local = drag.frame.inverse() * point;
                            let mut shift = Vec3::ZERO;
                            for axis in 0..3 {
                                if !matches!(drag.handle, TransformHandle::Plane { normal } if normal == axis)
                                {
                                    shift[axis] = snap(local[axis], 0.25);
                                }
                            }
                            pose.translation += drag.frame * shift;
                        }
                    }
                    Tool::Move => pose.translation += drag.direction * snap(delta, 0.25),
                    Tool::Scale if let TransformHandle::FogFace { axis, positive } = drag.handle => {
                        let original = pose.scale[axis].abs();
                        let size = (original + snap(delta, 0.1)).clamp(original.min(0.01), 1000.0);
                        pose = resize_fog_face(pose, axis, positive, size);
                    }
                    Tool::Scale => {
                        let original = if editor.local_space {
                            pose.scale[drag.axis].abs()
                        } else {
                            (pose.rotation.inverse() * drag.direction * pose.scale).length()
                        };
                        let scale = snap(original * (1.0 + delta / drag.scale_length), 0.1)
                            .clamp(0.01, 100.0);
                        scale_factor = scale / original;
                        pose = scaled_pose(pose, drag.frame, drag.axis, scale_factor);
                    }
                    Tool::Rotate => {
                        let angle = drag
                            .ring_start
                            .zip(rotation_direction(
                                camera,
                                view,
                                cursor,
                                pose.translation,
                                drag.direction,
                            ))
                            .map_or((offset.x - offset.y) * 0.011, |(start, end)| {
                                drag.direction.dot(start.cross(end)).atan2(start.dot(end))
                            });
                        pose.rotation = Quat::from_axis_angle(
                            drag.direction,
                            snap(angle, 15.0_f32.to_radians()),
                        ) * pose.rotation;
                    }
                }
                if pose.translation.is_finite()
                    && pose.translation.abs().max_element() <= 1000.0
                    && crate::Pose::from(pose).valid()
                {
                    if let TransformHandle::FogFace { .. } = drag.handle
                        && let Selection::Node(key) = drag.selection
                    {
                        let next = crate::Pose::from(pose);
                        if editor.edits.hierarchy.as_ref()
                            .and_then(|graph| graph.node(key))
                            .is_some_and(|node| node.local() != next)
                        {
                            editor.edit_poses(|graph| graph.set_local(key, next));
                        }
                    } else if pointer.group_start.len() <= 1
                        && pointer
                            .group_start
                            .first()
                            .is_none_or(|(target, _)| *target == drag.selection)
                    {
                        editor.set_pose(drag.selection, pose);
                    } else {
                        let mut updates = Vec::new();
                        for &(target, start) in &pointer.group_start {
                            let mut next = start;
                            match drag.tool {
                                Tool::Move => {
                                    next.translation += pose.translation - drag.start.translation
                                }
                                Tool::Rotate => {
                                    let rotation = pose.rotation * drag.start.rotation.inverse();
                                    next.translation = drag.start.translation
                                        + rotation * (start.translation - drag.start.translation);
                                    next.rotation = rotation * start.rotation;
                                }
                                Tool::Scale => {
                                    next = scaled_pose(start, drag.frame, drag.axis, scale_factor);
                                    let mut offset = drag.frame.inverse()
                                        * (start.translation - drag.start.translation);
                                    offset[drag.axis] *= scale_factor;
                                    next.translation = drag.start.translation + drag.frame * offset;
                                }
                                Tool::Universal => {}
                            }
                            updates.push((target, next));
                        }
                        if updates.iter().all(|(_, pose)| {
                            crate::Pose::from(*pose).valid()
                                && pose.translation.abs().max_element() <= 1000.0
                        }) {
                            editor.set_poses(&updates);
                        }
                    }
                }
            }
            pointer.drag = Some(drag);
        }
        return;
    }

    pointer.hover = None;
    if let Some(mut area) = pointer.area.take() {
        if !editor.ready
            || !window.focused
            || editor.tool != Tool::Universal
            || editor.room != area.room
            || keys.just_pressed(KeyCode::Escape)
            || mouse.just_pressed(MouseButton::Right)
            || mouse.just_pressed(MouseButton::Middle)
        {
            return;
        }
        if let Some(cursor) = window.cursor_position() {
            let rect = ui::scene_input_rect(&window, &drawer, &editor.sidebar);
            area.end = cursor.clamp(rect.min, rect.max);
            if mouse.just_released(MouseButton::Left) || !mouse.pressed(MouseButton::Left) {
                let mode = super::area_selection::Mode::keys(&keys);
                if super::area_selection::dragged(area.start, area.end) {
                    let hits = area::targets(
                        &editor,
                        &scene,
                        camera,
                        &global,
                        Rect::from_corners(area.start, area.end),
                        &bounds.0,
                        &bounds.1,
                        &bounds.2,
                    );
                    editor.select_targets(hits, mode);
                } else {
                    editor.pick_target(area.hit, mode);
                }
            } else {
                pointer.area = Some(area);
            }
        }
        return;
    }
    if !editor.ready || editor.pilot || pointer.nav.is_some() || !window.focused {
        return;
    }
    if !window.cursor_position().is_some_and(|cursor| {
        ui::scene_input_rect(&window, &drawer, &editor.sidebar).contains(cursor)
            && !ui::transform_panel_covers(&transform_panel, cursor)
            && !(matches!(editor.selection, Some(Selection::Camera(_)))
                && ui::camera_preview_rect(&window, &editor.sidebar).contains(cursor))
    }) {
        return;
    }
    let Some(cursor) = cursor.filter(|point| {
        camera
            .logical_viewport_rect()
            .is_some_and(|rect| rect.contains(*point))
    }) else {
        return;
    };
    let Ok(ray) = camera.viewport_to_world(&global, cursor) else {
        return;
    };
    if let Some(selection) = editor.selection
        && !editor.object_hidden(selection)
        && let Some(pose) = editor.pose(selection)
    {
        let pose = pose.transform();
        let rotation_radius = rotation_radius(camera, view, pose.translation);
        let face = fog_faces(&editor, selection).and_then(|faces| {
            faces.filter_map(|face| {
                let point = camera.world_to_viewport(&global, face.center).ok()?;
                let distance = cursor.distance_squared(point);
                (distance < 9.0_f32.powi(2)).then_some((face, point, distance))
            })
            .min_by(|(a, _, ad), (b, _, bd)| ad.total_cmp(bd).then_with(|| {
                a.center.distance_squared(view.translation)
                    .total_cmp(&b.center.distance_squared(view.translation))
            }))
        });
        pointer.hover = face.as_ref().map(|(face, _, _)| face.handle).or_else(|| {
            handle_at(&editor, selection, pose, camera, view, cursor, rotation_radius)
        });
        if let Some(handle) = pointer.hover
            && mouse.just_pressed(MouseButton::Left)
        {
            pointer.group_start = editor
                .transform_targets()
                .into_iter()
                .filter_map(|target| editor.pose(target).map(|p| (target, p.transform())))
                .collect();
            let (tool, axis, direction) = match handle {
                TransformHandle::FogFace { axis, .. } => (Tool::Scale, axis, Vec3::ZERO),
                TransformHandle::Axis { tool, axis } => {
                    (tool, axis, direction(&editor, pose, axis))
                }
                TransformHandle::Plane { normal } => {
                    (Tool::Move, normal, direction(&editor, pose, normal))
                }
                TransformHandle::ViewTranslation => (Tool::Move, 0, *view.back()),
                TransformHandle::ViewRotation => (Tool::Rotate, 0, *view.back()),
            };
            let length = axis_length(editor.tool, tool, length(camera, view, pose.translation));
            let pixels_per_metre = camera
                .world_to_viewport(&global, pose.translation + direction * length)
                .and_then(|end| {
                    camera
                        .world_to_viewport(&global, pose.translation)
                        .map(|start| (end - start) / length)
                })
                .unwrap_or(Vec2::X);
            let (start, pixels_per_metre) = if let Some((face, point, _)) = face {
                let FogFace { center, outward, local, .. } = face;
                let span = self::length(camera, view, center);
                let step = span * 0.05 / outward.length().max(1e-6);
                let pixels = camera
                    .world_to_viewport(&global, center + outward * step)
                    .map_or(Vec2::ZERO, |end| (end - point) / step);
                // Head-on faces have no projected axis. Use a vertical drag there.
                let fallback = Vec2::NEG_Y * (87.5 * outward.length() / span);
                let pixels = if pixels.length() < fallback.length() * 0.15 {
                    fallback
                } else {
                    pixels
                };
                (local, pixels)
            } else {
                (pose, pixels_per_metre)
            };
            pointer.drag = Some(Drag {
                selection,
                handle,
                tool,
                axis,
                direction,
                frame: editor.gizmo_rotation(pose),
                before: editor.edits.clone(),
                start,
                cursor,
                pixels_per_metre,
                scale_length: if tool == Tool::Rotate {
                    rotation_radius
                } else {
                    length
                },
                ring_start: rotation_direction(camera, view, cursor, pose.translation, direction),
                plane_start: matches!(
                    handle,
                    TransformHandle::Plane { .. } | TransformHandle::ViewTranslation
                )
                .then(|| plane_point(ray, pose.translation, direction))
                .flatten(),
            });
            return;
        }
    }
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }

    // Transform tools keep the current selection, including clicks on empty
    // space. Only the cursor mode performs scene picking or deselection.
    if editor.tool != Tool::Universal {
        return;
    }
    if keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]) {
        return;
    }

    let camera_hit = shots(&editor).find(|&shot| {
        if editor.object_hidden(Selection::Camera(shot)) {
            return false;
        }
        let position = editor.camera(shot).pose.transform().translation;
        position.distance_squared(view.translation) > 0.04
            && camera
                .world_to_viewport(&global, position)
                .is_ok_and(|point| point.distance(cursor) < 9.0)
    });
    let light_hit = super::lighting_gizmos::hit(&editor, camera, view, cursor);
    let target = camera_hit
        .map(Selection::Camera)
        .or_else(|| light_hit.map(Selection::Light))
        .or_else(|| {
            let find = |entity| {
                std::iter::once(entity)
                    .chain(parents.iter_ancestors(entity))
                    .find_map(|entity| {
                        editor
                            .imported
                            .iter()
                            .position(|node| node.entity == entity)
                            .map(Selection::Imported)
                            .or_else(|| {
                                scene.models.iter().find_map(|(&id, (root, _))| {
                                    (*root == entity).then_some(Selection::Model(id))
                                })
                            })
                    })
            };
            let filter = |entity| find(entity).is_some_and(|target| !editor.object_hidden(target));
            let settings = MeshRayCastSettings::default().with_filter(&filter);
            meshes
                .cast_ray(ray, &settings)
                .first()
                .and_then(|(entity, _)| find(*entity))
        });
    let point = cursor + Vec2::Y * ui::TOP;
    pointer.area = Some(area::SceneArea {
        start: point,
        end: point,
        hit: target,
        room: editor.room,
    });
}

pub(super) fn shots(editor: &Editor) -> std::ops::Range<usize> {
    0..if editor.has_scene() {
        editor.definition().cameras.len()
    } else {
        0
    }
}

pub(super) fn draw(
    editor: Res<Editor>,
    pointer: Res<PointerState>,
    camera: Query<(&Camera, &Transform), With<EditorCamera>>,
    mut handles: Gizmos<TransformGizmos>,
) {
    let Ok((camera, view)) = camera.single() else {
        return;
    };
    if editor.pilot || !editor.ready || !camera.is_active {
        return;
    }
    super::lighting_gizmos::draw(&editor, camera, view, &mut handles);
    draw_fog_boxes(&editor, &mut handles);
    if let Some(selection) = editor.selection
        && let Some(faces) = fog_faces(&editor, selection)
    {
        for FogFace { handle, center, .. } in faces {
            let color = handle_color(&pointer, handle, Color::srgb(1.0, 0.23, 0.32));
            let radius = length(camera, view, center) * (6.0 / 87.5);
            let facing = Isometry3d::new(center, view.rotation);
            handles.circle(facing, radius, Color::WHITE);
            handles.circle(facing, radius * 0.67, color);
            handles.circle(facing, radius * 0.32, color);
        }
    }
    for shot in shots(&editor) {
        if editor.object_hidden(Selection::Camera(shot)) {
            continue;
        }
        let placement = editor.camera(shot);
        let pose = placement.pose.transform();
        if pose.translation.distance_squared(view.translation) <= 0.04 {
            continue;
        }
        let selected = editor.is_selected(Selection::Camera(shot));
        let size = length(camera, view, pose.translation) * if selected { 0.43 } else { 0.14 };
        let forward = *pose.forward() * size;
        let right = *pose.right() * size * 0.70;
        let up = *pose.up() * size * 0.45;
        let origin = pose.translation;
        let corners = [right + up, right - up, -right - up, -right + up]
            .map(|offset| origin + forward + offset);
        let color = if selected { HIGHLIGHT } else { CAMERA_COLOR };
        handles.lineloop(corners, color);
        for corner in corners {
            handles.line(origin, corner, color);
        }
        if selected {
            let orthographic =
                editor.definition().cameras[shot].projection == LensKind::Orthographic;
            let corners_at = |depth: f32| {
                let half_height = if orthographic {
                    placement.lens * 0.5
                } else {
                    (placement.lens.to_radians() * 0.5).tan() * depth
                };
                let right = *pose.right() * half_height * CAMERA_ASPECT;
                let up = *pose.up() * half_height;
                let center = origin + *pose.forward() * depth;
                [right + up, right - up, -right - up, -right + up].map(|offset| center + offset)
            };
            let near = corners_at(0.05);
            let far = corners_at(3.0);
            handles.lineloop(near, CAMERA_COLOR);
            handles.lineloop(far, HIGHLIGHT);
            for (start, end) in near.into_iter().zip(far) {
                handles.line(start, end, CAMERA_COLOR);
            }
        }
    }
    let Some(selection) = editor.selection else {
        return;
    };
    if editor.object_hidden(selection) {
        return;
    }
    let Some(pose) = editor.pose(selection) else {
        return;
    };
    let pose = pose.transform();
    let pivot = pose.translation;
    let frame = editor.gizmo_rotation(pose);
    if editor.tool.operations().contains(&Tool::Rotate) {
        let active = pointer
            .drag
            .as_ref()
            .filter(|drag| drag.tool == Tool::Rotate && drag.selection == selection);
        // Geometry can rotate during a drag; keep its handle radius stable.
        let radius = active.map_or_else(
            || rotation_radius(camera, view, pivot),
            |drag| drag.scale_length,
        );
        for (axis, color) in ROTATION_COLORS.into_iter().enumerate() {
            if !allowed(&editor, selection, Tool::Rotate, axis) {
                continue;
            }
            let mut color = axis_color(&pointer, Tool::Rotate, axis, color);
            if active.is_some_and(|drag| {
                drag.handle
                    != (TransformHandle::Axis {
                        tool: Tool::Rotate,
                        axis,
                    })
            }) {
                color = color.with_alpha(0.25);
            }
            for (a, b) in universal_ring_segments(pivot, axis, radius, view, frame) {
                handles.line(a, b, color);
            }
        }
    }
}

/// Fog volumes are invisible from inside and hard to pick, so their boxes and
/// layer tops stay outlined.
fn draw_fog_boxes(editor: &Editor, handles: &mut Gizmos<TransformGizmos>) {
    const FOG_BOX: Color = Color::srgba(0.70, 0.80, 0.95, 0.45);
    let Some(graph) = editor.edits.hierarchy.as_ref().filter(|_| editor.has_scene()) else {
        return;
    };
    for (key, settings) in graph.fog_volumes() {
        let target = Selection::Node(key);
        if editor.object_hidden(target) {
            continue;
        }
        let affine = graph.node(key).unwrap().affine();
        let selected = editor.is_selected(target);
        let color = if selected { HIGHLIGHT } else { FOG_BOX };
        let corner = |x: f32, y: f32, z: f32| affine.transform_point3(Vec3::new(x, y, z));
        let ring = |y: f32| [(-0.5, -0.5), (0.5, -0.5), (0.5, 0.5), (-0.5, 0.5)].map(|(x, z)| corner(x, y, z));
        let (bottom, top) = (ring(-0.5), ring(0.5));
        handles.lineloop(bottom, color);
        handles.lineloop(top, color);
        for (a, b) in bottom.into_iter().zip(top) {
            handles.line(a, b, color);
        }
        if selected {
            // Where the undisturbed layer ends.
            handles.lineloop(ring(settings.height - 0.5), color.with_alpha(0.6));
        }
    }
}

fn axis_color(pointer: &PointerState, tool: Tool, axis: usize, color: Color) -> Color {
    handle_color(pointer, TransformHandle::Axis { tool, axis }, color)
}

fn handle_color(pointer: &PointerState, handle: TransformHandle, color: Color) -> Color {
    if pointer.hover == Some(handle)
        || pointer
            .drag
            .as_ref()
            .is_some_and(|drag| drag.handle == handle)
    {
        HIGHLIGHT
    } else {
        color
    }
}
