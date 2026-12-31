//! One assembly path for synchronous loads and bounded worker jobs.

use std::io::{Read, Seek};

use super::{
    CHUNK_SIDE, ChunkError, ChunkFrame, ChunkMap, ChunkStats, ImportedTiledMap, MAX_WINDOW_SIDE,
    Result, TileFlip2d, TiledRegion, cell_bytes, limit, page,
};

#[derive(Clone, Copy)]
pub(super) struct WindowLimits {
    layers: usize,
    cells: usize,
}

impl WindowLimits {
    pub fn from_reader<R>(reader: &ChunkMap<R>) -> Self {
        Self {
            layers: reader.catalog.template.visual_layers.len(),
            cells: reader.max_window_cells,
        }
    }

    pub fn check(self, window: TiledRegion) -> Result<([i32; 2], usize)> {
        if window.size.contains(&0) {
            return Err(ChunkError::Invalid("empty window"));
        }
        let last = window.last_tile().ok_or(ChunkError::Invalid(
            "window exceeds signed tile coordinates",
        ))?;
        for size in window.size {
            limit("window side", size as usize, MAX_WINDOW_SIDE as usize)?;
        }
        let area = window.size[0] as usize * window.size[1] as usize;
        limit("window visual cells", area * self.layers, self.cells)?;
        Ok((last, area))
    }
}

pub(super) struct Window {
    map: ImportedTiledMap,
    stats: ChunkStats,
    width: usize,
    remaining: std::vec::IntoIter<[i32; 2]>,
}

impl Window {
    pub fn prepare<R>(reader: &ChunkMap<R>, window: TiledRegion) -> Result<Self> {
        let (last, area) = WindowLimits::from_reader(reader).check(window)?;
        let template = &reader.catalog.template;
        let mut map = template.clone();
        map.tile_origin = window.origin;
        map.grid = window.size;
        map.solid = vec![false; area];
        for layer in &mut map.visual_layers {
            layer.cells = vec![None; area];
            layer.flips = vec![TileFlip2d::NONE; area];
        }
        map.object_layers = reader
            .objects
            .project(window, map.tile_pixel_size)
            .map_err(ChunkError::Invalid)?;

        let pages = &reader.catalog.pages;
        let mut hits = Vec::new();
        let mut misses = Vec::new();
        let [left, top] = window.origin.map(|v| v.div_euclid(CHUNK_SIDE));
        let [right, bottom] = last.map(|v| v.div_euclid(CHUNK_SIDE));
        for x in left..=right {
            let x = x * CHUNK_SIDE;
            let column = [x, top * CHUNK_SIDE]..=[x, bottom * CHUNK_SIDE];
            for (&origin, record) in pages.range(column) {
                if reader.cache.contains(record.id, record.last_used) {
                    hits.push(origin);
                } else {
                    misses.push(origin);
                }
            }
        }
        // A backward pan must consume all hits before inserting misses, even
        // when a host splits this window across several jobs.
        hits.extend(misses);
        let stats = ChunkStats {
            active_chunks: hits.len(),
            ..Default::default()
        };
        let width = cell_bytes(map.region_count());
        Ok(Self {
            map,
            stats,
            width,
            remaining: hits.into_iter(),
        })
    }

    pub fn advance<R: Read + Seek>(
        &mut self,
        reader: &mut ChunkMap<R>,
        budget: usize,
        cancelled: impl Fn() -> bool,
    ) -> Result<bool> {
        let template = &reader.catalog.template;
        let pages = &mut reader.catalog.pages;
        let stats = &mut self.stats;
        for origin in self.remaining.by_ref().take(budget) {
            if cancelled() {
                return Ok(false);
            }
            let record = pages
                .get_mut(&origin)
                .ok_or(ChunkError::Invalid("missing selected chunk"))?;
            let data = if let Some(hit) = reader.cache.take(record.id, record.last_used) {
                stats.cache_hits += 1;
                hit
            } else {
                let data = record.read(&mut reader.reader, origin, template)?;
                stats.read_chunks += 1;
                stats.read_bytes += data.len();
                data
            };
            page::copy(&data, origin, self.width, &mut self.map);
            stats.evictions += reader.cache.retain(record.id, &mut record.last_used, data);
        }
        Ok(self.remaining.len() == 0)
    }

    pub fn finish<R>(mut self, reader: &ChunkMap<R>) -> ChunkFrame {
        debug_assert_eq!(self.remaining.len(), 0);
        self.stats.cache_bytes = reader.cache.bytes();
        self.stats.cached_chunks = reader.cache.len();
        ChunkFrame {
            map: self.map,
            stats: self.stats,
        }
    }
}
