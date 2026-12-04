import bevy_pbr::render::forward_io::{Vertex, decompress_vertex};
import bevy_pbr::render::mesh_functions::{get_local_from_world, get_world_from_local, mesh_position_local_to_clip};
import bevy_pbr::render::mesh_view_bindings::view;

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var atlas_sampler: sampler;
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var depth_atlas: texture_2d<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<uniform> parallax: u32;

struct FragmentInput {
    @builtin(position) position: vec4<f32>,
    @location(0) surface_offset: vec3<f32>,
    @location(1) @interpolate(flat) direction: vec3<f32>,
    @location(2) camera_ray: vec3<f32>,
};

fn sign_nonzero(v: vec2<f32>) -> vec2<f32> {
    return select(vec2<f32>(-1.0), vec2<f32>(1.0), v >= vec2<f32>(0.0));
}

fn encode_direction(direction: vec3<f32>) -> vec2<f32> {
    let p = direction.xz / dot(abs(direction), vec3<f32>(1.0));
    let folded = (1.0 - abs(p.yx)) * sign_nonzero(p);
    return select(folded, p, direction.y >= 0.0) * 0.5 + 0.5;
}

fn decode_direction(uv: vec2<f32>) -> vec3<f32> {
    let p = uv * 2.0 - 1.0;
    let y = 1.0 - abs(p.x) - abs(p.y);
    let xz = select((1.0 - abs(p.yx)) * sign_nonzero(p), p, y >= 0.0);
    return normalize(vec3<f32>(xz.x, y, xz.y));
}

fn capture_right(direction: vec3<f32>) -> vec3<f32> {
    let reference = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(0.0, 0.0, 1.0), abs(direction.y) > 0.999);
    return normalize(cross(reference, direction));
}

@vertex
fn vertex(input: Vertex) -> FragmentInput {
    let model = get_world_from_local(input.instance_index);
    let inverse_model = get_local_from_world(input.instance_index);
    let vertex = decompress_vertex(input, input.instance_index);
    let toward_camera = view.world_position - model[3].xyz;
    let parallel = view.clip_from_view[3].w > 0.5 || dot(toward_camera, toward_camera) < 0.00000001;
    let to_eye = (inverse_model * vec4<f32>(
        select(toward_camera, view.world_from_view[2].xyz, parallel), 0.0
    )).xyz;
    let direction = normalize(to_eye);
    // Use the live camera's right axis to keep the card stable near the poles.
    // Atlas views retain their original capture basis.
    let camera_right = normalize((inverse_model * vec4<f32>(view.world_from_view[0].xyz, 0.0)).xyz);
    let projected_right = camera_right - direction * dot(camera_right, direction);
    var right = capture_right(direction);
    if dot(projected_right, projected_right) > 0.00000001 {
        right = normalize(projected_right);
    }
    let up = cross(direction, right);
    let local = right * vertex.position.x + up * vertex.position.y;

    // The standard GLB fallback samples one tile, whose span encodes the size.
    let corner = fract(vertex.uv * 8.0);
    let offset = (corner - 0.5) * (256.0 / 255.0);
    return FragmentInput(
        mesh_position_local_to_clip(model, vec4<f32>(local, 1.0)),
        right * offset.x - up * offset.y,
        direction,
        select(local - to_eye, -direction, parallel),
    );
}

fn atlas_uv(cell: vec2<f32>, uv: vec2<f32>) -> vec2<f32> {
    let inset = 0.5 / 256.0;
    return (cell + clamp(uv, vec2<f32>(inset), vec2<f32>(1.0 - inset))) / 8.0;
}

fn depth_at(cell: vec2<f32>, uv: vec2<f32>) -> f32 {
    if any(uv < vec2<f32>(0.0)) || any(uv >= vec2<f32>(1.0)) {
        return -2.0;
    }
    let texel = textureLoad(depth_atlas, vec2<i32>((cell + uv) * 256.0), 0);
    if texel.a < 0.5 {
        return -2.0;
    }
    let bytes = round(texel.rg * 255.0);
    return (bytes.x * 256.0 + bytes.y) / 65535.0 - 0.5;
}

fn sample_view(cell: vec2<f32>, offset: vec3<f32>, ray: vec3<f32>) -> vec4<f32> {
    let direction = decode_direction(cell / 7.0);
    let right = capture_right(direction);
    let up = cross(direction, right);
    let facing = dot(ray, direction);
    var projected = offset;
    if abs(facing) > 0.0001 {
        projected -= ray * (dot(offset, direction) / facing);
    }
    let plane_uv = vec2<f32>(dot(projected, right), -dot(projected, up)) + 0.5;
    if parallax == 0u || facing > -0.125 {
        return textureSampleLevel(atlas, atlas_sampler, atlas_uv(cell, plane_uv), 0.0);
    }

    let shift = vec2<f32>(dot(ray, right), -dot(ray, up)) / facing;
    let initial_depth = depth_at(cell, plane_uv);
    if initial_depth < -0.5 {
        return textureSampleLevel(atlas, atlas_sampler, atlas_uv(cell, plane_uv), 0.0);
    }
    // The baked depth extends a little beyond the color silhouette. This
    // keeps the UV shift continuous when the unshifted ray straddles an edge.
    let corrected_depth = depth_at(cell, plane_uv + shift * initial_depth);
    let surface = select(initial_depth, corrected_depth, corrected_depth >= -0.5);
    return textureSampleLevel(atlas, atlas_sampler, atlas_uv(cell, plane_uv + shift * surface), 0.0);
}

@fragment
fn fragment(input: FragmentInput) -> @location(0) vec4<f32> {
    let grid = encode_direction(input.direction) * 7.0;
    let cell = min(floor(grid), vec2<f32>(6.0));
    let f = grid - cell;
    let upper = f.x + f.y > 1.0;
    let third = select(cell, cell + vec2<f32>(1.0), upper);
    let first_weight = select(f.x, 1.0 - f.y, upper);
    let second_weight = select(f.y, 1.0 - f.x, upper);
    let third_weight = 1.0 - first_weight - second_weight;
    let ray = normalize(input.camera_ray);
    let color = sample_view(cell + vec2<f32>(1.0, 0.0), input.surface_offset, ray) * first_weight
        + sample_view(cell + vec2<f32>(0.0, 1.0), input.surface_offset, ray) * second_weight
        + sample_view(third, input.surface_offset, ray) * third_weight;
    if color.a < 0.45 {
        discard;
    }
    return vec4<f32>(color.rgb / color.a, 1.0);
}
