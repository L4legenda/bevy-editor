//! GPU UV atlas and view-only model materials. Assets and scene instances stay untouched.
use super::*;
use bevy::{
    asset::RenderAssetUsages,
    camera::{ClearColorConfig, RenderTarget, ScalingMode, visibility::RenderLayers},
    gizmos::config::{GizmoConfigGroup, GizmoConfigStore},
    render::render_resource::{Extent3d, TextureDimension, TextureFormat},
};
pub(super) const UV_LAYER: usize = 19;
#[derive(Component)]
pub(in crate::editor) struct AtlasCamera;
#[derive(Component)]
struct AtlasGeometry;
#[derive(Default, Reflect, GizmoConfigGroup)]
pub(super) struct UvSeams;
#[derive(Resource, Default)]
pub(super) struct AssetsState {
    pub(super) checker: Option<Handle<StandardMaterial>>,
    pub(super) flat: Option<Handle<StandardMaterial>>,
    blend: Option<Handle<StandardMaterial>>,
    entities: Vec<Entity>,
    meshes: Vec<Handle<Mesh>>,
    stamp: Option<(usize, usize, u64, bool, Vec<usize>, u32, u64, u64)>,
    overlay: Option<Entity>,
    overlay_key: Option<(Entity, usize, u64, bool, u64)>,
    overlay_material: Option<Handle<StandardMaterial>>,
}
pub(super) fn setup(commands: &mut Commands, image: Handle<Image>) {
    commands.spawn((
        AtlasCamera,
        Camera3d::default(),
        Camera {
            is_active: false,
            order: -3,
            clear_color: ClearColorConfig::Custom(Color::srgb(0.035, 0.045, 0.065)),
            ..default()
        },
        RenderTarget::Image(image.into()),
        RenderLayers::layer(UV_LAYER),
        Transform::from_xyz(0.5, 0.5, 10.),
        Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::FixedVertical {
                viewport_height: 1.2,
            },
            near: 0.01,
            far: 100.,
            ..OrthographicProjection::default_3d()
        }),
        bevy::render::view::Tonemapping::None,
        bevy::render::view::DebandDither::Disabled,
        Msaa::Off,
    ));
}
pub(super) fn setup_gizmos(mut configs: ResMut<GizmoConfigStore>) {
    let (config, _) = configs.config_mut::<UvSeams>();
    config.render_layers = RenderLayers::layer(LAYER);
    config.depth_bias = -0.0002;
    config.line.width = 1.8;
}

#[derive(Default)]
struct Drawing {
    positions: Vec<[f32; 3]>,
    colors: Vec<[f32; 4]>,
}
impl Drawing {
    fn triangle(&mut self, points: [Vec2; 3], depth: f32, color: Color) {
        for p in points {
            self.positions.push([p.x, p.y, depth]);
            self.colors.push(color.to_linear().to_f32_array());
        }
    }
    fn quad(&mut self, a: Vec2, b: Vec2, depth: f32, color: Color) {
        self.triangle([a, Vec2::new(b.x, a.y), b], depth, color);
        self.triangle([a, b, Vec2::new(a.x, b.y)], depth, color);
    }
    fn line(&mut self, a: Vec2, b: Vec2, depth: f32, width: f32, color: Color) {
        let n = (b - a).perp().normalize_or_zero() * width * 0.5;
        self.triangle([a + n, a - n, b + n], depth, color);
        self.triangle([a - n, b - n, b + n], depth, color);
    }
    fn mesh(self) -> Mesh {
        let n = self.positions.len();
        Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        )
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, self.positions)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, vec![[0., 0., 1.]; n])
        .with_inserted_attribute(Mesh::ATTRIBUTE_COLOR, self.colors)
    }
}
fn hue(id: usize) -> Color {
    let h = (id as f32 * 0.618034 + 0.52).fract();
    Color::hsl(h * 360., 0.5, 0.6)
}
pub(super) fn refresh(
    mut commands: Commands,
    editor: Res<Editor>,
    editing: Res<State>,
    uv: Res<UvState>,
    ui: Res<ui::UvUi>,
    mut cache: ResMut<AssetsState>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut meshes: ResMut<Assets<Mesh>>,
    canvas: Query<(&ComputedNode, &UiGlobalTransform), With<ui::UvCanvas>>,
    mut cameras: Query<(&mut Camera, &mut Transform, &mut Projection), With<AtlasCamera>>,
) {
    let Ok((mut camera, mut transform, mut projection)) = cameras.single_mut() else {
        return;
    };
    let doc = editor.viewing_model.and_then(|i| editing.documents.get(&i));
    let showing =
        doc.is_some_and(|d| d.mode == Mode::Uv) && editor.pending.is_none() && uv.split > 0.002;
    camera.is_active = showing;
    if !showing {
        cache.stamp = None;
        return;
    }
    let Some((index, doc, object)) = editor.viewing_model.and_then(|i| {
        editing
            .documents
            .get(&i)
            .and_then(|d| d.active().map(|o| (i, d, o)))
    }) else {
        return;
    };
    let Ok((computed, _)) = canvas.get(ui.canvas) else {
        return;
    };
    let pixels = computed.size().max(Vec2::ONE).round().as_uvec2();
    if let Some(mut image) = images.get_mut(&ui.image) {
        if image.texture_descriptor.size.width != pixels.x
            || image.texture_descriptor.size.height != pixels.y
        {
            image.resize(Extent3d {
                width: pixels.x,
                height: pixels.y,
                depth_or_array_layers: 1,
            });
        }
    }
    let aspect = (pixels.x as f32 / pixels.y as f32).max(0.01);
    let height = 1.18_f32.max(1.18 / aspect) / uv.zoom;
    *transform = Transform::from_xyz(uv.center.x, uv.center.y, 10.);
    *projection = Projection::Orthographic(OrthographicProjection {
        scaling_mode: ScalingMode::FixedVertical {
            viewport_height: height,
        },
        near: 0.01,
        far: 100.,
        ..OrthographicProjection::default_3d()
    });
    let width = height / (pixels.y as f32).max(1.);
    let line_key = (width * 1e7).round() as u32;
    let stamp = (
        index,
        object.id,
        doc.revision,
        uv.comparing,
        uv.selected.iter().copied().collect(),
        line_key,
        uv.overlay_revision,
        uv.view_revision,
    );
    if cache.stamp.as_ref() == Some(&stamp) {
        return;
    }
    cache.stamp = Some(stamp);
    if cache
        .flat
        .as_ref()
        .is_none_or(|h| !materials.contains(h.id()))
    {
        cache.flat = Some(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            double_sided: true,
            cull_mode: None,
            ..default()
        }));
    }
    if cache
        .blend
        .as_ref()
        .is_none_or(|h| !materials.contains(h.id()))
    {
        cache.blend = Some(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            unlit: true,
            double_sided: true,
            cull_mode: None,
            alpha_mode: AlphaMode::Blend,
            ..default()
        }));
    }
    for entity in std::mem::take(&mut cache.entities) {
        commands.entity(entity).try_despawn();
    }
    cache.meshes.clear();
    let geometry = uv.display_geometry(index, object);
    let mut offsets: BTreeSet<_> = object.udim_tiles().map(|tile| tile.offset().as_ivec2().to_array()).collect();
    if offsets.is_empty() || object.materials.iter().any(|slot| slot.udim().is_none()) {
        offsets.insert([0, 0]);
    }
    let mut backdrop = Drawing::default();
    let mut grid = Drawing::default();
    for [u, v] in &offsets {
        let offset = Vec2::new(*u as f32, *v as f32);
        // Quiet two-tone checker: reads as "texture space" without competing with islands.
        for x in 0..8 {
            for y in 0..8 {
                let a = offset + Vec2::new(x as f32, y as f32) / 8.;
                let b = a + Vec2::splat(1. / 8.);
                let color = if (x + y) % 2 == 0 { TILE_DARK } else { TILE_LIGHT };
                backdrop.quad(a, b, -0.03, color);
            }
        }
        for step in 1..16 {
            let t = step as f32 / 16.;
            let (w, color) = match step {
                8 => (1.1, GRID_MAJOR),
                4 | 12 => (0.9, GRID_MID),
                _ => (0.7, GRID_MINOR),
            };
            grid.line(offset + Vec2::new(t, 0.), offset + Vec2::new(t, 1.), -0.02, width * w, color);
            grid.line(offset + Vec2::new(0., t), offset + Vec2::new(1., t), -0.02, width * w, color);
        }
        for (a, b) in [
            (Vec2::ZERO, Vec2::X),
            (Vec2::X, Vec2::ONE),
            (Vec2::ONE, Vec2::Y),
            (Vec2::Y, Vec2::ZERO),
        ] {
            grid.line(a + offset, b + offset, -0.015, width * 1.6, TILE_BORDER);
        }
    }
    let mut fills = Drawing::default();
    let mut lines = Drawing::default();
    let shades = Shades::new(index, &uv, doc, object);
    let outline = topology::outline(&geometry);
    let hovered_island = match uv.hover {
        Some(Hover::Island(id)) => Some(id),
        _ => None,
    };
    let edges_mode = uv.select_mode == SelectMode::Edges;
    for (fi, face) in geometry.faces.iter().enumerate() {
        let id = uv.atlas.islands.get(fi).copied().unwrap_or(0);
        let selected = uv.selected.contains(&id);
        let hovered = hovered_island == Some(id);
        let overlapped = uv.atlas.overlapping.contains(&id);
        let base = if selected {
            SELECTED
        } else if overlapped {
            OVERLAP
        } else {
            hue(id)
        };
        let fill = base.with_alpha(match (selected, hovered) {
            (true, _) => 0.42,
            (false, true) => 0.36,
            _ if overlapped => 0.3,
            _ if edges_mode => 0.12,
            _ => 0.2,
        });
        for (ti, triangle) in geometry.triangles(face).into_iter().enumerate() {
            let shade = shades
                .color(&uv, fi, ti, triangle.map(|i| face.corners[i].vertex))
                .map(|c| c.with_alpha(0.85))
                .unwrap_or(fill);
            fills.triangle(triangle.map(|i| face.corners[i].uv), 0., shade);
        }
        let n = face.corners.len();
        for ci in 0..n {
            let (a, b) = (&face.corners[ci], &face.corners[(ci + 1) % n]);
            let edge = Edge::new(a.vertex, b.vertex);
            let border = outline.contains(&(fi, ci));
            let (depth, w, color) = if uv.edges.contains(&edge) {
                (0.008, 2.6, EDGE_SELECTED)
            } else if uv.hover == Some(Hover::Edge(edge)) {
                (0.007, 2.4, EDGE_HOVER)
            } else if geometry.uv_seams.contains(&edge) {
                (0.006, 2., SEAM)
            } else if border {
                let color = if selected {
                    SELECTED_OUTLINE
                } else if overlapped {
                    OVERLAP
                } else {
                    mix(base, Color::WHITE, 0.35)
                };
                (0.005, if selected { 1.9 } else { 1.3 }, color)
            } else {
                let color = if selected {
                    SELECTED.with_alpha(0.75)
                } else {
                    mix(base, TILE_DARK, 0.45)
                };
                (0.004, if edges_mode { 0.9 } else { 0.7 }, color)
            };
            lines.line(a.uv, b.uv, depth, width * w, color);
        }
    }
    if edges_mode {
        // Endpoints of selected edges make short selections readable at any zoom.
        let mut points = BTreeSet::new();
        for face in &geometry.faces {
            for (a, b) in face.corners.iter().zip(face.corners.iter().cycle().skip(1)) {
                if uv.edges.contains(&Edge::new(a.vertex, b.vertex)) {
                    points.insert((a.uv.x.to_bits(), a.uv.y.to_bits()));
                    points.insert((b.uv.x.to_bits(), b.uv.y.to_bits()));
                }
            }
        }
        for (x, y) in points.into_iter().take(20_000) {
            let p = Vec2::new(f32::from_bits(x), f32::from_bits(y));
            lines.quad(p - Vec2::splat(width * 2.2), p + Vec2::splat(width * 2.2), 0.009, EDGE_SELECTED);
        }
    }
    if let Some(drag) = &uv.drag
        && let Some(delta) = drag.tile_delta
        && let Some(original) = drag.snapshot.objects.iter().find(|source| source.id == object.id)
    {
        for (face, island) in original.geometry.faces.iter().zip(&drag.atlas.islands) {
            if !drag.selected.contains(island) {
                continue;
            }
            for (a, b) in face.corners.iter().zip(face.corners.iter().cycle().skip(1)) {
                lines.line(a.uv + delta, b.uv + delta, 0.01, width * 2., SELECTED_OUTLINE);
            }
        }
    }
    let mut glass = Drawing::default();
    if let Some(drag) = &uv.drag
        && drag.gesture != Gesture::Move
    {
        // Pivot cross and a rubber band to the cursor for rotate / scale.
        let pivot = drag.pivot;
        let arm = width * 9.;
        lines.line(pivot - Vec2::X * arm, pivot + Vec2::X * arm, 0.012, width * 1.6, EDGE_SELECTED);
        lines.line(pivot - Vec2::Y * arm, pivot + Vec2::Y * arm, 0.012, width * 1.6, EDGE_SELECTED);
        dashed(&mut lines, pivot, drag.current, width, EDGE_SELECTED.with_alpha(0.8));
    }
    if let Some(marquee) = &uv.marquee {
        let (a, b) = (marquee.start.min(marquee.end), marquee.start.max(marquee.end));
        glass.quad(a, b, 0.02, FOCUS.with_alpha(0.1));
        for (p, q) in [
            (a, Vec2::new(b.x, a.y)),
            (Vec2::new(b.x, a.y), b),
            (b, Vec2::new(a.x, b.y)),
            (Vec2::new(a.x, b.y), a),
        ] {
            lines.line(p, q, 0.02, width * 1.2, FOCUS.with_alpha(0.9));
        }
    }
    for (drawing, blend) in [(backdrop, false), (grid, false), (fills, true), (lines, false), (glass, true)] {
        if drawing.positions.is_empty() {
            continue;
        }
        let mesh = meshes.add(drawing.mesh());
        let material = if blend { &cache.blend } else { &cache.flat };
        let entity = commands
            .spawn((
                AtlasGeometry,
                Mesh3d(mesh.clone()),
                MeshMaterial3d(material.clone().unwrap()),
                RenderLayers::layer(UV_LAYER),
                Transform::IDENTITY,
                Visibility::Visible,
            ))
            .id();
        cache.entities.push(entity);
        cache.meshes.push(mesh);
    }
}

const TILE_DARK: Color = Color::srgb(0.052, 0.064, 0.086);
const TILE_LIGHT: Color = Color::srgb(0.062, 0.076, 0.1);
const GRID_MINOR: Color = Color::srgb(0.085, 0.104, 0.134);
const GRID_MID: Color = Color::srgb(0.11, 0.135, 0.17);
const GRID_MAJOR: Color = Color::srgb(0.15, 0.18, 0.225);
const TILE_BORDER: Color = Color::srgb(0.36, 0.52, 0.6);
const SELECTED: Color = Color::srgb(0.95, 0.72, 0.32);
const SELECTED_OUTLINE: Color = Color::srgb(1., 0.88, 0.55);
const SEAM: Color = Color::srgb(1., 0.42, 0.2);
const EDGE_SELECTED: Color = Color::srgb(1., 0.93, 0.62);
const OVERLAP: Color = Color::srgb(1., 0.3, 0.3);
const EDGE_HOVER: Color = Color::srgb(0.78, 0.92, 1.);

fn mix(a: Color, b: Color, t: f32) -> Color {
    let (a, b) = (a.to_srgba(), b.to_srgba());
    Color::srgb(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
    )
}

fn dashed(drawing: &mut Drawing, a: Vec2, b: Vec2, width: f32, color: Color) {
    let length = a.distance(b);
    let dash = width * 6.;
    if length <= 1e-9 || dash <= 0. {
        return;
    }
    let count = ((length / dash) as usize).min(400);
    for i in (0..count).step_by(2) {
        let p = a.lerp(b, i as f32 / count as f32);
        let q = a.lerp(b, (i + 1) as f32 / count as f32);
        drawing.line(p, q, 0.012, width * 1.2, color);
    }
}

pub(super) fn materials(
    editor: Res<Editor>,
    editing: Res<State>,
    uv: Res<UvState>,
    mut cache: ResMut<AssetsState>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut displayed: Query<(&xray::SourceMaterial, &mut MeshMaterial3d<StandardMaterial>)>,
) {
    let showing = editor
        .viewing_model
        .and_then(|i| editing.documents.get(&i))
        .is_some_and(|d| d.mode == Mode::Uv);
    if !showing || !uv.checker {
        return;
    }
    if cache
        .checker
        .as_ref()
        .is_none_or(|h| !materials.contains(h.id()))
    {
        let size = 512usize;
        let mut data = Vec::with_capacity(size * size * 4);
        for y in 0..size {
            for x in 0..size {
                data.extend_from_slice(if (x / 16 + y / 16) % 2 == 0 {
                    &[193, 220, 226, 255]
                } else {
                    &[47, 74, 104, 255]
                });
            }
        }
        let mut image = Image::new(
            Extent3d {
                width: size as u32,
                height: size as u32,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            data,
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        image.sampler = bevy::image::ImageSampler::nearest();
        cache.checker = Some(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(images.add(image)),
            unlit: true,
            perceptual_roughness: 0.8,
            double_sided: true,
            cull_mode: None,
            ..default()
        }));
    }
    for (_, mut material) in &mut displayed {
        if Some(&material.0) != cache.checker.as_ref() {
            material.0 = cache.checker.clone().unwrap();
        }
    }
}
pub(super) fn seams(
    editor: Res<Editor>,
    editing: Res<State>,
    uv: Res<UvState>,
    mut gizmos: Gizmos<UvSeams>,
) {
    let Some((index, doc, object)) = editor.viewing_model.and_then(|i| {
        editing
            .documents
            .get(&i)
            .and_then(|d| d.active().map(|o| (i, d, o)))
    }) else {
        return;
    };
    if doc.mode != Mode::Uv || editor.pending.is_some() {
        return;
    }
    let geometry = uv.display_geometry(index, object);
    let world = |i| object.transform.transform_point(geometry.positions[i]);
    if uv.seams {
        for edge in &uv.atlas.seams {
            gizmos.line(world(edge.0), world(edge.1), Color::srgb(1., 0.24, 0.12));
        }
        for edge in &geometry.uv_seams {
            gizmos.line(world(edge.0), world(edge.1), Color::srgb(1., 0.62, 0.18));
        }
    }
    let vertices = geometry.positions.len();
    for edge in uv.edges.iter().filter(|e| e.0 < vertices && e.1 < vertices).take(20_000) {
        gizmos.line(world(edge.0), world(edge.1), EDGE_SELECTED);
    }
    if let Some(Hover::Edge(edge)) = uv.hover
        && edge.0 < vertices
        && edge.1 < vertices
    {
        gizmos.line(world(edge.0), world(edge.1), EDGE_HOVER);
    }
    if !uv.selected.is_empty() && uv.selected.len() < uv.atlas.count {
        let mut edges = BTreeSet::new();
        for (fi, face) in geometry.faces.iter().enumerate() {
            if uv
                .atlas
                .islands
                .get(fi)
                .is_some_and(|id| uv.selected.contains(id))
            {
                edges.extend(face.edges().map(|(a, b)| Edge::new(a, b)));
            }
        }
        for edge in edges.into_iter().take(12_000) {
            gizmos.line(world(edge.0), world(edge.1), Color::srgb(1., 0.8, 0.3));
        }
    }
}

struct Shades<'a> {
    mask: Option<&'a FaceMask>,
    proposal: Option<&'a FaceMask>,
}
impl<'a> Shades<'a> {
    fn new(index: usize, uv: &'a UvState, doc: &Document, object: &Object) -> Self {
        Self {
            mask: uv.masks.get(&(doc.source.path.clone(), object.id)),
            proposal: uv
                .proposal
                .as_ref()
                .filter(|p| {
                    p.index == index && p.object == object.id && p.original == object.geometry
                })
                .and_then(|p| match &p.result {
                    Proposed::Island(mask) => Some(mask),
                    _ => None,
                }),
        }
    }
    fn color(&self, uv: &UvState, fi: usize, ti: usize, vertices: [usize; 3]) -> Option<Color> {
        let key = face_key(vertices);
        if self.proposal.is_some_and(|m| m.contains(&key)) {
            return Some(Color::srgb(0.77, 0.4, 1.));
        }
        if self.mask.is_some_and(|m| m.contains(&key)) && (!uv.heatmap || uv.tool == Tool::Brush) {
            return Some(Color::srgb(0.22, 0.78, 0.95));
        }
        if !uv.heatmap {
            return None;
        }
        let ratio = *uv.atlas.distortion.get(fi)?.get(ti)?;
        if !ratio.is_finite() {
            return Some(Color::srgb(0.9, 0.08, 0.62));
        }
        let t = ((ratio - 1.) * 2.).clamp(0., 2.);
        let stops = [
            Vec3::new(0.16, 0.72, 0.66),
            Vec3::new(1., 0.76, 0.22),
            Vec3::new(0.94, 0.17, 0.15),
        ];
        let c = if t < 1. {
            stops[0].lerp(stops[1], t)
        } else {
            stops[1].lerp(stops[2], t - 1.)
        };
        Some(Color::srgb(c.x, c.y, c.z))
    }
}
pub(super) fn overlay(
    mut commands: Commands,
    editor: Res<Editor>,
    editing: Res<State>,
    uv: Res<UvState>,
    mut cache: ResMut<AssetsState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    let active = editor.viewing_model.and_then(|index| {
        let doc = editing.documents.get(&index)?;
        let object = doc.active()?;
        let entity = editing.render_objects.get(&object.id)?.entity;
        (doc.mode == Mode::Uv
            && !object.hidden
            && editor.pending.is_none()
            && editor.viewing_image.is_none())
        .then_some((index, doc, object, entity))
    });
    let key = active
        .map(|(idx, d, _, parent)| (parent, idx, d.revision, uv.comparing, uv.overlay_revision));
    if key == cache.overlay_key {
        return;
    }
    cache.overlay_key = key;
    if let Some(old) = cache.overlay.take() {
        commands.entity(old).try_despawn();
    }
    let Some((index, doc, object, parent)) = active else {
        return;
    };
    let shades = Shades::new(index, &uv, doc, object);
    if !uv.heatmap && shades.mask.is_none_or(|m| m.is_empty()) && shades.proposal.is_none() {
        return;
    }
    let geom = uv.display_geometry(index, object);
    let mut drawing = Drawing::default();
    let key_light = Vec3::new(-0.4, 0.8, 0.45).normalize();
    for (fi, face) in geom.faces.iter().enumerate() {
        let normal = geom.normal(face);
        for (ti, tri) in geom.triangles(face).into_iter().enumerate() {
            let vertices = tri.map(|i| face.corners[i].vertex);
            if let Some(shade) = shades.color(&uv, fi, ti, vertices) {
                drawing
                    .positions
                    .extend(vertices.map(|i| geom.positions[i].to_array()));
                let [r, g, b, a] = shade.to_linear().to_f32_array();
                drawing.colors.extend(tri.map(|c| {
                    let normal = face.corners[c].source_normal.unwrap_or(normal);
                    let light = 0.72 + 0.28 * normal.dot(key_light).clamp(-1., 1.);
                    [r * light, g * light, b * light, a]
                }));
            }
        }
    }
    if drawing.positions.is_empty() {
        return;
    }
    let material = cache
        .overlay_material
        .get_or_insert_with(|| {
            materials.add(StandardMaterial {
                unlit: true,
                cull_mode: None,
                double_sided: true,
                depth_bias: 8.,
                ..default()
            })
        })
        .clone();
    cache.overlay = Some(
        commands
            .spawn((
                Mesh3d(meshes.add(drawing.mesh())),
                MeshMaterial3d(material),
                RenderLayers::layer(LAYER),
                Transform::IDENTITY,
                ChildOf(parent),
            ))
            .id(),
    );
}
