//! Самодостаточная статическая сцена с подготовленной картой примитивов.

mod hierarchy;

use yuyib_assets::{CookError, ImporterRegistryLimits, content_hash_blake3};
use yuyib_model::{MeshSplitSource, ModelMaterialPolicy};

use super::blob;
use crate::{
    ImportLimits, ImportOptions, ImportPolicy, ImportedAsset, MeshSplitLimits, MeshSplitReport,
    import_scene_bytes_embedded,
};

#[cfg(test)]
mod tests;

const MAGIC: &[u8; 4] = b"Y3SP";
const SCHEMA: u32 = 1;
const HASH_LEN: usize = b"blake3:".len() + 64;
const COUNT_OFFSET: usize = 8 + HASH_LEN;
const HEADER: usize = COUNT_OFFSET + 4;
const ROW: usize = 3 * 4;
const MAX_SOURCES: usize = 1 << 20;

#[doc = include_str!("static_scene/guide.md")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StaticSceneCookConfig {
    /// Верхняя граница размера исходного файла и готового результата по отдельности.
    pub max_bytes: usize,
    /// Лимиты строгого импорта исходного документа.
    pub import: ImportLimits,
    /// Лимиты исходной и готовой геометрии, в том числе одной части.
    pub split: MeshSplitLimits,
}

impl Default for StaticSceneCookConfig {
    fn default() -> Self {
        Self {
            max_bytes: ImporterRegistryLimits::default().max_source_bytes,
            import: ImportLimits::default(),
            split: MeshSplitLimits::default(),
        }
    }
}

impl StaticSceneCookConfig {
    /// Применяет правила к исходным адресам, делит меши и записывает части вместе с моделью.
    ///
    /// # Errors
    ///
    /// [`CookError::Encode`] при внешних зависимостях, неполном импорте, ошибке
    /// материала, превышении бюджета или ошибке записи.
    pub fn cook(
        &self,
        source: &[u8],
        policy: Option<&ModelMaterialPolicy>,
    ) -> Result<Vec<u8>, CookError> {
        if source.len() > self.max_bytes {
            return Err(CookError::Encode(format!(
                "source requires {} bytes, limit {}",
                source.len(),
                self.max_bytes
            )));
        }
        let options = ImportOptions {
            limits: self.import,
            policy: ImportPolicy::Strict,
        };
        let mut asset = import_scene_bytes_embedded(source, options).map_err(encode_error)?;
        self.validate_static(&asset).map_err(CookError::Encode)?;
        let count = asset
            .model
            .meshes()
            .iter()
            .map(|mesh| mesh.primitives().len())
            .sum::<usize>();
        if count > MAX_SOURCES {
            return Err(CookError::Encode(format!(
                "more than {MAX_SOURCES} source primitives"
            )));
        }
        if let Some(policy) = policy {
            policy.apply(&mut asset.model).map_err(encode_error)?;
        }
        let report = asset
            .split_static_primitives(self.limits())
            .map_err(encode_error)?;
        debug_assert_eq!(count, report.sources().len());
        let prefix = HEADER + count * ROW;
        let mut bytes = blob::encode_prefixed(&asset, prefix, self.max_bytes)?;
        bytes[..4].copy_from_slice(MAGIC);
        bytes[4..8].copy_from_slice(&SCHEMA.to_le_bytes());
        bytes[COUNT_OFFSET..HEADER].copy_from_slice(&word(count)?);
        let rows = bytes[HEADER..prefix].as_chunks_mut::<ROW>().0;
        for (row, entry) in rows.iter_mut().zip(report.sources()) {
            row[..4].copy_from_slice(&word(entry.vertices)?);
            row[4..8].copy_from_slice(&word(entry.retained)?);
            row[8..].copy_from_slice(&word(entry.parts)?);
        }
        let hash = content_hash_blake3(&bytes[COUNT_OFFSET..]);
        bytes[8..COUNT_OFFSET].copy_from_slice(hash.as_bytes());
        Ok(bytes)
    }

    /// Проверяет файл сборки и восстанавливает отчёт без исходника и разбиения.
    ///
    /// # Errors
    ///
    /// [`CookError::SchemaMismatch`] для другой версии, [`CookError::Decode`]
    /// при нарушении целостности, несовместимой разметке или превышении лимита.
    pub fn decode(&self, bytes: &[u8]) -> Result<(ImportedAsset, MeshSplitReport), CookError> {
        if bytes.len() > self.max_bytes {
            return Err(CookError::Decode(format!(
                "cooked scene requires {} bytes, limit {}",
                bytes.len(),
                self.max_bytes
            )));
        }
        let Some((header, body)) = bytes.split_first_chunk::<HEADER>() else {
            return Err(CookError::Decode("truncated static scene".into()));
        };
        if &header[..4] != MAGIC {
            return Err(CookError::Decode("invalid static scene signature".into()));
        }
        let schema = read_word(&header[4..8]);
        if schema != SCHEMA {
            return Err(CookError::SchemaMismatch {
                found: schema,
                expected: SCHEMA,
            });
        }
        let count = read_word(&header[COUNT_OFFSET..]) as usize;
        if count == 0 || count > MAX_SOURCES || count > self.split.max_parts {
            return Err(CookError::Decode(format!(
                "invalid source primitive count {count}, max_parts {}, format limit {MAX_SOURCES}",
                self.split.max_parts
            )));
        }
        let (table, payload) = body
            .split_at_checked(count * ROW)
            .ok_or_else(|| CookError::Decode("truncated static scene layout".into()))?;
        if content_hash_blake3(&bytes[COUNT_OFFSET..]).as_bytes() != &header[8..COUNT_OFFSET] {
            return Err(CookError::Decode("static scene checksum mismatch".into()));
        }
        let limits = self.limits();
        let layout = read_layout(table, limits)?;
        let asset = blob::decode(payload)?;
        self.validate_static(&asset).map_err(CookError::Decode)?;
        let report = MeshSplitReport::from_cooked_layout(&asset.model, &layout, limits)
            .map_err(|error| CookError::Decode(error.to_string()))?;
        Ok((asset, report))
    }

    fn limits(&self) -> MeshSplitLimits {
        MeshSplitLimits {
            max_source_vertices: self.split.max_source_vertices.min(self.import.max_vertices),
            max_indices: self.split.max_indices.min(self.import.max_indices),
            max_output_bytes: self.split.max_output_bytes.min(self.max_bytes),
            ..self.split
        }
    }

    fn validate_static(&self, asset: &ImportedAsset) -> Result<(), String> {
        asset
            .validate_static_primitives()
            .map_err(|error| error.to_string())?;
        if !asset.scene.animations().is_empty() {
            return Err("static scene cannot contain animation".into());
        }
        hierarchy::validate(&asset.scene)?;
        let mut remaining = self.import.max_embedded_image_bytes;
        for texture in asset.model.textures() {
            let Some((_, image)) = texture.encoded() else {
                return Err("static scene requires embedded images".into());
            };
            remaining = remaining.checked_sub(image.len()).ok_or_else(|| {
                format!(
                    "embedded images exceed {} bytes",
                    self.import.max_embedded_image_bytes
                )
            })?;
        }
        Ok(())
    }
}

fn encode_error(error: impl std::fmt::Display) -> CookError {
    CookError::Encode(error.to_string())
}

fn word(value: usize) -> Result<[u8; 4], CookError> {
    u32::try_from(value)
        .map(u32::to_le_bytes)
        .map_err(encode_error)
}

fn read_word(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

fn read_layout(table: &[u8], limits: MeshSplitLimits) -> Result<Vec<MeshSplitSource>, CookError> {
    let rows = table.as_chunks::<ROW>().0;
    let mut layout = Vec::new();
    layout
        .try_reserve_exact(rows.len())
        .map_err(|e| CookError::Decode(e.to_string()))?;
    let mut parts = limits.max_parts;
    let mut vertices = limits.max_source_vertices;
    for (index, row) in rows.iter().enumerate() {
        let entry = MeshSplitSource {
            vertices: read_word(&row[..4]) as usize,
            retained: read_word(&row[4..8]) as usize,
            parts: read_word(&row[8..]) as usize,
        };
        if entry.parts == 0 || entry.retained == 0 || entry.retained > entry.vertices {
            return Err(CookError::Decode(format!(
                "invalid split layout at source {index}"
            )));
        }
        if entry.parts > limits.max_parts_per_primitive {
            return Err(CookError::Decode(format!(
                "source {index} requires {} parts, max_parts_per_primitive {}",
                entry.parts, limits.max_parts_per_primitive
            )));
        }
        parts = parts.checked_sub(entry.parts).ok_or_else(|| {
            CookError::Decode(format!(
                "source {index} exceeds max_parts {}",
                limits.max_parts
            ))
        })?;
        vertices = vertices.checked_sub(entry.vertices).ok_or_else(|| {
            CookError::Decode(format!(
                "source {index} exceeds max_source_vertices {}",
                limits.max_source_vertices
            ))
        })?;
        layout.push(entry);
    }
    Ok(layout)
}
