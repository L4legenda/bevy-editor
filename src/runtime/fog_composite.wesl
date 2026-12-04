//! Upsamples the reduced-resolution fog over the HDR scene. Each pixel blends
//! its four nearest fog samples, trusting those whose march stopped at about
//! the same depth, so fog never bleeds across object silhouettes.
import bevy_core_pipeline::fullscreen_vertex_shader::FullscreenVertexOutput;
import bevy_pbr::render::mesh_view_bindings::view;
import bevy_pbr::render::view_transformations::depth_ndc_to_view_z;

@group(1) @binding(0) var fog_color: texture_2d<f32>;
@group(1) @binding(1) var fog_depth: texture_2d<f32>;
@if(MULTISAMPLED)
@group(1) @binding(2) var scene_depth: texture_depth_multisampled_2d;
@if(!MULTISAMPLED)
@group(1) @binding(2) var scene_depth: texture_depth_2d;

/// Full-resolution pixels per fog pixel along each axis; matches `SCALE` in Rust.
const SCALE: f32 = 2.0;

/// Distance along the view axis; the sky reads as very far away.
fn view_distance(depth: f32) -> f32 {
    return -depth_ndc_to_view_z(max(depth, 1e-7));
}

@fragment
fn fragment(input: FullscreenVertexOutput) -> @location(0) vec4<f32> {
    let pixel = input.position.xy - view.viewport.xy;
    if any(pixel < vec2<f32>(0.0)) || any(pixel >= view.viewport.zw) {
        discard;
    }
    let here = view_distance(textureLoad(scene_depth, vec2<i32>(input.position.xy), 0));
    let tolerance = here * 0.03 + 0.05;
    let limit = vec2<i32>(textureDimensions(fog_color)) - 1;
    // Fog texel (i, j) was traced through full-resolution pixel i * SCALE + 0.5.
    let position = (pixel - 0.5) / SCALE;
    let base = floor(position);
    let f = position - base;

    var sum = vec4<f32>(0.0);
    var weight = 0.0;
    var nearest = vec4<f32>(0.0);
    var nearest_gap = 1e30;
    for (var k = 0; k < 4; k += 1) {
        let offset = vec2<i32>(k & 1, k >> 1);
        let texel = clamp(vec2<i32>(base) + offset, vec2<i32>(0), limit);
        let color = textureLoad(fog_color, texel, 0);
        let gap = abs(view_distance(textureLoad(fog_depth, texel, 0).r) - here);
        let bilinear = select(1.0 - f.x, f.x, offset.x == 1) * select(1.0 - f.y, f.y, offset.y == 1);
        let w = bilinear * exp(-gap / tolerance) + 1e-6 * bilinear;
        sum += color * w;
        weight += w;
        if gap < nearest_gap {
            nearest_gap = gap;
            nearest = color;
        }
    }
    // When no neighbour shares this surface, the closest match is the best guess.
    let fog = select(nearest, sum / max(weight, 1e-8), weight > 1e-3);
    if fog.a < 0.001 {
        discard;
    }
    return fog;
}
