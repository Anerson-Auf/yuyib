//! Sparse infinite layers are clipped before entering the finite map pipeline.

use std::collections::BTreeMap;

use serde::{
    Deserialize, Deserializer,
    de::{Error, SeqAccess, Visitor},
};

use super::{
    GID_MASK, RawLayer, ResolvedTileset, TiledImportError, TiledImportLimits, layers::MAX_CELLS,
    resolve_gid,
};
use TiledImportError::Unsupported;

pub(super) const MAX_CHUNKS: usize = 16_384;
const MAX_CHUNK_CELLS: usize = 1024 * 1024;
const HEX_ROTATION: u32 = 0x1000_0000;

/// Half-open rectangle in signed Tiled tile coordinates, increasing right and down.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TiledRegion {
    /// Top-left tile, included.
    pub origin: [i32; 2],
    /// Width and height in tiles.
    pub size: [u32; 2],
}

impl TiledRegion {
    /// Defines a window. The importer validates dimensions against its limits.
    #[must_use]
    pub const fn new(origin: [i32; 2], size: [u32; 2]) -> Self {
        Self { origin, size }
    }

    pub(super) fn validate(self, limits: &TiledImportLimits) -> Result<(), TiledImportError> {
        if self.size.contains(&0)
            || self.size[0] > limits.max_width
            || self.size[1] > limits.max_height
        {
            return Err(TiledImportError::GridOutOfLimits {
                grid: self.size,
                limit: [limits.max_width, limits.max_height],
            });
        }
        check_bounds(self.origin, self.size)?;
        if area(self.size) > MAX_CELLS as u64 {
            return Err(Unsupported("region exceeds cell budget"));
        }
        Ok(())
    }
}

fn area([w, h]: [u32; 2]) -> u64 {
    u64::from(w) * u64::from(h)
}

fn check_bounds(origin: [i32; 2], size: [u32; 2]) -> Result<(), TiledImportError> {
    for axis in 0..2 {
        if size[axis] == 0 || origin[axis].checked_add_unsigned(size[axis] - 1).is_none() {
            return Err(Unsupported("empty or overflowing chunk/region bounds"));
        }
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct RawChunk {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub data: ChunkData,
}

#[derive(Debug)]
pub(super) enum ChunkData {
    Gids(Vec<u32>),
    Base64(String),
}

// Read numeric JSON arrays directly into u32 storage instead of buffering a
// generic value for every tile. Enforce per-array bounds before growing the Vec.
fn bounded_sequence<'de, T: Deserialize<'de>, A: SeqAccess<'de>>(
    mut seq: A,
    limit: usize,
    message: &'static str,
) -> Result<Vec<T>, A::Error> {
    let mut values = Vec::new();
    while let Some(value) = seq.next_element()? {
        if values.len() == limit {
            return Err(A::Error::custom(message));
        }
        values.push(value);
    }
    Ok(values)
}

pub(super) fn deserialize_chunks<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<RawChunk>>, D::Error> {
    struct Chunks;
    impl<'de> Visitor<'de> for Chunks {
        type Value = Vec<RawChunk>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an array of Tiled chunks")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            bounded_sequence(seq, MAX_CHUNKS, "Tiled map exceeds 16384 chunks")
        }
    }
    deserializer.deserialize_seq(Chunks).map(Some)
}

impl<'de> Deserialize<'de> for ChunkData {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Payload;
        impl<'de> Visitor<'de> for Payload {
            type Value = ChunkData;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a Tiled GID array or base64 string")
            }
            fn visit_str<E: Error>(self, text: &str) -> Result<Self::Value, E> {
                Ok(ChunkData::Base64(text.to_owned()))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
                bounded_sequence(seq, MAX_CHUNK_CELLS, "Tiled chunk exceeds 1048576 cells")
                    .map(ChunkData::Gids)
            }
        }
        deserializer.deserialize_any(Payload)
    }
}

impl RawChunk {
    pub(super) fn cells(&self) -> Result<usize, TiledImportError> {
        check_bounds([self.x, self.y], [self.width, self.height])?;
        let cells = area([self.width, self.height]);
        if cells > MAX_CHUNK_CELLS as u64 {
            return Err(Unsupported("Tiled chunk exceeds 1048576 cells"));
        }
        Ok(cells as usize)
    }
}

// Sweep columns, removing ends before starts so touching edges are legal.
// Active Y intervals are disjoint, so only the last start below bottom matters.
fn check_overlap(chunks: &[RawChunk]) -> Result<(), TiledImportError> {
    let mut edges = Vec::with_capacity(chunks.len() * 2);
    for chunk in chunks {
        let left = i64::from(chunk.x);
        let top = i64::from(chunk.y);
        edges.push((left, true, top, top + i64::from(chunk.height)));
        edges.push((left + i64::from(chunk.width), false, top, 0));
    }
    edges.sort_unstable();
    let mut active = BTreeMap::new();
    for (_, start, top, bottom) in edges {
        if !start {
            active.remove(&top);
        } else {
            if active
                .range(..bottom)
                .next_back()
                .is_some_and(|(_, end)| *end > top)
            {
                return Err(Unsupported("overlapping chunks in one Tiled layer"));
            }
            active.insert(top, bottom);
        }
    }
    Ok(())
}

fn split_offset(offset: &mut f64, tile: u32) -> Result<i32, TiledImportError> {
    let pixels = *offset;
    let tile = f64::from(tile);
    let whole = (pixels / tile).floor();
    if whole < f64::from(i32::MIN) || whole > f64::from(i32::MAX) {
        return Err(Unsupported("layer offset exceeds tile coordinate range"));
    }
    *offset = pixels - whole * tile;
    Ok(whole as i32)
}

pub(super) fn keep_layer(layer: &RawLayer) -> bool {
    layer.visible != Some(false) || layer.name.eq_ignore_ascii_case("collision")
}

fn validate_layers(
    layers: &[RawLayer],
    output_len: usize,
    limits: &TiledImportLimits,
) -> Result<(), TiledImportError> {
    let mut remaining_chunks = MAX_CHUNKS;
    let mut remaining_input = MAX_CELLS;
    let mut remaining_output = MAX_CELLS;
    let mut visuals = 0;
    for layer in layers.iter().filter(|l| l.layer_type == "tilelayer") {
        if layer.data.is_some() {
            return Err(Unsupported(
                "infinite tile layers require chunks instead of flat data",
            ));
        }
        let chunks = layer
            .chunks
            .as_deref()
            .ok_or(Unsupported("missing chunks on infinite tile layer"))?;
        remaining_chunks = remaining_chunks
            .checked_sub(chunks.len())
            .ok_or(Unsupported("Tiled map exceeds 16384 chunks"))?;
        for chunk in chunks {
            remaining_input = remaining_input
                .checked_sub(chunk.cells()?)
                .ok_or(Unsupported("Tiled chunks exceed input cell budget"))?;
        }
        check_overlap(chunks)?;
        if keep_layer(layer) {
            remaining_output = remaining_output
                .checked_sub(output_len)
                .ok_or(Unsupported("Tiled region layers exceed output cell budget"))?;
            if !layer.name.eq_ignore_ascii_case("collision") {
                visuals += 1;
            }
        }
    }
    if visuals > limits.max_visual_tile_layers {
        return Err(TiledImportError::VisualLayerLimit {
            limit: limits.max_visual_tile_layers,
            actual: visuals,
        });
    }
    Ok(())
}

pub(super) fn prepare(
    layers: &mut [RawLayer],
    output_len: usize,
    tile_size: [u32; 2],
    limits: &TiledImportLimits,
) -> Result<(), TiledImportError> {
    validate_layers(layers, output_len, limits)?;
    for layer in layers {
        let Some(chunks) = layer.chunks.as_mut() else {
            continue;
        };
        let encoding = layer.encoding.as_deref().unwrap_or("csv");
        let compression = layer.compression.as_deref().unwrap_or_default();
        match (encoding, compression) {
            ("csv", "") | ("base64", "" | "gzip" | "zlib" | "zstd") => {}
            _ => return Err(Unsupported("unsupported chunk encoding or compression")),
        }
        let shift = [
            split_offset(&mut layer.offsetx, tile_size[0])?,
            split_offset(&mut layer.offsety, tile_size[1])?,
        ];
        for chunk in chunks {
            if !matches!(
                (encoding, &chunk.data),
                ("csv", ChunkData::Gids(_)) | ("base64", ChunkData::Base64(_))
            ) {
                return Err(Unsupported("chunk data does not match layer encoding"));
            }
            if let ChunkData::Gids(gids) = &chunk.data {
                let expected = chunk.cells()?;
                if gids.len() != expected {
                    return Err(TiledImportError::LayerDataCount {
                        expected,
                        actual: gids.len(),
                    });
                }
            }
            let origin = [
                chunk
                    .x
                    .checked_add(shift[0])
                    .ok_or(Unsupported("chunk X offset overflow"))?,
                chunk
                    .y
                    .checked_add(shift[1])
                    .ok_or(Unsupported("chunk Y offset overflow"))?,
            ];
            let size = [chunk.width, chunk.height];
            check_bounds(origin, size)?;
            [chunk.x, chunk.y] = origin;
        }
    }
    Ok(())
}

pub(super) fn validate_gids(
    data: &mut [u32],
    count: usize,
    tilesets: &[ResolvedTileset],
) -> Result<(), TiledImportError> {
    if data.len() != count {
        return Err(TiledImportError::LayerDataCount {
            expected: count,
            actual: data.len(),
        });
    }
    for raw in data {
        // Tiled can retain bit 29 after a map is changed from hexagonal.
        *raw &= !HEX_ROTATION;
        if *raw != 0 {
            resolve_gid(*raw & GID_MASK, tilesets)?;
        }
    }
    Ok(())
}

pub(super) fn project(
    layers: &mut [RawLayer],
    window: TiledRegion,
    tile_size: [u32; 2],
    tilesets: &[ResolvedTileset],
    limits: &TiledImportLimits,
) -> Result<(), TiledImportError> {
    let output_len = area(window.size) as usize;
    prepare(layers, output_len, tile_size, limits)?;
    for layer in layers {
        let Some(chunks) = layer.chunks.take() else {
            continue;
        };
        let compression = layer.compression.as_deref().unwrap_or_default();
        let mut output = keep_layer(layer).then(|| vec![0; output_len]);
        for chunk in chunks {
            let count = chunk.cells()?;
            let origin = [chunk.x, chunk.y];
            let size = [chunk.width, chunk.height];
            let mut data = match chunk.data {
                ChunkData::Gids(gids) => gids,
                ChunkData::Base64(text) => super::parse_base64_gids(&text, compression, count)?,
            };
            validate_gids(&mut data, count, tilesets)?;
            if let Some(dst) = &mut output {
                copy_intersection(window, dst, origin, size, &data);
            }
        }
        layer.width = Some(window.size[0]);
        layer.height = Some(window.size[1]);
        layer.data = output;
    }
    Ok(())
}

pub(super) fn copy_intersection(
    window: TiledRegion,
    dst: &mut [u32],
    origin: [i32; 2],
    size: [u32; 2],
    src: &[u32],
) {
    // Relative coordinates can span the entire signed 32-bit domain.
    let x = i64::from(origin[0]) - i64::from(window.origin[0]);
    let y = i64::from(origin[1]) - i64::from(window.origin[1]);
    let left = x.max(0);
    let right = (x + i64::from(size[0])).min(i64::from(window.size[0]));
    let bottom = (y + i64::from(size[1])).min(i64::from(window.size[1]));
    if right <= left {
        return;
    }
    let width = (right - left) as usize;
    for row in y.max(0)..bottom {
        let from = (row - y) as usize * size[0] as usize + (left - x) as usize;
        let to = row as usize * window.size[0] as usize + left as usize;
        dst[to..to + width].copy_from_slice(&src[from..from + width]);
    }
}

#[cfg(test)]
pub(crate) mod tests;
