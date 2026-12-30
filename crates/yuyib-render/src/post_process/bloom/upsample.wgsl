@group(0) @binding(0) var coarse_tex: texture_2d<f32>;
@group(0) @binding(1) var source_sampler: sampler;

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

@fragment
fn upsample_main(input: VertexOutput) -> @location(0) vec4<f32> {
    let texel = 1.0 / vec2<f32>(textureDimensions(coarse_tex, 0));
    var color = vec3<f32>(0.0);
    color += textureSampleLevel(coarse_tex, source_sampler, input.uv + texel * vec2<f32>(-1.0,  0.0), 0.0).rgb;
    color += textureSampleLevel(coarse_tex, source_sampler, input.uv + texel * vec2<f32>( 1.0,  0.0), 0.0).rgb;
    color += textureSampleLevel(coarse_tex, source_sampler, input.uv + texel * vec2<f32>( 0.0, -1.0), 0.0).rgb;
    color += textureSampleLevel(coarse_tex, source_sampler, input.uv + texel * vec2<f32>( 0.0,  1.0), 0.0).rgb;
    color += textureSampleLevel(coarse_tex, source_sampler, input.uv, 0.0).rgb * 2.0;
    return vec4<f32>(color * (1.0 / 6.0), 1.0);
}
