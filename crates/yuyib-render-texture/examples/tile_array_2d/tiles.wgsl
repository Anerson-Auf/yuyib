@group(0) @binding(0) var tiles: texture_2d_array<f32>;
@group(0) @binding(1) var tile_sampler: sampler;

struct Tile {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
    @location(1) @interpolate(flat) layer: u32,
    @location(2) @interpolate(flat) lod: f32,
}

@vertex
fn vs(@builtin(vertex_index) vertex: u32, @location(0) rect: vec4f,
      @location(1) layer: u32, @location(2) lod: f32) -> Tile {
    let corners = array<vec2f, 6>(
        vec2f(0, 0), vec2f(1, 0), vec2f(0, 1),
        vec2f(0, 1), vec2f(1, 0), vec2f(1, 1)
    );
    let uv = corners[vertex];
    return Tile(vec4f(rect.xy + uv * rect.zw, 0, 1), uv, layer, lod);
}

@fragment
fn fs(input: Tile) -> @location(0) vec4f {
    let automatic = textureSample(tiles, tile_sampler, input.uv, input.layer);
    if input.lod < 0.0 {
        return automatic;
    }
    return textureSampleLevel(tiles, tile_sampler, input.uv, input.layer, input.lod);
}
