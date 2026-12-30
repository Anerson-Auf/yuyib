use std::{error::Error, fmt};

use yuyib_model::MeshSplitError;

use crate::{ImportedAsset, MeshSplitLimits, MeshSplitReport, NodeIndex};

#[cfg(test)]
mod tests;

/// Причина отказа до изменения импортированной модели.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StaticMeshSplitError {
    /// После пропусков в предпросмотре нельзя однозначно восстановить
    /// исходные адреса всех мешей по одной компактной модели.
    IncompleteImport {
        /// Число пропущенных примитивов в исходном отчёте.
        skipped: usize,
    },
    /// Для скелета требуется одновременно перенумеровать привязки вершин.
    Skin,
    /// Для морфинга требуется перенести дельты и проверить каналы весов.
    Morph,
    /// Узел указывает за пределы массива мешей.
    MissingMesh {
        /// Номер узла в сцене.
        node: NodeIndex,
        /// Недоступный индекс меша.
        mesh: usize,
    },
    /// Некорректная геометрия, превышение лимита либо нехватка памяти.
    Geometry(MeshSplitError),
}

impl fmt::Display for StaticMeshSplitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IncompleteImport { skipped } => write!(
                f,
                "static split requires a complete import, skipped {skipped} primitives"
            ),
            Self::Skin => f.write_str("static split does not remap skin bindings"),
            Self::Morph => f.write_str("static split does not remap morph targets"),
            Self::MissingMesh { node, mesh } => {
                write!(f, "node {} references missing mesh {mesh}", node.get())
            }
            Self::Geometry(error) => error.fmt(f),
        }
    }
}

impl Error for StaticMeshSplitError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        if let Self::Geometry(error) = self {
            Some(error)
        } else {
            None
        }
    }
}

impl ImportedAsset {
    #[doc = include_str!("split/guide.md")]
    pub fn split_static_primitives(
        &mut self,
        limits: MeshSplitLimits,
    ) -> Result<MeshSplitReport, StaticMeshSplitError> {
        self.validate_static_primitives()?;
        self.model
            .split_static_primitives(limits)
            .map_err(StaticMeshSplitError::Geometry)
    }

    pub(crate) fn validate_static_primitives(&self) -> Result<(), StaticMeshSplitError> {
        if !self.report.is_complete() {
            return Err(StaticMeshSplitError::IncompleteImport {
                skipped: self.report.skipped_primitive_count(),
            });
        }
        let scene = &self.scene;
        if !scene.skins.is_empty() || !scene.skinned_primitives.is_empty() {
            return Err(StaticMeshSplitError::Skin);
        }
        if !scene.morph_primitives.is_empty()
            || scene
                .animations
                .iter()
                .any(|clip| !clip.morph_tracks.is_empty())
        {
            return Err(StaticMeshSplitError::Morph);
        }
        for (index, node) in scene.nodes.iter().enumerate() {
            if node.skin.is_some() {
                return Err(StaticMeshSplitError::Skin);
            }
            if !node.morph_weights.is_empty() {
                return Err(StaticMeshSplitError::Morph);
            }
            if let Some(mesh) = node.mesh
                && mesh >= self.model.meshes().len()
            {
                return Err(StaticMeshSplitError::MissingMesh {
                    node: NodeIndex::new(index),
                    mesh,
                });
            }
        }
        Ok(())
    }
}
