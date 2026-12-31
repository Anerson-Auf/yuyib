//! One versioned YPack record. The payload binds the world fingerprint and
//! stable level IDs to the same sorted cell rows used by chunk edits.

use std::{
    io::{Read, Seek, SeekFrom},
    sync::Arc,
};
use yuyib_assets::{
    CookKey, CookManifest, CookedArtifact, YPackEntry, content_hash_blake3, encode_ypack,
};

use super::super::{LdtkWorldReader, WorldError, catalog::read_record};
use super::{
    ChunkEdits, LdtkWorldEdits, Result, WorldEditError, WorldEditLimits, WorldStreamError,
};
use crate::cook::{
    HASH_LEN, MapCookError,
    chunks::edits::{MAX_EDIT_INDEX_BYTES, RECORD},
    decode, pack,
    world::{MAX_NAME_BYTES, MAX_WORLD_LEVELS, pack::level_cells},
};
use WorldEditError::Invalid;

const ID: &str = "yuyib.ldtk.world_edits";
const SCHEMA: u32 = 1;

fn manifest(world: &str, hash: String) -> CookManifest {
    CookManifest {
        key: CookKey {
            content_hash: hash,
            importer_id: ID.into(),
            importer_version: "1".into(),
            cooker_id: ID.into(),
            cooker_version: "1".into(),
            options_hash: world.to_owned(),
            schema_version: SCHEMA,
        },
        dependencies: Vec::new(),
        dependency_fingerprints: Vec::new(),
    }
}

fn bound(limits: WorldEditLimits) -> usize {
    12 + MAX_EDIT_INDEX_BYTES
        + HASH_LEN
        + MAX_WORLD_LEVELS.min(limits.max_edits) * (8 + MAX_NAME_BYTES)
        + limits.max_edits * RECORD
}

impl LdtkWorldEdits {
    /// Максимальная длина сохранения при выбранных ограничениях.
    #[must_use]
    pub fn max_encoded_bytes(&self) -> usize {
        bound(self.limits)
    }

    /// Одна запись для атомарной записи через [`yuyib_assets::write_ypack`].
    /// Используйте отдельный файл, сохраняя исходный мир неизменным.
    #[must_use]
    pub fn entry(&self) -> YPackEntry {
        let levels = &self.catalog.directory.layout.levels;
        let groups = levels
            .iter()
            .zip(&self.floors)
            .filter_map(|(level, rows)| Some((&level.iid, rows.as_deref()?)));
        let headers: usize = groups.clone().map(|(iid, _)| 8 + iid.len()).sum();
        let mut bytes = Vec::with_capacity(HASH_LEN + headers + self.count * RECORD);
        bytes.extend(self.world_id().as_bytes());
        for (iid, rows) in groups {
            bytes.extend((iid.len() as u32).to_le_bytes());
            bytes.extend(iid.as_bytes());
            bytes.extend((rows.len() as u32).to_le_bytes());
            rows.append_rows(&mut bytes);
        }
        let manifest = manifest(self.world_id(), content_hash_blake3(&bytes));
        YPackEntry {
            relative_path: manifest.key.relative_path(),
            artifact: CookedArtifact { manifest, bytes },
        }
    }

    /// Кодирует изменения всех этажей в памяти независимо от порядка их посещения.
    ///
    /// # Errors
    /// Ошибка формата YPack.
    pub fn encode(&self) -> Result<Vec<u8>> {
        encode_ypack(&[self.entry()])
            .map_err(|error| WorldStreamError::from(MapCookError::Pack(error)).into())
    }
}

fn take<'a>(input: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    let (value, rest) = input
        .split_at_checked(len)
        .ok_or(Invalid("truncated level edits"))?;
    *input = rest;
    Ok(value)
}

fn count(input: &mut &[u8]) -> Result<usize> {
    let word = take(input, 4)?.try_into().expect("fixed word length");
    Ok(u32::from_le_bytes(word) as usize)
}

impl<R: Read + Seek> LdtkWorldReader<R> {
    /// Восстанавливает правки из отдельного файла до создания потока.
    /// Проверяет длину до выделения буфера. Вызывайте вне кадра.
    ///
    /// # Errors
    /// Ошибки чтения, размера или [`Self::restore_edits`].
    pub fn read_edits(
        &mut self,
        save: impl Read + Seek,
        limits: WorldEditLimits,
    ) -> Result<LdtkWorldEdits> {
        self.restore_edits(&Self::read_edit_bytes(save, limits)?, limits)
    }

    pub(in super::super) fn read_edit_bytes(
        mut save: impl Read + Seek,
        limits: WorldEditLimits,
    ) -> Result<Vec<u8>> {
        limits.validate()?;
        let size = save.seek(SeekFrom::End(0)).map_err(WorldStreamError::Io)?;
        if size > bound(limits) as u64 {
            return Err(Invalid("save exceeds byte budget"));
        }
        save.rewind().map_err(WorldStreamError::Io)?;
        let len = usize::try_from(size).map_err(|_| Invalid("edit length overflow"))?;
        let mut bytes = vec![0; len];
        save.read_exact(&mut bytes).map_err(WorldStreamError::Io)?;
        if save.read(&mut [0]).map_err(WorldStreamError::Io)? != 0 {
            return Err(Invalid("save grew while reading"));
        }
        Ok(bytes)
    }

    /// Проверяет сохранение и возвращает набор только целиком. Читает по одному
    /// YMAP на изменённый этаж без развёртывания сеток и чтения тел PNG.
    ///
    /// # Errors
    /// Неверный мир, версия, адрес, лимит, повреждение или ошибка чтения.
    pub fn restore_edits(
        &mut self,
        bytes: &[u8],
        limits: WorldEditLimits,
    ) -> Result<LdtkWorldEdits> {
        limits.validate()?;
        if bytes.len() > bound(limits) {
            return Err(Invalid("save exceeds byte budget"));
        }
        self.restore_record(Self::edit_record(bytes)?, limits)
    }

    // Keep physical damage distinct from semantic failures. Only the former
    // permits falling back to an older copy of the user's edits.
    pub(in super::super) fn edit_record(bytes: &[u8]) -> Result<pack::Record<'_>> {
        let mut records =
            pack::records::<1>(bytes, MAX_EDIT_INDEX_BYTES).map_err(WorldStreamError::from)?;
        let record = records
            .pop()
            .ok_or(Invalid("expected a single LDtk edits record"))?;
        if content_hash_blake3(record.data) != record.hash {
            return Err(Invalid("edit payload checksum mismatch"));
        }
        Ok(record)
    }

    pub(in super::super) fn restore_record(
        &mut self,
        record: pack::Record<'_>,
        limits: WorldEditLimits,
    ) -> Result<LdtkWorldEdits> {
        let mut edits = LdtkWorldEdits::new(&self.catalog, limits)?;
        let mut data = record.data;
        if record.manifest.key.options_hash != edits.world_id()
            || take(&mut data, HASH_LEN)? != edits.world_id().as_bytes()
        {
            return Err(WorldEditError::WrongWorld);
        }
        if record.manifest != manifest(edits.world_id(), record.hash) {
            return Err(Invalid("unexpected edit schema or manifest"));
        }

        // Reject excess counts and non-canonical groups before reading a YMAP.
        let levels = &self.catalog.directory.layout.levels;
        let mut groups = Vec::new();
        let mut next = 0;
        while !data.is_empty() {
            let len = count(&mut data)?;
            if len > MAX_NAME_BYTES {
                return Err(Invalid("level iid too long"));
            }
            let iid = take(&mut data, len)?;
            let index = levels[next..]
                .iter()
                .position(|l| l.iid.as_bytes() == iid)
                .ok_or(Invalid("unknown, duplicate or unordered level iid"))?
                + next;
            next = index + 1;
            let rows = count(&mut data)?;
            if rows == 0 || rows > limits.max_edits - edits.count {
                return Err(Invalid("empty level edits or exceeded world edit budget"));
            }
            edits.count += rows;
            groups.push((index, take(&mut data, rows * RECORD)?));
        }
        for (index, rows) in groups {
            let level = &levels[index];
            let failure = |e| WorldError::Level(level.iid.clone(), e);
            let meta = &self.catalog.levels[index];
            let map = read_record(&mut self.reader, &meta.span, || {
                failure(MapCookError::Checksum)
            })?;
            let (header, input) = decode::header(&map, Some(&meta.stamp))
                .map_err(|e| WorldStreamError::World(failure(e)))?;
            level_cells(level, &header).map_err(WorldStreamError::World)?;
            let regions = decode::level_region_count(input)
                .map_err(|e| WorldStreamError::World(failure(e)))?;
            let mut cells = ChunkEdits::level(header.grid, header.visuals, regions, limits)?;
            cells.restore_rows(rows)?;
            edits.floors[index] = Some(Arc::new(cells));
        }
        Ok(edits)
    }
}
