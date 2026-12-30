//! Cross-level paths on borrowed collision grids.

use std::{
    collections::{HashMap, HashSet},
    error::Error,
    fmt,
};
use yuyib_game_2d::TileNavGrid2d;

mod flow;
pub use flow::{LevelFlow2d, LevelFlowUpdate2d};
#[cfg(test)]
mod tests;

/// A cell in one named grid. Levels may share coordinates and differ in size.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LevelCell2d<'a> {
    /// Case-sensitive stable ID, for example the level IID in `LDtk`.
    pub level: &'a str,
    /// Zero-based column and row relative to this level.
    pub cell: [u32; 2],
}

impl<'a> LevelCell2d<'a> {
    /// Coordinates are checked when adding a portal or finding a path.
    #[must_use]
    pub const fn new(level: &'a str, cell: [u32; 2]) -> Self {
        Self { level, cell }
    }
}

/// A rejected level, link or search. An unreachable goal is a valid result.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LevelNavError2d {
    /// The ID is empty, exceeds 128 bytes or contains control characters.
    InvalidId,
    /// The ID already identifies a grid.
    DuplicateId,
    /// A cell refers to an unregistered level.
    UnknownLevel,
    /// Cell coordinates do not fit the named grid.
    OutsideMap,
    /// A portal must connect two different levels.
    SameLevel,
    /// A directed link already exists.
    DuplicatePortal,
    /// Too many registered grids.
    LevelLimit,
    /// Too many directed links.
    PortalLimit,
    /// One batch assigned the same cell more than once.
    DuplicateChange,
    /// An obstacle edit targeted a wall in the source grid.
    StaticObstacle,
    /// Too many temporary obstacles in a single field.
    ObstacleLimit,
    /// The search budget is zero or above the hard limit.
    InvalidBudget,
    /// The search would visit another distinct cell beyond the budget.
    SearchLimit,
}

impl fmt::Display for LevelNavError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidId => "invalid level ID",
            Self::DuplicateId => "duplicate level ID",
            Self::UnknownLevel => "unknown level",
            Self::OutsideMap => "cell outside level",
            Self::SameLevel => "portal endpoints on the same level",
            Self::DuplicatePortal => "duplicate portal direction",
            Self::LevelLimit => "too many levels",
            Self::PortalLimit => "too many directed portals",
            Self::DuplicateChange => "duplicate obstacle edit",
            Self::StaticObstacle => "cannot edit a static wall",
            Self::ObstacleLimit => "too many temporary obstacles",
            Self::InvalidBudget => "invalid level path budget",
            Self::SearchLimit => "level path cell budget exhausted",
        })
    }
}

impl Error for LevelNavError2d {}

#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
struct Node {
    level: usize,
    cell: [u32; 2],
}

/// Four-connected navigation with explicit one-way or two-way portals.
///
/// Grids stay with the host. A blocked endpoint disables a portal without
/// changing its definition. Rebuild the lightweight network after changing
/// the borrowed grids. Each local step and portal crossing costs one step.
/// The search never activates a level or mutates a world.
///
/// ```
/// use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
/// use yuyib_profile_2d::{LevelCell2d, LevelNav2d};
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// let tiles = TileCollision2d::new([2, 1], vec![false, false])?;
/// let grid = TileNavGrid2d::from_collision([2, 1], &tiles)?;
/// let lower = LevelCell2d::new("lower", [1, 0]);
/// let upper = LevelCell2d::new("upper", [0, 0]);
/// let mut nav = LevelNav2d::default();
/// nav.add_level("lower", &grid)?;
/// nav.add_level("upper", &grid)?;
/// nav.connect(lower, upper)?;
/// assert_eq!(nav.find_path(lower, upper, 4)?, Some(vec![lower, upper]));
/// assert_eq!(nav.find_path(upper, lower, 4)?, None);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Default)]
pub struct LevelNav2d<'a> {
    levels: Vec<(&'a str, &'a TileNavGrid2d)>,
    edges: HashMap<Node, Vec<Node>>,
    links: usize,
}

impl<'a> LevelNav2d<'a> {
    /// Largest number of distinct grids.
    pub const MAX_LEVELS: usize = 32;
    /// Each two-way connection counts as two directed links.
    pub const MAX_LINKS: usize = 1024;
    /// Hard upper bound on unique cells indexed by a single search.
    pub const MAX_VISITS: usize = 1_048_576;

    /// Register a navigation grid without copying or scanning its cells.
    ///
    /// # Errors
    /// Rejects blank, duplicate, non-printable or oversized IDs and too many grids.
    pub fn add_level(
        &mut self,
        id: &'a str,
        grid: &'a TileNavGrid2d,
    ) -> Result<(), LevelNavError2d> {
        if id.len() > 128 || id.trim().is_empty() || id.chars().any(char::is_control) {
            return Err(LevelNavError2d::InvalidId);
        }
        if self.levels.iter().any(|&(key, _)| key == id) {
            return Err(LevelNavError2d::DuplicateId);
        }
        if self.levels.len() >= Self::MAX_LEVELS {
            return Err(LevelNavError2d::LevelLimit);
        }
        self.levels.push((id, grid));
        Ok(())
    }

    fn resolve(&self, at: LevelCell2d<'_>) -> Result<Node, LevelNavError2d> {
        let level = self
            .levels
            .iter()
            .position(|&(id, _)| id == at.level)
            .ok_or(LevelNavError2d::UnknownLevel)?;
        let [w, h] = self.levels[level].1.grid();
        if at.cell[0] >= w || at.cell[1] >= h {
            return Err(LevelNavError2d::OutsideMap);
        }
        Ok(Node {
            level,
            cell: at.cell,
        })
    }

    fn address(&self, node: Node) -> LevelCell2d<'a> {
        LevelCell2d::new(self.levels[node.level].0, node.cell)
    }

    fn open(&self, node: Node) -> bool {
        self.levels[node.level].1.is_walkable(node.cell)
    }

    /// Register a one-way crossing. The reverse direction stays unchanged.
    ///
    /// # Errors
    /// Rejects unknown levels, out-of-bounds cells, same-level or duplicate
    /// links and changes exceeding the link limit.
    pub fn connect(
        &mut self,
        from: LevelCell2d<'_>,
        to: LevelCell2d<'_>,
    ) -> Result<(), LevelNavError2d> {
        self.link(from, to, false)
    }

    /// Register both directions atomically.
    ///
    /// # Errors
    /// Applies the checks of [`Self::connect`] to both directions before insertion.
    pub fn connect_both(
        &mut self,
        a: LevelCell2d<'_>,
        b: LevelCell2d<'_>,
    ) -> Result<(), LevelNavError2d> {
        self.link(a, b, true)
    }

    fn link(
        &mut self,
        a: LevelCell2d<'_>,
        b: LevelCell2d<'_>,
        both: bool,
    ) -> Result<(), LevelNavError2d> {
        let a = self.resolve(a)?;
        let b = self.resolve(b)?;
        if a.level == b.level {
            return Err(LevelNavError2d::SameLevel);
        }
        let directions = [(a, b), (b, a)];
        let links = &directions[..=usize::from(both)];
        if self.links + links.len() > Self::MAX_LINKS {
            return Err(LevelNavError2d::PortalLimit);
        }
        for (src, dst) in links {
            if self
                .edges
                .get(src)
                .is_some_and(|targets| targets.contains(dst))
            {
                return Err(LevelNavError2d::DuplicatePortal);
            }
        }
        for &(src, dst) in links {
            let targets = self.edges.entry(src).or_default();
            let index = targets.partition_point(|node| {
                (self.levels[node.level].0, node.cell) < (self.levels[dst.level].0, dst.cell)
            });
            targets.insert(index, dst);
        }
        self.links += links.len();
        Ok(())
    }

    fn adjacent(node: Node) -> impl Iterator<Item = Node> {
        let [x, y] = node.cell;
        // A valid index is strictly below the u32 grid size on both axes.
        let local = [
            Some([x + 1, y]),
            Some([x, y + 1]),
            x.checked_sub(1).map(|i| [i, y]),
            y.checked_sub(1).map(|j| [x, j]),
        ];
        local
            .into_iter()
            .flatten()
            .map(move |cell| Node { cell, ..node })
    }

    fn neighbors(&self, node: Node) -> impl Iterator<Item = Node> + '_ {
        Self::adjacent(node)
            .chain(self.edges.get(&node).into_iter().flatten().copied())
            .filter(|&next| self.open(next))
    }

    /// Find a shortest path including both endpoints. Two adjacent cells
    /// with different level IDs are the departure and arrival of a portal.
    /// Returns `Ok(None)` for a blocked endpoint or an unreachable target.
    ///
    /// Equal paths prefer right, down, left, up, then links in destination
    /// ID and cell order. Work and storage scale with discovered cells and
    /// reachable portals. No full-size per-level scratch grid is allocated.
    ///
    /// # Errors
    /// Rejects unknown levels, invalid coordinates and budgets outside
    /// `1..=MAX_VISITS`. [`LevelNavError2d::SearchLimit`] means exploration
    /// stopped early. The budget counts distinct cells including the start.
    pub fn find_path(
        &self,
        start: LevelCell2d<'_>,
        goal: LevelCell2d<'_>,
        budget: usize,
    ) -> Result<Option<Vec<LevelCell2d<'a>>>, LevelNavError2d> {
        if !(1..=Self::MAX_VISITS).contains(&budget) {
            return Err(LevelNavError2d::InvalidBudget);
        }
        let start = self.resolve(start)?;
        let goal = self.resolve(goal)?;
        if !self.open(start) || !self.open(goal) {
            return Ok(None);
        }
        if start == goal {
            return Ok(Some(vec![self.address(start)]));
        }
        // Breadth-first queue and parent indices share the same allocation.
        let mut queue = vec![(start, 0)];
        let mut seen = HashSet::from([start]);
        let mut cursor = 0;
        while let Some(&(node, _)) = queue.get(cursor) {
            for next in self.neighbors(node) {
                if queue.len() == budget && !seen.contains(&next) {
                    return Err(LevelNavError2d::SearchLimit);
                }
                if seen.insert(next) {
                    queue.push((next, cursor));
                    if next == goal {
                        return Ok(Some(self.reconstruct(&queue)));
                    }
                }
            }
            cursor += 1;
        }
        Ok(None)
    }

    fn reconstruct(&self, queue: &[(Node, usize)]) -> Vec<LevelCell2d<'a>> {
        let mut cursor = queue.len() - 1;
        let mut path = Vec::new();
        loop {
            let (at, parent) = queue[cursor];
            path.push(self.address(at));
            if cursor == 0 {
                break;
            }
            cursor = parent;
        }
        path.reverse();
        path
    }
}
