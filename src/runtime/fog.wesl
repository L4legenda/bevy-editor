//! Raymarches one fog volume into the reduced-resolution fog buffer.
//! Output 0 holds premultiplied in-scattered light and opacity; output 1 the
//! scene depth the march stopped at, which guides the upsample.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view, lights, globals, clustered_lights};
import bevy_pbr::render::mesh_view_types::DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT;
import bevy_pbr::render::view_transformations::{uv_to_ndc, position_ndc_to_world, position_world_to_view};
import bevy_pbr::render::shadows::{get_cascade_index, world_to_directional_light_local};
import bevy_pbr::render::shadow_sampling::sample_shadow_map_hardware;
import bevy_pbr::render::clustered_forward as clustering;
import bevy_pbr::render::pbr_lighting::getRangeFalloff;

struct FogParams {
    local_from_world: mat4x4<f32>,
    color_density: vec4<f32>,
    shape: vec4<f32>,
    motion: vec4<f32>,
    light: vec4<f32>,
    size: vec4<f32>,
};

@group(1) @binding(0) var<uniform> params: FogParams;
@if(MULTISAMPLED)
@group(1) @binding(1) var scene_depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED)
@group(1) @binding(1) var scene_depth: texture_depth_2d;
@group(1) @binding(2) var fog_map: texture_2d<f32>;
@group(1) @binding(3) var fog_map_sampler: sampler;
@group(1) @binding(4) var noise: texture_3d<f32>;
@group(1) @binding(5) var noise_sampler: sampler;

const PI: f32 = 3.14159265;
/// Full-resolution pixels per fog pixel along each axis; matches `SCALE` in Rust.
const SCALE: f32 = 2.0;

struct FogOutput {
    @location(0) color: vec4<f32>,
    @location(1) depth: f32,
};

/// Fog density (0..1) at a point in the unit box's local space.
fn density(local: vec3<f32>) -> f32 {
    if any(abs(local) > vec3<f32>(0.5)) {
        return 0.0;
    }
    let uv = local.xz + 0.5;
    let map = textureSampleLevel(fog_map, fog_map_sampler, uv, 0.0);
    let height = local.y + 0.5;
    let amount = min(map.b, 1.6);
    if amount <= 0.0 {
        return 0.0;
    }

    let edge = min(min(uv.x, 1.0 - uv.x), min(uv.y, 1.0 - uv.y));
    let fade = smoothstep(0.0, 0.06, edge);
    let metres = local * params.size.xyz;
    let wind = params.motion.xy;
    let scale = params.shape.z;
    let air = metres.xz - wind * globals.time - map.rg * params.motion.z;
    let broad = textureSampleLevel(noise, noise_sampler,
        vec3<f32>(air.x * 0.7 / scale, globals.time * 0.004, air.y * 0.7 / scale), 0.0);
    let axis = select(vec2<f32>(1.0, 0.0), wind / max(length(wind), 1e-4), length(wind) > 1e-4);
    let stream = vec2<f32>(dot(air, axis) * 0.6, dot(air, vec2<f32>(-axis.y, axis.x)));
    let bend = (broad.gb - 0.5) * 0.65;
    let q = vec3<f32>(stream.x / scale + bend.x,
        metres.y * 1.3 / scale - globals.time * 0.03, stream.y / scale + bend.y);
    let base = textureSampleLevel(noise, noise_sampler, q, 0.0).r;
    let fine = textureSampleLevel(noise, noise_sampler,
        q * 3.1 + vec3<f32>(0.37, globals.time * 0.012, 0.73), 0.0).r;
    let variation = params.shape.x * (broad.a - 0.5) * 0.65;
    let top = amount * (params.shape.x + variation);
    let softness = max(params.shape.y * params.shape.x, 0.001);
    let shape = clamp((top - height) / softness, 0.0, 1.0);
    let billows = smoothstep(0.16, 0.78, mix(base, fine, params.shape.w * 0.45));
    return shape * billows * clamp(amount * 3.0, 0.0, 1.0) * fade;
}

fn phase(cos_theta: f32, g: f32) -> f32 {
    let g2 = g * g;
    let hg = (1.0 - g2) / (4.0 * PI * pow(max(1.0 + g2 - 2.0 * g * cos_theta, 1e-4), 1.5));
    return mix(1.0 / (4.0 * PI), hg, 0.5);
}

fn interleaved_gradient_noise(pixel: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(pixel, vec2<f32>(0.06711056, 0.00583715))));
}

fn point_scattering(pixel: vec2<f32>, world: vec3<f32>, direction: vec3<f32>) -> vec3<f32> {
    let orthographic = view.clip_from_view[3].w == 1.0;
    let cluster = clustering::view_fragment_cluster_index(pixel, position_world_to_view(world).z, orthographic);
    let ranges = clustering::unpack_clusterable_object_index_ranges(cluster);
    var scattering = vec3<f32>(0.0);
    for (var i = ranges.first_point_light_index_offset; i < ranges.first_spot_light_index_offset; i += 1u) {
        let light = &clustered_lights.data[clustering::get_clusterable_object_id(i)];
        let offset = (*light).position_radius.xyz - world;
        let distance_squared = dot(offset, offset);
        let falloff = getRangeFalloff(distance_squared, (*light).color_inverse_square_range.w);
        let to_light = offset * inverseSqrt(max(distance_squared, 1e-6));
        let attenuation = falloff / (distance_squared + max(pow((*light).position_radius.w, 2.0), 0.04));
        scattering += (*light).color_inverse_square_range.rgb * attenuation * phase(dot(to_light, direction), params.light.x);
    }
    return scattering;
}

/// One hardware-filtered shadow tap; the jittered march averages the rest.
fn sun_visibility(world: vec3<f32>) -> f32 {
    let light = &lights.directional_lights[0];
    let cascade = get_cascade_index(0u, position_world_to_view(world).z);
    if cascade >= (*light).num_cascades {
        return 1.0;
    }
    let offset = world + (*light).shadow_depth_bias * (*light).direction_to_light;
    let local = world_to_directional_light_local(0u, cascade, vec4<f32>(offset, 1.0));
    if local.w == 0.0 {
        return 1.0;
    }
    return sample_shadow_map_hardware(local.xy, local.z, i32((*light).depth_texture_base_index + cascade));
}

@fragment
fn fragment(input: FullscreenVertexOutput) -> FogOutput {
    // March through the centre of the block's first full-resolution pixel,
    // so the recorded depth belongs to exactly the ray that was traced.
    let size = view.viewport.zw;
    let pixel = min(floor(input.position.xy) * SCALE, size - 1.0) + 0.5;
    let depth = textureLoad(scene_depth, vec2<i32>(pixel + view.viewport.xy), 0);
    var out: FogOutput;
    out.depth = depth;
    out.color = vec4<f32>(0.0);

    let ndc = uv_to_ndc(pixel / size);
    // Rays start on the near plane, which also covers orthographic views.
    let origin = position_ndc_to_world(vec3<f32>(ndc, 1.0));
    let direction = normalize(position_ndc_to_world(vec3<f32>(ndc, 0.001)) - origin);
    var scene = 1e30;
    if depth > 0.0 {
        scene = dot(position_ndc_to_world(vec3<f32>(ndc, depth)) - origin, direction);
    }

    let local_from_world = params.local_from_world;
    let local_origin = (local_from_world * vec4<f32>(origin, 1.0)).xyz;
    let local_direction = (local_from_world * vec4<f32>(direction, 0.0)).xyz;
    // Use a finite reciprocal for axis-parallel rays on a box face.
    let inverse = select(vec3<f32>(-1.0), vec3<f32>(1.0), local_direction >= vec3<f32>(0.0))
        / max(abs(local_direction), vec3<f32>(1e-20));
    let a = (vec3<f32>(-0.5) - local_origin) * inverse;
    // Nothing lives above the tallest possible layer, so skip that air.
    let ceiling = min(0.5, params.shape.x * (1.6 * 1.325) - 0.5);
    let b = (vec3<f32>(0.5, ceiling, 0.5) - local_origin) * inverse;
    let near = min(a, b);
    let far = max(a, b);
    let enter = max(max(max(near.x, near.y), near.z), 0.0);
    let exit = min(min(min(far.x, far.y), far.z), scene);
    if exit <= enter {
        return out;
    }

    // About one sample per 10 cm, capped by the configured quality.
    let steps = clamp(u32(ceil((exit - enter) / 0.1)), 4u, u32(params.motion.w));
    let step = (exit - enter) / f32(steps);
    let jitter = interleaved_gradient_noise(input.position.xy + f32(globals.frame_count % 64u) * 5.588238);
    let albedo = params.color_density.rgb;
    let sigma = params.color_density.a;
    let ambient = lights.ambient_color.rgb * params.light.y;
    let has_sun = lights.n_directional_lights > 0u;
    let sun = &lights.directional_lights[0];
    let to_sun = (*sun).direction_to_light;
    let local_to_sun = (local_from_world * vec4<f32>(to_sun, 0.0)).xyz;
    let sun_phase = phase(dot(to_sun, direction), params.light.x);
    let sun_shadows = ((*sun).flags & DIRECTIONAL_LIGHT_FLAGS_SHADOWS_ENABLED_BIT) != 0u;

    var transmittance = 1.0;
    var radiance = vec3<f32>(0.0);
    for (var i = 0u; i < steps; i += 1u) {
        let t = enter + (f32(i) + jitter) * step;
        let local = local_origin + local_direction * t;
        let d = density(local);
        if d > 0.002 {
            let extinction = d * sigma;
            let world = origin + direction * t;
            var light = ambient + point_scattering(pixel + view.viewport.xy, world, direction);
            if has_sun {
                var visible = 1.0;
                if sun_shadows {
                    visible = sun_visibility(world);
                }
                if visible > 0.0 {
                    var optical = 0.0;
                    var previous = 0.0;
                    for (var k = 0u; k < 2u; k += 1u) {
                        let along = 0.4 * f32((k + 1u) * (k + 1u));
                        optical += density(local + local_to_sun * along) * (along - previous);
                        previous = along;
                    }
                    visible *= exp(-optical * sigma);
                }
                light += (*sun).color.rgb * sun_phase * visible;
            }
            let absorbed = exp(-extinction * step);
            // Energy-conserving integration across the step (Hillaire 2015).
            radiance += transmittance * light * albedo * (1.0 - absorbed);
            transmittance *= absorbed;
            if transmittance < 0.01 {
                break;
            }
        }
    }
    out.color = vec4<f32>(radiance * view.exposure, 1.0 - transmittance);
    return out;
}
