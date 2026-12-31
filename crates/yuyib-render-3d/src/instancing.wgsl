// The second vertex stream is one packed LitMeshUniform per instance.
struct Camera { view_projection: mat4x4<f32>, };
@group(0) @binding(0) var<uniform> camera: Camera;
@group(1) @binding(0) var base_color_texture: texture_2d<f32>;
@group(1) @binding(1) var base_color_sampler: sampler;

struct Instance {
    @location(3) m0: vec4<f32>,
    @location(4) m1: vec4<f32>,
    @location(5) m2: vec4<f32>,
    @location(6) m3: vec4<f32>,
    @location(7) n0: vec4<f32>,
    @location(8) n1: vec4<f32>,
    @location(9) n2: vec4<f32>,
    @location(10) base_color: vec4<f32>,
    @location(11) light_direction: vec4<f32>,
    @location(12) light_color: vec4<f32>,
    @location(13) ambient_cutoff: vec4<f32>,
};

struct Surface {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) @interpolate(flat) base_color: vec4<f32>,
    @location(3) @interpolate(flat) light_direction: vec3<f32>,
    @location(4) @interpolate(flat) light_color: vec3<f32>,
    @location(5) @interpolate(flat) ambient_cutoff: vec4<f32>,
};

fn project(position: vec3<f32>, normal: vec3<f32>, uv: vec2<f32>, item: Instance) -> Surface {
    let model = mat4x4<f32>(item.m0, item.m1, item.m2, item.m3);
    let inverse_transpose = mat3x3<f32>(item.n0.xyz, item.n1.xyz, item.n2.xyz);
    var out: Surface;
    out.clip_position = camera.view_projection * model * vec4<f32>(position, 1.0);
    out.normal = normalize(inverse_transpose * normal);
    out.uv = uv;
    out.base_color = item.base_color;
    out.light_direction = item.light_direction.xyz;
    out.light_color = item.light_color.xyz;
    out.ambient_cutoff = item.ambient_cutoff;
    return out;
}

@vertex fn vs_solid(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>,
                    item: Instance) -> Surface {
    return project(position, normal, vec2<f32>(0.0), item);
}

@vertex fn vs_textured(@location(0) position: vec3<f32>, @location(1) normal: vec3<f32>,
                       @location(2) uv: vec2<f32>, item: Instance) -> Surface {
    return project(position, normal, uv, item);
}

fn shade(input: Surface, front: bool, base: vec4<f32>) -> vec4<f32> {
    let normal = select(-normalize(input.normal), normalize(input.normal), front);
    let diffuse = max(dot(normal, normalize(-input.light_direction)), 0.0);
    return vec4<f32>(base.rgb * (input.ambient_cutoff.xyz + input.light_color * diffuse), base.a);
}

@fragment fn fs_solid(input: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return shade(input, front, input.base_color);
}

@fragment fn fs_textured(input: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let base = textureSample(base_color_texture, base_color_sampler, input.uv) * input.base_color;
    return shade(input, front, base);
}

fn shade_mask(input: Surface, front: bool, base: vec4<f32>) -> vec4<f32> {
    // Opaque instances in a mixed draw have cutoff -1 and non-negative alpha.
    if (base.a < input.ambient_cutoff.w) { discard; }
    return shade(input, front, base);
}

@fragment fn fs_solid_mask(input: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    return shade_mask(input, front, input.base_color);
}

@fragment fn fs_textured_mask(input: Surface, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let base = textureSample(base_color_texture, base_color_sampler, input.uv) * input.base_color;
    return shade_mask(input, front, base);
}
