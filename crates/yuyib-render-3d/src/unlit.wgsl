struct Camera { view_projection: mat4x4<f32>, };
struct Instance {
    model: mat4x4<f32>,
    color: vec4<f32>,
    mask: vec4<f32>,
};
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var<uniform> instance: Instance;

fn apply_alpha(color: vec4<f32>) -> vec4<f32> {
    let cutoff = instance.mask.x;
    if (cutoff < 0.0) { return color; }
    if (color.a < cutoff) { discard; }
    return vec4<f32>(color.rgb, 1.0);
}
