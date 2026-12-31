#![doc = include_str!("atlas/README.md")]

mod multi;
#[cfg(feature = "source-import")]
pub(super) use multi::check_inputs;
pub(super) use multi::{atlas_error, png_records};

pub use crate::cook::chunks::{
    ChunkAtlas as AtlasImage, ChunkAtlasLimits as AtlasLimits, ChunkAtlasSet as AtlasSet,
    MAX_ATLAS_IMAGES, MAX_ATLAS_PIXELS, MAX_ATLAS_SIDE, MAX_TOTAL_PNG_BYTES,
};
#[cfg(feature = "source-import")]
pub use multi::cook_atlases_pack;
pub use multi::{
    AtlasPackLimits, MAX_ATLASES_INDEX_BYTES, MAX_ATLASES_PACK_BYTES, MultiAtlasMap,
    decode_atlases_pack, decode_atlases_pack_with_limits,
};

use super::{MAP_COOKER_ID, MapCookError, Result, decode_artifact, limit};
use crate::ImportedTiledMap;
#[cfg(feature = "source-import")]
use crate::{
    TiledImportLimits,
    cook::{MapSelection, cook_map},
};
use serde::Deserialize;
use yuyib_assets::{
    CookKey, CookManifest, YPACK_FORMAT_VERSION, YPACK_MAGIC, YPackDecodeLimits, YPackEntry,
    YPackError, content_hash_blake3, decode_ypack_with_limits, options_hash_blake3,
};
#[cfg(feature = "source-import")]
use yuyib_assets::{CookedArtifact, ImportSource, encode_ypack};

pub(super) const ATLAS_COOKER_ID: &str = "yuyib.tiled.atlas";
const HEADER_BYTES: usize = 12;
const PNG_IHDR: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
const MAX_MAP: usize = 32 * 1024 * 1024;
/// Предельный размер сжатого атласа.
pub const MAX_PNG_BYTES: usize = 16 * 1024 * 1024;
const BUDGET: YPackDecodeLimits = YPackDecodeLimits {
    max_index_bytes: 64 * 1024,
    max_entries: 2,
    max_artifact_bytes: MAX_MAP + MAX_PNG_BYTES,
};
/// Максимальный размер всего пакета в байтах, включая заголовок и индекс.
pub const MAX_PACK_BYTES: usize = HEADER_BYTES + BUDGET.max_index_bytes + BUDGET.max_artifact_bytes;

/// Готовая карта и атлас в памяти. Исходные файлы для привязки не нужны.
#[derive(Debug)]
pub struct AtlasMap {
    /// Карта до привязки текстуры.
    pub map: ImportedTiledMap,
    /// Исходные байты PNG. Декодируйте с лимитами и проверьте размер перед привязкой.
    pub png: Vec<u8>,
}

pub(super) fn atlas_manifest(content_hash: String) -> CookManifest {
    CookManifest {
        key: CookKey {
            content_hash,
            importer_id: "yuyib.tiled.png".into(),
            importer_version: "1".into(),
            cooker_id: ATLAS_COOKER_ID.into(),
            cooker_version: "1".into(),
            options_hash: options_hash_blake3("embedded-png"),
            schema_version: 1,
        },
        dependencies: Vec::new(),
        dependency_fingerprints: Vec::new(),
    }
}

#[cfg(feature = "source-import")]
pub(super) fn entry(artifact: CookedArtifact) -> YPackEntry {
    YPackEntry {
        relative_path: artifact.manifest.key.relative_path(),
        artifact,
    }
}

fn check_pair(
    map: &ImportedTiledMap,
    scene: &CookManifest,
    texture: &CookManifest,
    png: &[u8],
) -> Result<()> {
    if map.tilesets().len() != 1
        || scene.dependencies.as_slice() != [map.image_uri()]
        || scene.dependency_fingerprints.as_slice() != [texture.key.content_hash.as_str()]
    {
        return Err(MapCookError::Invalid(
            "expected a single matching atlas dependency",
        ));
    }
    check_png_header(map.image_pixel_size(), png)
}

pub(super) fn check_png_header([width, height]: [u32; 2], png: &[u8]) -> Result<()> {
    // Include the 13 data bytes and CRC. The host decoder verifies the CRC and pixels.
    if png.len() < PNG_IHDR.len() + 13 + 4
        || !png.starts_with(PNG_IHDR)
        || png[16..20] != width.to_be_bytes()
        || png[20..24] != height.to_be_bytes()
    {
        return Err(MapCookError::Invalid(
            "expected PNG header with matching atlas size",
        ));
    }
    Ok(())
}

#[cfg(feature = "source-import")]
/// Собирает стандартный ypack с картой YMAP и её единственным атласом.
/// Передайте логическое имя из Tiled в `atlas.uri()`. Ввод и вывод в памяти.
///
/// # Errors
/// Ошибка импорта, отсутствие атласа, неверный размер или превышение лимита.
pub fn cook_atlas_pack(
    source: ImportSource<'_>,
    atlas: ImportSource<'_>,
    limits: TiledImportLimits,
) -> Result<Vec<u8>> {
    let png = atlas.bytes();
    limit("PNG bytes", png.len(), MAX_PNG_BYTES)?;
    let cooked = cook_map(source, MapSelection::Tiled, &[atlas], limits)?;
    let scene = cooked.artifact;
    limit("YMAP bytes", scene.bytes.len(), MAX_MAP)?;
    let manifest = atlas_manifest(content_hash_blake3(png));
    check_pair(&cooked.map, &scene.manifest, &manifest, png)?;
    let texture = CookedArtifact {
        manifest,
        bytes: png.to_vec(),
    };
    let payload = scene.bytes.len() + png.len();
    let pack = encode_ypack(&[entry(scene), entry(texture)]).map_err(MapCookError::Pack)?;
    limit(
        "pack index bytes",
        pack.len() - HEADER_BYTES - payload,
        BUDGET.max_index_bytes,
    )?;
    Ok(pack)
}

// The shared decoder limits the sum and copies each blob. Enforce the
// per-record limits and exact coverage of the payload before those copies.
#[derive(Deserialize)]
struct Index {
    entries: [Span; 2],
}

#[derive(Deserialize)]
struct Span {
    byte_offset: u64,
    byte_length: u64,
    cooker_id: String,
}

fn check_layout(bytes: &[u8]) -> Result<()> {
    limit("atlas pack bytes", bytes.len(), MAX_PACK_BYTES)?;
    let (header, body) = bytes
        .split_first_chunk::<HEADER_BYTES>()
        .ok_or(MapCookError::Truncated)?;
    if &header[..4] != YPACK_MAGIC || header[4..8] != YPACK_FORMAT_VERSION.to_le_bytes() {
        return Err(MapCookError::Invalid("incompatible ypack header"));
    }
    let len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    limit("pack index bytes", len, BUDGET.max_index_bytes)?;
    let (index, payload) = body.split_at_checked(len).ok_or(MapCookError::Truncated)?;
    let mut index: Index = serde_json::from_slice(index)
        .map_err(|e| MapCookError::Pack(YPackError::Format(e.to_string())))?;
    if index.entries[0].cooker_id == index.entries[1].cooker_id {
        return Err(MapCookError::Invalid("expected one YMAP and one PNG"));
    }
    index.entries.sort_unstable_by_key(|span| span.byte_offset);
    let mut end = 0;
    for span in index.entries {
        let (field, max) = match span.cooker_id.as_str() {
            MAP_COOKER_ID => ("YMAP bytes", MAX_MAP),
            ATLAS_COOKER_ID => ("PNG bytes", MAX_PNG_BYTES),
            _ => return Err(MapCookError::Invalid("unexpected atlas pack cooker")),
        };
        let size = usize::try_from(span.byte_length).unwrap_or(usize::MAX);
        limit(field, size, max)?;
        if span.byte_offset != end as u64 || size == 0 || size > payload.len() - end {
            return Err(MapCookError::Invalid("invalid atlas pack range"));
        }
        end += size;
    }
    if end != payload.len() {
        return Err(MapCookError::Invalid("trailing atlas pack bytes"));
    }
    Ok(())
}

/// Открывает пакет без TMX, JSON, кэша и доступа к файлам.
/// Перед чтением файла ограничьте его размер через [`MAX_PACK_BYTES`].
///
/// # Errors
/// Несовместимая версия, повреждённые данные, несовпадение изображения или лимиты.
pub fn decode_atlas_pack(bytes: &[u8]) -> Result<AtlasMap> {
    check_layout(bytes)?;
    let [a, b]: [YPackEntry; 2] = decode_ypack_with_limits(bytes, BUDGET)
        .map_err(MapCookError::Pack)?
        .try_into()
        .map_err(|_| MapCookError::Invalid("expected one YMAP and one PNG"))?;
    for entry in [&a, &b] {
        if entry.relative_path != entry.artifact.manifest.key.relative_path() {
            return Err(MapCookError::Invalid(
                "pack path does not match the cook key",
            ));
        }
    }
    let (scene, atlas) = if a.artifact.manifest.key.cooker_id == MAP_COOKER_ID {
        (a.artifact, b.artifact)
    } else {
        (b.artifact, a.artifact)
    };
    if atlas.manifest != atlas_manifest(content_hash_blake3(&atlas.bytes)) {
        return Err(MapCookError::Invalid("incompatible atlas manifest"));
    }
    let map = decode_artifact(&scene)?;
    check_pair(&map, &scene.manifest, &atlas.manifest, &atlas.bytes)?;
    Ok(AtlasMap {
        map,
        png: atlas.bytes,
    })
}
