//! One ordinary `YPack` entry. Its checked payload starts with the directory
//! fingerprint so swapping an outer manifest cannot retarget the edits.

use super::{ChunkEditError, ChunkEdits, Key, Result, Row, SOLID, Source, check_limit};
use crate::cook::{
    HASH_LEN,
    chunks::{HEADER, index::Entry},
    decode::unpack_cell,
};
use serde::Deserialize;
use std::io::{Read, Seek, SeekFrom};
use yuyib_assets::{
    CookKey, CookManifest, CookedArtifact, YPACK_FORMAT_ID, YPACK_FORMAT_VERSION, YPACK_MAGIC,
    YPackEntry, YPackError, content_hash_blake3, encode_ypack,
};

use ChunkEditError::Invalid;

/// Версия записей `yuyib.tiled.chunk_edits` в отдельном `YPack`.
pub const EDIT_SCHEMA: u32 = 1;
/// Предел индекса сохранения с единственной записью.
pub const MAX_EDIT_INDEX_BYTES: usize = 2048;

const ID: &str = "yuyib.tiled.chunk_edits";
pub(in crate::cook) const RECORD: usize = 16;
// The documented row and scratch budgets also cover the in-memory representation.
const _: () = assert!(size_of::<Row>() == RECORD);

// Reuse the chunk reader's strict entry schema. The general container accepts
// unknown keys and defaults missing dependency fingerprints for legacy files.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EditIndex {
    format: String,
    format_version: u32,
    entries: [Entry; 1],
}

fn manifest(content_hash: String, directory: &str) -> CookManifest {
    CookManifest {
        key: CookKey {
            content_hash,
            importer_id: ID.into(),
            importer_version: "1".into(),
            cooker_id: ID.into(),
            cooker_version: "1".into(),
            options_hash: directory.to_owned(),
            schema_version: EDIT_SCHEMA,
        },
        dependencies: Vec::new(),
        dependency_fingerprints: Vec::new(),
    }
}

impl ChunkEdits {
    /// Верхняя граница файла сохранения для лимитов данного набора.
    #[must_use]
    pub fn max_encoded_bytes(&self) -> usize {
        HEADER + MAX_EDIT_INDEX_BYTES + HASH_LEN + self.limits.max_edits * RECORD
    }

    /// Единственная запись отдельного сохранения. Хост может передать её
    /// в [`yuyib_assets::write_ypack`] для атомарной публикации по своему пути.
    #[must_use]
    pub fn entry(&self) -> YPackEntry {
        let mut bytes = Vec::with_capacity(HASH_LEN + self.len() * RECORD);
        bytes.extend(self.map_id().as_bytes());
        self.append_rows(&mut bytes);
        let manifest = manifest(content_hash_blake3(&bytes), self.map_id());
        YPackEntry {
            relative_path: manifest.key.relative_path(),
            artifact: CookedArtifact { manifest, bytes },
        }
    }

    pub(in crate::cook) fn append_rows(&self, bytes: &mut Vec<u8>) {
        for row in &self.rows {
            bytes.extend(row.key.x.to_le_bytes());
            bytes.extend(row.key.y.to_le_bytes());
            bytes.extend(row.key.layer.to_le_bytes());
            bytes.extend(row.code.to_le_bytes());
        }
    }

    /// Кодирует весь набор в отдельный `YPack` без доступа к диску.
    ///
    /// # Errors
    /// Ошибка кодирования контейнера или превышение бюджета индекса.
    pub fn encode(&self) -> Result<Vec<u8>> {
        let bytes = encode_ypack(&[self.entry()])?;
        self.preflight(&bytes, bytes.len())?;
        Ok(bytes)
    }

    /// Читает отдельное сохранение с начала файла. Сначала проверяет
    /// размер файла, индекс и число записей по заголовку.
    ///
    /// # Errors
    /// Ошибки ввода или [`Self::restore`]. Старый набор остаётся целым.
    pub fn read_from(&mut self, mut reader: impl Read + Seek) -> Result<()> {
        let size = usize::try_from(reader.seek(SeekFrom::End(0))?).unwrap_or(usize::MAX);
        check_limit("save bytes", size, self.max_encoded_bytes())?;
        if size < HEADER {
            return Err(Invalid("truncated edit header"));
        }
        reader.rewind()?;
        let mut header = [0; HEADER];
        reader.read_exact(&mut header)?;
        let payload = self.preflight(&header, size)?;
        let mut index = vec![0; size - HEADER - payload];
        reader.read_exact(&mut index)?;
        let hash = self.check_index(&index, payload)?;
        drop(index);
        let mut data = vec![0; payload];
        reader.read_exact(&mut data)?;
        if reader.read(&mut [0])? != 0 {
            return Err(Invalid("edit file grew while reading"));
        }
        self.decode(&data, &hash)
    }

    /// Заменяет весь набор сохранением от той же подготовленной карты.
    /// При успешном чтении записи относятся к текущему открытию карты.
    ///
    /// # Errors
    /// Отвергает чужую карту, лишние или повреждённые записи, превышение
    /// бюджетов и несовместимую версию. При ошибке набор не меняется.
    pub fn restore(&mut self, bytes: &[u8]) -> Result<()> {
        let payload = self.preflight(bytes, bytes.len())?;
        let (prefix, data) = bytes.split_at(bytes.len() - payload);
        let hash = self.check_index(&prefix[HEADER..], payload)?;
        self.decode(data, &hash)
    }

    fn preflight(&self, bytes: &[u8], len: usize) -> Result<usize> {
        check_limit("save bytes", len, self.max_encoded_bytes())?;
        let header = bytes
            .first_chunk::<HEADER>()
            .ok_or(Invalid("truncated edit header"))?;
        if &header[..4] != YPACK_MAGIC || header[4..8] != YPACK_FORMAT_VERSION.to_le_bytes() {
            return Err(Invalid("expected a version-one edit pack"));
        }
        let index =
            u32::from_le_bytes(header[8..].try_into().expect("fixed index length")) as usize;
        check_limit("index bytes", index, MAX_EDIT_INDEX_BYTES)?;
        let payload = len
            .checked_sub(HEADER + index)
            .ok_or(Invalid("truncated edit index"))?;
        let rows = payload
            .checked_sub(HASH_LEN)
            .ok_or(Invalid("missing map fingerprint"))?;
        if !rows.is_multiple_of(RECORD) {
            return Err(Invalid("incomplete edit record"));
        }
        check_limit("edits", rows / RECORD, self.limits.max_edits)?;
        Ok(payload)
    }

    fn check_index(&self, bytes: &[u8], payload: usize) -> Result<String> {
        let index: EditIndex = serde_json::from_slice(bytes)
            .map_err(|e| YPackError::Format(format!("invalid edit index: {e}")))?;
        if index.format != YPACK_FORMAT_ID || index.format_version != YPACK_FORMAT_VERSION {
            return Err(Invalid("incompatible edit index"));
        }
        let [entry] = index.entries;
        if entry.artifact_schema_version != EDIT_SCHEMA {
            return Err(ChunkEditError::Schema(entry.artifact_schema_version));
        }
        let (record, meta) = entry
            .split(0)
            .map_err(|_| Invalid("invalid edit path, hash or length"))?;
        if record.offset != 0 || record.len != payload {
            return Err(Invalid("edit record must span the entire payload"));
        }
        if meta.key.options_hash != self.map_id() {
            return Err(ChunkEditError::WrongMap);
        }
        if meta != manifest(record.hash.clone(), self.map_id()) {
            return Err(Invalid("unexpected edit manifest"));
        }
        Ok(record.hash)
    }

    fn decode(&mut self, data: &[u8], hash: &str) -> Result<()> {
        if content_hash_blake3(data) != hash {
            return Err(Invalid("edit payload checksum mismatch"));
        }
        let (directory, records) = data.split_at(HASH_LEN);
        if directory != self.map_id().as_bytes() {
            return Err(ChunkEditError::WrongMap);
        }
        self.restore_rows(records)
    }

    pub(in crate::cook) fn restore_rows(&mut self, records: &[u8]) -> Result<()> {
        if !records.len().is_multiple_of(RECORD) {
            return Err(Invalid("incomplete edit record"));
        }
        check_limit("edits", records.len() / RECORD, self.limits.max_edits)?;
        let mut rows = Vec::with_capacity(records.len() / RECORD);
        let mut previous = None;
        for data in records.as_chunks::<RECORD>().0 {
            let row = self.target.0.read_row(data)?;
            if previous == Some(row.key) {
                return Err(row.key.duplicate());
            }
            if previous.is_some_and(|key| key > row.key) {
                return Err(Invalid("unordered edit records"));
            }
            previous = Some(row.key);
            rows.push(row);
        }
        self.rows = rows;
        Ok(())
    }
}

impl Source {
    fn read_row(&self, data: &[u8; RECORD]) -> Result<Row> {
        let &[x, y, layer, code] = data.as_chunks::<4>().0 else {
            unreachable!("four edit fields")
        };
        let layer = u32::from_le_bytes(layer);
        let code = u32::from_le_bytes(code);
        if layer == SOLID {
            if code > 1 {
                return Err(Invalid("invalid edit collision flag"));
            }
        } else {
            self.check_layer(layer)?;
            let (region, flip) = unpack_cell(code);
            if let Some(region) = region {
                self.check_region(region)?;
            } else if flip.is_any() {
                return Err(Invalid("flip on erased tile"));
            }
        }
        let x = i32::from_le_bytes(x);
        let y = i32::from_le_bytes(y);
        self.check_cell(x, y)?;
        Ok(Row {
            key: Key { x, y, layer },
            code,
        })
    }
}
