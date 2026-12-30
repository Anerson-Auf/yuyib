use std::collections::BTreeMap;

use serde::Deserialize;
use yuyib_assets::{
    CookKey, CookManifest, CookedArtifact, YPACK_FORMAT_VERSION, YPACK_MAGIC, YPackDecodeLimits,
    YPackError, content_hash_blake3, decode_ypack_with_limits,
};
#[cfg(feature = "source-import")]
use yuyib_assets::{ImportSource, YPackEntry, encode_ypack};

use super::{
    Directory, LdtkWorldPack, LevelRecord, MAX_LAYOUT_BYTES, MAX_LEVEL_BYTES, MAX_WORLD_LEVELS,
    MAX_WORLD_PACK_BYTES, Result, WORLD_SCHEMA, WorldError, atlases::Links, check_grid,
};
#[cfg(feature = "source-import")]
use crate::{
    ExternalLdtkLevelBytes, TiledImportLimits,
    cook::{MapSelection, cache, world::MAX_WORLD_DOCUMENT_BYTES},
    ldtk::WorldProject,
};
use crate::{
    LdtkLevelPlacement2d,
    cook::{MAP_COOK_SCHEMA, MAP_COOKER_ID, MapCookError, decode, limit, manifest, valid_hash},
    layout::{self, WORLD_LEVEL_CELLS},
};

pub(super) const DIRECTORY_ID: &str = "yuyib.ldtk.world";
pub(super) const MAX_INDEX_BYTES: usize = 512 * 1024;
const WORLD_PACK_LIMITS: YPackDecodeLimits = YPackDecodeLimits {
    max_index_bytes: MAX_INDEX_BYTES,
    max_entries: MAX_WORLD_LEVELS + 1,
    max_artifact_bytes: MAX_WORLD_PACK_BYTES,
};

#[cfg(feature = "source-import")]
/// Собирает стандартный ypack с раскладкой и отдельными записями YMAP.
/// Исходный проект разбирается один раз. Файлы и кэш не изменяются.
///
/// # Errors
/// Ошибка любого уровня, ссылки, лимита или зависимости отклоняет весь результат.
pub fn cook_ldtk_world(
    source: ImportSource<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
) -> Result<Vec<u8>> {
    build(source, inputs, limits, None)
}

#[cfg(feature = "source-import")]
pub(super) fn build(
    source: ImportSource<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
    mut links: Option<Links>,
) -> Result<Vec<u8>> {
    let limits = limits.validate().map_err(MapCookError::Limits)?;
    manifest::check_uri(source.uri())?;
    limit(
        "world source bytes",
        source.bytes().len(),
        limits.max_manifest_bytes.min(MAX_WORLD_DOCUMENT_BYTES),
    )?;
    let inputs = cache::index_inputs(inputs)?;
    let external: Vec<_> = inputs
        .iter()
        .map(|(uri, data)| ExternalLdtkLevelBytes::new(uri, data.bytes))
        .collect();
    let project = WorldProject::parse(source.bytes()).map_err(MapCookError::Import)?;
    let (layout, depths) = project.layout();
    let mut key = MapSelection::Ldtk(None).key(source, limits)?;
    let mut limits = cache::bounded_limits(limits);
    limits.max_manifest_bytes = limits.max_manifest_bytes.min(MAX_WORLD_DOCUMENT_BYTES);
    let directory = Directory {
        layout,
        depths,
        project_options: key.options_hash.clone(),
    };
    directory.origins()?;
    let bytes = serde_json::to_vec(&directory).map_err(WorldError::Layout)?;
    limit("world layout bytes", bytes.len(), MAX_LAYOUT_BYTES)?;
    key.cooker_id = DIRECTORY_ID.into();
    key.schema_version = WORLD_SCHEMA;
    key.options_hash = content_hash_blake3(&bytes);
    let mut manifest = CookManifest {
        key,
        dependencies: Vec::new(),
        dependency_fingerprints: Vec::new(),
    };

    let mut entries = Vec::with_capacity(directory.layout.levels.len() + 1);
    let mut total = bytes.len();
    let mut uri_bytes = 0;
    let mut image_sizes = BTreeMap::new();
    for (i, level) in directory.layout.levels.iter().enumerate() {
        let output = project
            .import_level(i, &limits, &external)
            .map_err(|e| WorldError::Level(level.iid.clone(), MapCookError::Import(e)))?;
        check_grid(level, output.asset.grid(), output.asset.tile_pixel_size())?;
        let key = directory.level_key(&manifest.key, level);
        let artifact = cache::build_artifact(key, source.uri(), &output, &inputs)
            .map_err(|e| WorldError::Level(level.iid.clone(), e))?;
        limit("encoded level bytes", artifact.bytes.len(), MAX_LEVEL_BYTES)?;
        let images = output
            .asset
            .tilesets()
            .iter()
            .map(|set| (set.image_uri(), set.image_pixel_size()));
        if let Some(links) = &mut links {
            links.add(&level.iid, images, &artifact.manifest)?;
        } else {
            for (uri, size) in images {
                if image_sizes
                    .insert(uri.to_owned(), size)
                    .is_some_and(|other| other != size)
                {
                    return Err(WorldError::Texture(
                        uri.to_owned(),
                        "conflicting image dimensions across levels",
                    ));
                }
            }
        }
        total += artifact.bytes.len();
        limit("world payload bytes", total, MAX_WORLD_PACK_BYTES)?;
        uri_bytes += artifact
            .manifest
            .dependencies
            .iter()
            .map(String::len)
            .sum::<usize>();
        limit("world dependency URI bytes", uri_bytes, MAX_INDEX_BYTES)?;
        let relative_path = artifact.manifest.key.relative_path();
        manifest.dependencies.push(relative_path.clone());
        manifest
            .dependency_fingerprints
            .push(content_hash_blake3(&artifact.bytes));
        entries.push(YPackEntry {
            relative_path,
            artifact,
        });
    }
    entries.push(YPackEntry {
        relative_path: manifest.key.relative_path(),
        artifact: CookedArtifact { bytes, manifest },
    });
    if let Some(links) = links {
        return links.encode(entries, &inputs, total);
    }
    let bytes = encode_ypack(&entries).map_err(WorldError::Pack)?;
    preflight(&bytes, WORLD_PACK_LIMITS)?;
    Ok(bytes)
}

impl Directory {
    fn level_key(&self, world: &CookKey, level: &LdtkLevelPlacement2d) -> CookKey {
        let options = format!("iid|{}|{}", self.project_options, level.iid);
        CookKey {
            cooker_id: MAP_COOKER_ID.into(),
            schema_version: MAP_COOK_SCHEMA,
            options_hash: content_hash_blake3(options.as_bytes()),
            ..world.clone()
        }
    }

    pub(super) fn read(key: &CookKey, bytes: &[u8]) -> Result<Self> {
        if key.schema_version != WORLD_SCHEMA
            || key.importer_id != layout::NAME
            || key.importer_version != layout::VERSION
            || key.cooker_version != env!("CARGO_PKG_VERSION")
        {
            return Err(WorldError::Invalid(
                "incompatible world schema, importer or cooker",
            ));
        }
        if !valid_hash(key.content_hash.as_bytes())
            || key.options_hash != content_hash_blake3(bytes)
        {
            return Err(WorldError::Invalid("world source or layout fingerprint"));
        }
        limit("world layout bytes", bytes.len(), MAX_LAYOUT_BYTES)?;
        let directory: Self = serde_json::from_slice(bytes).map_err(WorldError::Layout)?;
        if !valid_hash(directory.project_options.as_bytes()) {
            return Err(WorldError::Invalid("world options fingerprint"));
        }
        Ok(directory)
    }

    pub(super) fn record_origins(
        &self,
        world: &CookManifest,
        count: usize,
    ) -> Result<Vec<[i32; 2]>> {
        let origins = self.origins()?;
        if count != origins.len()
            || world.dependencies.len() != count
            || world.dependency_fingerprints.len() != count
        {
            return Err(WorldError::Invalid("world and map counts differ"));
        }
        Ok(origins)
    }

    pub(super) fn level_stamp(
        &self,
        index: usize,
        world: &CookManifest,
        map: &CookManifest,
        hash: &str,
    ) -> Result<String> {
        let level = &self.layout.levels[index];
        let failure = |e| WorldError::Level(level.iid.clone(), e);
        if map.key != self.level_key(&world.key, level)
            || world.dependency_fingerprints[index] != hash
        {
            return Err(failure(MapCookError::Invalid(
                "level key or fingerprint does not match iid",
            )));
        }
        manifest::manifest_hash(map).map_err(failure)
    }
}

pub(super) fn level_cells(
    level: &LdtkLevelPlacement2d,
    header: &decode::MapHeader,
) -> Result<usize> {
    let failure = |error| WorldError::Level(level.iid.clone(), error);
    if header.tile_origin != [0, 0] {
        return Err(failure(MapCookError::Invalid(
            "LDtk map cannot have a tile window origin",
        )));
    }
    check_grid(level, header.grid, header.tile_pixel_size)?;
    let cells = header.area * header.visuals;
    limit("level visual cells", cells, WORLD_LEVEL_CELLS).map_err(failure)?;
    Ok(cells)
}

impl LdtkWorldPack {
    /// Проверяет контейнер, связи, манифесты и заголовки всех карт без выделения сеток.
    /// Порядок записей ypack не влияет на порядок этажей.
    ///
    /// # Errors
    /// Повтор, пропуск, лишняя запись или подмена карты отклоняет пакет целиком.
    pub fn open(bytes: &[u8]) -> Result<Self> {
        Self::open_with_limits(bytes, WORLD_PACK_LIMITS)
    }

    /// Открывает мир с дополнительными ограничениями хоста на индекс, число
    /// записей и суммарный размер их данных. Раскладка тоже занимает одну запись.
    /// Лимиты хоста могут только уменьшать пределы [`Self::open`].
    ///
    /// # Errors
    /// Возвращает [`WorldError`] при превышении бюджета или нарушении структуры мира.
    pub fn open_with_limits(bytes: &[u8], limits: YPackDecodeLimits) -> Result<Self> {
        preflight(bytes, limits)?;
        let entries = decode_ypack_with_limits(bytes, limits).map_err(WorldError::Pack)?;
        if entries
            .iter()
            .any(|e| e.relative_path != e.artifact.manifest.key.relative_path())
        {
            return Err(WorldError::Invalid("ypack path does not match key"));
        }
        let records = entries
            .into_iter()
            .map(|e| (e.artifact.manifest, e.artifact.bytes));
        Ok(CheckedWorld::read(records, None)?.into_world())
    }
}

// The legacy decoder owns its payloads. The atlas reader borrows them until
// the last PNG and every level link have passed validation.
struct CheckedLevel<B> {
    manifest: CookManifest,
    bytes: B,
    origin_px: [i32; 2],
    cells: usize,
}

pub(super) struct CheckedWorld<B> {
    directory: Directory,
    records: Vec<CheckedLevel<B>>,
}

impl<B: AsRef<[u8]> + Into<Vec<u8>>> CheckedWorld<B> {
    pub(super) fn read(
        entries: impl IntoIterator<Item = (CookManifest, B)>,
        mut links: Option<&mut Links>,
    ) -> Result<Self> {
        let mut world = None;
        let mut maps = BTreeMap::new();
        for (manifest, data) in entries {
            if manifest.key.cooker_id == DIRECTORY_ID {
                if world.replace((manifest, data)).is_some() {
                    return Err(WorldError::Invalid("multiple world directories"));
                }
            } else if maps
                .insert(manifest.key.relative_path(), (manifest, data))
                .is_some()
            {
                return Err(WorldError::Invalid("duplicate level entry"));
            }
        }
        let (manifest, bytes) = world.ok_or(WorldError::Invalid("missing world directory"))?;
        let directory = Directory::read(&manifest.key, bytes.as_ref())?;
        let origins = directory.record_origins(&manifest, maps.len())?;

        let mut records = Vec::with_capacity(maps.len());
        for (i, (level, origin_px)) in directory.layout.levels.iter().zip(origins).enumerate() {
            let failure = |error| WorldError::Level(level.iid.clone(), error);
            let path = &manifest.dependencies[i];
            let (level_manifest, bytes) = maps
                .remove(path)
                .ok_or_else(|| failure(MapCookError::Invalid("missing level entry")))?;
            let hash = directory.level_stamp(
                i,
                &manifest,
                &level_manifest,
                &content_hash_blake3(bytes.as_ref()),
            )?;
            let (header, input) = decode::header(bytes.as_ref(), Some(&hash)).map_err(failure)?;
            let cells = level_cells(level, &header)?;
            if let Some(links) = links.as_deref_mut() {
                let images =
                    decode::level_images(input, header.tile_pixel_size).map_err(failure)?;
                let names = images.iter().map(|(uri, size)| (uri.as_str(), *size));
                links.add(&level.iid, names, &level_manifest)?;
            }
            records.push(CheckedLevel {
                manifest: level_manifest,
                bytes,
                origin_px,
                cells,
            });
        }
        Ok(Self { directory, records })
    }

    pub(super) fn into_world(self) -> LdtkWorldPack {
        let records = self
            .records
            .into_iter()
            .map(|level| LevelRecord {
                artifact: CookedArtifact {
                    manifest: level.manifest,
                    bytes: level.bytes.into(),
                },
                origin_px: level.origin_px,
                cells: level.cells,
            })
            .collect();
        LdtkWorldPack {
            directory: self.directory,
            records,
        }
    }
}

// World records must partition the payload. Check their individual limits
// and reject aliases before the shared decoder copies any artifact bytes.
#[derive(Deserialize)]
struct Index {
    #[serde(deserialize_with = "entry_ranges")]
    entries: Vec<Span>,
}

#[derive(Deserialize)]
struct Span {
    byte_offset: u64,
    byte_length: u64,
    cooker_id: String,
}

fn entry_ranges<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<Span>, D::Error> {
    crate::bounds::bounded_list(d, MAX_WORLD_LEVELS + 1, "too many world pack entries")
        .map(Option::unwrap_or_default)
}

fn preflight(bytes: &[u8], limits: YPackDecodeLimits) -> Result<()> {
    limit("world pack bytes", bytes.len(), MAX_WORLD_PACK_BYTES)?;
    let Some((header, body)) = bytes.split_first_chunk::<12>() else {
        return Err(WorldError::Invalid("truncated ypack header"));
    };
    if &header[..4] != YPACK_MAGIC || header[4..8] != YPACK_FORMAT_VERSION.to_le_bytes() {
        return Err(WorldError::Invalid("incompatible ypack header"));
    }
    let size = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    limit(
        "world index bytes",
        size,
        limits.max_index_bytes.min(MAX_INDEX_BYTES),
    )?;
    let (index, blobs) = body
        .split_at_checked(size)
        .ok_or(WorldError::Invalid("truncated ypack index"))?;
    limit(
        "world payload bytes",
        blobs.len(),
        limits.max_artifact_bytes,
    )?;
    let mut index: Index = serde_json::from_slice(index)
        .map_err(|e| WorldError::Pack(YPackError::Format(e.to_string())))?;
    limit(
        "world pack entries",
        index.entries.len(),
        limits.max_entries,
    )?;
    index.entries.sort_unstable_by_key(|span| span.byte_offset);
    let mut end = 0;
    for span in index.entries {
        let is_layout = span.cooker_id == DIRECTORY_ID;
        let max = if is_layout {
            MAX_LAYOUT_BYTES
        } else {
            MAX_LEVEL_BYTES
        };
        let len = usize::try_from(span.byte_length).unwrap_or(usize::MAX);
        limit(
            if is_layout {
                "world layout bytes"
            } else {
                "encoded level bytes"
            },
            len,
            max,
        )?;
        if span.byte_offset != end as u64 || len == 0 || len > blobs.len() - end {
            return Err(WorldError::Invalid(
                "overlapping, empty or missing ypack range",
            ));
        }
        end += len;
    }
    if end != blobs.len() {
        return Err(WorldError::Invalid("trailing ypack bytes"));
    }
    Ok(())
}
