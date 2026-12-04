//! Bake the visible model into a self-contained octahedral impostor GLB.
use super::*;
use crate::editor::{
    browser_files,
    model_document::{Mode, glb as model_glb},
};
use crate::runtime::impostor::{GRID, MARKER, TILE};
use bevy::{
    asset::RenderAssetUsages,
    camera::{Exposure, Hdr, ScalingMode},
    core_pipeline::{Core3d, Core3dSystems},
    mesh::{PrimitiveTopology, skinning::SkinnedMesh},
    render::{
        RenderApp,
        extract_component::{ExtractComponent, ExtractComponentPlugin},
        gpu_readback::{ReadbackComplete, ReadbackOnce},
        render_asset::RenderAssets,
        render_resource::{
            DownlevelFlags, Extent3d, TexelCopyBufferInfo, TexelCopyBufferLayout, TextureAspect,
            TextureUsages,
        },
        renderer::{RenderAdapter, RenderContext, ViewQuery},
        storage::{GpuShaderBuffer, ShaderBuffer},
        view::{DebandDither, Tonemapping, ViewDepthStencilTexture},
    },
    tasks::{IoTaskPool, Task, block_on, poll_once},
    window::RequestRedraw,
};
use image::{ImageEncoder, RgbaImage, codecs::png::PngEncoder};
use serde_json::json;
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

const LAYER: usize = 38;
const TIMEOUT: Duration = Duration::from_secs(90);

#[derive(Component, Clone, ExtractComponent)]
#[extract_app(RenderApp)]
struct CaptureDepth(Handle<ShaderBuffer>);

pub(super) fn register(app: &mut App) {
    app.add_plugins(ExtractComponentPlugin::<CaptureDepth>::default());
    if let Some(render) = app.get_sub_app_mut(RenderApp) {
        render.add_systems(Core3d, copy_depth.in_set(Core3dSystems::EarlyPostProcess));
    }
}

fn copy_depth(
    view: ViewQuery<(&ViewDepthStencilTexture, &CaptureDepth)>,
    buffers: Res<RenderAssets<GpuShaderBuffer>>,
    mut render: RenderContext,
) {
    let (depth, target) = view.into_inner();
    let Some(target) = buffers.get(&target.0) else {
        return;
    };
    let mut source = depth.texture().as_image_copy();
    source.aspect = TextureAspect::DepthOnly;
    render.command_encoder().copy_texture_to_buffer(
        source,
        TexelCopyBufferInfo {
            buffer: &target.buffer,
            layout: TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(TILE * 4),
                rows_per_image: None,
            },
        },
        Extent3d {
            width: TILE,
            height: TILE,
            depth_or_array_layers: 1,
        },
    );
}

struct Readbacks {
    color: Entity,
    depth: Option<Entity>,
    color_data: Option<Vec<u8>>,
    depth_data: Option<Vec<u8>>,
}

type Surface<'a> = (
    &'a Mesh3d,
    &'a MeshMaterial3d<StandardMaterial>,
    Option<&'a editing::xray::SourceMaterial>,
    &'a Aabb,
    &'a GlobalTransform,
    &'a InheritedVisibility,
    Has<SkinnedMesh>,
);

#[derive(Resource, Default)]
pub(super) struct Bake {
    capture: Option<Capture>,
    save: Option<(usize, bool, Task<Result<PathBuf, String>>)>,
}

struct Capture {
    stage: Entity,
    camera: Entity,
    target: Handle<Image>,
    readback: Option<Readbacks>,
    depth_target: Option<Handle<ShaderBuffer>>,
    depth_atlas: Option<RgbaImage>,
    start: Instant,
    warmup: u8,
    frame: u32,
    probe: Option<u32>,
    model: usize,
    project: PathBuf,
    asset: String,
    radius: f32,
    atlas: RgbaImage,
}

impl Capture {
    fn setup(
        commands: &mut Commands,
        images: &mut Assets<Image>,
        depth_target: Option<Handle<ShaderBuffer>>,
        surfaces: Vec<(Handle<Mesh>, Handle<StandardMaterial>, Transform)>,
        center: Vec3,
        radius: f32,
        model: usize,
        project: PathBuf,
        asset: String,
    ) -> Self {
        let layer = RenderLayers::layer(LAYER);
        let stage = commands
            .spawn((Transform::IDENTITY, Visibility::Inherited))
            .id();
        for (mesh, material, mut transform) in surfaces {
            transform.translation -= center;
            commands.spawn((
                Mesh3d(mesh),
                MeshMaterial3d(material),
                transform,
                layer.clone(),
                ChildOf(stage),
            ));
        }
        let mut image = Image::new_target_texture(TILE, TILE, TextureFormat::Rgba8UnormSrgb, None);
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
        let target = images.add(image);
        let camera = commands
            .spawn((
                Camera3d {
                    depth_texture_usages: if depth_target.is_some() {
                        (TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC).into()
                    } else {
                        Camera3d::default().depth_texture_usages
                    },
                    ..default()
                },
                Camera {
                    order: -8,
                    clear_color: ClearColorConfig::Custom(Color::NONE),
                    ..default()
                },
                Hdr,
                Exposure::BLENDER,
                Tonemapping::None,
                DebandDither::Disabled,
                Msaa::Off,
                AmbientLight {
                    brightness: 550.0,
                    ..default()
                },
                Projection::Orthographic(OrthographicProjection {
                    near: 0.0,
                    far: radius * 5.0,
                    scaling_mode: ScalingMode::Fixed {
                        width: radius * 2.0,
                        height: radius * 2.0,
                    },
                    ..OrthographicProjection::default_3d()
                }),
                pose(front_frame(), radius * 3.0),
                RenderTarget::Image(target.clone().into()),
                layer.clone(),
                ChildOf(stage),
            ))
            .id();
        if let Some(depth) = &depth_target {
            commands.entity(camera).insert(CaptureDepth(depth.clone()));
        }
        commands.spawn((
            DirectionalLight {
                illuminance: 4500.0,
                ..default()
            },
            Transform::from_xyz(1.0, 2.0, 3.0).looking_at(Vec3::ZERO, Vec3::Y),
            layer,
            ChildOf(stage),
        ));
        Self {
            stage,
            camera,
            target,
            readback: None,
            depth_atlas: depth_target
                .as_ref()
                .map(|_| RgbaImage::new(GRID * TILE, GRID * TILE)),
            depth_target,
            start: Instant::now(),
            warmup: 3,
            frame: 0,
            probe: Some(front_frame()),
            model,
            project,
            asset,
            radius,
            atlas: RgbaImage::new(GRID * TILE, GRID * TILE),
        }
    }
}

pub(super) fn update(
    mut commands: Commands,
    mut actions: ParamSet<(MessageReader<Action>, MessageWriter<Action>)>,
    mut redraw: MessageWriter<RequestRedraw>,
    mut bake: ResMut<Bake>,
    viewer: Res<Viewer>,
    mut editing: ResMut<editing::State>,
    mut editor: ResMut<Editor>,
    mut browser: ResMut<Browser>,
    mut images: ResMut<Assets<Image>>,
    meshes: Res<Assets<Mesh>>,
    (adapter, mut buffers, materials): (
        Option<Res<RenderAdapter>>,
        ResMut<Assets<ShaderBuffer>>,
        Res<Assets<StandardMaterial>>,
    ),
    children: Query<&Children>,
    surfaces: Query<Surface>,
) {
    let requested = actions
        .p0()
        .read()
        .any(|action| matches!(action, Action::ModelView(ModelViewAction::BakeImpostor)));
    if let Some((model, has_depth, task)) = &mut bake.save {
        let (model, has_depth) = (*model, *has_depth);
        if let Some(result) = block_on(poll_once(task)) {
            bake.save = None;
            match result {
                Ok(path) => {
                    browser.refresh(&mut editor.project);
                    let path = path.to_string_lossy().replace('\\', "/");
                    let status = if has_depth {
                        format!("Сохранён импостор · {path}")
                    } else {
                        format!("Сохранён импостор · {path} · цветовой атлас без глубины")
                    };
                    editor.status.clone_from(&status);
                    if editor.viewing_model == Some(model) {
                        editing.status = status;
                        if let Some(index) = editor
                            .project
                            .catalog
                            .iter()
                            .position(|model| model.asset == path)
                        {
                            actions.p1().write(Action::ViewModel(index));
                        }
                    }
                }
                Err(error) => {
                    let status = format!("Не удалось сохранить импостор · {error}");
                    editor.status.clone_from(&status);
                    if editor.viewing_model == Some(model) {
                        editing.status = status;
                    }
                }
            }
        } else {
            redraw.write(RequestRedraw);
        }
        return;
    }
    if let Some(job) = &mut bake.capture {
        redraw.write(RequestRedraw);
        if job.start.elapsed() > TIMEOUT {
            commands.entity(job.stage).try_despawn();
            let status = "Не удалось запечь импостор · графический процессор не вернул кадр";
            if editor.viewing_model == Some(job.model) {
                editing.status = status.into();
            }
            editor.status = status.into();
            bake.capture = None;
        } else if job.readback.is_none() {
            if job.warmup > 0 {
                job.warmup -= 1;
            } else {
                let color = commands
                    .spawn((
                        ReadbackOnce::texture(job.target.clone()),
                        ChildOf(job.stage),
                    ))
                    .observe(captured)
                    .id();
                let depth = job
                    .depth_target
                    .as_ref()
                    .filter(|_| job.probe.is_none())
                    .map(|target| {
                        commands
                            .spawn((ReadbackOnce::buffer(target.clone()), ChildOf(job.stage)))
                            .observe(captured)
                            .id()
                    });
                job.readback = Some(Readbacks {
                    color,
                    depth,
                    color_data: None,
                    depth_data: None,
                });
            }
        }
        return;
    }
    if !requested
        || editor.pending.is_some()
        || editor.browser_popup
        || editor.hdri_library_open
        || editor.viewing_image.is_some()
        || editor.viewing_model != viewer.model
        || editing.mode(viewer.model) != Mode::Object
    {
        return;
    }
    let Some(model) = viewer.model else { return };
    let Some(asset) = editor
        .project
        .catalog
        .get(model)
        .map(|item| item.asset.clone())
    else {
        return;
    };
    let Some(root) = viewer.root.filter(|_| viewer.fitted && !viewer.uv_mode) else {
        editing.status = "Откройте модель в 3D-виде и дождитесь загрузки".into();
        return;
    };

    let mut min = Vec3::splat(f32::INFINITY);
    let mut max = Vec3::splat(f32::NEG_INFINITY);
    let mut parts = Vec::new();
    for entity in children.iter_descendants(root) {
        let Ok((mesh, material, source, bounds, transform, visible, skinned)) =
            surfaces.get(entity)
        else {
            continue;
        };
        if !visible.get()
            || meshes
                .get(&mesh.0)
                .is_none_or(|mesh| mesh.primitive_topology() != PrimitiveTopology::TriangleList)
        {
            continue;
        }
        if skinned {
            editing.status = "Запекание импостора доступно для статических моделей".into();
            return;
        }
        let world = transform.affine();
        let center = world.transform_point3(bounds.center.into());
        let half: Vec3 = (world.matrix3.abs() * bounds.half_extents).into();
        min = min.min(center - half);
        max = max.max(center + half);
        let material = source.map_or(&material.0, |source| &source.0);
        parts.push((
            mesh.0.clone(),
            material.clone(),
            transform.compute_transform(),
        ));
    }
    let radius = (max - min).length() * 0.55;
    if parts.is_empty() || !radius.is_finite() || radius <= 0.0 {
        editing.status = "Для запекания нужна видимая геометрия".into();
        return;
    }
    let depth_target = (adapter.is_some_and(|adapter| {
        adapter
            .get_downlevel_capabilities()
            .flags
            .contains(DownlevelFlags::DEPTH_TEXTURE_AND_BUFFER_COPIES)
    }) && parts.iter().all(|(_, material, _)| {
        materials.get(material).is_some_and(|material| {
            matches!(
                material.alpha_mode,
                AlphaMode::Opaque | AlphaMode::Mask(_) | AlphaMode::AlphaToCoverage
            ) && material.specular_transmission == 0.0
        })
    }))
    .then(|| {
        buffers.add(ShaderBuffer::with_size(
            u64::from(TILE * TILE * 4),
            RenderAssetUsages::default(),
        ))
    });
    bake.capture = Some(Capture::setup(
        &mut commands,
        &mut images,
        depth_target,
        parts,
        (min + max) * 0.5,
        radius,
        model,
        editor.root.clone(),
        asset,
    ));
    editing.status = format!("Запекание импостора · 0/{}", GRID * GRID);
    redraw.write(RequestRedraw);
}

fn captured(
    mut event: On<ReadbackComplete>,
    mut commands: Commands,
    mut bake: ResMut<Bake>,
    mut editor: ResMut<Editor>,
    mut editing: ResMut<editing::State>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let Some(job) = bake.capture.as_mut() else {
        return;
    };
    let Some(readback) = job.readback.as_mut() else {
        return;
    };
    let slot = if readback.color == event.entity {
        &mut readback.color_data
    } else if readback.depth == Some(event.entity) {
        &mut readback.depth_data
    } else {
        return;
    };
    commands.entity(event.entity).try_despawn();
    *slot = Some(std::mem::take(&mut event.event_mut().data));
    if readback.color_data.is_none() || (readback.depth.is_some() && readback.depth_data.is_none())
    {
        return;
    }
    let Some(readback) = job.readback.take() else {
        return;
    };
    let Some(bytes) = readback.color_data else {
        return;
    };
    let stride = (TILE * 4) as usize;
    if bytes.len() != stride * TILE as usize
        || readback
            .depth_data
            .as_ref()
            .is_some_and(|data| data.len() != bytes.len())
    {
        commands.entity(job.stage).try_despawn();
        let status = "Не удалось прочитать текстуру импостора";
        editor.status = status.into();
        if editor.viewing_model == Some(job.model) {
            editing.status = status.into();
        }
        bake.capture = None;
        return;
    }
    // Confirm the pipeline on a visible view before accepting transparent frames.
    if let Some(probe) = job.probe {
        let next = if bytes.chunks_exact(4).any(|pixel| pixel[3] != 0) {
            job.probe = None;
            0
        } else {
            let next = (probe + 1) % (GRID * GRID);
            job.probe = Some(next);
            next
        };
        commands
            .entity(job.camera)
            .try_insert(pose(next, job.radius * 3.0));
        job.warmup = 2;
        redraw.write(RequestRedraw);
        return;
    }
    let x = (job.frame % GRID * TILE * 4) as usize;
    let y = (job.frame / GRID * TILE) as usize;
    let atlas_stride = stride * GRID as usize;
    for (row, pixels) in bytes.chunks_exact(stride).enumerate() {
        let offset = (y + row) * atlas_stride + x;
        job.atlas.as_mut()[offset..offset + stride].copy_from_slice(pixels);
    }
    if let (Some(atlas), Some(depth)) = (&mut job.depth_atlas, readback.depth_data) {
        for (row, (color_row, depth_row)) in bytes
            .chunks_exact(stride)
            .zip(depth.chunks_exact(stride))
            .enumerate()
        {
            let offset = (y + row) * atlas_stride + x;
            let output = &mut atlas.as_mut()[offset..offset + stride];
            for ((output, color), depth) in output
                .chunks_exact_mut(4)
                .zip(color_row.chunks_exact(4))
                .zip(depth_row.chunks_exact(4))
            {
                let z = f32::from_le_bytes([depth[0], depth[1], depth[2], depth[3]]);
                if z > 0.0 && color[3] != 0 {
                    // Reverse-Z, camera at 3 radii, clip range [0, 5 radii].
                    let normalized = ((5.0 * z - 1.0) * 0.5).clamp(0.0, 1.0);
                    let [high, low] = ((normalized * 65535.0).round() as u16).to_be_bytes();
                    output.copy_from_slice(&[high, low, 0, 255]);
                }
            }
        }
    }
    job.frame += 1;
    if editor.viewing_model == Some(job.model) {
        editing.status = format!("Запекание импостора · {}/{}", job.frame, GRID * GRID);
    }
    if job.frame < GRID * GRID {
        commands
            .entity(job.camera)
            .try_insert(pose(job.frame, job.radius * 3.0));
        job.warmup = 1;
    } else if let Some(job) = bake.capture.take() {
        commands.entity(job.stage).try_despawn();
        bake.save = Some((
            job.model,
            job.depth_atlas.is_some(),
            IoTaskPool::get().spawn(async move {
                save_model(
                    &job.project,
                    &job.asset,
                    job.radius,
                    &job.atlas,
                    job.depth_atlas.as_ref(),
                )
            }),
        ));
    }
    redraw.write(RequestRedraw);
}

fn direction(frame: u32) -> Vec3 {
    let p = Vec2::new((frame % GRID) as f32, (frame / GRID) as f32) * (2.0 / (GRID - 1) as f32)
        - Vec2::ONE;
    let y = 1.0 - p.x.abs() - p.y.abs();
    let xz = if y < 0.0 {
        (Vec2::ONE - p.yx().abs())
            * Vec2::new(
                if p.x < 0.0 { -1.0 } else { 1.0 },
                if p.y < 0.0 { -1.0 } else { 1.0 },
            )
    } else {
        p
    };
    Vec3::new(xz.x, y, xz.y).normalize()
}

fn pose(frame: u32, distance: f32) -> Transform {
    let direction = direction(frame);
    let up = if direction.y.abs() > 0.999 {
        Vec3::Z
    } else {
        Vec3::Y
    };
    Transform::from_translation(direction * distance).looking_to(-direction, up)
}

fn save_model(
    root: &Path,
    asset: &str,
    radius: f32,
    atlas: &RgbaImage,
    depth: Option<&RgbaImage>,
) -> Result<PathBuf, String> {
    let asset = Path::new(asset);
    let source = asset
        .file_stem()
        .and_then(|name| name.to_str())
        .ok_or("Неверное имя модели")?;
    let parent = asset.parent().ok_or("Нет папки модели")?;
    let directory = browser_files::directory(root, parent).map_err(|error| error.to_string())?;
    let label = format!("{source} — импостор");
    browser_files::validate_name(&label).map_err(str::to_owned)?;
    let glb = encode_glb(radius, atlas, depth)?;
    let mut temp =
        tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    temp.write_all(&glb)
        .and_then(|_| temp.as_file().sync_all())
        .map_err(|error| error.to_string())?;
    for number in 1..10_000 {
        let name = if number == 1 {
            label.clone()
        } else {
            format!("{label} ({number})")
        };
        let filename = format!("{name}.glb");
        let path = directory.join(&filename);
        match temp.persist_noclobber(&path) {
            Ok(_) => return Ok(parent.join(filename)),
            Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
                temp = error.file
            }
            Err(error) => return Err(error.error.to_string()),
        }
    }
    Err("Не удалось подобрать свободное имя импостора".into())
}

fn front_frame() -> u32 {
    (0..GRID * GRID)
        .max_by(|&a, &b| direction(a).z.total_cmp(&direction(b).z))
        .unwrap_or(0)
}

fn extend_depth(atlas: &mut RgbaImage) {
    const PADDING: i32 = 14;
    let mut nearest = vec![u32::MAX; (TILE * TILE) as usize];
    let distance = |a: u32, b: u32| {
        let dx = (a % TILE) as i32 - (b % TILE) as i32;
        let dy = (a / TILE) as i32 - (b / TILE) as i32;
        dx * dx + dy * dy
    };
    for frame in 0..GRID * GRID {
        let ox = frame % GRID * TILE;
        let oy = frame / GRID * TILE;
        nearest.fill(u32::MAX);
        let mut visible = false;
        for index in 0..TILE * TILE {
            if atlas.get_pixel(ox + index % TILE, oy + index / TILE)[3] == 255 {
                nearest[index as usize] = index;
                visible = true;
            }
        }
        if !visible {
            continue;
        }
        // Propagate the nearest covered sample in two directional sweeps.
        for reverse in [false, true] {
            for step in 0..TILE * TILE {
                let index = if reverse {
                    TILE * TILE - 1 - step
                } else {
                    step
                };
                let x = (index % TILE) as i32;
                let y = (index / TILE) as i32;
                let mut best = nearest[index as usize];
                let mut best_distance = if best == u32::MAX {
                    PADDING * PADDING + 1
                } else {
                    distance(index, best)
                };
                let direction = if reverse { 1 } else { -1 };
                for (dx, dy) in [
                    (direction, 0),
                    (-1, direction),
                    (0, direction),
                    (1, direction),
                ] {
                    let (nx, ny) = (x + dx, y + dy);
                    if !(0..TILE as i32).contains(&nx) || !(0..TILE as i32).contains(&ny) {
                        continue;
                    }
                    let seed = nearest[(ny * TILE as i32 + nx) as usize];
                    if seed != u32::MAX {
                        let candidate = distance(index, seed);
                        if candidate < best_distance {
                            best_distance = candidate;
                            best = seed;
                        }
                    }
                }
                nearest[index as usize] = best;
            }
        }
        for (index, &seed) in nearest.iter().enumerate() {
            let index = index as u32;
            if seed != u32::MAX && seed != index {
                let pixel = *atlas.get_pixel(ox + seed % TILE, oy + seed / TILE);
                atlas.put_pixel(ox + index % TILE, oy + index / TILE, pixel);
            }
        }
    }
}

fn encode_png(atlas: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut png = Vec::new();
    PngEncoder::new(&mut png)
        .write_image(
            atlas.as_raw(),
            atlas.width(),
            atlas.height(),
            image::ExtendedColorType::Rgba8,
        )
        .map_err(|error| error.to_string())?;
    Ok(png)
}

fn encode_glb(
    radius: f32,
    atlas: &RgbaImage,
    depth: Option<&RgbaImage>,
) -> Result<Vec<u8>, String> {
    let png = encode_png(atlas)?;
    let front = front_frame();
    let base = Vec2::new((front % GRID) as f32, (front / GRID) as f32);
    let inset = 0.5 / TILE as f32;
    let mut bin = Vec::new();
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    for (x, y) in corners {
        for value in [x * radius, y * radius, 0.0] {
            bin.extend(value.to_le_bytes());
        }
    }
    for (x, y) in corners {
        let uv = (base + Vec2::new(x, -y) * (0.5 - inset) + Vec2::splat(0.5)) / GRID as f32;
        for value in uv.to_array() {
            bin.extend(value.to_le_bytes());
        }
    }
    for index in [0u16, 1, 2, 0, 2, 3] {
        bin.extend(index.to_le_bytes());
    }
    let png_start = bin.len();
    bin.extend(&png);
    let mut document = json!({
        "asset": {"version": "2.0", "generator": "Bevy Editor"},
        "extensionsUsed": ["KHR_materials_unlit"],
        "scene": 0, "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "Импостор", "mesh": 0}],
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0, "TEXCOORD_0": 1}, "indices": 2, "material": 0,
            "extras": {(MARKER): {"version": 1, "radius": radius}}
        }]}],
        "materials": [{
            "extensions": {"KHR_materials_unlit": {}}, "alphaMode": "MASK", "alphaCutoff": 0.45,
            "pbrMetallicRoughness": {"baseColorTexture": {"index": 0}}
        }],
        "textures": [{"source": 0, "sampler": 0}],
        "samplers": [{"magFilter": 9729, "minFilter": 9729, "wrapS": 33071, "wrapT": 33071}],
        "images": [{"bufferView": 3, "mimeType": "image/png"}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3", "min": [-radius, -radius, 0], "max": [radius, radius, 0]},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC2"},
            {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48, "target": 34962},
            {"buffer": 0, "byteOffset": 48, "byteLength": 32, "target": 34962},
            {"buffer": 0, "byteOffset": 80, "byteLength": 12, "target": 34963},
            {"buffer": 0, "byteOffset": png_start, "byteLength": png.len()}
        ],
        "buffers": [{"byteLength": bin.len()}]
    });
    if let Some(depth) = depth {
        let mut depth = depth.clone();
        extend_depth(&mut depth);
        let depth = encode_png(&depth)?;
        bin.resize(bin.len().next_multiple_of(4), 0);
        document["bufferViews"]
            .as_array_mut()
            .ok_or("Malformed GLB buffer views")?
            .push(json!({ "buffer": 0, "byteOffset": bin.len(), "byteLength": depth.len() }));
        bin.extend(depth);
        document["buffers"][0]["byteLength"] = json!(bin.len());
        document["images"]
            .as_array_mut()
            .ok_or("Malformed GLB images")?
            .push(json!({ "bufferView": 4, "mimeType": "image/png" }));
        document["textures"]
            .as_array_mut()
            .ok_or("Malformed GLB textures")?
            .push(json!({ "source": 1, "sampler": 0 }));
        // This glTF slot is linear and is ignored by the unlit fallback material.
        document["materials"][0]["pbrMetallicRoughness"]["metallicRoughnessTexture"] =
            json!({ "index": 1 });
        document["meshes"][0]["primitives"][0]["extras"][MARKER]["version"] = json!(2);
    }
    model_glb::serialize_glb(&document, bin, &[])
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::GenericImageView;

    #[test]
    fn impostor_glb_keeps_its_embedded_atlases_and_does_not_replace_previous_bakes() {
        let root = tempfile::tempdir().unwrap();
        std::fs::create_dir(root.path().join("models")).unwrap();
        let atlas = RgbaImage::new(GRID * TILE, GRID * TILE);
        let first = save_model(root.path(), "models/block.glb", 2.0, &atlas, None).unwrap();
        let mut depth = atlas.clone();
        let sample = image::Rgba([128, 17, 0, 255]);
        depth.put_pixel(TILE - 1, TILE / 2, sample);
        let second =
            save_model(root.path(), "models/block.glb", 3.0, &atlas, Some(&depth)).unwrap();
        assert_ne!(first, second);
        assert_eq!(
            std::fs::read_dir(root.path().join("models"))
                .unwrap()
                .count(),
            2
        );
        for (path, radius) in [(first, 2.0), (second, 3.0)] {
            assert_eq!(path.extension().unwrap(), "glb");
            let glb = bevy::gltf::gltf::Gltf::open(root.path().join(&path)).unwrap();
            let primitive = glb.meshes().next().unwrap().primitives().next().unwrap();
            assert_eq!(primitive.indices().unwrap().count(), 6);
            assert_eq!(primitive.bounding_box().max, [radius, radius, 0.0]);
            let version = if radius == 3.0 { 2 } else { 1 };
            let extras: serde_json::Value =
                serde_json::from_str(primitive.extras().as_ref().unwrap().get()).unwrap();
            assert_eq!(extras[MARKER]["version"], version);
            assert_eq!(glb.images().count(), version as usize);
            assert_eq!(
                primitive
                    .material()
                    .pbr_metallic_roughness()
                    .metallic_roughness_texture()
                    .is_some(),
                version == 2
            );
            let bevy::gltf::gltf::image::Source::View { view, .. } =
                glb.images().next().unwrap().source()
            else {
                panic!("Missing embedded atlas");
            };
            let png = &glb.blob.as_ref().unwrap()[view.offset()..view.offset() + view.length()];
            let image = image::load_from_memory(png).unwrap();
            assert_eq!((image.width(), image.height()), (GRID * TILE, GRID * TILE));
            if version == 2 {
                let bevy::gltf::gltf::image::Source::View { view, .. } =
                    glb.images().nth(1).unwrap().source()
                else {
                    panic!("Missing embedded depth atlas");
                };
                let depth = image::load_from_memory(
                    &glb.blob.as_ref().unwrap()[view.offset()..view.offset() + view.length()],
                )
                .unwrap()
                .into_rgba8();
                assert_eq!(*depth.get_pixel(TILE - 2, TILE / 2), sample);
                assert_eq!(depth.get_pixel(TILE, TILE / 2)[3], 0);
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    #[ignore = "requires GPU; clicks the model-viewer control and checks the standalone GLB and preview shader"]
    fn gpu_impostor_button_bakes_and_opens_a_rendered_model() {
        use crate::editor::{
            selection_outline::render_tests::{capture_when, frame},
            tests::lighting_ui_render::{fixture_project, mouse, move_pointer},
        };
        use bevy::input::ButtonState;

        let files = tempfile::tempdir().unwrap();
        let root = files.path().join("assets");
        std::fs::create_dir_all(root.join("models")).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/legacy/assets/models/blue_block.glb");
        std::fs::copy(source, root.join("models/block.glb")).unwrap();
        let original = std::fs::read(root.join("models/block.glb")).unwrap();
        let initial_scene =
            crate::editor::browser_scene::create(&root, Path::new(""), "test").unwrap();
        let manifest = files.path().join("project.json");
        std::fs::write(
            &manifest,
            json!({
                "title": "Impostor test",
                "asset_root": "assets",
                "scenes": [{"file": initial_scene}],
                "catalog": [{"asset": "models/block.glb", "label": "Block", "category": "Test"}]
            })
            .to_string(),
        )
        .unwrap();

        let (mut app, window, target) =
            fixture_project(crate::EditorProject::load(manifest).unwrap());
        app.world_mut().write_message(Action::ViewModel(0));
        for _ in 0..150 {
            frame(&mut app);
            if app.world().resource::<Viewer>().fitted {
                break;
            }
        }
        for _ in 0..10 {
            frame(&mut app);
        }
        let point = {
            let world = app.world_mut();
            let (_, node, pose) = world
                .query::<(&Control, &ComputedNode, &UiGlobalTransform)>()
                .iter(world)
                .find(|(control, ..)| {
                    matches!(
                        control.action,
                        Action::ModelView(ModelViewAction::BakeImpostor)
                    )
                })
                .unwrap();
            assert!(node.size().min_element() > 0.0);
            pose.affine().translation * node.inverse_scale_factor()
        };
        move_pointer(&mut app, window, point);
        mouse(&mut app, window, ButtonState::Pressed);
        mouse(&mut app, window, ButtonState::Released);
        for _ in 0..750 {
            frame(&mut app);
            let editor = app.world().resource::<Editor>();
            if editor
                .viewing_model
                .is_some_and(|index| editor.project.catalog[index].asset.contains("импостор"))
                && app.world().resource::<Viewer>().fitted
            {
                break;
            }
        }
        let editor = app.world().resource::<Editor>();
        let baked = editor
            .viewing_model
            .and_then(|index| editor.project.catalog.get(index))
            .filter(|model| model.asset.contains("импостор"))
            .unwrap_or_else(|| {
                panic!(
                    "{} / {}",
                    editor.status,
                    app.world().resource::<editing::State>().status
                )
            });
        let preview_root = app.world().resource::<Viewer>().root.unwrap();
        assert!(app.world().get::<PreviewImpostor>(preview_root).is_some());
        assert!(
            !app.world()
                .resource::<editing::State>()
                .documents
                .contains_key(&editor.viewing_model.unwrap())
        );
        assert_eq!(editor.project.scenes.len(), 1);
        assert_eq!(std::fs::read_dir(root.join("models")).unwrap().count(), 2);
        let baked = bevy::gltf::gltf::Gltf::open(root.join(&baked.asset)).unwrap();
        let bevy::gltf::gltf::image::Source::View { view, .. } =
            baked.images().next().unwrap().source()
        else {
            panic!("Missing embedded atlas");
        };
        let png = &baked.blob.as_ref().unwrap()[view.offset()..view.offset() + view.length()];
        let atlas = image::load_from_memory(png).unwrap().into_rgba8();
        let adapter = app.world().resource::<RenderAdapter>();
        if adapter
            .get_downlevel_capabilities()
            .flags
            .contains(DownlevelFlags::DEPTH_TEXTURE_AND_BUFFER_COPIES)
        {
            let bevy::gltf::gltf::image::Source::View { view, .. } = baked
                .images()
                .nth(1)
                .expect("Missing embedded depth atlas")
                .source()
            else {
                panic!("Missing embedded depth image");
            };
            let png = &baked.blob.as_ref().unwrap()[view.offset()..view.offset() + view.length()];
            let depth = image::load_from_memory(png).unwrap().into_rgba8();
            assert_eq!(depth.dimensions(), atlas.dimensions());
            for index in [0, front_frame(), GRID * GRID / 2] {
                let origin = UVec2::new(index % GRID, index / GRID) * TILE;
                let x = origin.x + TILE / 2;
                let y = origin.y + TILE / 2;
                assert_eq!(depth.get_pixel(x, y)[3], 255);
                assert_eq!(depth.get_pixel(origin.x, origin.y)[3], 0);
            }
        }
        for index in [0, front_frame(), GRID * GRID / 2] {
            let tile = image::imageops::crop_imm(
                &atlas,
                index % GRID * TILE,
                index / GRID * TILE,
                TILE,
                TILE,
            );
            assert!(
                tile.pixels().any(|(_, _, pixel)| pixel[3] > 240
                    && u16::from(pixel[2]) > u16::from(pixel[0]) + 20)
            );
        }
        assert_eq!(
            std::fs::read(root.join("models/block.glb")).unwrap(),
            original
        );
        let mut activated = false;
        for _ in 0..150 {
            frame(&mut app);
            let world = app.world_mut();
            activated = world
                .query_filtered::<&bevy::gltf::GltfExtras, (
                    With<Mesh3d>, Without<MeshMaterial3d<StandardMaterial>>,
                )>()
                .iter(world)
                .any(|extra| extra.value.contains(MARKER));
            if activated {
                break;
            }
        }
        assert!(
            activated,
            "The model preview is still using the fallback material"
        );
        capture_when(
            &mut app,
            &target,
            &files.path().join("impostor.png"),
            |image| {
                let (cx, cy) = (image.width() / 2, image.height() / 2);
                image
                    .enumerate_pixels()
                    .filter(|(x, y, pixel)| {
                        x.abs_diff(cx) < 100
                            && y.abs_diff(cy) < 100
                            && u16::from(pixel[2]) > u16::from(pixel[0]) + 40
                    })
                    .count()
                    > 150
            },
        );
    }
}
