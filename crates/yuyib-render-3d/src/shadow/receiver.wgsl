// Относительная ширина перехода у каждой границы глубины.
const SHADOW_DEPTH_BAND: f32 = 1.0 / 64.0;

fn shadow_coord(position: vec3<f32>, vp: mat4x4<f32>) -> vec3<f32> {
    let clip = vp * vec4<f32>(position, 1.0);
    let ndc = clip.xyz / clip.w;
    return vec3<f32>(ndc.xy * vec2<f32>(0.5, -0.5) + vec2<f32>(0.5), ndc.z);
}

fn shadow_filter(coord: vec3<f32>, layer: i32, pcf: bool) -> f32 {
    let depth_ref = coord.z - shadow.params.y;
    if (!pcf) {
        return textureSampleCompareLevel(shadow_map, shadow_sampler, coord.xy, layer, depth_ref);
    }
    var visibility = 0.0;
    for (var x = -1; x <= 1; x = x + 1) {
        for (var y = -1; y <= 1; y = y + 1) {
            let uv = coord.xy + vec2<f32>(f32(x), f32(y)) * shadow.params.z;
            visibility += textureSampleCompareLevel(shadow_map, shadow_sampler, uv, layer, depth_ref);
        }
    }
    return visibility / 9.0;
}

fn cascade_weight(coord: vec3<f32>) -> f32 {
    // Радиус ядра 3×3 плюс полтекселя для билинейного сравнения.
    let margin = min(coord, vec3<f32>(1.0) - coord);
    let guard = min(1.5 * shadow.params.z, 0.25);
    let band = clamp(6.0 * shadow.params.z, 1.0 / 32.0, 0.5);
    return smoothstep(guard, band, min(margin.x, margin.y))
        * smoothstep(0.0, SHADOW_DEPTH_BAND, margin.z);
}

// У проекций общий центр и направление. Отношение максимальных
// компонент строк Z равно обратному отношению полуразмеров по глубине.
fn shadow_depth_scale(vp: mat4x4<f32>) -> f32 {
    return max(abs(vp[0].z), max(abs(vp[1].z), abs(vp[2].z)));
}

// Даже в центре дорогу может затенять объект перед ближним объёмом.
// Проверяем все 4×4 текселя под девятью билинейными выборками PCF
// (2×2 для одной выборки) и завершаем переход до отсечения объекта.
fn caster_weight(far_uv: vec2<f32>, entry: f32, pcf: bool) -> f32 {
    let size = vec2<i32>(textureDimensions(shadow_map));
    let base = vec2<i32>(floor(far_uv * vec2<f32>(size) - vec2<f32>(0.5)));
    let radius = select(0, 1, pcf);
    var closest = 1.0;
    for (var y = -radius; y <= radius + 1; y++) {
        for (var x = -radius; x <= radius + 1; x++) {
            let pixel = clamp(base + vec2<i32>(x, y), vec2<i32>(0), size - vec2<i32>(1));
            closest = min(closest, textureLoad(shadow_map, pixel, 1, 0));
        }
    }
    let overlap = min(3.0 * shadow.params.z, 1.0 / 32.0);
    return smoothstep(overlap, overlap + SHADOW_DEPTH_BAND, closest - entry);
}

fn filtered_shadow(position: vec3<f32>, pcf: bool) -> f32 {
    let near = shadow_coord(position, shadow.light_view_proj_0);
    if (shadow.params.w < 1.5) {
        if (any(near < vec3<f32>(0.0)) || any(near > vec3<f32>(1.0))) {
            return 1.0;
        }
        return shadow_filter(near, 0, pcf);
    }
    let far = shadow_coord(position, shadow.light_view_proj_1);
    var near_weight = cascade_weight(near);
    let far_weight = cascade_weight(far);
    if (near_weight > 0.0 && far_weight > 0.0) {
        let zn = shadow_depth_scale(shadow.light_view_proj_0);
        let zf = shadow_depth_scale(shadow.light_view_proj_1);
        let entry = 0.5 * (1.0 - zf / zn);
        if (entry > 0.0) {
            near_weight *= mix(1.0, caster_weight(far.xy, entry, pcf), far_weight);
        }
    }
    var detail = 1.0;
    if (near_weight > 0.0) {
        detail = shadow_filter(near, 0, pcf);
    }
    if (near_weight >= 1.0) {
        return detail;
    }
    var outer = 1.0;
    if (far_weight > 0.0) {
        outer = mix(1.0, shadow_filter(far, 1, pcf), far_weight);
    }
    return mix(outer, detail, near_weight);
}
