//! Схема 2. Заголовок, записи пропусков в порядке исходного файла, модель и сцена.

use bincode::Options;
use gltf::mesh::Mode;
use yuyib_assets::CookError;

use super::GLTF_IMPORTED_COOK_SCHEMA;
use crate::{ImportReport, ImportedAsset, SkippedPrimitive};

#[cfg(test)]
mod tests;

const HEADER_BYTES: usize = 4 + 4 + 8;
const ENTRY_BYTES: usize = 4 + 4 + 1;
const MAX_SKIPPED: usize = 1 << 20;
const LIMIT_ERROR: &str = "more than 1048576 skipped glTF primitives";

// Номера из glTF 2.0. Дискриминанты Rust начинаются с другого значения.
fn mode_tag(mode: Mode) -> Result<u8, CookError> {
    match mode {
        Mode::Points => Ok(0),
        Mode::Lines => Ok(1),
        Mode::LineLoop => Ok(2),
        Mode::LineStrip => Ok(3),
        Mode::Triangles => Err(CookError::Encode("cannot skip triangles".into())),
        Mode::TriangleStrip => Ok(5),
        Mode::TriangleFan => Ok(6),
    }
}

fn skipped_mode(tag: u8) -> Result<Mode, CookError> {
    match tag {
        0 => Ok(Mode::Points),
        1 => Ok(Mode::Lines),
        2 => Ok(Mode::LineLoop),
        3 => Ok(Mode::LineStrip),
        5 => Ok(Mode::TriangleStrip),
        6 => Ok(Mode::TriangleFan),
        _ => Err(CookError::Decode(format!(
            "invalid skipped glTF mode {tag}"
        ))),
    }
}

fn source_index(index: usize) -> Result<[u8; 4], CookError> {
    u32::try_from(index)
        .map(u32::to_le_bytes)
        .map_err(|_| CookError::Encode("glTF source index exceeds u32".into()))
}

pub(super) fn encode(asset: &ImportedAsset) -> Result<Vec<u8>, CookError> {
    encode_prefixed(asset, 0, usize::MAX)
}

// Сборщик готовых частей заполняет начало того же буфера без второй копии сцены.
pub(super) fn encode_prefixed(
    asset: &ImportedAsset,
    prefix: usize,
    maximum: usize,
) -> Result<Vec<u8>, CookError> {
    let count = asset.report.skipped_primitive_count();
    if count > MAX_SKIPPED {
        return Err(CookError::Encode(LIMIT_ERROR.into()));
    }

    // Пишем в один буфер без копии модели и промежуточного массива отчёта.
    let payload = (&asset.model, &asset.scene);
    let payload_len =
        bincode::serialized_size(&payload).map_err(|error| CookError::Encode(error.to_string()))?;
    let size = usize::try_from(payload_len)
        .ok()
        .and_then(|len| len.checked_add(HEADER_BYTES + count * ENTRY_BYTES))
        .and_then(|len| len.checked_add(prefix))
        .ok_or_else(|| CookError::Encode("glTF cook size overflow".into()))?;
    if size > maximum {
        return Err(CookError::Encode(format!(
            "cooked scene requires {size} bytes, limit {maximum}"
        )));
    }
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size)
        .map_err(|error| CookError::Encode(error.to_string()))?;
    bytes.resize(prefix, 0);
    bytes.extend(GLTF_IMPORTED_COOK_SCHEMA.to_le_bytes());
    bytes.extend(source_index(count)?);
    bytes.extend(payload_len.to_le_bytes());
    for entry in asset.report.skipped_primitives() {
        bytes.extend(source_index(entry.mesh())?);
        bytes.extend(source_index(entry.primitive())?);
        bytes.push(mode_tag(entry.mode())?);
    }
    bincode::serialize_into(&mut bytes, &payload)
        .map_err(|error| CookError::Encode(error.to_string()))?;
    Ok(bytes)
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Result<[u8; N], CookError> {
    let (value, rest) = bytes
        .split_first_chunk::<N>()
        .ok_or_else(|| CookError::Decode("truncated glTF cook data".into()))?;
    *bytes = rest;
    Ok(*value)
}

fn read_entry(row: &[u8; ENTRY_BYTES]) -> Result<SkippedPrimitive, CookError> {
    let mut bytes = row.as_slice();
    Ok(SkippedPrimitive {
        mesh: u32::from_le_bytes(take(&mut bytes)?) as usize,
        primitive: u32::from_le_bytes(take(&mut bytes)?) as usize,
        mode: skipped_mode(take::<1>(&mut bytes)?[0])?,
    })
}

pub(super) fn decode(mut bytes: &[u8]) -> Result<ImportedAsset, CookError> {
    let schema = u32::from_le_bytes(take(&mut bytes)?);
    if schema != GLTF_IMPORTED_COOK_SCHEMA {
        return Err(CookError::SchemaMismatch {
            found: schema,
            expected: GLTF_IMPORTED_COOK_SCHEMA,
        });
    }
    let count = u32::from_le_bytes(take(&mut bytes)?) as usize;
    if count > MAX_SKIPPED {
        return Err(CookError::Decode(LIMIT_ERROR.into()));
    }
    let payload_len = u64::from_le_bytes(take(&mut bytes)?);
    let (report, payload) = bytes
        .split_at_checked(count * ENTRY_BYTES)
        .ok_or_else(|| CookError::Decode("truncated glTF import report".into()))?;
    if payload.len() as u64 != payload_len {
        return Err(CookError::Decode("glTF cook length mismatch".into()));
    }

    // До выделения памяти проверяем даже последнюю запись. Меш с одними
    // пропусками не попадает в модель, поэтому индексы здесь исходные.
    let entries = report.as_chunks::<ENTRY_BYTES>().0.iter().map(read_entry);
    let mut previous = None;
    for entry in entries.clone() {
        let entry = entry?;
        let key = (entry.mesh(), entry.primitive());
        if previous.is_some_and(|last| last >= key) {
            return Err(CookError::Decode("unordered glTF import report".into()));
        }
        previous = Some(key);
    }

    let (model, scene) = bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .reject_trailing_bytes()
        .deserialize(payload)
        .map_err(|error| CookError::Decode(error.to_string()))?;
    let mut primitives = Vec::new();
    primitives
        .try_reserve_exact(count)
        .map_err(|error| CookError::Decode(error.to_string()))?;
    for entry in entries {
        primitives.push(entry?);
    }
    Ok(ImportedAsset {
        model,
        scene,
        report: ImportReport { primitives },
    })
}
