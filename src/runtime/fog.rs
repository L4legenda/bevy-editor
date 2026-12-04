//! Interactive fog volumes: boxes of noise-shaped fog carved by a top-down air
//! simulation that moving objects stir.
//!
//! Add [`FogVolume`] to an entity whose `Transform` scale is the box size in
//! metres, and [`FogDisturber`] to anything that should part the fog. The fog
//! is raymarched at reduced resolution after the main pass and upsampled with
//! scene depth before tonemapping, see `fog_render`.
use bevy::{
    asset::RenderAssetUsages,
    camera::visibility::{RenderLayers, VisibilitySystems},
    image::{ImageAddressMode, ImageFilterMode, ImageSampler, ImageSamplerDescriptor},
    prelude::*,
    render::{
        RenderApp,
        extract_component::ExtractComponent,
        render_resource::{Extent3d, ShaderType, TextureDimension, TextureFormat},
        sync_world::SyncToRenderWorld,
    },
    transform::TransformSystems,
};

use crate::fog::{FogSimulation, FogVolumeSettings, Footprint};

const NOISE_SIZE: u32 = 64;

/// A box of interactive fog. The entity's scale is the box size in metres;
/// the fog layer rests on the box floor (local -Y).
#[derive(Component, Clone, Debug, Default)]
#[require(Transform, Visibility)]
pub struct FogVolume(pub FogVolumeSettings);

/// Parts fog layers it moves through, like a body wading through mist.
#[derive(Component, Clone, Copy, Debug)]
#[require(Transform)]
pub struct FogDisturber {
    /// Body radius in metres; the cleared area reaches a little beyond it.
    pub radius: f32,
    /// 0..1 scale of the clearing and the push.
    pub strength: f32,
}

impl Default for FogDisturber {
    fn default() -> Self {
        Self {
            radius: 0.5,
            strength: 1.0,
        }
    }
}

pub struct FogVolumePlugin;

impl Plugin for FogVolumePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PostUpdate,
            (
                forget_removed,
                prepare_volumes,
                simulate,
                remember_positions,
            )
                .chain()
                .after(TransformSystems::Propagate)
                .after(VisibilitySystems::VisibilityPropagate),
        );
        super::fog_render::build(app);
    }
}

/// Per-volume shader data, laid out for `fog.wesl`.
#[derive(Clone, Copy, Debug, Default, PartialEq, ShaderType)]
pub(crate) struct FogVolumeUniform {
    pub local_from_world: Mat4,
    /// rgb: linear scattering albedo, a: extinction per metre.
    pub color_density: Vec4,
    /// x: layer height (0..1 of the box), y: top softness, z: noise tile in metres, w: detail.
    pub shape: Vec4,
    /// xy: wind in m/s (local X/Z), z: swirl distortion, w: max steps.
    pub motion: Vec4,
    /// x: anisotropy, y: ambient multiplier.
    pub light: Vec4,
    /// xyz: box size in metres, w: unused.
    pub size: Vec4,
}

/// What the render world needs to draw one volume this frame.
#[derive(Component, Clone, Debug, ExtractComponent)]
#[extract_app(RenderApp)]
pub(crate) struct FogVolumeRender {
    pub uniform: FogVolumeUniform,
    pub center: Vec3,
    pub map: AssetId<Image>,
    pub noise: AssetId<Image>,
    /// Views whose layers share none of these skip the volume.
    pub layers: RenderLayers,
}

#[derive(Component)]
struct FogState {
    simulation: FogSimulation,
    map: Handle<Image>,
    texels: Vec<u8>,
    disturbed: bool,
}

#[derive(Component)]
struct PreviousPosition(Vec3);

#[derive(Resource)]
struct FogAssets {
    noise: Handle<Image>,
}

fn box_size(transform: &GlobalTransform) -> Vec3 {
    transform.scale().abs().max(Vec3::splat(1e-3))
}

fn map_image(simulation: &FogSimulation, texels: Vec<u8>) -> Image {
    let mut image = Image::new(
        Extent3d {
            width: simulation.nx as u32,
            height: simulation.nz as u32,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        texels,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..ImageSamplerDescriptor::default()
    });
    image
}

fn uniform(settings: &FogVolumeSettings, transform: &GlobalTransform) -> FogVolumeUniform {
    let color = Color::srgb(settings.color[0], settings.color[1], settings.color[2]).to_linear();
    FogVolumeUniform {
        local_from_world: Mat4::from(transform.affine().inverse()),
        color_density: Vec4::new(color.red, color.green, color.blue, settings.density),
        shape: Vec4::new(
            settings.height,
            settings.softness,
            settings.noise_scale,
            settings.detail,
        ),
        motion: Vec4::new(
            settings.wind[0],
            settings.wind[1],
            0.35,
            settings.steps as f32,
        ),
        light: Vec4::new(settings.anisotropy, settings.ambient, 0.0, 0.0),
        size: box_size(transform).extend(0.0),
    }
}

fn prepare_volumes(
    mut commands: Commands,
    volumes: Query<(Entity, &FogVolume, &GlobalTransform), Without<FogState>>,
    assets: Option<Res<FogAssets>>,
    mut images: ResMut<Assets<Image>>,
) {
    if volumes.is_empty() {
        return;
    }
    if assets.is_none() {
        commands.insert_resource(FogAssets {
            noise: images.add(noise_image()),
        });
    }
    for (entity, volume, transform) in &volumes {
        if let Err(error) = volume.0.validate() {
            warn!("Fog volume {entity}: {error}");
            continue;
        }
        let size = box_size(transform);
        let (nx, nz) = volume.0.grid(size.x, size.z);
        let simulation = FogSimulation::new(nx, nz, size.to_array());
        let mut texels = Vec::new();
        simulation.write_texels(&mut texels);
        let map = images.add(map_image(&simulation, texels.clone()));
        commands.entity(entity).insert((
            SyncToRenderWorld::default(),
            FogState {
                simulation,
                map,
                texels,
                disturbed: false,
            },
        ));
    }
}

fn simulate(
    mut commands: Commands,
    time: Res<Time>,
    assets: Option<Res<FogAssets>>,
    mut volumes: Query<(
        Entity,
        &FogVolume,
        &GlobalTransform,
        &InheritedVisibility,
        Option<&RenderLayers>,
        &mut FogState,
    )>,
    disturbers: Query<(&FogDisturber, &GlobalTransform, Option<&PreviousPosition>)>,
    mut images: ResMut<Assets<Image>>,
) {
    let dt = time.delta_secs();
    let Some(assets) = assets else {
        return;
    };
    let mut footprints = Vec::new();
    for (entity, volume, transform, visible, layers, mut state) in &mut volumes {
        let settings = &volume.0;
        let affine = transform.affine();
        if !visible.get()
            || settings.validate().is_err()
            || settings.density == 0.0
            || settings.height == 0.0
            || !affine.is_finite()
            || affine.matrix3.determinant() == 0.0
        {
            commands.entity(entity).remove::<FogVolumeRender>();
            continue;
        }
        let size = box_size(transform);
        let state = &mut *state;
        let (nx, nz) = settings.grid(size.x, size.z);
        let resized = (nx, nz) != (state.simulation.nx, state.simulation.nz);
        state.simulation.resize(nx, nz, size.to_array());
        if resized {
            state.disturbed = false;
        }
        footprints.clear();
        if dt > 0.0 {
            let local_from_world = affine.inverse();
            for (disturber, body, previous) in &disturbers {
                let position = body.translation();
                let local = local_from_world.transform_point3(position);
                let reach = disturber.radius * 2.5;
                let metres = local * size;
                let bottom = (local.y + 0.5) * size.y - disturber.radius;
                if !position.is_finite()
                    || !reach.is_finite()
                    || reach <= 0.0
                    || !disturber.strength.is_finite()
                    || disturber.strength <= 0.0
                    || bottom > settings.height * size.y
                    || bottom + 2.0 * disturber.radius <= 0.0
                    || metres.x.abs() > size.x * 0.5 + reach
                    || metres.z.abs() > size.z * 0.5 + reach
                {
                    continue;
                }
                let moved = previous.map_or(Vec3::ZERO, |previous| position - previous.0);
                let velocity = local_from_world.transform_vector3(moved) * size / dt;
                footprints.push(Footprint {
                    position: [metres.x, metres.z],
                    bottom,
                    radius: disturber.radius,
                    velocity: [velocity.x, velocity.z],
                    strength: disturber.strength,
                });
            }
        }

        // A pristine map is constant. The shader animates the wind even when
        // no body has entered the volume, so there is nothing to solve or upload.
        state.disturbed |= !footprints.is_empty();
        let stepped = dt > 0.0 && state.disturbed;
        if stepped {
            state.simulation.step(settings, &footprints, dt);
        }
        if resized || stepped {
            state.simulation.write_texels(&mut state.texels);
            if resized {
                state.map = images.add(map_image(&state.simulation, state.texels.clone()));
            } else if let Some(mut image) = images.get_mut(&state.map) {
                if let Some(data) = &mut image.data {
                    std::mem::swap(data, &mut state.texels);
                } else {
                    image.data = Some(state.texels.clone());
                }
            }
        }
        commands.entity(entity).insert(FogVolumeRender {
            uniform: uniform(settings, transform),
            center: transform.translation(),
            map: state.map.id(),
            noise: assets.noise.id(),
            layers: layers.cloned().unwrap_or_default(),
        });
    }
}

/// Stop drawing and simulating volumes whose `FogVolume` was removed.
fn forget_removed(mut commands: Commands, mut removed: RemovedComponents<FogVolume>) {
    for entity in removed.read() {
        if let Ok(mut entity) = commands.get_entity(entity) {
            entity.remove::<(FogState, FogVolumeRender)>();
        }
    }
}

fn remember_positions(
    mut commands: Commands,
    mut disturbers: Query<
        (Entity, &GlobalTransform, Option<&mut PreviousPosition>),
        With<FogDisturber>,
    >,
) {
    for (entity, transform, previous) in &mut disturbers {
        match previous {
            Some(mut previous) => previous.0 = transform.translation(),
            None => {
                commands
                    .entity(entity)
                    .insert(PreviousPosition(transform.translation()));
            }
        }
    }
}

/// Tileable RGBA8 noise: R billows, G/B domain warp, A layer height.
fn noise_image() -> Image {
    let size = NOISE_SIZE;
    let mut channels = [
        bake_fbm(size, &[(4, 1.0), (8, 0.5), (16, 0.25)], 11),
        bake_fbm(size, &[(3, 1.0), (6, 0.4)], 23),
        bake_fbm(size, &[(3, 1.0), (6, 0.4)], 37),
        bake_fbm(size, &[(4, 1.0), (8, 0.4)], 51),
    ];
    // Stretch each channel to the full range so thresholds behave predictably.
    for channel in &mut channels {
        let mut sorted = channel.clone();
        sorted.sort_by(f32::total_cmp);
        let low = sorted[sorted.len() / 100];
        let high = sorted[sorted.len() - 1 - sorted.len() / 100];
        for value in channel.iter_mut() {
            *value = ((*value - low) / (high - low).max(1e-6)).clamp(0.0, 1.0);
        }
    }
    let mut data = Vec::with_capacity((size * size * size * 4) as usize);
    for i in 0..(size * size * size) as usize {
        for channel in &channels {
            data.push((channel[i] * 255.0).round() as u8);
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: size,
        },
        TextureDimension::D3,
        data,
        TextureFormat::Rgba8Unorm,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        address_mode_w: ImageAddressMode::Repeat,
        mag_filter: ImageFilterMode::Linear,
        min_filter: ImageFilterMode::Linear,
        ..ImageSamplerDescriptor::default()
    });
    image
}

fn bake_fbm(size: u32, octaves: &[(u32, f32)], seed: u32) -> Vec<f32> {
    let mut out = vec![0.0; (size * size * size) as usize];
    let scale = 1.0 / size as f32;
    for z in 0..size {
        for y in 0..size {
            for x in 0..size {
                let p = Vec3::new(x as f32, y as f32, z as f32) * scale;
                out[((z * size + y) * size + x) as usize] = octaves
                    .iter()
                    .map(|&(period, weight)| weight * perlin(p * period as f32, period, seed))
                    .sum();
            }
        }
    }
    out
}

fn hash(x: u32, y: u32, z: u32, seed: u32) -> u32 {
    let mut h =
        x.wrapping_mul(0x8da6_b343) ^ y.wrapping_mul(0xd816_3841) ^ z.wrapping_mul(0xcb1a_b31f);
    h ^= seed.wrapping_mul(0x9e37_79b9);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297a_2d39);
    h ^ (h >> 15)
}

fn gradient(h: u32) -> Vec3 {
    const DIRECTIONS: [Vec3; 12] = [
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(-1.0, 1.0, 0.0),
        Vec3::new(1.0, -1.0, 0.0),
        Vec3::new(-1.0, -1.0, 0.0),
        Vec3::new(1.0, 0.0, 1.0),
        Vec3::new(-1.0, 0.0, 1.0),
        Vec3::new(1.0, 0.0, -1.0),
        Vec3::new(-1.0, 0.0, -1.0),
        Vec3::new(0.0, 1.0, 1.0),
        Vec3::new(0.0, -1.0, 1.0),
        Vec3::new(0.0, 1.0, -1.0),
        Vec3::new(0.0, -1.0, -1.0),
    ];
    DIRECTIONS[(h % 12) as usize]
}

/// Gradient noise that tiles every `period` lattice cells.
fn perlin(p: Vec3, period: u32, seed: u32) -> f32 {
    let cell = p.floor();
    let f = p - cell;
    let fade = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let wrap = |v: f32| (v as i64).rem_euclid(period as i64) as u32;
    let mut corners = [0.0; 8];
    for (i, corner) in corners.iter_mut().enumerate() {
        let offset = Vec3::new((i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32);
        let lattice = cell + offset;
        let g = gradient(hash(
            wrap(lattice.x),
            wrap(lattice.y),
            wrap(lattice.z),
            seed,
        ));
        *corner = g.dot(f - offset);
    }
    let x00 = corners[0] + (corners[1] - corners[0]) * fade.x;
    let x10 = corners[2] + (corners[3] - corners[2]) * fade.x;
    let x01 = corners[4] + (corners[5] - corners[4]) * fade.x;
    let x11 = corners[6] + (corners[7] - corners[6]) * fade.x;
    let y0 = x00 + (x10 - x00) * fade.y;
    let y1 = x01 + (x11 - x01) * fade.y;
    y0 + (y1 - y0) * fade.z
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_tiles_seamlessly() {
        for &(x, y, z) in &[(0.13, 0.7, 0.42), (0.9, 0.05, 0.5)] {
            let p = Vec3::new(x, y, z) * 8.0;
            let a = perlin(p, 8, 3);
            for offset in [Vec3::X, Vec3::Y, Vec3::Z] {
                assert!((a - perlin(p + offset * 8.0, 8, 3)).abs() < 1e-5);
            }
        }
    }
}
