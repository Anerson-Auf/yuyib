//! Проверка готовых записей без кэша и экземпляров импортёров.

use yuyib_assets::{CookManifest, CookedArtifact, content_hash_blake3};

use super::{
    MAP_COOK_SCHEMA, MAP_COOKER_ID, MAX_TILESETS, MAX_URI, MapCookError, Result, decode, limit,
    valid_hash,
};
use crate::{ImportedTiledMap, TILED_ID, TILED_VERSION, layout};
use MapCookError::Invalid;

/// Читает запись кэша или ypack без исходников и проверяет привязку манифеста.
///
/// # Errors
/// Возвращает [`MapCookError`] при подмене манифеста, несовместимости или повреждении.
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

// CookCache verifies the blob checksum. This stamp also binds the blob to the
// exact dependency list and key when sidecars are swapped or edited.
pub(super) fn manifest_hash(manifest: &CookManifest) -> Result<String> {
    let key = &manifest.key;
    if key.schema_version != MAP_COOK_SCHEMA {
        return Err(MapCookError::Schema(key.schema_version));
    }
    let format = (key.importer_id.as_str(), key.importer_version.as_str());
    if key.cooker_id != MAP_COOKER_ID
        || key.cooker_version != env!("CARGO_PKG_VERSION")
        || !matches!(
            format,
            (TILED_ID, TILED_VERSION) | (layout::NAME, layout::VERSION)
        )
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
        let len = u32::try_from(uri.len()).map_err(|_| Invalid("URI length"))?;
        stamp.extend(len.to_le_bytes());
        stamp.extend(uri.as_bytes());
        stamp.extend(hash.as_bytes());
    }
    Ok(content_hash_blake3(&stamp))
}
