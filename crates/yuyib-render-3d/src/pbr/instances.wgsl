struct Instance {
    @location(7) x: vec4<f32>, @location(8) y: vec4<f32>,
    @location(9) z: vec4<f32>, @location(10) w: vec4<f32>,
    @location(11) nx: vec4<f32>, @location(12) ny: vec4<f32>, @location(13) nz: vec4<f32>,
};

@vertex fn vs_main(input: VertexInput) -> VertexOutput {
    return transform_vertex(input, draw.model, draw.normal_matrix);
}

@vertex fn vs_instanced(input: VertexInput, instance: Instance) -> VertexOutput {
    let model = mat4x4<f32>(instance.x, instance.y, instance.z, instance.w);
    let normals = mat3x3<f32>(instance.nx.xyz, instance.ny.xyz, instance.nz.xyz);
    return transform_vertex(input, model, normals);
}
