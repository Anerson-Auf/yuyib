//! Grid visibility and persistent exploration, independent of textures and ECS.

use std::{error::Error, fmt};

use crate::{TileMapComposer2d, TileNavGrid2d};

mod save;
mod sweep;
#[cfg(test)]
mod tests;

pub use save::TileFogSaveError2d;

/// One observer. The circular range is measured between tile centres.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileVision2d {
    /// Origin, always visible to this observer, even on an opaque tile.
    pub cell: [u32; 2],
    /// Distance in whole tiles. Zero reveals only the origin.
    pub radius: u16,
}

/// What one team knows about a tile. Remembered terrain does not reveal actors.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TileVisibility2d {
    /// No observer has seen this cell.
    #[default]
    Unknown,
    /// Previously seen, outside everyone's current line of sight.
    Explored,
    /// Currently visible to at least one observer.
    Visible,
}

/// Memory and work bounds for one team's view of one floor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileFogLimits2d {
    /// Maximum area allocated at construction.
    pub max_cells: usize,
    /// Maximum number of observers in a single update.
    pub max_sources: usize,
    /// Maximum candidates examined across all sweeps, including repeated
    /// axes, origins and candidates rejected by the circular range.
    pub max_visits: usize,
}

impl Default for TileFogLimits2d {
    fn default() -> Self {
        Self {
            max_cells: TileMapComposer2d::DEFAULT_MAX_CELLS,
            max_sources: 64,
            max_visits: 1_048_576,
        }
    }
}

/// Work and unique tile counts after a successful update or restore.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct TileFogStats2d {
    /// Charged work, independent of overlap between observers.
    pub visits: usize,
    /// In sight now.
    pub visible: usize,
    /// Currently remembered cells, including those in sight.
    pub explored: usize,
    /// Previously unknown cells revealed by observers. Zero on restore.
    pub discovered: usize,
    /// Cells whose state changed in this update or restore.
    pub changed: usize,
}

/// Failure to construct a field of view or replace its current observers.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileFogError2d {
    /// Empty grid, area overflow or area above the configured limit.
    InvalidGrid([u32; 2]),
    /// Occlusion and visibility grids do not cover the same cells.
    GridMismatch,
    /// The source slice exceeds the configured count.
    SourceLimit(usize),
    /// An observer outside the map, identified by its index in the slice.
    Outside(usize),
    /// Work budget exhausted. No partial result was published.
    VisitLimit(usize),
}

impl fmt::Display for TileFogError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidGrid(size) => write!(f, "invalid or oversized fog grid {size:?}"),
            Self::GridMismatch => f.write_str("fog and navigation grid dimensions differ"),
            Self::SourceLimit(limit) => write!(f, "fog accepts at most {limit} observers"),
            Self::Outside(index) => write!(f, "observer {index} lies outside the fog grid"),
            Self::VisitLimit(limit) => write!(f, "fog update exceeded {limit} visits"),
        }
    }
}

impl Error for TileFogError2d {}

// Only clear and compare words that contained a visible bit. A small field of
// view on a large floor costs no full-floor pass after construction.
struct Mask {
    bits: Vec<u64>,
    touched: Vec<usize>,
}

impl Mask {
    fn new(words: usize) -> Self {
        Self {
            bits: vec![0; words],
            touched: Vec::new(),
        }
    }

    fn clear(&mut self) {
        for word in self.touched.drain(..) {
            self.bits[word] = 0;
        }
    }

    fn mark(&mut self, index: usize) {
        let word = index / 64;
        if self.bits[word] == 0 {
            self.touched.push(word);
        }
        self.bits[word] |= 1 << (index % 64);
    }
}

/// Occluded vision with persistent exploration. Keep one instance per team
/// and floor. Only update when an observer or a sight blocker changes.
///
/// Opaque cells can be seen, but hide everything behind them. Rays between
/// open centres are symmetric. A ray grazing a blocking corner is blocked,
/// so a diagonal slit never leaks sight. Use [`Self::update_with`] to express
/// windows, smoke or any opacity rule independent of movement.
///
/// Three packed bits per map cell plus sparse word indices, deltas and
/// reusable sweep buffers. Save a floor with [`Self::save_exploration`]
/// and use [`Self::restore_exploration`] before updating its observers on
/// return. A rejected update or restore leaves memory and deltas intact.
pub struct TileFog2d {
    grid: [u32; 2],
    limits: TileFogLimits2d,
    explored: Vec<u64>,
    current: Mask,
    pending: Mask,
    changes: Vec<(usize, u64)>,
    sweep: sweep::Sweep,
    stats: TileFogStats2d,
}

impl TileFog2d {
    /// Allocates an initially unknown grid.
    ///
    /// # Errors
    ///
    /// Rejects empty grids and areas exceeding the configured cell limit.
    pub fn new(grid: [u32; 2], limits: TileFogLimits2d) -> Result<Self, TileFogError2d> {
        let cells = (grid[0] as usize)
            .checked_mul(grid[1] as usize)
            .filter(|&n| n > 0 && n <= limits.max_cells && n <= isize::MAX as usize)
            .ok_or(TileFogError2d::InvalidGrid(grid))?;
        let words = cells.div_ceil(64);
        Ok(Self {
            grid,
            limits,
            explored: vec![0; words],
            current: Mask::new(words),
            pending: Mask::new(words),
            changes: Vec::new(),
            sweep: sweep::Sweep::default(),
            stats: TileFogStats2d::default(),
        })
    }

    /// Dimensions in cells.
    #[must_use]
    pub const fn grid(&self) -> [u32; 2] {
        self.grid
    }

    /// Counters for the last accepted update or restore.
    #[must_use]
    pub const fn stats(&self) -> TileFogStats2d {
        self.stats
    }

    /// Returns `None` outside the grid.
    #[must_use]
    pub fn visibility(&self, [x, y]: [u32; 2]) -> Option<TileVisibility2d> {
        if x >= self.grid[0] || y >= self.grid[1] {
            return None;
        }
        let index = y as usize * self.grid[0] as usize + x as usize;
        Some(self.state(index / 64, 1 << (index % 64)))
    }

    /// Returns whether a tile has ever been visible, including the current
    /// frame. Off-map coordinates are always false. Suitable for
    /// [`TileNavGrid2d::find_path_where`].
    #[must_use]
    pub fn is_explored(&self, cell: [u32; 2]) -> bool {
        matches!(
            self.visibility(cell),
            Some(TileVisibility2d::Visible | TileVisibility2d::Explored)
        )
    }

    fn state(&self, word: usize, bit: u64) -> TileVisibility2d {
        if self.current.bits[word] & bit != 0 {
            TileVisibility2d::Visible
        } else if self.explored[word] & bit != 0 {
            TileVisibility2d::Explored
        } else {
            TileVisibility2d::Unknown
        }
    }

    /// Each changed cell and its new state once, in unspecified order.
    /// Use this to refresh a minimap without walking the entire level.
    /// Read these deltas before the next successful update or restore.
    pub fn changes(&self) -> impl Iterator<Item = ([u32; 2], TileVisibility2d)> + '_ {
        let width = self.grid[0] as usize;
        self.changes.iter().flat_map(move |&(word, mut bits)| {
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let offset = bits.trailing_zeros();
                bits &= bits - 1;
                let index = word * 64 + offset as usize;
                let cell =
                    [index % width, index / width].map(|n| u32::try_from(n).expect("in grid"));
                Some((cell, self.state(word, 1 << offset)))
            })
        })
    }

    /// Treats walls and temporary navigation obstacles as opaque.
    ///
    /// # Errors
    ///
    /// Rejects mismatched grids and propagates [`Self::update_with`] failures.
    pub fn update(
        &mut self,
        nav: &TileNavGrid2d,
        sources: &[TileVision2d],
    ) -> Result<TileFogStats2d, TileFogError2d> {
        if nav.grid() != self.grid {
            return Err(TileFogError2d::GridMismatch);
        }
        self.update_with(sources, |cell| !nav.is_walkable(cell))
    }

    /// Replaces the visible set with the union of all observers. An empty
    /// slice clears current visibility but keeps explored terrain. The
    /// predicate may run more than once per cell and must describe a stable
    /// snapshot for this update. It never receives out-of-grid coordinates.
    ///
    /// # Errors
    ///
    /// Rejects excess or misplaced observers and reports work exhaustion.
    pub fn update_with(
        &mut self,
        sources: &[TileVision2d],
        mut opaque: impl FnMut([u32; 2]) -> bool,
    ) -> Result<TileFogStats2d, TileFogError2d> {
        if sources.len() > self.limits.max_sources {
            return Err(TileFogError2d::SourceLimit(self.limits.max_sources));
        }
        if let Some(i) = sources
            .iter()
            .position(|v| v.cell[0] >= self.grid[0] || v.cell[1] >= self.grid[1])
        {
            return Err(TileFogError2d::Outside(i));
        }
        self.pending.clear();
        let mut budget = self.limits.max_visits;
        for &source in sources {
            if !self.sweep.cast(
                self.grid,
                source,
                &mut self.pending,
                &mut budget,
                &mut opaque,
            ) {
                return Err(TileFogError2d::VisitLimit(self.limits.max_visits));
            }
        }
        let mut stats = TileFogStats2d {
            visits: self.limits.max_visits - budget,
            explored: self.stats.explored,
            ..Default::default()
        };
        self.changes.clear();
        let old_only = self
            .current
            .touched
            .iter()
            .filter(|&&w| self.pending.bits[w] == 0);
        for &w in self.pending.touched.iter().chain(old_only) {
            let new = self.pending.bits[w];
            let diff = self.current.bits[w] ^ new;
            if diff != 0 {
                self.changes.push((w, diff));
                stats.changed += diff.count_ones() as usize;
            }
            stats.visible += new.count_ones() as usize;
            stats.discovered += (new & !self.explored[w]).count_ones() as usize;
            self.explored[w] |= new;
        }
        stats.explored += stats.discovered;
        std::mem::swap(&mut self.current, &mut self.pending);
        self.stats = stats;
        Ok(stats)
    }
}
