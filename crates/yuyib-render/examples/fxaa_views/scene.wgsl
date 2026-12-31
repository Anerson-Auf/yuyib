struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) code: u32,
}

@vertex
fn beams(@builtin(vertex_index) vertex: u32, @builtin(instance_index) index: u32) -> Vertex {
    // Two crossing groups of strips at different depths. The near group draws
    // first so the far one has to pass the depth test at the crossings.
    let corners = array<vec2f, 6>(
        vec2f(0,-1), vec2f(1,-1), vec2f(0,1),
        vec2f(0,1), vec2f(1,-1), vec2f(1,1)
    );
    let corner = corners[vertex];
    let far = index >= 5u;
    let row = f32(index % 5u) - 2.0;
    let rise = select(0.547, -0.371, far);
    let z = select(1.3, 3.2, far);
    let start = vec3f(-1.25, 0.314 * row - rise, 1.0) * z;
    let end = vec3f(1.25, 0.314 * row + rise, 1.0) * (z + 1.05);
    let p = mix(start, end, corner.x) + vec3f(0, 0.049 * corner.y, 0);
    return Vertex(vec4f(p.xy, p.z - 0.1, p.z), index);
}

@fragment
fn emissive(v: Vertex) -> @location(0) vec4f {
    return select(vec4f(5.0, 3.0, 1.5, 0.75), vec4f(0.3, 1.2, 4.0, 0.5), v.code >= 5u);
}

@group(0) @binding(0) var tile: texture_2d<f32>;

@vertex
fn sprites(@builtin(vertex_index) vertex: u32, @builtin(instance_index) code: u32) -> Vertex {
    let positions = array<vec2f, 3>(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return Vertex(vec4f(positions[vertex], 0, 1), code);
}

@fragment
fn checker(v: Vertex) -> @location(0) vec4f {
    let origin = vec2u(v.code & 7u, (v.code >> 3u) & 7u);
    let local = (vec2u(v.position.xy) + 8u - origin) % 8u;
    let pixel = textureLoad(tile, vec2i(local), 0);
    return select(pixel, vec4f(vec3f(1) - pixel.rgb, pixel.a), v.code >= 64u);
}
