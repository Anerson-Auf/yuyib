//! Partition normalized source chunks without rasterizing the space between them.

use std::collections::BTreeMap;

use yuyib_assets::{
    CookKey, CookManifest, CookedArtifact, ImportSource, ImporterOutput, YPackEntry,
    content_hash_blake3, encode_ypack,
};

use super::{
    ATLAS_DIRECTORY_SCHEMA, CELLS, CHUNK_SCHEMA, CHUNK_SIDE, ChunkError, ImportedTiledMap, MASK,
    MAX_ATLAS_PIXELS, MAX_CHUNKS, MAX_DIRECTORY, MAX_INDEX_BYTES, MAX_LAYER_BLOCKS, MAX_PACK_BYTES,
    MAX_TEMPLATE, MULTI_ATLAS_DIRECTORY_SCHEMA, MapCookError, PAGE_ID, Result, TileFlip2d,
    atlases::Layout, cell_bytes, embedded, index, limit,
};
use crate::{
    ExternalTilesetBytes, GID_MASK, RawLayer, ResolvedTileset, TiledImportError, TiledImportLimits,
    chunks,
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
    cook(source, inputs, limits, Images::None)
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
    cook(source, inputs, limits, Images::Single)
}

/// Собирает чанки и все используемые PNG в один `YPack`. Передайте точные URI
/// всех исходных тайлсетов и изображений. URI карты и её зависимостей должны
/// различаться. Совпадающие PNG хранятся один раз.
/// При одном тайлсете результат совпадает с [`cook_chunk_atlas_pack`].
///
/// # Errors
/// Ошибки [`cook_chunk_pack`], лишние или неверные зависимости, повреждённые
/// заголовки или CRC изображений, превышение бюджетов атласов.
pub fn cook_chunk_atlases_pack(
    source: ImportSource<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
) -> Result<Vec<u8>> {
    cook(source, inputs, limits, Images::All)
}

#[derive(Clone, Copy)]
enum Images {
    None,
    Single,
    All,
}

fn cook(
    source: ImportSource<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
    images: Images,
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
    if matches!(images, Images::All) && inputs.contains_key(source.uri()) {
        return Err(MapCookError::DuplicateDependency(source.uri().to_owned()).into());
    }
    let external: Vec<_> = inputs
        .iter()
        .map(|(uri, data)| ExternalTilesetBytes::new(uri, data.bytes))
        .collect();
    let raw = parse_map_document(source.bytes(), &bounded)?;
    let mut plan = prepare_map(raw, &bounded, &external, true)?;
    let multiple = matches!(images, Images::All) && plan.tilesets.len() > 1;
    let png = match images {
        Images::None => None,
        Images::All if multiple => {
            // Reject missing or oversized images before expanding layers or hashing inputs.
            for set in &plan.tilesets {
                let uri = set.image_uri();
                let input = inputs
                    .get(uri)
                    .ok_or_else(|| MapCookError::MissingDependency(uri.to_owned()))?;
                limit(
                    "PNG bytes",
                    input.bytes.len(),
                    crate::cook::atlas::MAX_PNG_BYTES,
                )?;
            }
            None
        }
        Images::Single | Images::All => Some(embedded::source(&plan, &inputs)?),
    };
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
    let template = || cache::build_artifact(key, source.uri(), &output, &inputs);
    let pages = || {
        partition(
            plan.layers,
            &plan.resolved,
            cell_bytes(output.asset.region_count()),
        )
    };
    if multiple {
        let artifact = template()?;
        if inputs.len() != artifact.manifest.dependencies.len() {
            return Err(ChunkError::Invalid("unexpected chunk atlas input"));
        }
        let layout = Layout::new(&output.asset, &artifact.manifest, MAX_ATLAS_PIXELS)?;
        layout.check_inputs(&inputs)?;
        let pages = pages()?;
        let (links, images) = layout.encode(&inputs);
        return pack(
            artifact,
            &positions,
            pages,
            MULTI_ATLAS_DIRECTORY_SCHEMA,
            &links,
            images,
        );
    }

    // Keep the original error order and bytes for the first two schemas.
    let pages = pages()?;
    let artifact = template()?;
    let (schema, links, images) = if let Some(png) = png {
        let (slot, image) = embedded::encode(&output.asset, &artifact.manifest, png)?;
        (ATLAS_DIRECTORY_SCHEMA, vec![slot], vec![image])
    } else {
        (CHUNK_SCHEMA, Vec::new(), Vec::new())
    };
    pack(artifact, &positions, pages, schema, &links, images)
}

struct Page {
    bytes: Vec<u8>,
    last_layer: Option<u8>,
}

type Pages = BTreeMap<[i32; 2], Page>;

fn partition(layers: Vec<RawLayer>, resolved: &[ResolvedTileset], width: usize) -> Result<Pages> {
    let mut pages = Pages::new();
    let mut blocks = 0;
    let mut visual = 0;
    for mut layer in layers {
        let Some(chunks) = layer.chunks.take() else {
            continue;
        };
        let compression = layer.compression.as_deref().unwrap_or_default();
        let keep = chunks::keep_layer(&layer);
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
            let data = chunk.into_gids(compression, resolved)?;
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
                    let region = resolve_gid(gid & GID_MASK, resolved)?;
                    let code = cell_code(Some(region), TileFlip2d::from_tiled_gid_flags(gid));
                    page.put(id, cell, code, width, &mut blocks)?;
                    if !layer_region_is_solid(&layer, resolved, region)? {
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
    schema: u32,
    links: &[u8],
    images: Vec<CookedArtifact>,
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
    directory.extend_from_slice(links);
    for point in positions {
        for value in point {
            directory.extend(value.to_le_bytes());
        }
    }
    let mut entries = Vec::with_capacity(pages.len() + 2 + images.len());
    entries.extend(images.into_iter().map(entry));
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
    // Bound the payload before the common encoder builds its contiguous blob.
    let payload = entries
        .iter()
        .map(|e| e.artifact.bytes.len())
        .sum::<usize>();
    limit("chunk pack bytes", super::HEADER + payload, MAX_PACK_BYTES)?;
    let bytes = encode_ypack(&entries).map_err(MapCookError::Pack)?;
    limit("chunk pack bytes", bytes.len(), MAX_PACK_BYTES)?;
    let size = u32::from_le_bytes(bytes[8..12].try_into().expect("ypack index length"));
    limit("chunk index bytes", size as usize, MAX_INDEX_BYTES)?;
    Ok(bytes)
}
