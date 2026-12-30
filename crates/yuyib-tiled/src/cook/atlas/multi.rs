//! Finite maps use the same YMAP and PNG entries as the original pair.
//! The stamped dependency list and YMAP tilesets already describe every link.

use super::{
    ATLAS_COOKER_ID, AtlasLimits, AtlasSet, HEADER_BYTES, MAX_ATLAS_IMAGES, MAX_MAP,
    MAX_TOTAL_PNG_BYTES, atlas_manifest,
};
use crate::{
    ImportedTiledMap, TILED_ID,
    bounds::MAX_CELLS,
    cook::{
        MAP_COOKER_ID, MapCookError, Result,
        chunks::{ChunkError, Layout},
        decode, limit,
        manifest::manifest_hash,
        pack::{self, Record},
    },
};
use MapCookError::{Invalid, Truncated};
use std::collections::BTreeMap;
use yuyib_assets::content_hash_blake3;

/// Индекс одной карты и до 64 уникальных PNG.
pub const MAX_ATLASES_INDEX_BYTES: usize = 1024 * 1024;
/// Предел файла целиком. Проверьте размер перед чтением с диска.
pub const MAX_ATLASES_PACK_BYTES: usize =
    HEADER_BYTES + MAX_ATLASES_INDEX_BYTES + MAX_MAP + MAX_TOTAL_PNG_BYTES;

/// Дополнительные ограничения хоста. Формат задаёт верхнюю границу каждого поля.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AtlasPackLimits {
    /// Весь файл вместе с заголовком и индексом.
    pub max_pack_bytes: usize,
    /// Длина индекса `YPack` в байтах.
    pub max_index_bytes: usize,
    /// Размер двоичной карты YMAP в байтах.
    pub max_map_bytes: usize,
    /// Число клеток во всех визуальных слоях до выделения их буферов.
    pub max_visual_cells: usize,
    /// Число, суммарный размер и площадь уникальных изображений.
    pub atlases: AtlasLimits,
}

impl Default for AtlasPackLimits {
    fn default() -> Self {
        Self {
            max_pack_bytes: MAX_ATLASES_PACK_BYTES,
            max_index_bytes: MAX_ATLASES_INDEX_BYTES,
            max_map_bytes: MAX_MAP,
            max_visual_cells: MAX_CELLS,
            atlases: AtlasLimits::default(),
        }
    }
}

/// Конечная карта с одним или несколькими тайлсетами и всеми их PNG.
#[derive(Debug)]
pub struct MultiAtlasMap {
    /// Карта до привязки текстур.
    pub map: ImportedTiledMap,
    /// Сжатые изображения и соответствие индексов тайлсетов изображениям.
    pub atlases: AtlasSet,
}

// The shared layout and PNG checks operate on in-memory slices here.
pub(in crate::cook) fn atlas_error(error: ChunkError) -> MapCookError {
    match error {
        ChunkError::Map(error) => error,
        ChunkError::Invalid(reason) | ChunkError::Chunk { reason, .. } => Invalid(reason),
        ChunkError::Io(_) => Truncated,
    }
}

#[cfg(feature = "source-import")]
pub(in crate::cook) fn check_inputs(
    source: yuyib_assets::ImportSource<'_>,
    inputs: &[yuyib_assets::ImportSource<'_>],
) -> Result<()> {
    limit("atlas inputs", inputs.len(), crate::cook::MAX_TILESETS * 2)?;
    crate::cook::manifest::check_uri(source.uri())?;
    let mut total = 0usize;
    for input in inputs {
        if input.uri() == source.uri() {
            return Err(MapCookError::DuplicateDependency(input.uri().to_owned()));
        }
        limit(
            "atlas input bytes",
            input.bytes().len(),
            super::MAX_PNG_BYTES,
        )?;
        total = total.saturating_add(input.bytes().len());
        limit("total atlas input bytes", total, 64 * 1024 * 1024)?;
    }
    Ok(())
}

/// Собирает стандартный `YPack` из конечной TMX или Tiled JSON и точного
/// набора зависимостей. Все TSX, TSJ и PNG передаются по логическим URI.
/// Повторяющийся PNG записывается один раз даже при разных URI.
///
/// # Errors
/// Ошибка импорта, неверный состав входов, превышение лимитов, несовпадение
/// размеров или повреждение PNG прерывают сборку до выдачи пакета.
#[cfg(feature = "source-import")]
pub fn cook_atlases_pack(
    source: yuyib_assets::ImportSource<'_>,
    inputs: &[yuyib_assets::ImportSource<'_>],
    limits: crate::TiledImportLimits,
) -> Result<Vec<u8>> {
    use crate::cook::{MapSelection, cache};
    use yuyib_assets::encode_ypack;

    check_inputs(source, inputs)?;
    let (cooked, index) =
        cache::cook_with_optional_cache(None, source, MapSelection::Tiled, inputs, limits)?;
    let scene = cooked.artifact;
    if index.len() != scene.manifest.dependencies.len() {
        return Err(Invalid("unexpected finite atlas input"));
    }
    limit("YMAP bytes", scene.bytes.len(), MAX_MAP)?;
    let layout = Layout::from_tilesets(
        cooked.map.tilesets(),
        &scene.manifest,
        super::MAX_ATLAS_PIXELS,
    )
    .map_err(atlas_error)?;
    layout.check_inputs(&index).map_err(atlas_error)?;
    drop(cooked.map);
    let (_, textures) = layout.encode(&index);
    let entries: Vec<_> = std::iter::once(scene)
        .chain(textures)
        .map(super::entry)
        .collect();
    let payload: usize = entries.iter().map(|e| e.artifact.bytes.len()).sum();
    let pack = encode_ypack(&entries).map_err(MapCookError::Pack)?;
    limit(
        "pack index bytes",
        pack.len() - HEADER_BYTES - payload,
        MAX_ATLASES_INDEX_BYTES,
    )?;
    Ok(pack)
}

pub(in crate::cook) fn png_records<'a>(
    records: &'a [Record<'a>],
    limits: AtlasLimits,
) -> Result<BTreeMap<&'a str, &'a [u8]>> {
    let mut images = BTreeMap::new();
    for record in records {
        if record.manifest.key.cooker_id != ATLAS_COOKER_ID {
            continue;
        }
        if record.manifest != atlas_manifest(record.hash.clone()) {
            return Err(Invalid("incompatible atlas manifest"));
        }
        if images.insert(record.hash.as_str(), record.data).is_some() {
            return Err(Invalid("duplicate PNG record"));
        }
    }
    limits.check_lengths(images.values().map(|png| png.len()))?;
    Ok(images)
}

/// Читает конечную карту и все изображения из одного буфера без исходников.
/// Одинаковые изображения разделяют один элемент [`AtlasSet::images`].
///
/// # Errors
/// Как у [`decode_atlases_pack_with_limits`] с предельными бюджетами формата.
pub fn decode_atlases_pack(bytes: &[u8]) -> Result<MultiAtlasMap> {
    decode_atlases_pack_with_limits(bytes, AtlasPackLimits::default())
}

/// Проверяет индекс, диапазоны, манифесты, контрольные суммы и соответствие
/// PNG тайлсетам. Копирует сжатые PNG после проверки всех изображений.
///
/// # Errors
/// Отвергает повреждённые или посторонние записи, повторы изображений,
/// недостающие зависимости, неподдерживаемые форматы и превышение бюджетов.
pub fn decode_atlases_pack_with_limits(
    bytes: &[u8],
    limits: AtlasPackLimits,
) -> Result<MultiAtlasMap> {
    limit(
        "atlas pack bytes",
        bytes.len(),
        limits.max_pack_bytes.min(MAX_ATLASES_PACK_BYTES),
    )?;
    let records = pack::records::<{ MAX_ATLAS_IMAGES + 1 }>(
        bytes,
        limits.max_index_bytes.min(MAX_ATLASES_INDEX_BYTES),
    )?;
    let mut scene = None;
    for record in &records {
        let key = &record.manifest.key;
        match key.cooker_id.as_str() {
            MAP_COOKER_ID if key.importer_id == TILED_ID => {
                if scene.replace(record).is_some() {
                    return Err(Invalid("duplicate YMAP record"));
                }
                limit(
                    "YMAP bytes",
                    record.data.len(),
                    limits.max_map_bytes.min(MAX_MAP),
                )?;
            }
            ATLAS_COOKER_ID => {}
            _ => return Err(Invalid("expected only a Tiled YMAP and its PNG records")),
        }
    }
    let scene = scene.ok_or(Invalid("missing Tiled YMAP"))?;
    let images = png_records(&records, limits.atlases)?;
    for record in &records {
        if content_hash_blake3(record.data) != record.hash {
            return Err(Invalid("finite atlas record checksum mismatch"));
        }
    }
    let stamp = manifest_hash(&scene.manifest)?;
    let (header, input) = decode::header(scene.data, Some(&stamp))?;
    if header.tile_origin != [0, 0] {
        return Err(Invalid("expected a finite map at the origin"));
    }
    limit(
        "visual cells",
        header.area.saturating_mul(header.visuals),
        limits.max_visual_cells.min(MAX_CELLS),
    )?;
    let table = decode::tilesets(input)?;
    let layout = Layout::from_tilesets(&table.sets, &scene.manifest, limits.atlases.max_pixels)
        .map_err(atlas_error)?;
    let checked = layout.check_images(&images).map_err(atlas_error)?;
    let map = decode::finish(&header, table)?;
    Ok(MultiAtlasMap {
        map,
        atlases: checked.into_set(),
    })
}
