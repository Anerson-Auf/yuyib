//! Разделение импорта исходника и чтения результата сборки до создания узлов.

use std::{io::Read, path::Path, sync::Arc};

use yuyib_assets::{
    ImportDiagnostic, ImportError as RegistryImportError, ImportSource, ImporterRegistry,
};
use yuyib_gltf::{
    GltfAssetImporter, ImportPolicy, ImportedAsset, MeshSplitReport, StaticSceneCookConfig,
    import_scene_bytes_cached_at,
};
use yuyib_tasks::{TaskPool, TaskPoolConfig};

use super::{GltfSceneLoad, GltfSceneLoadConfig, GltfSceneLoadError, GltfSceneLoadStartError};

pub(super) struct Decoded {
    pub asset: ImportedAsset,
    pub diagnostics: Vec<ImportDiagnostic>,
    pub layout: Option<MeshSplitReport>,
}

impl GltfSceneLoad {
    #[doc = include_str!("cooked_static.md")]
    pub fn start_cooked_static(
        path: impl AsRef<Path>,
        config: GltfSceneLoadConfig,
    ) -> Result<Self, GltfSceneLoadStartError> {
        let pool = worker_pool(config.workers)?;
        Self::start_cooked_static_on(path, config, pool)
    }

    /// Читает готовую статическую сцену на общем пуле приложения.
    ///
    /// # Errors
    ///
    /// Те же ограничения, что у [`Self::start_cooked_static`]. Заполненная
    /// очередь пула возвращает [`GltfSceneLoadStartError::Submit`].
    pub fn start_cooked_static_on(
        path: impl AsRef<Path>,
        config: GltfSceneLoadConfig,
        pool: Arc<TaskPool>,
    ) -> Result<Self, GltfSceneLoadStartError> {
        if config.cook_cache.is_some() {
            return Err(GltfSceneLoadStartError::CookedOption("with_cook_cache"));
        }
        if config.material_policy.is_some() {
            return Err(GltfSceneLoadStartError::CookedOption(
                "with_material_policy",
            ));
        }
        if config.import.policy != ImportPolicy::Strict {
            return Err(GltfSceneLoadStartError::CookedOption(
                "non-strict import policy",
            ));
        }
        let cooked = StaticSceneCookConfig {
            import: config.import.limits,
            max_bytes: config.importer_registry_limits.max_source_bytes,
            split: config.static_mesh_split.unwrap_or_default(),
        };
        Self::start_request(path.as_ref(), config, pool, Some(cooked))
    }
}

pub(super) fn worker_pool(
    workers: TaskPoolConfig,
) -> Result<Arc<TaskPool>, GltfSceneLoadStartError> {
    TaskPool::new(workers)
        .map(Arc::new)
        .map_err(GltfSceneLoadStartError::TaskPool)
}

pub(super) fn read(path: &Path, maximum: usize) -> Result<Vec<u8>, GltfSceneLoadError> {
    let read_error = |source| GltfSceneLoadError::Read {
        path: path.to_owned(),
        source,
    };
    let file = std::fs::File::open(path).map_err(read_error)?;
    let len = file.metadata().map_err(read_error)?.len();
    let actual = usize::try_from(len).unwrap_or(usize::MAX);
    let oversize = |actual| {
        GltfSceneLoadError::Import(RegistryImportError::SourceTooLarge { actual, maximum })
    };
    if actual > maximum {
        return Err(oversize(actual));
    }
    let mut bytes = Vec::new();
    // Файл может вырасти после чтения метаданных.
    file.take((maximum as u64).saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() > maximum {
        return Err(oversize(bytes.len()));
    }
    Ok(bytes)
}

pub(super) fn decode(
    config: &GltfSceneLoadConfig,
    cooked: Option<StaticSceneCookConfig>,
    path: &Path,
    asset_root: &Path,
    bytes: &[u8],
) -> Result<Decoded, GltfSceneLoadError> {
    if let Some(cooked) = cooked {
        let (asset, layout) = cooked
            .decode(bytes)
            .map_err(GltfSceneLoadError::StaticArtifact)?;
        return Ok(Decoded {
            asset,
            diagnostics: Vec::new(),
            layout: Some(layout),
        });
    }
    let (asset, diagnostics) = if let Some(cache) = config.cook_cache.as_ref() {
        let (imported, cache_hit) =
            import_scene_bytes_cached_at(bytes, asset_root, config.import, cache)
                .map_err(|error| GltfSceneLoadError::Cook(error.to_string()))?;
        let mut diagnostics = Vec::new();
        if cache_hit {
            diagnostics.push(ImportDiagnostic {
                code: "gltf-cook-cache-hit".to_owned(),
                message: "loaded ImportedAsset from disk cook cache (parse skipped; deps verified)"
                    .to_owned(),
                severity: yuyib_assets::ImportDiagnosticSeverity::Info,
            });
        }
        (imported, diagnostics)
    } else {
        let mut registry = ImporterRegistry::<ImportedAsset>::new(config.importer_registry_limits)
            .map_err(GltfSceneLoadError::ImporterRegistryConfig)?;
        registry
            .register(GltfAssetImporter::new(config.import))
            .map_err(GltfSceneLoadError::RegisterImporter)?;
        let imported_result = registry
            .import(ImportSource::new(path.to_string_lossy().as_ref(), bytes))
            .map_err(GltfSceneLoadError::Import)?;
        (imported_result.asset, imported_result.diagnostics)
    };
    Ok(Decoded {
        asset,
        diagnostics,
        layout: None,
    })
}
