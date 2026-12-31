//! A page contains a shared collision mask and only the occupied visual layers.
//! The low bits and variable cell width are exactly those of YMAP v1.

use std::io::{Read, Seek, SeekFrom};
use yuyib_assets::content_hash_blake3;

use super::{CELLS, CHUNK_SIDE, ChunkError, ImportedTiledMap, MASK, Record, Result};
use crate::cook::decode::unpack_cell;

pub(super) fn block_count(len: usize, layers: usize, width: usize) -> Option<usize> {
    let bytes = len.checked_sub(MASK)?;
    let stride = 1 + width * CELLS;
    (bytes.is_multiple_of(stride) && bytes / stride <= layers).then_some(bytes / stride)
}

fn code(bytes: &[u8]) -> u32 {
    match *bytes {
        [a] => u32::from(a),
        [a, b] => u32::from(u16::from_le_bytes([a, b])),
        [a, b, c, d] => u32::from_le_bytes([a, b, c, d]),
        _ => unreachable!("YMAP cell width"),
    }
}

fn validate(bytes: &[u8], map: &ImportedTiledMap) -> std::result::Result<(), &'static str> {
    let regions = map.region_count();
    let width = super::cell_bytes(regions);
    let (mask, layers) = bytes.split_at(MASK);
    if layers.is_empty() && mask.iter().all(|&b| b == 0) {
        return Err("empty chunk");
    }
    let mut previous = None;
    for block in layers.chunks_exact(1 + width * CELLS) {
        let id = block[0];
        if usize::from(id) >= map.visual_layers.len() || previous.is_some_and(|p| p >= id) {
            return Err("unknown, duplicate or unordered visual layer");
        }
        previous = Some(id);
        let mut occupied = false;
        for cell in block[1..].chunks_exact(width) {
            let code = code(cell);
            if code != 0 {
                let one_based = (code >> 3) as usize;
                if one_based == 0 || one_based > regions {
                    return Err("invalid cell region or flip on empty cell");
                }
                occupied = true;
            }
        }
        if !occupied {
            return Err("empty visual layer block");
        }
    }
    Ok(())
}

impl Record {
    pub(super) fn read(
        &self,
        reader: &mut (impl Read + Seek),
        origin: [i32; 2],
        template: &ImportedTiledMap,
    ) -> Result<Box<[u8]>> {
        reader.seek(SeekFrom::Start(self.offset))?;
        let mut bytes = vec![0; self.len].into_boxed_slice();
        reader.read_exact(&mut bytes)?;
        if content_hash_blake3(&bytes) != self.hash {
            return Err(ChunkError::Chunk {
                origin,
                reason: "checksum mismatch",
            });
        }
        validate(&bytes, template).map_err(|reason| ChunkError::Chunk { origin, reason })?;
        Ok(bytes)
    }
}

// Both rectangles contain the first cell of their intersection. Using abs_diff
// avoids subtracting signed coordinates at the ends of the i32 world.
pub(super) fn copy(bytes: &[u8], origin: [i32; 2], width: usize, map: &mut ImportedTiledMap) {
    let mut src = [0; 2];
    let mut dst = [0; 2];
    let mut count = [0; 2];
    let side = CHUNK_SIDE as usize;
    for axis in 0..2 {
        let first = origin[axis].max(map.tile_origin[axis]);
        src[axis] = first.abs_diff(origin[axis]) as usize;
        dst[axis] = first.abs_diff(map.tile_origin[axis]) as usize;
        count[axis] = (side - src[axis]).min(map.grid[axis] as usize - dst[axis]);
    }
    let rows = (0..count[1]).map(|row| {
        let from = (src[1] + row) * side + src[0];
        let to = (dst[1] + row) * map.grid[0] as usize + dst[0];
        (from, to)
    });
    let (mask, blocks) = bytes.split_at(MASK);
    for (from, to) in rows.clone() {
        for x in 0..count[0] {
            let i = from + x;
            map.solid[to + x] = mask[i / 8] & (1 << (i % 8)) != 0;
        }
    }
    for block in blocks.chunks_exact(1 + width * CELLS) {
        let layer = &mut map.visual_layers[usize::from(block[0])];
        let data = &block[1..];
        for (from, to) in rows.clone() {
            let part = &data[from * width..(from + count[0]) * width];
            for (x, cell) in part.chunks_exact(width).enumerate() {
                (layer.cells[to + x], layer.flips[to + x]) = unpack_cell(code(cell));
            }
        }
    }
}
