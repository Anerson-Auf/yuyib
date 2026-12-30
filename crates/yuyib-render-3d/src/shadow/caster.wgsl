struct ShadowDraw {
    light_view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    base_color: vec4<f32>,
    alpha_cutoff: vec4<f32>,
};
@group(0) @binding(0) var<uniform> draw: ShadowDraw;

@vertex fn vs_main(input: VertexInput) -> VertexOutput {
    return transform_vertex(input, draw.model);
}

@vertex fn vs_instanced(
    input: VertexInput,
    @location(7) x: vec4<f32>, @location(8) y: vec4<f32>,
    @location(9) z: vec4<f32>, @location(10) w: vec4<f32>,
) -> VertexOutput {
    return transform_vertex(input, mat4x4<f32>(x, y, z, w));
}
