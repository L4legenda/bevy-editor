//! Render-world half of the fog volumes: a reduced-resolution raymarch into an
//! offscreen buffer, then a depth-aware upsample over the HDR main texture
//! before tonemapping, modelled on Bevy's own volumetric fog pass.
//!
//! The raymarch costs far more than anything else in the effect, so it runs on
//! one pixel per `SCALE`×`SCALE` block. The low-resolution buffer also records
//! which scene depth each fog sample stopped at, so the upsample can prefer
//! samples from the same surface and keep silhouettes crisp.
use bevy::{
    asset::{embedded_asset, load_embedded_asset},
    camera::visibility::RenderLayers,
    core_pipeline::{
        FullscreenShader,
        core_3d::prepare_core_3d_depth_textures,
        schedule::{Core3d, Core3dSystems},
    },
    pbr::{
        MeshPipelineSystems, MeshPipelineViewLayoutKey, MeshPipelineViewLayouts, MeshViewBindGroup,
        ViewKeyCache,
    },
    prelude::*,
    render::{
        Render, RenderApp, RenderStartup, RenderSystems,
        extract_component::ExtractComponentPlugin,
        render_asset::RenderAssets,
        render_resource::{
            BindGroupEntries, BindGroupLayoutDescriptor, BindGroupLayoutEntries, BindingResource,
            BlendComponent, BlendFactor, BlendOperation, BlendState, CachedRenderPipelineId,
            ColorTargetState, ColorWrites, DynamicUniformBuffer, Extent3d, FragmentState, LoadOp,
            Operations, PipelineCache, RenderPassColorAttachment, RenderPassDescriptor,
            RenderPipelineDescriptor, SamplerBindingType, ShaderStages, SpecializedRenderPipeline,
            SpecializedRenderPipelines, StoreOp, TextureDescriptor, TextureDimension,
            TextureFormat, TextureSampleType, TextureUsages,
            binding_types::{
                sampler, texture_2d, texture_3d, texture_depth_2d, texture_depth_2d_multisampled,
                uniform_buffer,
            },
        },
        renderer::{RenderContext, RenderDevice, RenderQueue, ViewQuery},
        texture::{CachedTexture, GpuImage, TextureCache},
        view::{ExtractedView, Msaa, ViewDepthStencilTexture, ViewTarget},
    },
    shader::Shader,
};

use super::fog::{FogVolumeRender, FogVolumeUniform};

/// Linear downscale of the raymarch; keep in sync with `SCALE` in `fog.wesl`.
const SCALE: u32 = 2;
const FOG_COLOR_FORMAT: TextureFormat = TextureFormat::Rgba16Float;
const FOG_DEPTH_FORMAT: TextureFormat = TextureFormat::R32Float;

pub(super) fn build(app: &mut App) {
    embedded_asset!(app, "fog.wesl");
    embedded_asset!(app, "fog_composite.wesl");
    app.add_plugins(ExtractComponentPlugin::<FogVolumeRender>::default());
    let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
        return;
    };
    render_app
        .init_resource::<SpecializedRenderPipelines<FogPipeline>>()
        .init_resource::<FogUniforms>()
        .add_systems(RenderStartup, init_pipeline.after(MeshPipelineSystems))
        .add_systems(
            Render,
            (
                readable_depth
                    .in_set(RenderSystems::Prepare)
                    .before(prepare_core_3d_depth_textures),
                prepare_uniforms.in_set(RenderSystems::PrepareResources),
                prepare_views
                    .in_set(RenderSystems::PrepareResources)
                    .after(prepare_uniforms),
            ),
        )
        .add_systems(
            Core3d,
            fog_pass
                .after(Core3dSystems::MainPass)
                .before(Core3dSystems::EarlyPostProcess),
        );
}

#[derive(Resource)]
struct FogPipeline {
    view_layouts: MeshPipelineViewLayouts,
    /// Raymarch inputs, indexed by `multisampled as usize`.
    march: [BindGroupLayoutDescriptor; 2],
    /// Upsample inputs, indexed by `multisampled as usize`.
    composite: [BindGroupLayoutDescriptor; 2],
    march_shader: Handle<Shader>,
    composite_shader: Handle<Shader>,
    fullscreen: FullscreenShader,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Pass {
    March,
    Composite,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FogPipelineKey {
    view: MeshPipelineViewLayoutKey,
    target_format: TextureFormat,
    pass: Pass,
}

fn depth_input(multisampled: bool) -> bevy::render::render_resource::BindGroupLayoutEntryBuilder {
    if multisampled {
        texture_depth_2d_multisampled()
    } else {
        texture_depth_2d()
    }
}

fn init_pipeline(
    mut commands: Commands,
    view_layouts: Res<MeshPipelineViewLayouts>,
    fullscreen: Res<FullscreenShader>,
    asset_server: Res<AssetServer>,
) {
    let filterable = TextureSampleType::Float { filterable: true };
    let march = [false, true].map(|multisampled| {
        BindGroupLayoutDescriptor::new(
            "fog volume raymarch",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    uniform_buffer::<FogVolumeUniform>(true),
                    depth_input(multisampled),
                    texture_2d(filterable),
                    sampler(SamplerBindingType::Filtering),
                    texture_3d(filterable),
                    sampler(SamplerBindingType::Filtering),
                ),
            ),
        )
    });
    let composite = [false, true].map(|multisampled| {
        BindGroupLayoutDescriptor::new(
            "fog volume upsample",
            &BindGroupLayoutEntries::sequential(
                ShaderStages::FRAGMENT,
                (
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    texture_2d(TextureSampleType::Float { filterable: false }),
                    depth_input(multisampled),
                ),
            ),
        )
    });
    commands.insert_resource(FogPipeline {
        view_layouts: view_layouts.clone(),
        march,
        composite,
        march_shader: load_embedded_asset!(asset_server.as_ref(), "fog.wesl"),
        composite_shader: load_embedded_asset!(asset_server.as_ref(), "fog_composite.wesl"),
        fullscreen: fullscreen.clone(),
    });
}

/// Premultiplied "over": the fog in front attenuates what lies behind it.
const OVER: BlendState = BlendState {
    color: BlendComponent {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
        operation: BlendOperation::Add,
    },
    alpha: BlendComponent {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::OneMinusSrcAlpha,
        operation: BlendOperation::Add,
    },
};

impl SpecializedRenderPipeline for FogPipeline {
    type Key = FogPipelineKey;

    fn specialize(&self, key: Self::Key) -> RenderPipelineDescriptor {
        let multisampled = key.view.contains(MeshPipelineViewLayoutKey::MULTISAMPLED);
        let mut shader_defs = vec!["SHADOW_FILTER_METHOD_HARDWARE_2X2".into()];
        if multisampled {
            shader_defs.push("MULTISAMPLED".into());
        }
        if key.view.contains(MeshPipelineViewLayoutKey::ATMOSPHERE) {
            shader_defs.push("ATMOSPHERE".into());
        }
        let view_layout = self.view_layouts.get_view_layout(key.view).main_layout;
        let (label, shader, inputs, targets) = match key.pass {
            Pass::March => (
                "fog volume raymarch",
                self.march_shader.clone(),
                self.march[multisampled as usize].clone(),
                vec![
                    Some(ColorTargetState {
                        format: FOG_COLOR_FORMAT,
                        blend: Some(OVER),
                        write_mask: ColorWrites::ALL,
                    }),
                    Some(ColorTargetState {
                        format: FOG_DEPTH_FORMAT,
                        blend: None,
                        write_mask: ColorWrites::ALL,
                    }),
                ],
            ),
            Pass::Composite => (
                "fog volume upsample",
                self.composite_shader.clone(),
                self.composite[multisampled as usize].clone(),
                vec![Some(ColorTargetState {
                    format: key.target_format,
                    blend: Some(BlendState {
                        alpha: BlendComponent {
                            src_factor: BlendFactor::Zero,
                            dst_factor: BlendFactor::One,
                            operation: BlendOperation::Add,
                        },
                        ..OVER
                    }),
                    write_mask: ColorWrites::ALL,
                })],
            ),
        };
        RenderPipelineDescriptor {
            label: Some(label.into()),
            layout: vec![view_layout, inputs],
            vertex: self.fullscreen.to_vertex_state(),
            fragment: Some(FragmentState {
                shader,
                shader_defs,
                targets,
                ..default()
            }),
            ..default()
        }
    }
}

/// One uniform per volume, shared by every view.
#[derive(Resource, Default)]
struct FogUniforms {
    buffer: DynamicUniformBuffer<FogVolumeUniform>,
    volumes: Vec<PreparedVolume>,
}

struct PreparedVolume {
    offset: u32,
    center: Vec3,
    map: AssetId<Image>,
    noise: AssetId<Image>,
    layers: RenderLayers,
}

#[derive(Component)]
struct FogViewResources {
    march: CachedRenderPipelineId,
    composite: CachedRenderPipelineId,
    color: CachedTexture,
    depth: CachedTexture,
}

/// The passes read scene depth, which Bevy only exposes when asked to.
fn readable_depth(mut cameras: Query<&mut Camera3d>, volumes: Query<(), With<FogVolumeRender>>) {
    if volumes.is_empty() {
        return;
    }
    for mut camera in &mut cameras {
        let usages = TextureUsages::from_bits_retain(camera.depth_texture_usages.0);
        if !usages.contains(TextureUsages::TEXTURE_BINDING) {
            camera.depth_texture_usages.0 |= TextureUsages::TEXTURE_BINDING.bits();
        }
    }
}

fn prepare_uniforms(
    volumes: Query<&FogVolumeRender>,
    mut uniforms: ResMut<FogUniforms>,
    device: Res<RenderDevice>,
    queue: Res<RenderQueue>,
) {
    let uniforms = &mut *uniforms;
    uniforms.volumes.clear();
    let Some(mut writer) = uniforms
        .buffer
        .get_writer(volumes.iter().len(), &device, &queue)
    else {
        return;
    };
    for volume in &volumes {
        uniforms.volumes.push(PreparedVolume {
            offset: writer.write(&volume.uniform),
            center: volume.center,
            map: volume.map,
            noise: volume.noise,
            layers: volume.layers.clone(),
        });
    }
}

fn prepare_views(
    mut commands: Commands,
    views: Query<(Entity, &ExtractedView, Option<&RenderLayers>), With<Camera3d>>,
    uniforms: Res<FogUniforms>,
    view_keys: Res<ViewKeyCache>,
    pipeline: Res<FogPipeline>,
    pipeline_cache: Res<PipelineCache>,
    mut pipelines: ResMut<SpecializedRenderPipelines<FogPipeline>>,
    mut textures: ResMut<TextureCache>,
    device: Res<RenderDevice>,
) {
    if uniforms.volumes.is_empty() {
        return;
    }
    for (entity, view, layers) in &views {
        let layers = layers.cloned().unwrap_or_default();
        // Thumbnail and preview cameras on other layers never see the fog.
        if !uniforms
            .volumes
            .iter()
            .any(|v| v.layers.intersects(&layers))
        {
            commands.entity(entity).remove::<FogViewResources>();
            continue;
        }
        let Some(mesh_key) = view_keys.get(&view.retained_view_entity) else {
            continue;
        };
        let key = |pass| FogPipelineKey {
            view: (*mesh_key).into(),
            target_format: view.target_format,
            pass,
        };
        let size = Extent3d {
            width: view.viewport.z.div_ceil(SCALE).max(1),
            height: view.viewport.w.div_ceil(SCALE).max(1),
            depth_or_array_layers: 1,
        };
        let target = |label, format| TextureDescriptor {
            label: Some(label),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        };
        commands.entity(entity).insert(FogViewResources {
            march: pipelines.specialize(&pipeline_cache, &pipeline, key(Pass::March)),
            composite: pipelines.specialize(&pipeline_cache, &pipeline, key(Pass::Composite)),
            color: textures.get(&device, target("fog volume color", FOG_COLOR_FORMAT)),
            depth: textures.get(&device, target("fog volume depth", FOG_DEPTH_FORMAT)),
        });
    }
}

fn fog_pass(
    view: ViewQuery<(
        &ExtractedView,
        &ViewTarget,
        &ViewDepthStencilTexture,
        &MeshViewBindGroup,
        &FogViewResources,
        &Msaa,
        Option<&RenderLayers>,
    )>,
    uniforms: Res<FogUniforms>,
    pipeline: Res<FogPipeline>,
    pipeline_cache: Res<PipelineCache>,
    images: Res<RenderAssets<GpuImage>>,
    mut context: RenderContext,
) {
    let (extracted, target, depth, view_bind_group, resources, msaa, layers) = view.into_inner();
    let layers = layers.cloned().unwrap_or_default();
    if uniforms.volumes.is_empty() {
        return;
    }
    let (Some(march), Some(composite), Some(uniform), Some(depth_view)) = (
        pipeline_cache.get_render_pipeline(resources.march),
        pipeline_cache.get_render_pipeline(resources.composite),
        uniforms.buffer.binding(),
        depth.attachment.depth_stencil_views().depth_only_view(),
    ) else {
        return;
    };
    let multisampled = !matches!(msaa, Msaa::Off);
    let device = context.render_device().clone();

    // Far volumes first, so nearer fog composites over them.
    let camera = extracted.world_from_view.translation();
    let mut order: Vec<_> = uniforms
        .volumes
        .iter()
        .filter(|v| v.layers.intersects(&layers))
        .collect();
    order.sort_by(|a, b| {
        b.center
            .distance_squared(camera)
            .total_cmp(&a.center.distance_squared(camera))
    });
    let march_layout = pipeline_cache.get_bind_group_layout(&pipeline.march[multisampled as usize]);
    let groups: Vec<_> = order
        .iter()
        .filter_map(|volume| {
            let map = images.get(volume.map)?;
            let noise = images.get(volume.noise)?;
            let group = device.create_bind_group(
                "fog volume raymarch",
                &march_layout,
                &BindGroupEntries::sequential((
                    uniform.clone(),
                    BindingResource::TextureView(depth_view),
                    &map.texture_view,
                    &map.sampler,
                    &noise.texture_view,
                    &noise.sampler,
                )),
            );
            Some((group, volume.offset))
        })
        .collect();
    if groups.is_empty() {
        return;
    }

    let encoder = context.command_encoder();
    encoder.push_debug_group("fog volumes");
    {
        let clear = |view| {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(default()),
                    store: StoreOp::Store,
                },
            })
        };
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("fog volume raymarch"),
            color_attachments: &[
                clear(&resources.color.default_view),
                clear(&resources.depth.default_view),
            ],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(march);
        pass.set_bind_group(0, &view_bind_group.main, &view_bind_group.main_offsets);
        for (group, offset) in &groups {
            pass.set_bind_group(1, group, &[*offset]);
            pass.draw(0..3, 0..1);
        }
    }

    let composite_group = device.create_bind_group(
        "fog volume upsample",
        &pipeline_cache.get_bind_group_layout(&pipeline.composite[multisampled as usize]),
        &BindGroupEntries::sequential((
            &resources.color.default_view,
            &resources.depth.default_view,
            BindingResource::TextureView(depth_view),
        )),
    );
    {
        let mut pass = encoder.begin_render_pass(&RenderPassDescriptor {
            label: Some("fog volume upsample"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: target.main_texture_view(),
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(composite);
        pass.set_bind_group(0, &view_bind_group.main, &view_bind_group.main_offsets);
        pass.set_bind_group(1, &composite_group, &[]);
        pass.draw(0..3, 0..1);
    }
    encoder.pop_debug_group();
}
