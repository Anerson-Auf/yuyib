//! One team's remembered terrain on one floor. No observer state or file I/O.

use std::fmt;

use super::{TileFog2d, TileFogStats2d};
use TileFogSaveError2d as Error;

#[cfg(test)]
mod tests;

const MAGIC: &[u8; 4] = b"YFOG";
const HEADER_BYTES: usize = 4 + 4 + 4 + 4;
const CHECKSUM_BYTES: usize = 8;

/// Failure to save or replace explored terrain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileFogSaveError2d {
    /// The complete input or output block exceeds the caller's budget.
    ByteLimit {
        /// Size of the block, including header and checksum.
        required: usize,
        /// Maximum permitted size in bytes.
        maximum: usize,
    },
    /// Failed to reserve space for the output or change set.
    Allocation,
    /// Missing `YFOG` signature.
    BadMagic,
    /// Unrecognized exploration format version.
    UnsupportedVersion(u32),
    /// Saved dimensions differ from the destination grid.
    GridMismatch {
        /// Width and height in the block.
        saved: [u32; 2],
        /// Width and height of the live grid.
        expected: [u32; 2],
    },
    /// Incomplete header, bitset or checksum.
    Truncated,
    /// Extra bytes after the expected block.
    TrailingBytes,
    /// Set bits outside the grid in the last word.
    InvalidPadding,
    /// Block checksum mismatch.
    Checksum,
}

impl fmt::Display for TileFogSaveError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ByteLimit { required, maximum } => {
                write!(f, "fog save needs {required} bytes, limit is {maximum}")
            }
            Self::Allocation => f.write_str("fog save buffer allocation failed"),
            Self::BadMagic => f.write_str("invalid fog save signature"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported fog save version {v}"),
            Self::GridMismatch { saved, expected } => {
                write!(f, "saved fog grid {saved:?} differs from {expected:?}")
            }
            Self::Truncated => f.write_str("truncated fog save"),
            Self::TrailingBytes => f.write_str("trailing bytes in fog save"),
            Self::InvalidPadding => f.write_str("saved exploration extends past the grid"),
            Self::Checksum => f.write_str("fog save checksum mismatch"),
        }
    }
}

impl std::error::Error for TileFogSaveError2d {}

fn check_size(required: usize, maximum: usize) -> Result<(), Error> {
    if required > maximum {
        return Err(Error::ByteLimit { required, maximum });
    }
    Ok(())
}

// Same FNV-1a 64 as YTLV. Covers everything except the checksum itself.
fn checksum(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325;
    for &byte in bytes {
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

impl TileFog2d {
    /// Binary format version written by [`Self::save_exploration`].
    pub const EXPLORATION_SAVE_VERSION: u32 = 1;

    /// Exact block size in bytes, independent of how much has been explored.
    /// Use this to bound reads from storage before loading the block.
    #[must_use]
    pub fn exploration_save_len(&self) -> usize {
        // The live bitset already fits in isize::MAX bytes.
        HEADER_BYTES + std::mem::size_of_val(self.explored.as_slice()) + CHECKSUM_BYTES
    }

    /// Saves all explored cells, including those currently visible. Keep the
    /// block under the team's ID, stable floor ID and map revision. The grid
    /// alone cannot identify two floors of the same size.
    ///
    /// Version 1 stores `YFOG`, then version, width and height as little-endian
    /// `u32` values. Cells follow in row-major order, one bit per cell starting
    /// at bit 0 of each little-endian `u64`. Unused high bits are zero. A little-endian
    /// FNV-1a 64 checksum of all preceding bytes closes the block. The size
    /// is `24 + 8 * ceil(cells / 64)` bytes. No observers or counters are saved.
    ///
    /// # Errors
    ///
    /// Fails if the complete block exceeds `max_bytes` or reservation fails.
    pub fn save_exploration(&self, max_bytes: usize) -> Result<Vec<u8>, TileFogSaveError2d> {
        let size = self.exploration_save_len();
        check_size(size, max_bytes)?;
        let mut bytes = Vec::new();
        bytes
            .try_reserve_exact(size)
            .map_err(|_| Error::Allocation)?;
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&Self::EXPLORATION_SAVE_VERSION.to_le_bytes());
        for n in self.grid {
            bytes.extend_from_slice(&n.to_le_bytes());
        }
        for word in &self.explored {
            bytes.extend_from_slice(&word.to_le_bytes());
        }
        let digest = checksum(&bytes);
        bytes.extend_from_slice(&digest.to_le_bytes());
        Ok(bytes)
    }

    /// Replaces exploration and clears sight. A previously visible cell
    /// becomes explored if saved, unknown otherwise. Only `explored` and
    /// `changed` can be nonzero in the returned counters. Read [`Self::changes`]
    /// before updating observers, or rebuild the minimap after both operations.
    ///
    /// The destination is bounded by [`TileFogLimits2d::max_cells`](crate::TileFogLimits2d::max_cells).
    /// Save and restore take time linear in the number of packed words.
    /// Restore reuses the live masks and needs at most one delta per word.
    ///
    /// # Errors
    ///
    /// Rejects blocks over `max_bytes`, malformed data, grid mismatches and
    /// allocation failures without changing visibility, counters or the last deltas.
    /// The checksum detects accidental damage. The caller owns authentication.
    ///
    /// # Examples
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use std::collections::BTreeMap;
    /// use yuyib_game_2d::{TileFog2d, TileVisibility2d, TileVision2d};
    ///
    /// let mut floors = BTreeMap::new();
    /// let key = ("scouts", "west", 7_u64); // team, floor, map revision
    /// let mut fog = TileFog2d::new([8, 1], Default::default())?;
    /// let eye = |x| TileVision2d { cell: [x, 0], radius: 1 };
    /// fog.update_with(&[eye(0)], |_| false)?;
    /// floors.insert(key, fog.save_exploration(1024)?);
    ///
    /// let mut back = TileFog2d::new([8, 1], Default::default())?;
    /// back.restore_exploration(&floors[&key], 1024)?;
    /// back.update_with(&[eye(7)], |_| false)?;
    /// assert_eq!(back.visibility([0, 0]), Some(TileVisibility2d::Explored));
    /// assert_eq!(back.visibility([7, 0]), Some(TileVisibility2d::Visible));
    /// # Ok(())
    /// # }
    /// ```
    pub fn restore_exploration(
        &mut self,
        bytes: &[u8],
        max_bytes: usize,
    ) -> Result<TileFogStats2d, TileFogSaveError2d> {
        let words = self.validated_words(bytes, max_bytes)?;
        // Sight always disappears, even when both explored bits agree.
        let deltas = words
            .iter()
            .enumerate()
            .map(|(i, &raw)| {
                let diff = (self.explored[i] ^ u64::from_le_bytes(raw)) | self.current.bits[i];
                (i, diff)
            })
            .filter(|&(_, diff)| diff != 0);

        // Reserve only changed words. Nothing below the reservation can fail.
        let count = deltas.clone().count();
        self.changes
            .try_reserve_exact(count.saturating_sub(self.changes.len()))
            .map_err(|_| Error::Allocation)?;
        let mut stats = TileFogStats2d::default();
        self.changes.clear();
        for (i, diff) in deltas {
            self.changes.push((i, diff));
            stats.changed += diff.count_ones() as usize;
        }
        for (word, &raw) in self.explored.iter_mut().zip(words) {
            *word = u64::from_le_bytes(raw);
            stats.explored += word.count_ones() as usize;
        }
        self.current.clear();
        self.pending.clear();
        self.stats = stats;
        Ok(stats)
    }

    fn validated_words<'a>(
        &self,
        bytes: &'a [u8],
        max_bytes: usize,
    ) -> Result<&'a [[u8; 8]], Error> {
        check_size(bytes.len(), max_bytes)?;
        let [magic, version, width, height, ..] = bytes.as_chunks::<4>().0 else {
            return Err(Error::Truncated);
        };
        if magic != MAGIC {
            return Err(Error::BadMagic);
        }
        let version = u32::from_le_bytes(*version);
        if version != Self::EXPLORATION_SAVE_VERSION {
            return Err(Error::UnsupportedVersion(version));
        }
        let saved = [*width, *height].map(u32::from_le_bytes);
        if saved != self.grid {
            return Err(Error::GridMismatch {
                saved,
                expected: self.grid,
            });
        }
        // All sizes come from the validated destination, never from file dimensions.
        match bytes.len().cmp(&self.exploration_save_len()) {
            std::cmp::Ordering::Less => return Err(Error::Truncated),
            std::cmp::Ordering::Greater => return Err(Error::TrailingBytes),
            std::cmp::Ordering::Equal => {}
        }
        let (body, digest) = bytes.split_at(bytes.len() - CHECKSUM_BYTES);
        if digest != checksum(body).to_le_bytes() {
            return Err(Error::Checksum);
        }
        let words = body[HEADER_BYTES..].as_chunks::<8>().0;
        let used = (u64::from(self.grid[0]) * u64::from(self.grid[1])) % 64;
        if used != 0
            && words
                .last()
                .is_some_and(|&last| u64::from_le_bytes(last) >> used != 0)
        {
            return Err(Error::InvalidPadding);
        }
        Ok(words)
    }
}
