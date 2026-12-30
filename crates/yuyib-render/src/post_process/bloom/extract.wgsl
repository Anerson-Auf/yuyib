struct ExtractParams {
    threshold: f32,
    soft_knee: f32,
    multiplier: f32,
    maximum: f32,
    origin: vec2<u32>,
    extent: vec2<u32>,
    exposure: f32,
    minimum: f32,
};

@group(0) @binding(0) var<uniform> params: ExtractParams;
@group(0) @binding(1) var source_tex: texture_2d<f32>;
@group(0) @binding(2) var source_sampler: sampler;

// The compute pass writes one exposed threshold. The extract pass reads the
// same buffer as a uniform through binding 0, after the compute pass ends.
@group(0) @binding(3) var<storage, read_write> meter: ExtractParams;
var<workgroup> partial: array<f32, 256>;

@compute @workgroup_size(256)
fn meter_main(@builtin(local_invocation_index) lane: u32) {
    let grid = min(meter.extent, vec2u(32u));
    let count = grid.x * grid.y;
    var sum = 0.0;
    for (var i = lane; i < count; i += 256u) {
        let cell = vec2u(i % grid.x, i / grid.x);
        let sample_pos = meter.origin + ((cell * 2u + 1u) * meter.extent) / (grid * 2u);
        let rgb = max(textureLoad(source_tex, vec2i(sample_pos), 0).rgb, vec3f(0.0));
        let luminance = dot(rgb, vec3f(0.2126, 0.7152, 0.0722)) * meter.exposure;
        sum += min(luminance, meter.maximum);
    }
    partial[lane] = sum;
    for (var stride = 128u; stride > 0u; stride >>= 1u) {
        workgroupBarrier();
        if (lane < stride) {
            partial[lane] += partial[lane + stride];
        }
    }
    if (lane == 0u) {
        let mean = partial[0] / f32(count);
        meter.threshold = clamp(mean * meter.multiplier, meter.minimum, meter.maximum);
    }
}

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

fn soft_threshold(color: vec3<f32>, threshold: f32, knee: f32) -> vec3<f32> {
    let brightness = max(max(color.r, color.g), color.b);
    let soft = brightness - threshold + knee;
    let soft_clamped = clamp(soft, 0.0, 2.0 * knee);
    let soft_factor = (soft_clamped * soft_clamped) / max(4.0 * knee + 0.00001, 0.00001);
    let contribution = max(brightness - threshold, soft_factor) / max(brightness, 0.00001);
    return color * max(contribution, 0.0);
}

fn scene_sample(uv: vec2f) -> vec3f {
    if (all(params.extent == textureDimensions(source_tex, 0))) {
        return textureSampleLevel(source_tex, source_sampler, uv, 0.0).rgb;
    }
    // Clamp all four taps to this view, including one-pixel strips.
    let p = clamp(uv * vec2f(params.extent) - 0.5, vec2f(0.0), vec2f(params.extent - 1u));
    let lo = vec2i(p) + vec2i(params.origin);
    let hi = min(lo + 1, vec2i(params.origin + params.extent - 1u));
    let weight = fract(p);
    let a = textureLoad(source_tex, lo, 0).rgb;
    let b = textureLoad(source_tex, vec2i(hi.x, lo.y), 0).rgb;
    let c = textureLoad(source_tex, vec2i(lo.x, hi.y), 0).rgb;
    let d = textureLoad(source_tex, hi, 0).rgb;
    return mix(mix(a, b, weight.x), mix(c, d, weight.x), weight.y);
}

@fragment
fn extract_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let color = max(scene_sample(input.uv), vec3f(0.0));
    let knee = params.threshold * params.soft_knee;
    if (params.multiplier > 0.0) {
        let exposed = color * params.exposure;
        let glow = soft_threshold(exposed, params.threshold, knee) / params.exposure;
        // Four additive levels must still fit a finite binary16 value.
        return vec4f(min(glow, vec3f(16376.0)), 1.0);
    }
    return vec4<f32>(soft_threshold(color, params.threshold, knee), 1.0);
}

@fragment
fn downsample_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(source_tex, 0));
    var color = vec3<f32>(0.0);
    color += textureSampleLevel(source_tex, source_sampler, input.uv + texel * vec2<f32>(-1.0, -1.0), 0.0).rgb;
    color += textureSampleLevel(source_tex, source_sampler, input.uv + texel * vec2<f32>( 1.0, -1.0), 0.0).rgb;
    color += textureSampleLevel(source_tex, source_sampler, input.uv + texel * vec2<f32>(-1.0,  1.0), 0.0).rgb;
    color += textureSampleLevel(source_tex, source_sampler, input.uv + texel * vec2<f32>( 1.0,  1.0), 0.0).rgb;
    return vec4<f32>(color * 0.25, 1.0);
}
