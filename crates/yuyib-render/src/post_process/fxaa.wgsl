struct FxaaParams {
    inv_resolution: vec2<f32>,
    quality: u32,
    view_count: u32,
    bounds: array<vec4<i32>, 4>,
};

@group(0) @binding(0) var<uniform> params: FxaaParams;
@group(0) @binding(1) var source_tex: texture_2d<f32>;
@group(0) @binding(2) var source_sampler: sampler;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vertex_main(@builtin(vertex_index) index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var output: VertexOutput;
    let pos = positions[index];
    output.position = vec4<f32>(pos, 0.0, 1.0);
    output.uv = pos * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5, 0.5);
    return output;
}

fn luma(rgb: vec3<f32>) -> f32 {
    return dot(rgb, vec3<f32>(0.299, 0.587, 0.114));
}

// With no registrations, keep the full-frame hardware sampler and its UVs.
// Scoped views use integer texels, including at the four diagonal offsets.
fn neighbour(pos: vec2f, delta: vec2f, bounds: vec4i) -> vec3f {
    if (params.view_count == 0u) {
        return textureSampleLevel(source_tex, source_sampler, pos + delta, 0.0).rgb;
    }
    let texel = clamp(vec2i(pos) + vec2i(delta), bounds.xy, bounds.zw);
    return textureLoad(source_tex, texel, 0).rgb;
}

fn sample_edge(pos: vec2f, delta: vec2f, bounds: vec4i) -> vec3f {
    if (params.view_count == 0u) {
        return textureSampleLevel(source_tex, source_sampler, pos + delta, 0.0).rgb;
    }
    // Clamp all four taps, not only the sample centre. Split the offset
    // before adding the origin so translation cannot change the weights.
    let base = vec2i(pos) + vec2i(floor(delta));
    let lo = clamp(base, bounds.xy, bounds.zw);
    let hi = clamp(base + 1, bounds.xy, bounds.zw);
    let weight = fract(delta);
    let a = textureLoad(source_tex, lo, 0).rgb;
    let b = textureLoad(source_tex, vec2i(hi.x, lo.y), 0).rgb;
    let c = textureLoad(source_tex, vec2i(lo.x, hi.y), 0).rgb;
    let d = textureLoad(source_tex, hi, 0).rgb;
    return mix(mix(a, b, weight.x), mix(c, d, weight.x), weight.y);
}

fn fxaa(pos: vec2f, texel: vec2f, center: vec4f, bounds: vec4i) -> vec4f {
    let rgb_m = center.rgb;
    let luma_m = luma(rgb_m);
    let luma_nw = luma(neighbour(pos, vec2<f32>(-texel.x, -texel.y), bounds));
    let luma_ne = luma(neighbour(pos, vec2<f32>( texel.x, -texel.y), bounds));
    let luma_sw = luma(neighbour(pos, vec2<f32>(-texel.x,  texel.y), bounds));
    let luma_se = luma(neighbour(pos, vec2<f32>( texel.x,  texel.y), bounds));

    let luma_min = min(luma_m, min(min(luma_nw, luma_ne), min(luma_sw, luma_se)));
    let luma_max = max(luma_m, max(max(luma_nw, luma_ne), max(luma_sw, luma_se)));
    let luma_range = luma_max - luma_min;

    var edge_threshold = 0.166;
    var edge_threshold_min = 0.0833;
    var subpix_trim = 0.25;
    if (params.quality == 0u) {
        edge_threshold = 0.333;
        edge_threshold_min = 0.125;
        subpix_trim = 0.5;
    } else if (params.quality == 2u) {
        edge_threshold = 0.125;
        edge_threshold_min = 0.0625;
        subpix_trim = 0.125;
    }

    if (luma_range < max(edge_threshold_min, luma_max * edge_threshold)) {
        return vec4<f32>(rgb_m, center.a);
    }

    let luma_l = (luma_nw + luma_ne + luma_sw + luma_se) * 0.25;
    let range_l = abs(luma_l - luma_m);
    let blend_l = max(0.0, (range_l / luma_range) - subpix_trim) * (1.0 / (1.0 - subpix_trim));
    let blend = min(1.0, blend_l * blend_l);

    let dir_x = -((luma_nw + luma_ne) - (luma_sw + luma_se));
    let dir_y =  ((luma_nw + luma_sw) - (luma_ne + luma_se));
    let dir_reduce = max((luma_nw + luma_ne + luma_sw + luma_se) * 0.03125, 0.0078125);
    let rcp_dir_min = 1.0 / (min(abs(dir_x), abs(dir_y)) + dir_reduce);
    var dir = clamp(vec2<f32>(dir_x, dir_y) * rcp_dir_min, vec2<f32>(-8.0), vec2<f32>(8.0)) * texel;

    let rgb_a = 0.5 * (
        sample_edge(pos, dir * (1.0 / 3.0 - 0.5), bounds) +
        sample_edge(pos, dir * (2.0 / 3.0 - 0.5), bounds)
    );
    let rgb_b = rgb_a * 0.5 + 0.25 * (
        sample_edge(pos, dir * -0.5, bounds) +
        sample_edge(pos, dir * 0.5, bounds)
    );
    let luma_b = luma(rgb_b);
    var rgb_out = rgb_b;
    if (luma_b < luma_min || luma_b > luma_max) {
        rgb_out = rgb_a;
    }
    rgb_out = mix(rgb_m, rgb_out, blend);
    return vec4<f32>(rgb_out, center.a);
}

@fragment
fn fragment_main(input: VertexOutput) -> @location(0) vec4f {
    if (params.view_count == 0u) {
        let center = textureSampleLevel(source_tex, source_sampler, input.uv, 0.0);
        return fxaa(input.uv, params.inv_resolution, center, vec4i(0));
    }
    let pixel = vec2i(input.position.xy);
    let center = textureLoad(source_tex, pixel, 0);
    for (var i = 0u; i < params.view_count; i++) {
        let bounds = params.bounds[i];
        if (all(pixel >= bounds.xy) && all(pixel <= bounds.zw)) {
            return fxaa(vec2f(pixel), vec2f(1.0), center, bounds);
        }
    }
    return center;
}
