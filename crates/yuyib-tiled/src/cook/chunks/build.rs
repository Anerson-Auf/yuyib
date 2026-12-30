//! Partition normalized source chunks without rasterizing the space between them.

use std::collections::BTreeMap;

use yuyib_assets::{
    CookKey, CookManifest, CookedArtifact, ImportSource, ImporterOutput, YPackEntry,
    content_hash_blake3, encode_ypack,
};

use super::{
    ATLAS_DIRECTORY_SCHEMA, CELLS, CHUNK_SCHEMA, CHUNK_SIDE, ChunkError, ImportedTiledMap, MASK,
    MAX_CHUNKS, MAX_DIRECTORY, MAX_INDEX_BYTES, MAX_LAYER_BLOCKS, MAX_PACK_BYTES, MAX_TEMPLATE,
    MapCookError, PAGE_ID, Result, TileFlip2d, cell_bytes, embedded, index, limit,
};
use crate::{
    ExternalTilesetBytes, GID_MASK, MapPlan, TiledImportError, TiledImportLimits, chunks,
    cook::{MapSelection, cache, encode::cell_code, manifest::check_uri},
    layer_region_is_solid, parse_map_document, prepare_map, resolve_gid,
};

impl From<TiledImportError> for ChunkError {
    fn from(error: TiledImportError) -> Self {
        Self::Map(MapCookError::Import(error))
    }
}

/// Собирает бесконечную ортогональную карту TMX или JSON в один `YPack`.
/// В `inputs` нужны все внешние тайлсеты и изображения по их логическим URI.
/// Изображения входят в манифест по отпечатку. Текстуры предоставляет хост.
///
/// # Errors
/// Ошибка импорта, отсутствующая зависимость, неподдерживаемые данные
/// или превышение бюджетов формата. Частичный пакет не возвращается.
pub fn cook_chunk_pack(
    source: ImportSource<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
) -> Result<Vec<u8>> {
    cook(source, inputs, limits, false)
}

/// Собирает пакет чанков с единственным сжатым PNG. В `inputs` передайте
/// изображение и, если указан внешний тайлсет, его TSX или TSJ по точным URI.
/// Чтение через [`ChunkMap::open`](super::ChunkMap::open) не требует исходников.
///
/// # Errors
/// Ошибки [`cook_chunk_pack`], лишний вход, несколько тайлсетов, неверный PNG
/// или несовпадение размера изображения. Пиксели проверяет декодер хоста.
pub fn cook_chunk_atlas_pack(
    source: ImportSource<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
) -> Result<Vec<u8>> {
    cook(source, inputs, limits, true)
}

fn cook(
    source: ImportSource<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
    embed_png: bool,
) -> Result<Vec<u8>> {
    let limits = limits.validate().map_err(MapCookError::Limits)?;
    let bounded = cache::bounded_limits(limits);
    limit(
        "source bytes",
        source.bytes().len(),
        bounded.max_manifest_bytes,
    )?;
    check_uri(source.uri())?;
    let mut key = MapSelection::Tiled.key(source, limits)?;
    let options = format!("chunks|{CHUNK_SCHEMA}|{CHUNK_SIDE}|{}", key.options_hash);
    key.options_hash = content_hash_blake3(options.as_bytes());
    let inputs = cache::index_inputs(inputs)?;
    let external: Vec<_> = inputs
        .iter()
        .map(|(uri, data)| ExternalTilesetBytes::new(uri, data.bytes))
        .collect();
    let raw = parse_map_document(source.bytes(), &bounded)?;
    let mut plan = prepare_map(raw, &bounded, &external, true)?;
    let png = embed_png
        .then(|| embedded::source(&plan, &inputs))
        .transpose()?;
    chunks::prepare(&mut plan.layers, 1, plan.tile_size, &bounded)?;

    // Reuse ordinary import validation for order, names, visibility and transforms.
    plan.grid = [1, 1];
    for layer in &mut plan.layers {
        if layer.layer_type == "tilelayer" && chunks::keep_layer(layer) {
            layer.width = Some(1);
            layer.height = Some(1);
            layer.data = Some(vec![0]);
        }
    }
    let (visual_layers, solid) = plan.build_grid(&bounded, true)?;
    let pages = partition(&mut plan)?;
    let (object_layers, positions) = plan.objects.into_templates();
    let mut output = ImporterOutput::new(ImportedTiledMap {
        tile_origin: [0; 2],
        grid: [1, 1],
        tile_pixel_size: plan.tile_size,
        tilesets: plan.tilesets,
        tile_animations: plan.animations,
        visual_layers,
        solid,
        object_layers,
    });
    output.dependencies = plan.dependencies;
    let artifact = cache::build_artifact(key, source.uri(), &output, &inputs)?;
    let atlas = png
        .map(|bytes| embedded::encode(&output.asset, &artifact.manifest, bytes))
        .transpose()?;
    pack(artifact, &positions, pages, atlas)
}

struct Page {
    bytes: Vec<u8>,
    last_layer: Option<u8>,
}

type Pages = BTreeMap<[i32; 2], Page>;

fn partition(plan: &mut MapPlan) -> Result<Pages> {
    let mut pages = Pages::new();
    let mut blocks = 0;
    let width = cell_bytes(plan.tilesets.iter().map(|t| t.region_origins.len()).sum());
    let mut visual = 0;
    for layer in &mut plan.layers {
        let Some(chunks) = layer.chunks.take() else {
            continue;
        };
        let compression = layer.compression.as_deref().unwrap_or_default();
        let keep = chunks::keep_layer(layer);
        let collision = layer.name.eq_ignore_ascii_case("collision");
        let id = if keep && !collision {
            let id = u8::try_from(visual).map_err(|_| ChunkError::Invalid("visual layer index"))?;
            visual += 1;
            Some(id)
        } else {
            None
        };
        for chunk in chunks {
            let (left, top, stride) = (chunk.x, chunk.y, chunk.width as usize);
            let data = chunk.into_gids(compression, &plan.resolved)?;
            if !keep {
                continue;
            }
            for (i, gid) in data.into_iter().enumerate().filter(|&(_, gid)| gid != 0) {
                // prepare checked the inclusive end of both axes after applying offsets.
                let x = left + i32::try_from(i % stride).expect("bounded chunk column");
                let y = top + i32::try_from(i / stride).expect("bounded chunk row");
                let origin = [x, y].map(|v| v.div_euclid(CHUNK_SIDE) * CHUNK_SIDE);
                let cell = usize::try_from(
                    y.rem_euclid(CHUNK_SIDE) * CHUNK_SIDE + x.rem_euclid(CHUNK_SIDE),
                )
                .expect("non-negative index within a chunk");
                let count = pages.len();
                let page = match pages.entry(origin) {
                    std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
                    std::collections::btree_map::Entry::Vacant(entry) => {
                        limit("chunk count", count + 1, MAX_CHUNKS)?;
                        entry.insert(Page {
                            bytes: vec![0; MASK],
                            last_layer: None,
                        })
                    }
                };
                if let Some(id) = id {
                    let region = resolve_gid(gid & GID_MASK, &plan.resolved)?;
                    let code = cell_code(Some(region), TileFlip2d::from_tiled_gid_flags(gid));
                    page.put(id, cell, code, width, &mut blocks)?;
                    if !layer_region_is_solid(layer, &plan.resolved, region)? {
                        continue;
                    }
                }
                page.bytes[cell / 8] |= 1 << (cell % 8);
            }
        }
    }
    Ok(pages)
}

impl Page {
    fn put(
        &mut self,
        id: u8,
        cell: usize,
        code: u32,
        width: usize,
        blocks: &mut usize,
    ) -> Result<()> {
        // Source layers are visited in draw order, including all their chunks.
        if self.last_layer != Some(id) {
            limit("chunk layer blocks", *blocks + 1, MAX_LAYER_BLOCKS)?;
            *blocks += 1;
            self.last_layer = Some(id);
            self.bytes.push(id);
            self.bytes.resize(self.bytes.len() + width * CELLS, 0);
        }
        let start = self.bytes.len() - (CELLS - cell) * width;
        self.bytes[start..start + width].copy_from_slice(&code.to_le_bytes()[..width]);
        Ok(())
    }
}

fn entry(artifact: CookedArtifact) -> YPackEntry {
    YPackEntry {
        relative_path: artifact.manifest.key.relative_path(),
        artifact,
    }
}

fn record(key: CookKey, bytes: Vec<u8>) -> YPackEntry {
    let manifest = CookManifest {
        key,
        dependencies: Vec::new(),
        dependency_fingerprints: Vec::new(),
    };
    entry(CookedArtifact { manifest, bytes })
}

fn pack(
    template: CookedArtifact,
    positions: &[[f64; 2]],
    pages: Pages,
    atlas: Option<(u8, CookedArtifact)>,
) -> Result<Vec<u8>> {
    limit("chunk template bytes", template.bytes.len(), MAX_TEMPLATE)?;
    let map = &template.manifest.key;
    let mut directory = Vec::from(*index::MAGIC);
    directory.extend(CHUNK_SIDE.to_le_bytes());
    directory.extend(
        u32::try_from(pages.len())
            .expect("bounded page count")
            .to_le_bytes(),
    );
    directory.extend(content_hash_blake3(&template.bytes).as_bytes());
    let schema = if let Some((slot, _)) = &atlas {
        directory.push(*slot);
        ATLAS_DIRECTORY_SCHEMA
    } else {
        CHUNK_SCHEMA
    };
    for point in positions {
        for value in point {
            directory.extend(value.to_le_bytes());
        }
    }
    let mut entries = Vec::with_capacity(pages.len() + 2 + usize::from(atlas.is_some()));
    if let Some((_, texture)) = atlas {
        entries.push(entry(texture));
    }
    for (id, (origin, page)) in pages.into_iter().enumerate() {
        let hash = content_hash_blake3(&page.bytes);
        for value in origin {
            directory.extend(value.to_le_bytes());
        }
        directory.extend(hash.as_bytes());
        entries.push(record(
            index::record_key(map, PAGE_ID, id, &hash),
            page.bytes,
        ));
    }
    limit("chunk directory bytes", directory.len(), MAX_DIRECTORY)?;
    let key = index::directory_key(map, schema, &content_hash_blake3(&directory));
    entries.insert(0, record(key, directory));
    entries.insert(0, entry(template));
    let bytes = encode_ypack(&entries).map_err(MapCookError::Pack)?;
    limit("chunk pack bytes", bytes.len(), MAX_PACK_BYTES)?;
    let size = u32::from_le_bytes(bytes[8..12].try_into().expect("ypack index length"));
    limit("chunk index bytes", size as usize, MAX_INDEX_BYTES)?;
    Ok(bytes)
}
