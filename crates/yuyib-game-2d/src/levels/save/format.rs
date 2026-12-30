//! Формат YTLV v1. Числа little-endian, порядок уровней по байтам UTF-8.
//! Запись клетки занимает девять байт независимо от разрядности платформы.

use std::{cmp::Ordering, sync::Arc};

use super::{
    Cell, Change, LoadedLevel, Policy, Result, TileLevel2d, TileLevels2d, TileSaveError2d as Error,
    check,
};
use crate::{TileFlip2d, TileStamp2d};

const MAGIC: &[u8; 4] = b"YTLV";
const HEADER_BYTES: usize = 4 + 4 + 8 + 4;
const LEVEL_BYTES: usize = 4 + 8 + 1 + 4;
const CELL_BYTES: usize = 4 + 5;
const CHECKSUM_BYTES: usize = 8;

// FNV-1a 64 для обнаружения случайных изменений. Порядок полей входит в версию формата.
const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

fn checksum(mut state: u64, bytes: &[u8]) -> u64 {
    for &byte in bytes {
        state = (state ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    state
}

fn cell_bytes(cell: Cell) -> [u8; 5] {
    let flags = u8::from(cell.stamp.tile.is_some())
        | u8::from(cell.stamp.solid) << 1
        | u8::from(cell.flip.horizontal) << 2
        | u8::from(cell.flip.vertical) << 3
        | u8::from(cell.flip.diagonal) << 4;
    let [a, b, c, d] = cell.stamp.tile.unwrap_or_default().to_le_bytes();
    [flags, a, b, c, d]
}

pub(super) fn source_fingerprint(level: &TileLevel2d) -> u64 {
    let map = &level.map;
    let mut hash = OFFSET;
    for n in map.grid {
        hash = checksum(hash, &n.to_le_bytes());
    }
    for pair in [map.position, map.tile_size, map.parallax_factor] {
        for value in pair {
            let bits = if value == 0.0 { 0 } else { value.to_bits() };
            hash = checksum(hash, &bits.to_le_bytes());
        }
    }
    hash = checksum(hash, &map.layer.to_le_bytes());
    hash = checksum(hash, &[u8::from(map.visible)]);
    hash = checksum(hash, &(map.regions.len() as u64).to_le_bytes());
    for region in &map.regions {
        let p = region.origin();
        let size = region.size();
        for n in [p.x, p.y, size.width(), size.height()] {
            hash = checksum(hash, &n.to_le_bytes());
        }
    }
    for index in 0..map.tiles.len() {
        hash = checksum(hash, &cell_bytes(level.state(index)));
    }
    hash
}

fn ordered(levels: &TileLevels2d) -> Vec<(usize, &LoadedLevel)> {
    let mut entries: Vec<_> = levels.levels.iter().enumerate().collect();
    entries.sort_unstable_by_key(|(_, entry)| &entry.level.id);
    entries
}

fn number(n: usize) -> Result<[u8; 4]> {
    Ok(u32::try_from(n).map_err(|_| Error::Overflow)?.to_le_bytes())
}

fn encoded_len(levels: &TileLevels2d, policy: &Policy) -> Result<usize> {
    let mut total = HEADER_BYTES + CHECKSUM_BYTES;
    let mut work = 0_usize;
    for entry in &levels.levels {
        let base = entry.base.as_ref().ok_or(Error::Disabled)?;
        work = work
            .checked_add(base.originals.len())
            .ok_or(Error::Overflow)?;
        let bytes = base
            .originals
            .len()
            .checked_mul(CELL_BYTES)
            .ok_or(Error::Overflow)?;
        for n in [LEVEL_BYTES, entry.level.id.len(), bytes] {
            total = total.checked_add(n).ok_or(Error::Overflow)?;
        }
    }
    // Такой же бюджет должен позволять загрузить блок поверх чистых карт.
    check("max_restore_work", work, policy.limits.max_restore_work)?;
    check("max_bytes", total, policy.limits.max_bytes)?;
    Ok(total)
}

pub(super) fn encode(levels: &TileLevels2d, policy: &Policy) -> Result<Vec<u8>> {
    let size = encoded_len(levels, policy)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(size)
        .map_err(|_| Error::Allocation)?;
    bytes.extend_from_slice(MAGIC);
    bytes.extend_from_slice(&TileLevels2d::SAVE_VERSION.to_le_bytes());
    bytes.extend_from_slice(&policy.revision.to_le_bytes());
    bytes.extend_from_slice(&number(levels.levels.len())?);
    for (index, entry) in ordered(levels) {
        let level = &entry.level;
        let base = entry.base.as_ref().ok_or(Error::Disabled)?;
        bytes.extend_from_slice(&number(level.id.len())?);
        bytes.extend_from_slice(level.id.as_bytes());
        bytes.extend_from_slice(&base.fingerprint.to_le_bytes());
        bytes.push(u8::from(level.map.visible) | u8::from(levels.active == Some(index)) << 1);
        bytes.extend_from_slice(&number(base.originals.len())?);
        for &cell in base.originals.keys() {
            bytes.extend_from_slice(&number(cell)?);
            bytes.extend_from_slice(&cell_bytes(level.state(cell)));
        }
    }
    let digest = checksum(OFFSET, &bytes);
    bytes.extend_from_slice(&digest.to_le_bytes());
    debug_assert_eq!(bytes.len(), size);
    Ok(bytes)
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Result<&'a [u8]> {
        let (part, rest) = self.0.split_at_checked(count).ok_or(Error::Truncated)?;
        self.0 = rest;
        Ok(part)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(
            self.take(4)?.try_into().expect("four bytes"),
        ))
    }

    fn u64(&mut self) -> Result<u64> {
        Ok(u64::from_le_bytes(
            self.take(8)?.try_into().expect("eight bytes"),
        ))
    }

    fn cell(&mut self, region_count: usize) -> Result<Cell> {
        let flags = self.take(1)?[0];
        let index = self.u32()?;
        if flags & !31 != 0 || (flags & 1 == 0 && index != 0) {
            return Err(Error::InvalidFlags);
        }
        let tile = (flags & 1 != 0).then_some(index);
        if tile.is_some() && index as usize >= region_count {
            return Err(Error::InvalidTile(index));
        }
        Ok(Cell {
            stamp: TileStamp2d {
                tile,
                solid: flags & 2 != 0,
            },
            flip: TileFlip2d {
                horizontal: flags & 4 != 0,
                vertical: flags & 8 != 0,
                diagonal: flags & 16 != 0,
            },
        })
    }

    fn changes(
        &mut self,
        entry: &LoadedLevel,
        work: &mut usize,
        maximum: usize,
    ) -> Result<Arc<[Change]>> {
        let level = &entry.level;
        let base = entry.base.as_ref().ok_or(Error::Disabled)?;
        let count = self.u32()? as usize;
        check("max_edits_per_level", count, base.maximum)?;
        if count > level.map.tiles.len() {
            return Err(Error::TooManyCells(count as u32));
        }
        let length = count.checked_mul(CELL_BYTES).ok_or(Error::Overflow)?;
        let mut records = Reader(self.take(length)?);
        // Слияние двух упорядоченных наборов. Позднейшие правки, которых
        // нет в блоке, нужно откатить к источнику даже при пустом сохранении.
        let mut old = base.originals.iter().peekable();
        let mut changes = Vec::new();
        let capacity = count
            .checked_add(base.originals.len())
            .ok_or(Error::Overflow)?;
        *work = work.checked_add(capacity).ok_or(Error::Overflow)?;
        check("max_restore_work", *work, maximum)?;
        changes
            .try_reserve_exact(capacity.min(level.map.tiles.len()))
            .map_err(|_| Error::Allocation)?;
        let width = level.map.grid[0] as usize;
        let mut set = |index: usize, after| {
            let before = level.state(index);
            if before != after {
                changes.push(Change {
                    cell: [(index % width) as u32, (index / width) as u32],
                    before,
                    after,
                });
            }
        };
        let mut previous = None;
        for _ in 0..count {
            let raw = records.u32()?;
            let index = raw as usize;
            if index >= level.map.tiles.len() {
                return Err(Error::InvalidCell(raw));
            }
            if previous == Some(index) {
                return Err(Error::DuplicateCell(raw));
            }
            if previous.is_some_and(|last| last > index) {
                return Err(Error::OutOfOrder);
            }
            previous = Some(index);
            let target = records.cell(level.map.regions.len())?;
            while let Some((&cell, &original)) = old.next_if(|(cell, _)| **cell < index) {
                set(cell, original);
            }
            let original = old
                .next_if(|(cell, _)| **cell == index)
                .map_or_else(|| level.state(index), |(_, &cell)| cell);
            if original == target {
                return Err(Error::RedundantCell(raw));
            }
            set(index, target);
        }
        for (&index, &original) in old {
            set(index, original);
        }
        Ok(changes.into())
    }
}

pub(super) struct Restored {
    pub(super) index: usize,
    pub(super) visible: bool,
    pub(super) active: bool,
    pub(super) changes: Arc<[Change]>,
}

pub(super) fn decode(
    levels: &TileLevels2d,
    policy: &Policy,
    bytes: &[u8],
) -> Result<Vec<Restored>> {
    let limits = policy.limits;
    check("max_bytes", bytes.len(), limits.max_bytes)?;
    let mut input = Reader(bytes);
    if input.take(MAGIC.len())? != MAGIC {
        return Err(Error::BadMagic);
    }
    let version = input.u32()?;
    if version != TileLevels2d::SAVE_VERSION {
        return Err(Error::UnsupportedVersion(version));
    }
    let revision = input.u64()?;
    if revision != policy.revision {
        return Err(Error::RevisionMismatch(revision));
    }
    let count = input.u32()? as usize;
    check("max_levels", count, limits.max_levels)?;
    if count != levels.levels.len() {
        return Err(Error::LevelSetMismatch);
    }
    let mut result = Vec::new();
    result
        .try_reserve_exact(count)
        .map_err(|_| Error::Allocation)?;
    let mut selected = false;
    let mut work = 0;
    for (index, entry) in ordered(levels) {
        let id_len = input.u32()? as usize;
        check("max_id_bytes", id_len, limits.max_id_bytes)?;
        let id = std::str::from_utf8(input.take(id_len)?).map_err(|_| Error::InvalidId)?;
        if id.trim().is_empty() {
            return Err(Error::InvalidId);
        }
        // Предыдущие ID уже совпали с началом отсортированного набора.
        match id.cmp(&entry.level.id) {
            Ordering::Less if levels.get(id).is_some() => return Err(Error::DuplicateId),
            Ordering::Greater if levels.get(id).is_some() => return Err(Error::OutOfOrder),
            Ordering::Equal => {}
            _ => return Err(Error::LevelSetMismatch),
        }
        let base = entry.base.as_ref().ok_or(Error::Disabled)?;
        if input.u64()? != base.fingerprint {
            return Err(Error::SourceMismatch(index));
        }
        let flags = input.take(1)?[0];
        let visible = flags & 1 != 0;
        let active = flags & 2 != 0;
        if flags & !3 != 0 {
            return Err(Error::InvalidFlags);
        }
        if active && !visible {
            return Err(Error::HiddenActive);
        }
        if active && selected {
            return Err(Error::MultipleActive);
        }
        selected |= active;
        result.push(Restored {
            index,
            visible,
            active,
            changes: input.changes(entry, &mut work, limits.max_restore_work)?,
        });
    }
    let found = input.u64()?;
    if !input.0.is_empty() {
        return Err(Error::TrailingBytes);
    }
    if found != checksum(OFFSET, &bytes[..bytes.len() - CHECKSUM_BYTES]) {
        return Err(Error::Checksum);
    }
    Ok(result)
}

#[cfg(all(test, target_pointer_width = "64"))]
#[test]
fn format_counts_do_not_truncate_on_wide_hosts() {
    assert_eq!(number(u32::MAX as usize).unwrap(), [255; 4]);
    assert_eq!(number(u32::MAX as usize + 1), Err(Error::Overflow));
    assert_eq!(number(usize::MAX), Err(Error::Overflow));
}
