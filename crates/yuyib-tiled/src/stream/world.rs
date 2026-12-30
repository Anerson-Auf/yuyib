//! Worker-owned spatial index and byte-bounded decoded chunk cache.

use std::{collections::BTreeMap, io::Write, mem::size_of_val, sync::Arc};

use super::{Completion, Request, Shared, TiledStreamError, TiledStreamFrame, TiledStreamStats};
use crate::{
    ExternalTilesetBytes, ImportedTiledMap, ImporterOutput, MapPlan, TiledImportError,
    TiledImportLimits, TiledRegion,
    chunks::{self, ChunkData},
    encoding, estimate_cpu_bytes,
    layers::MAX_CELLS,
    parse_map_document, prepare_map,
    tileset::ResolvedTileset,
};
use TiledImportError::Unsupported;

pub(super) struct World {
    plan: MapPlan,
    limits: TiledImportLimits,
    chunks: Vec<SourceChunk>,
    tree: Option<Node>,
    source_bytes: usize,
    cache: Cache,
}

struct SourceChunk {
    layer: usize,
    rect: TiledRegion,
    data: Payload,
    last_used: u64,
}

enum Payload {
    Base64(String),
    Binary { bytes: Box<[u8]>, compressed: bool },
}

impl Payload {
    fn pack(data: ChunkData) -> Result<Self, TiledImportError> {
        match data {
            ChunkData::Base64(text) => Ok(Self::Base64(text)),
            ChunkData::Gids(gids) => {
                // Keep one reloadable source, never the expanded grid between distant chunks.
                let mut bytes: Vec<u8> = gids.into_iter().flat_map(u32::to_le_bytes).collect();
                let mut compressed = false;
                if bytes.len() >= 256 {
                    let mut encoder =
                        flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
                    encoder
                        .write_all(&bytes)
                        .map_err(|_| Unsupported("cannot pack Tiled chunk"))?;
                    let packed = encoder
                        .finish()
                        .map_err(|_| Unsupported("cannot finish Tiled chunk"))?;
                    if packed.len() < bytes.len() {
                        bytes = packed;
                        compressed = true;
                    }
                }
                Ok(Self::Binary {
                    bytes: bytes.into_boxed_slice(),
                    compressed,
                })
            }
        }
    }

    fn len(&self) -> usize {
        match self {
            Self::Base64(text) => text.len(),
            Self::Binary { bytes, .. } => bytes.len(),
        }
    }

    fn decode(
        &self,
        compression: &str,
        count: usize,
        tilesets: &[ResolvedTileset],
    ) -> Result<Box<[u32]>, TiledImportError> {
        let mut data = match self {
            Self::Base64(text) => encoding::parse_base64_gids(text, compression, count)?,
            Self::Binary { bytes, compressed } => {
                encoding::decode_gids(bytes, if *compressed { "zlib" } else { "" }, count * 4)?
            }
        };
        chunks::validate_gids(&mut data, count, tilesets)?;
        Ok(data.into_boxed_slice())
    }
}

impl World {
    pub(super) fn open(
        bytes: Vec<u8>,
        docs: Vec<(String, Vec<u8>)>,
        limits: TiledImportLimits,
        budget: usize,
        shared: &Shared,
    ) -> Result<Self, TiledImportError> {
        if shared.lock().stopped {
            return Err(Unsupported("Tiled stream closed"));
        }
        let raw = parse_map_document(&bytes, &limits)?;
        drop(bytes);
        let mut plan = {
            let external: Vec<_> = docs
                .iter()
                .map(|(name, data)| ExternalTilesetBytes::new(name, data))
                .collect();
            prepare_map(raw, &limits, &external, true)?
        };
        drop(docs);
        chunks::prepare(&mut plan.layers, 0, plan.tile_size, &limits)?;
        let mut chunks = Vec::new();
        let mut source_bytes = 0;
        for (index, layer) in plan.layers.iter_mut().enumerate() {
            let Some(source) = layer.chunks.take() else {
                continue;
            };
            if !chunks::keep_layer(layer) {
                continue;
            }
            for chunk in source {
                if shared.lock().stopped {
                    return Err(Unsupported("Tiled stream closed"));
                }
                let data = Payload::pack(chunk.data)?;
                source_bytes += data.len();
                chunks.push(SourceChunk {
                    layer: index,
                    rect: TiledRegion::new([chunk.x, chunk.y], [chunk.width, chunk.height]),
                    data,
                    last_used: 0,
                });
            }
        }
        let mut ids: Vec<_> = (0..chunks.len()).collect();
        let tree = (!ids.is_empty()).then(|| Node::build(&mut ids, &chunks));
        Ok(Self {
            plan,
            limits,
            chunks,
            tree,
            source_bytes,
            cache: Cache::new(budget),
        })
    }

    pub(super) fn load(&mut self, req: &Request, current: impl Fn() -> bool) -> Completion {
        let result = self.compose(req, current);
        // Temporary GID windows are not retained, even on cancellation or decode failure.
        for layer in &mut self.plan.layers {
            layer.data = None;
        }
        result
    }

    fn compose(&mut self, req: &Request, current: impl Fn() -> bool) -> Completion {
        let window = req.window;
        let mut active = Vec::new();
        if let Some(tree) = &self.tree {
            tree.query(Bounds::from(window), &mut active);
            active.sort_unstable();
        }
        let reused = active
            .iter()
            .filter(|id| req.previous.binary_search(id).is_ok())
            .count();
        let mut stats = TiledStreamStats {
            indexed_chunks: self.chunks.len(),
            source_bytes: self.source_bytes,
            active_chunks: active.len(),
            loaded_chunks: active.len() - reused,
            unloaded_chunks: req.previous.len() - reused,
            ..Default::default()
        };
        let area = window.size[0] as usize * window.size[1] as usize;
        let tile_layers = self
            .plan
            .layers
            .iter()
            .filter(|l| l.layer_type == "tilelayer" && chunks::keep_layer(l))
            .count();
        if tile_layers > MAX_CELLS / area {
            return Err(Unsupported("Tiled region layers exceed output cell budget").into());
        }
        self.plan.grid = window.size;
        for layer in &mut self.plan.layers {
            if layer.layer_type == "tilelayer" && chunks::keep_layer(layer) {
                layer.width = Some(window.size[0]);
                layer.height = Some(window.size[1]);
                layer.data = Some(vec![0; area]);
            }
        }
        // Touch all reusable entries before loading misses. Otherwise a backward
        // scroll can evict a still-visible neighbor before its turn.
        let (hits, misses): (Vec<_>, Vec<_>) = active.iter().copied().partition(|&id| {
            self.cache
                .entries
                .contains_key(&(self.chunks[id].last_used, id))
        });
        for id in hits.into_iter().chain(misses) {
            if !current() {
                return Err(Unsupported("superseded Tiled window").into());
            }
            let chunk = &mut self.chunks[id];
            let layer = &mut self.plan.layers[chunk.layer];
            let dst = layer
                .data
                .as_mut()
                .expect("only visible or collision chunks are indexed");
            let data = self
                .cache
                .take(
                    id,
                    chunk,
                    layer.compression.as_deref().unwrap_or_default(),
                    &self.plan.resolved,
                    &mut stats,
                )
                .map_err(|source| TiledStreamError::Chunk {
                    layer: layer.name.clone(),
                    origin: chunk.rect.origin,
                    source,
                })?;
            chunks::copy_intersection(window, dst, chunk.rect.origin, chunk.rect.size, &data);
            self.cache.retain(id, chunk, data, &mut stats);
        }
        if !current() {
            return Err(Unsupported("superseded Tiled window").into());
        }
        let (visual_layers, solid) = self.plan.build_grid(&self.limits, true)?;
        let object_layers = self.plan.objects.project(window, self.plan.tile_size)?;
        let map = ImportedTiledMap {
            tile_origin: window.origin,
            grid: window.size,
            tile_pixel_size: self.plan.tile_size,
            tilesets: self.plan.tilesets.clone(),
            tile_animations: self.plan.animations.clone(),
            visual_layers,
            solid,
            object_layers,
        };
        let mut output = ImporterOutput::new(map);
        output.cpu_bytes = Some(estimate_cpu_bytes(&output.asset) as u64);
        output.dependencies.clone_from(&self.plan.dependencies);
        stats.cached_chunks = self.cache.entries.len();
        stats.cache_bytes = self.cache.used;
        Ok((TiledStreamFrame { output, stats }, Arc::from(active)))
    }
}

struct Cache {
    entries: BTreeMap<(u64, usize), Box<[u32]>>,
    budget: usize,
    used: usize,
    tick: u64,
}

impl Cache {
    fn new(budget: usize) -> Self {
        Self {
            entries: BTreeMap::new(),
            budget,
            used: 0,
            tick: 0,
        }
    }

    fn take(
        &mut self,
        id: usize,
        chunk: &SourceChunk,
        compression: &str,
        tilesets: &[ResolvedTileset],
        stats: &mut TiledStreamStats,
    ) -> Result<Box<[u32]>, TiledImportError> {
        if let Some(data) = self.entries.remove(&(chunk.last_used, id)) {
            self.used -= size_of_val(&*data);
            stats.cache_hits += 1;
            return Ok(data);
        }
        let cells = chunk.rect.size[0] as usize * chunk.rect.size[1] as usize;
        stats.decoded_chunks += 1;
        chunk.data.decode(compression, cells, tilesets)
    }

    fn retain(
        &mut self,
        id: usize,
        chunk: &mut SourceChunk,
        data: Box<[u32]>,
        stats: &mut TiledStreamStats,
    ) {
        let cost = size_of_val(&*data);
        if cost > self.budget {
            return;
        }
        while self.used > self.budget - cost {
            let (_, old) = self.entries.pop_first().expect("non-empty byte budget");
            self.used -= size_of_val(&*old);
            stats.evictions += 1;
        }
        self.tick += 1;
        chunk.last_used = self.tick;
        self.entries.insert((self.tick, id), data);
        self.used += cost;
    }
}

#[derive(Clone, Copy)]
struct Bounds {
    min: [i64; 2],
    max: [i64; 2],
}
impl From<TiledRegion> for Bounds {
    fn from(rect: TiledRegion) -> Self {
        let min = rect.origin.map(i64::from);
        Self {
            min,
            max: std::array::from_fn(|i| min[i] + i64::from(rect.size[i])),
        }
    }
}

// Median splits bound depth even for coincident centers on different layers.
struct Node {
    bounds: Bounds,
    kind: Branch,
}
enum Branch {
    Leaf(usize),
    Pair(Box<[Node; 2]>),
}

impl Node {
    fn build(ids: &mut [usize], chunks: &[SourceChunk]) -> Self {
        let mut bounds = Bounds::from(chunks[ids[0]].rect);
        for &id in &ids[1..] {
            let rect = Bounds::from(chunks[id].rect);
            for axis in 0..2 {
                bounds.min[axis] = bounds.min[axis].min(rect.min[axis]);
                bounds.max[axis] = bounds.max[axis].max(rect.max[axis]);
            }
        }
        let kind = if ids.len() == 1 {
            Branch::Leaf(ids[0])
        } else {
            let axis = usize::from(bounds.max[1] - bounds.min[1] > bounds.max[0] - bounds.min[0]);
            let mid = ids.len() / 2;
            ids.select_nth_unstable_by_key(mid, |&id| {
                let b = Bounds::from(chunks[id].rect);
                b.min[axis] + b.max[axis]
            });
            let (left, right) = ids.split_at_mut(mid);
            Branch::Pair(Box::new([
                Self::build(left, chunks),
                Self::build(right, chunks),
            ]))
        };
        Self { bounds, kind }
    }
    fn query(&self, rect: Bounds, out: &mut Vec<usize>) {
        if (0..2).any(|axis| {
            self.bounds.min[axis] >= rect.max[axis] || self.bounds.max[axis] <= rect.min[axis]
        }) {
            return;
        }
        match &self.kind {
            Branch::Leaf(id) => out.push(*id),
            Branch::Pair(pair) => {
                pair[0].query(rect, out);
                pair[1].query(rect, out);
            }
        }
    }
}
