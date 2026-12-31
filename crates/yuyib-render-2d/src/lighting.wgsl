struct Light {
    center: vec2f,
    first: u32,
    end: u32,
    color: vec3f,
    radius: f32,
}

struct Scene {
    ambient: vec3f,
    cone_slots: u32,
    origin: vec2u,
    columns: u32,
    words: u32,
    lights: array<Light, 128>,
    cones: array<vec4f, 128>,
}

@group(0) @binding(0) var<uniform> scene: Scene;
@group(0) @binding(1) var<storage, read> cells: array<u32>;
@group(0) @binding(2) var<storage, read> walls: array<vec4f>;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let corners = array<vec2f, 3>(vec2f(-1, -1), vec2f(3, -1), vec2f(-1, 3));
    return vec4f(corners[i], 0, 1);
}

// Separating axes for the segment [0, p] and a closed rectangle are x, y
// and the segment normal. No reciprocal, even for rays along a tile edge.
fn blocked(p: vec2f, first: u32, end: u32) -> bool {
    let low = min(p, vec2f(0));
    let high = max(p, vec2f(0));
    let normal = vec2f(-p.y, p.x);
    for (var i = first; i < end; i++) {
        let wall = walls[i];
        if any(high < wall.xy) || any(low > wall.zw) {
            continue;
        }
        let a = select(wall.xy, wall.zw, normal < vec2f(0));
        let b = select(wall.zw, wall.xy, normal < vec2f(0));
        if dot(a, normal) <= 0.0 && dot(b, normal) >= 0.0 {
            return true;
        }
    }
    return false;
}

// xy is a unit world direction (zero for a radial slot). For hard edges zw
// is twice (cos, sin) of the guarded half-angle, otherwise two soft cosines.
fn angular_weight(cone: vec4f, delta: vec2f, p: vec2f, d: f32) -> f32 {
    if any(abs(cone.zw) > vec2f(1.0)) {
        // For unsigned ray angle b and half-angle a, test sin(a - b) >= 0.
        // Use the unnormalized screen ray even when length(p) underflows.
        // Scaling leaves headroom for the doubled coefficients at huge radii.
        let ray = delta * 0.25;
        let axial = dot(ray, cone.xy);
        let side = abs(dot(ray, vec2f(-cone.y, cone.x)));
        let in_sector = (cone.z <= 0.0 || axial >= 0.0) && cone.z * side <= cone.w * axial;
        return select(0.0, 1.0, in_sector);
    }
    if d == 0.0 || all(cone.xy == vec2f(0.0)) {
        return 1.0;
    }
    let alignment = clamp(dot(p, cone.xy) / d, -1.0, 1.0);
    if cone.z >= cone.w {
        return step(cone.z, alignment);
    }
    return smoothstep(cone.z, cone.w, alignment);
}

@fragment
fn fs_main(@builtin(position) position: vec4f) -> @location(0) vec4f {
    let pixel = vec2u(position.xy) - scene.origin;
    let cell = pixel / 32u;
    let base = (cell.y * scene.columns + cell.x) * scene.words;
    var rgb = scene.ambient;
    for (var word = 0u; word < scene.words; word++) {
        var mask = cells[base + word];
        while mask != 0u {
            let slot = word * 32u + firstTrailingBit(mask);
            mask &= mask - 1u;
            let light = scene.lights[slot];
            let delta = position.xy - light.center;
            if any(abs(delta) >= vec2f(light.radius)) {
                continue;
            }
            let p = delta / light.radius;
            let d = length(p);
            if d >= 1.0 {
                continue;
            }
            var weight = 1.0;
            if slot < scene.cone_slots {
                weight = angular_weight(scene.cones[slot], delta, p, d);
            }
            if weight > 0.0 && !blocked(p, light.first, light.end) {
                rgb += light.color * (weight * (1.0 - smoothstep(0.0, 1.0, d)));
            }
        }
    }
    return vec4f(min(rgb, vec3f(1.0)), 1.0);
}
