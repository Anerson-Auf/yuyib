struct Params {
    inv_projection: mat4x4<f32>,
    radius: f32,
    bias: f32,
    intensity: f32,
    sample_count: u32,
    inv_ao_size: vec2<f32>,
    depth_delta: f32,
    _pad: u32,
    origin: vec2<u32>,
    draw_size: vec2<u32>,
};

@group(0) @binding(0) var<uniform> params: Params;
@group(1) @binding(0) var depth_tex: texture_depth_2d;
@group(1) @binding(1) var depth_sampler: sampler;
@group(2) @binding(0) var ao_tex: texture_2d<f32>;
@group(2) @binding(1) var ao_sampler: sampler;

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

fn view_position(uv: vec2<f32>, depth: f32) -> vec3<f32> {
    let ndc = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, depth, 1.0);
    var view = params.inv_projection * ndc;
    view = view / view.w;
    return view.xyz;
}

fn ign(uv: vec2<f32>) -> f32 {
    return fract(52.9829189 * fract(dot(uv, vec2<f32>(0.06711056, 0.00583715))));
}

// The nearest full pixel at a half-texel centre is 2*p for odd extents
// and 2*p+1 for even extents. Use the same integer mapping in all passes.
fn representative(p: vec2<u32>) -> vec2<u32> {
    return 2u * p + ((params.draw_size + 1u) & vec2<u32>(1u));
}

fn local_depth(local: vec2<u32>) -> f32 {
    return textureLoad(depth_tex, params.origin + local, 0);
}

@fragment
fn extract_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let guided = params.depth_delta > 0.0;
    let depth_size = vec2<f32>(params.draw_size);
    var uv = input.uv;
    var depth: f32;
    if (guided) {
        let local = representative(vec2<u32>(input.position.xy));
        uv = (vec2<f32>(local) + 0.5) / depth_size;
        depth = local_depth(local);
    } else {
        depth = textureSample(depth_tex, depth_sampler, uv);
    }
    let clear = select(0.999, 1.0, guided);
    if (depth >= clear) {
        return vec4<f32>(1.0);
    }
    let origin = view_position(uv, depth);
    let noise = ign(uv * depth_size);
    var occlusion = 0.0;
    let count = params.sample_count;
    for (var i = 0u; i < 32u; i = i + 1u) {
        if (i >= count) { break; }
        let fi = f32(i) + 1.0;
        let angle = fi * 2.399963 + noise * 6.283185;
        let radius_scale = (fi / f32(count)) * params.radius;
        let offset = vec3<f32>(
            cos(angle),
            sin(angle),
            0.35 + 0.65 * fract(noise + fi * 0.17),
        ) * radius_scale;
        let scale = 8.0 / max(-origin.z, 0.05);
        let sample_uv = clamp(
            uv + vec2<f32>(offset.x, -offset.y) * params.inv_ao_size * scale,
            vec2<f32>(0.0),
            vec2<f32>(1.0),
        );
        var sample_depth: f32;
        if (guided) {
            sample_depth = local_depth(min(vec2<u32>(sample_uv * depth_size), params.draw_size - 1u));
        } else {
            sample_depth = textureSample(depth_tex, depth_sampler, sample_uv);
        }
        if (sample_depth >= clear) { continue; }
        let sample_view = view_position(sample_uv, sample_depth);
        let dist = length(sample_view - origin);
        var range_check = smoothstep(0.0, 1.0, params.radius / max(dist, 0.0001));
        if (guided) {
            // A distant surface must not already carry the silhouette before blur.
            range_check = 1.0 - smoothstep(0.75, 1.0, dist / params.radius);
        }
        if (sample_view.z >= origin.z + params.bias) {
            occlusion = occlusion + range_check;
        }
    }
    let ao = clamp(1.0 - (occlusion / f32(count)), 0.0, 1.0);
    return vec4<f32>(ao);
}

// Positive view-space distance for the perspective projection. Raw depth
// differences would make the cutoff depend on the camera clip planes.
fn view_depth(depth: f32) -> f32 {
    return 1.0 / (params.inv_projection[2].w * depth + params.inv_projection[3].w);
}

fn guided_weight(z: f32, p: vec2<u32>) -> f32 {
    let depth = local_depth(representative(p));
    if (depth >= 1.0) { return 0.0; }
    let t = abs(view_depth(depth) - z) / params.depth_delta;
    return 1.0 - smoothstep(0.0, 1.0, t);
}

fn blur(pixel: vec2<i32>, axis: vec2<i32>) -> f32 {
    let depth = local_depth(representative(vec2<u32>(pixel)));
    if (depth >= 1.0) { return 1.0; }
    let z = view_depth(depth);
    let extent = vec2<i32>(textureDimensions(ao_tex));
    // The centre always matches its own depth, so the divisor is at least six.
    var total = 6.0 * textureLoad(ao_tex, pixel, 0).r;
    var weight = 6.0;
    for (var i = -2; i <= 2; i++) {
        if (i == 0) { continue; }
        let q = pixel + axis * i;
        if (any(q < vec2<i32>(0)) || any(q >= extent)) { continue; }
        let w = select(1.0, 4.0, abs(i) == 1) * guided_weight(z, vec2<u32>(q));
        total += textureLoad(ao_tex, q, 0).r * w;
        weight += w;
    }
    return total / weight;
}

@fragment
fn blur_x(input: VertexOutput) -> @location(0) f32 {
    return blur(vec2<i32>(input.position.xy), vec2<i32>(1, 0));
}

@fragment
fn blur_y(input: VertexOutput) -> @location(0) f32 {
    return blur(vec2<i32>(input.position.xy), vec2<i32>(0, 1));
}

fn upsample(local: vec2<u32>) -> f32 {
    let depth = local_depth(local);
    if (depth >= 1.0) { return 1.0; }
    let z = view_depth(depth);
    let size = textureDimensions(ao_tex);
    let pos = (vec2<f32>(local) + 0.5) * vec2<f32>(size) / vec2<f32>(params.draw_size) - 0.5;
    let base = vec2<i32>(floor(pos));
    let f = fract(pos);
    var total = 0.0;
    var weight = 0.0;
    for (var i = 0u; i < 4u; i++) {
        let offset = vec2<u32>(i & 1u, i >> 1u);
        let q = clamp(base + vec2<i32>(offset), vec2<i32>(0), vec2<i32>(size) - 1);
        let coeff = select(1.0 - f, f, offset != vec2<u32>(0u));
        let w = coeff.x * coeff.y * guided_weight(z, vec2<u32>(q));
        total += textureLoad(ao_tex, q, 0).r * w;
        weight += w;
    }
    // A sub-pixel silhouette can have no matching half-resolution sample.
    if (weight <= 0.0) { return 1.0; }
    return total / weight;
}

@fragment
fn bilateral_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let ao = upsample(vec2<u32>(input.position.xy) - params.origin);
    let factor = mix(1.0, ao, params.intensity);
    return vec4<f32>(factor, factor, factor, 1.0);
}

@fragment
fn composite_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let ao = textureSampleLevel(ao_tex, ao_sampler, input.uv, 0.0).r;
    let factor = mix(1.0, ao, params.intensity);
    return vec4<f32>(factor, factor, factor, 1.0);
}
