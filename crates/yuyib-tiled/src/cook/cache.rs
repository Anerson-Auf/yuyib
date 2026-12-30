use std::{cell::OnceCell, collections::BTreeMap, fs, io};

use yuyib_assets::{
    AssetCooker, AssetImporter, CookCache, CookCacheError, CookContext, CookKey, CookManifest,
    CookedArtifact, ImportSource, ImporterDescriptor, ImporterOutput, content_hash_blake3,
};

use crate::{
    ExternalLdtkLevelBytes, ExternalTilesetBytes, ImportedTiledMap, LdtkProjectImporter,
    TiledImportLimits, TiledMapImporter, TiledRegion,
};

use super::{
    MAP_COOK_SCHEMA, MAX_COOKED_MAP_BYTES, MAX_LAYERS, MAX_OBJECT_PROPERTIES, MAX_STRING,
    MAX_TILESETS, MAX_URI, MapCookError, MapCooker, Result, decode, limit, valid_hash,
};
use MapCookError::Invalid;

const MAX_DOCUMENT: usize = 16 * 1024 * 1024;
const MAX_INPUT_BYTES: usize = 512 * 1024 * 1024;
const MAX_SIDECAR: usize = 4 * 1024 * 1024;

/// Выбор карты входит в ключ кэша вместе с URI, исходными байтами и лимитами.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MapSelection<'a> {
    /// Конечная карта TMX или Tiled JSON.
    Tiled,
    /// Прямоугольное окно бесконечной карты.
    Region(TiledRegion),
    /// Уровень LDtk по идентификатору или первый уровень при None.
    Ldtk(Option<&'a str>),
}

/// Результат с готовой картой для привязки и артефактом для упаковки.
#[derive(Debug)]
pub struct CookedMap {
    /// Нейтральная карта без дескрипторов текстур.
    pub map: ImportedTiledMap,
    /// Артефакт для стандартного YPackEntry.
    pub artifact: CookedArtifact,
    /// При true исходные документы не разбирались.
    pub cache_hit: bool,
}

/// Собирает карту и её манифест в памяти за один проход импорта.
///
/// Хост передаёт исходник и зависимости как логические URI и байты.
/// Функция не открывает файлы. При тех же входных данных артефакт совпадает
/// с результатом [`cook_map_cached`], а [`CookedMap::cache_hit`] всегда равен `false`.
///
/// # Errors
/// Ошибка импорта, пропущенная или неоднозначная зависимость и превышение лимита
/// прерывают сборку до выдачи артефакта.
pub fn cook_map(
    source: ImportSource<'_>,
    selection: MapSelection<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
) -> Result<CookedMap> {
    cook_with_optional_cache(None, source, selection, inputs, limits)
}

/// Загружает свежую запись или заново импортирует и сохраняет карту.
///
/// Хост передаёт логические URI и байты внешних TSX, TSJ, уровней LDtk и
/// изображений. Учитываются зависимости выбранной карты. Корень кэша принадлежит хосту.
///
/// # Errors
/// Ошибка импорта, пропущенная или неоднозначная зависимость, повреждение, лимиты или ошибка кэша.
pub fn cook_map_cached(
    cache: &CookCache,
    source: ImportSource<'_>,
    selection: MapSelection<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
) -> Result<CookedMap> {
    cook_with_optional_cache(Some(cache), source, selection, inputs, limits)
}

fn cook_with_optional_cache(
    cache: Option<&CookCache>,
    source: ImportSource<'_>,
    selection: MapSelection<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
) -> Result<CookedMap> {
    let limits = limits.validate().map_err(MapCookError::Limits)?;
    limit(
        "source bytes",
        source.bytes().len(),
        limits.max_manifest_bytes.min(MAX_DOCUMENT),
    )?;
    check_uri(source.uri())?;
    let key = selection.key(source, limits)?;
    let inputs = index_inputs(inputs)?;

    // CookCache::get_or_insert_with compares keys only. Recheck the recorded
    // dependency set before accepting a hit, without parsing the source.
    if let Some(cache) = cache
        && let Some(artifact) = lookup(cache, &key)?
    {
        let hash = manifest_hash(&artifact.manifest)?;
        if artifact
            .manifest
            .dependencies
            .iter()
            .zip(&artifact.manifest.dependency_fingerprints)
            .all(|(uri, hash)| {
                inputs
                    .get(uri.as_str())
                    .is_some_and(|data| data.hash() == hash)
            })
        {
            let map = decode::map(&artifact.bytes, Some(&hash))?;
            return Ok(CookedMap {
                map,
                artifact,
                cache_hit: true,
            });
        }
    }

    let output = selection.import(source, &inputs, limits)?;
    let artifact = build_artifact(key, source.uri(), &output, &inputs)?;
    if let Some(cache) = cache {
        cache.put(&artifact).map_err(MapCookError::Cache)?;
    }
    Ok(CookedMap {
        map: output.asset,
        artifact,
        cache_hit: false,
    })
}

pub(super) fn build_artifact(
    key: CookKey,
    uri: &str,
    output: &ImporterOutput<ImportedTiledMap>,
    inputs: &Inputs<'_>,
) -> Result<CookedArtifact> {
    let mut dependencies: Vec<_> = output.dependencies.iter().map(|d| d.uri.clone()).collect();
    dependencies.sort_unstable();
    dependencies.dedup();
    let mut dependency_fingerprints = Vec::with_capacity(dependencies.len());
    for uri in &dependencies {
        check_uri(uri)?;
        let input = inputs
            .get(uri.as_str())
            .ok_or_else(|| MapCookError::MissingDependency(uri.clone()))?;
        dependency_fingerprints.push(input.hash().to_owned());
    }
    let manifest = CookManifest {
        key,
        dependencies,
        dependency_fingerprints,
    };
    let cooker = MapCooker {
        manifest_hash: Some(manifest_hash(&manifest)?),
    };
    let context = CookContext {
        source: Some(uri.to_owned()),
    };
    let bytes = cooker.cook(&output.asset, &context)?;
    Ok(CookedArtifact { bytes, manifest })
}

/// Читает запись кэша или ypack без исходников и проверяет привязку манифеста.
///
/// # Errors
/// Возвращает [MapCookError] при подмене манифеста, несовместимости или повреждении.
pub fn decode_artifact(artifact: &CookedArtifact) -> Result<ImportedTiledMap> {
    let hash = manifest_hash(&artifact.manifest)?;
    decode::map(&artifact.bytes, Some(&hash))
}

pub(super) fn check_uri(uri: &str) -> Result<()> {
    limit("URI bytes", uri.len(), MAX_URI)?;
    if uri.is_empty() {
        return Err(Invalid("empty URI"));
    }
    Ok(())
}

pub(super) struct Input<'a> {
    pub bytes: &'a [u8],
    hash: OnceCell<String>,
}

impl Input<'_> {
    fn hash(&self) -> &str {
        self.hash.get_or_init(|| content_hash_blake3(self.bytes))
    }
}

pub(super) type Inputs<'a> = BTreeMap<&'a str, Input<'a>>;

pub(super) fn index_inputs<'a>(inputs: &[ImportSource<'a>]) -> Result<Inputs<'a>> {
    limit("dependency inputs", inputs.len(), 256)?;
    let mut index = BTreeMap::new();
    let mut total = 0usize;
    for input in inputs {
        check_uri(input.uri())?;
        total = total.saturating_add(input.bytes().len());
        limit("dependency bytes", total, MAX_INPUT_BYTES)?;
        if index
            .insert(
                input.uri(),
                Input {
                    bytes: input.bytes(),
                    hash: OnceCell::new(),
                },
            )
            .is_some()
        {
            return Err(MapCookError::DuplicateDependency(input.uri().to_owned()));
        }
    }
    Ok(index)
}

pub(super) fn bounded_limits(mut limits: TiledImportLimits) -> TiledImportLimits {
    limits.max_manifest_bytes = limits.max_manifest_bytes.min(MAX_DOCUMENT);
    limits.max_tilesets = limits.max_tilesets.min(MAX_TILESETS);
    limits.max_tileset_tiles = limits.max_tileset_tiles.min(65_536);
    limits.max_image_uri_bytes = limits.max_image_uri_bytes.min(MAX_URI);
    limits.max_visual_tile_layers = limits.max_visual_tile_layers.min(MAX_LAYERS);
    limits.max_object_layers = limits.max_object_layers.min(MAX_LAYERS);
    limits.max_objects_per_layer = limits
        .max_objects_per_layer
        .min(crate::MAX_TILED_LAYER_OBJECTS);
    limits.max_properties_per_object = limits.max_properties_per_object.min(MAX_OBJECT_PROPERTIES);
    limits
}

impl MapSelection<'_> {
    fn descriptor(self) -> ImporterDescriptor {
        match self {
            Self::Tiled | Self::Region(_) => TiledMapImporter::default().descriptor(),
            Self::Ldtk(_) => LdtkProjectImporter::default().descriptor(),
        }
    }

    fn import(
        self,
        source: ImportSource<'_>,
        inputs: &Inputs<'_>,
        limits: TiledImportLimits,
    ) -> Result<ImporterOutput<ImportedTiledMap>> {
        let limits = bounded_limits(limits);
        match self {
            Self::Tiled | Self::Region(_) => {
                let importer = TiledMapImporter::new(limits).map_err(MapCookError::Limits)?;
                let external: Vec<_> = inputs
                    .iter()
                    .map(|(uri, data)| ExternalTilesetBytes::new(uri, data.bytes))
                    .collect();
                if let Self::Region(region) = self {
                    importer.import_region_with_external_tilesets(source, region, &external)
                } else {
                    importer.import_map_with_external_tilesets(source, &external)
                }
            }
            Self::Ldtk(level) => {
                let importer = LdtkProjectImporter::new(limits).map_err(MapCookError::Limits)?;
                let external: Vec<_> = inputs
                    .iter()
                    .map(|(uri, data)| ExternalLdtkLevelBytes::new(uri, data.bytes))
                    .collect();
                importer.import_project_with_external_levels(source, level, &external)
            }
        }
        .map_err(MapCookError::Import)
    }

    pub(super) fn key(
        self,
        source: ImportSource<'_>,
        limits: TiledImportLimits,
    ) -> Result<CookKey> {
        let importer = self.descriptor();
        let cooker = MapCooker::default().identity();
        let mut options = content_hash_blake3(source.uri().as_bytes()).into_bytes();
        match self {
            Self::Tiled => options.push(0),
            Self::Region(window) => {
                options.push(1);
                for axis in window.origin {
                    options.extend(axis.to_le_bytes());
                }
                for axis in window.size {
                    options.extend(axis.to_le_bytes());
                }
            }
            Self::Ldtk(None) => options.push(2),
            Self::Ldtk(Some(level)) => {
                limit("level identifier bytes", level.len(), MAX_STRING)?;
                options.push(3);
                options.extend(content_hash_blake3(level.as_bytes()).as_bytes());
            }
        }
        // Destructure exhaustively so a new import option cannot silently alias an old key.
        let TiledImportLimits {
            max_manifest_bytes,
            max_width,
            max_height,
            max_tileset_tiles,
            max_tilesets,
            max_image_uri_bytes,
            max_layer_name_bytes,
            max_object_layers,
            max_objects_per_layer,
            max_visual_tile_layers,
            max_object_name_bytes,
            max_properties_per_object,
            max_property_string_bytes,
        } = limits;
        for value in [
            max_manifest_bytes,
            max_width as usize,
            max_height as usize,
            max_tileset_tiles as usize,
            max_tilesets,
            max_image_uri_bytes,
            max_layer_name_bytes,
            max_object_layers,
            max_objects_per_layer,
            max_visual_tile_layers,
            max_object_name_bytes,
            max_properties_per_object,
            max_property_string_bytes,
        ] {
            options.extend((value as u64).to_le_bytes());
        }
        Ok(CookKey {
            content_hash: content_hash_blake3(source.bytes()),
            importer_id: importer.id().to_owned(),
            importer_version: importer.version().to_owned(),
            cooker_id: cooker.id,
            cooker_version: cooker.version,
            options_hash: content_hash_blake3(&options),
            schema_version: MAP_COOK_SCHEMA,
        })
    }
}

// CookCache verifies the blob checksum. This stamp also binds the blob to the
// exact dependency list and key when sidecars are swapped or edited.
pub(super) fn manifest_hash(manifest: &CookManifest) -> Result<String> {
    let key = &manifest.key;
    if key.schema_version != MAP_COOK_SCHEMA {
        return Err(MapCookError::Schema(key.schema_version));
    }
    let cooker = MapCooker::default().identity();
    if key.cooker_id != cooker.id
        || key.cooker_version != cooker.version
        || ![MapSelection::Tiled, MapSelection::Ldtk(None)]
            .iter()
            .any(|kind| {
                let importer = kind.descriptor();
                key.importer_id == importer.id() && key.importer_version == importer.version()
            })
    {
        return Err(Invalid("incompatible importer or cooker"));
    }
    if !valid_hash(key.content_hash.as_bytes()) || !valid_hash(key.options_hash.as_bytes()) {
        return Err(Invalid("cache key fingerprint"));
    }
    let dependencies = &manifest.dependencies;
    limit(
        "manifest dependencies",
        dependencies.len(),
        MAX_TILESETS * 2,
    )?;
    if dependencies.len() != manifest.dependency_fingerprints.len()
        || dependencies.windows(2).any(|pair| pair[0] >= pair[1])
    {
        return Err(Invalid("dependency order or count"));
    }
    let mut stamp = key.relative_path().into_bytes();
    for (uri, hash) in dependencies.iter().zip(&manifest.dependency_fingerprints) {
        check_uri(uri)?;
        if !valid_hash(hash.as_bytes()) {
            return Err(Invalid("dependency fingerprint"));
        }
        stamp.extend((uri.len() as u32).to_le_bytes());
        stamp.extend(uri.as_bytes());
        stamp.extend(hash.as_bytes());
    }
    Ok(content_hash_blake3(&stamp))
}

fn lookup(cache: &CookCache, key: &CookKey) -> Result<Option<CookedArtifact>> {
    // The shared cache reads whole files. Preflight both files in the host-owned cache.
    let path = cache.root().join(key.relative_path());
    for (path, field, max) in [
        (
            path.with_extension("ycook.json"),
            "sidecar bytes",
            MAX_SIDECAR,
        ),
        (path, "artifact bytes", MAX_COOKED_MAP_BYTES),
    ] {
        match fs::metadata(&path) {
            Ok(meta) => limit(
                field,
                usize::try_from(meta.len()).unwrap_or(usize::MAX),
                max,
            )?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(source) => return Err(MapCookError::Cache(CookCacheError::Io { path, source })),
        }
    }
    cache.get(key).map_err(MapCookError::Cache)
}
