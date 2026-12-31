//! Versioned bincode cook-cache support for imported glTF assets.

mod blob;
mod static_scene;

pub use static_scene::StaticSceneCookConfig;

use std::{error::Error, path::Path};

use crate::{
    ImportError, ImportOptions, ImportPolicy, ImportedAsset, discover_external_dependencies,
    external_dependencies, import_document, import_scene_bytes_embedded, load_uri_buffer,
};
use yuyib_assets::{
    CookCache, CookCacheError, CookError, CookKey, CookManifest, CookedArtifact, CookerIdentity,
    ImportDependency, ImportDependencyKind, content_hash_blake3, options_hash_blake3,
};

/// Версия формата блока и ключа кэша glTF.
pub const GLTF_IMPORTED_COOK_SCHEMA: u32 = 2;
/// Stable identifier for the glTF imported-asset cooker.
pub const GLTF_IMPORTED_COOKER_ID: &str = "yuyib.gltf.imported";

// Оба состояния отделены от отпечатков реальных файлов с префиксом blake3.
const MISSING_IMAGE: &str = "missing-image";
const UNRESOLVED_IMAGE: &str = "unresolved-image";

/// Returns the stable identity used for imported glTF cook-cache entries.
#[must_use]
pub fn gltf_imported_cooker_identity() -> CookerIdentity {
    CookerIdentity::new(GLTF_IMPORTED_COOKER_ID, env!("CARGO_PKG_VERSION"))
}

/// Returns a stable textual fingerprint for the complete import configuration.
#[must_use]
pub fn import_options_fingerprint(options: &ImportOptions) -> String {
    let limits = options.limits;
    let policy = match options.policy {
        ImportPolicy::Strict => "strict",
        ImportPolicy::StaticPreview => "static-preview",
        ImportPolicy::Skeletal => "skeletal",
        ImportPolicy::SkeletalPreview => "skeletal-preview",
    };
    format!(
        "policy={policy};max_buffer_bytes={};max_vertices={};max_indices={};\
         max_embedded_image_bytes={};max_skin_joints={};max_animation_keyframes={}",
        limits.max_buffer_bytes,
        limits.max_vertices,
        limits.max_indices,
        limits.max_embedded_image_bytes,
        limits.max_skin_joints,
        limits.max_animation_keyframes,
    )
}

/// Кодирует модель, сцену и полный отчёт об импорте в одном блоке.
///
/// # Errors
///
/// [`CookError::Encode`] при превышении лимита отчёта, недопустимых
/// исходных индексах или ошибке сериализации.
pub fn encode_imported_asset(asset: &ImportedAsset) -> Result<Vec<u8>, CookError> {
    blob::encode(asset)
}

/// Читает модель, сцену и исходные номера пропущенных примитивов.
///
/// # Errors
///
/// [`CookError::SchemaMismatch`] для другой схемы, [`CookError::Decode`]
/// для повреждённой структуры, неверной топологии или превышения лимита.
pub fn decode_imported_asset(bytes: &[u8]) -> Result<ImportedAsset, CookError> {
    blob::decode(bytes)
}

/// Builds the deterministic cache key for glTF source bytes and import options.
///
/// External buffer/image files are **not** folded into this key. Path-aware
/// cookers keep the source-only key so an unchanged document can hit without
/// re-parsing, then re-check [`CookManifest::dependency_fingerprints`].
#[must_use]
pub fn cook_key_for_gltf_source(source_bytes: &[u8], options: &ImportOptions) -> CookKey {
    let identity = gltf_imported_cooker_identity();
    CookKey {
        content_hash: content_hash_blake3(source_bytes),
        importer_id: "yuyib.gltf".to_owned(),
        importer_version: env!("CARGO_PKG_VERSION").to_owned(),
        cooker_id: identity.id,
        cooker_version: identity.version,
        options_hash: options_hash_blake3(&import_options_fingerprint(options)),
        schema_version: GLTF_IMPORTED_COOK_SCHEMA,
    }
}

/// Fingerprints external glTF dependencies relative to `base_path`.
///
/// Required buffer URIs must resolve; optional image URIs may be missing and
/// then fingerprint as a stable sentinel so appearance later still misses.
///
/// # Errors
///
/// Returns [`ImportError`] when the document cannot be probed or a required
/// dependency cannot be read safely under `base_path`.
pub fn fingerprint_gltf_dependencies(
    source_bytes: &[u8],
    base_path: &Path,
) -> Result<(Vec<String>, Vec<String>), ImportError> {
    fingerprint_dependencies(discover_external_dependencies(source_bytes)?, base_path)
}

fn fingerprint_dependencies(
    dependencies: Vec<ImportDependency>,
    base_path: &Path,
) -> Result<(Vec<String>, Vec<String>), ImportError> {
    let base = std::fs::canonicalize(base_path).map_err(|source| ImportError::ReadBasePath {
        path: base_path.to_owned(),
        source,
    })?;
    let mut uris = Vec::with_capacity(dependencies.len());
    let mut fingerprints = Vec::with_capacity(dependencies.len());
    for dependency in dependencies {
        let token = match load_uri_buffer(&dependency.uri, &base) {
            Ok(bytes) => content_hash_blake3(&bytes),
            Err(ImportError::ReadBuffer { .. })
                if dependency.kind == ImportDependencyKind::Optional =>
            {
                MISSING_IMAGE.to_owned()
            }
            Err(error) => return Err(error),
        };
        uris.push(dependency.uri);
        fingerprints.push(token);
    }
    Ok((uris, fingerprints))
}

/// Returns true when every recorded dependency fingerprint still matches disk.
///
/// # Errors
///
/// Returns [`ImportError`] for unsafe paths or I/O while re-reading required
/// dependencies.
pub fn dependency_fingerprints_match(
    uris: &[String],
    fingerprints: &[String],
    base_path: &Path,
) -> Result<bool, ImportError> {
    if uris.len() != fingerprints.len() || fingerprints.iter().any(|f| f == UNRESOLVED_IMAGE) {
        return Ok(false);
    }
    if uris.is_empty() {
        return Ok(true);
    }
    let base = std::fs::canonicalize(base_path).map_err(|source| ImportError::ReadBasePath {
        path: base_path.to_owned(),
        source,
    })?;
    for (uri, expected) in uris.iter().zip(fingerprints.iter()) {
        let actual = match load_uri_buffer(uri, &base) {
            Ok(bytes) => content_hash_blake3(&bytes),
            Err(ImportError::ReadBuffer { .. }) => MISSING_IMAGE.to_owned(),
            Err(error) => return Err(error),
        };
        if actual != *expected {
            return Ok(false);
        }
    }
    Ok(true)
}

#[doc = include_str!("cook/guide.md")]
pub fn import_scene_bytes_cached(
    source_bytes: &[u8],
    options: ImportOptions,
    cache: &CookCache,
) -> Result<(ImportedAsset, bool), Box<dyn Error + Send + Sync>> {
    let key = cook_key_for_gltf_source(source_bytes, &options);
    if let Some(hit) = cache.get(&key)? {
        if hit
            .manifest
            .dependency_fingerprints
            .iter()
            .all(|f| f == UNRESOLVED_IMAGE)
        {
            return Ok((decode_imported_asset(&hit.bytes)?, true));
        }
        // Запись с путём могла включить внешний буфер. Сохраняем её для
        // следующей проверки файлов и применяем правила байтового импорта.
        drop(hit);
        let asset = import_scene_bytes_embedded(source_bytes, options).map_err(cook_error)?;
        return Ok((asset, false));
    }

    let gltf = gltf::Gltf::from_slice(source_bytes)
        .map_err(ImportError::Parse)
        .map_err(cook_error)?;
    let asset = import_document(&gltf, None, options).map_err(cook_error)?;
    let (dependencies, dependency_fingerprints) = external_dependencies(&gltf.document)
        .into_iter()
        .map(|dependency| (dependency.uri, UNRESOLVED_IMAGE.to_owned()))
        .unzip();
    drop(gltf);
    let manifest = CookManifest {
        key,
        dependency_fingerprints,
        dependencies,
    };
    cache.put(&CookedArtifact {
        bytes: encode_imported_asset(&asset).map_err(cook_error)?,
        manifest,
    })?;
    Ok((asset, false))
}

fn cook_error(error: impl std::fmt::Display) -> CookCacheError {
    CookCacheError::Cook(error.to_string())
}

/// Импортирует glTF с зависимостями относительно `base_path` и возвращает
/// модель, сцену и полный отчёт. Второй результат отмечает попадание в кэш.
///
/// Ключ совпадает с [`import_scene_bytes_cached`]. Перед повторным использованием
/// сверяются отпечатки внешних файлов. Изменение буфера или изображения
/// приводит к пересборке записи без изменения ключа.
///
/// # Errors
///
/// [`ImportError`] при отказе импорта или чтения зависимостей, [`CookError`]
/// при ошибке формата блока и [`CookCacheError`] при ошибке дискового кэша.
pub fn import_scene_bytes_cached_at(
    source_bytes: &[u8],
    base_path: &Path,
    options: ImportOptions,
    cache: &CookCache,
) -> Result<(ImportedAsset, bool), Box<dyn Error + Send + Sync>> {
    let key = cook_key_for_gltf_source(source_bytes, &options);
    if let Some(hit) = cache.get(&key)? {
        let fresh = dependency_fingerprints_match(
            &hit.manifest.dependencies,
            &hit.manifest.dependency_fingerprints,
            base_path,
        )?;
        if fresh {
            return Ok((decode_imported_asset(&hit.bytes)?, true));
        }
    }

    let gltf = gltf::Gltf::from_slice(source_bytes).map_err(ImportError::Parse)?;
    let (uris, fingerprints) =
        fingerprint_dependencies(external_dependencies(&gltf.document), base_path)?;
    let asset = import_document(&gltf, Some(base_path), options)?;
    drop(gltf);
    let bytes = encode_imported_asset(&asset)?;
    let artifact = CookedArtifact {
        bytes,
        manifest: CookManifest {
            key,
            dependencies: uris,
            dependency_fingerprints: fingerprints,
        },
    };
    cache.put(&artifact)?;
    Ok((asset, false))
}

#[cfg(test)]
mod tests;
