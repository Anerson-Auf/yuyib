//! Version 1 of the `.yworld` format for levels joined by directed portals.
//!
//! The caller owns file access and grid construction. Neither parsing nor planning
//! opens any paths. Resolve each checked name relative to the manifest and reject
//! symlinks or reparse points before reading it.

use crate::{LevelCell2d, LevelNav2d, LevelNavError2d};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    error::Error,
    fmt,
};
use yuyib_game_2d::TileNavGrid2d;

#[cfg(test)]
mod tests;

/// Largest accepted UTF-8 manifest.
pub const MAX_FILE: usize = 64 * 1024;
/// Maximum number of level entries, including repeated uses of one file.
pub const MAX_LEVELS: usize = 8;
/// Maximum number of portal records, whether one-way or two-way.
pub const MAX_PORTALS: usize = 256;
/// Maximum number of temporary cell closures in one authoring preview.
pub const MAX_BLOCKS: usize = 256;
/// Maximum combined area of the navigation grids.
pub const MAX_CELLS: usize = 128 * 1024;

/// Zero-based column and row.
pub type Cell = [u32; 2];
/// Index into the manifest's levels plus the cell on that level.
pub type Location = (usize, Cell);
/// An exit is unambiguous. Arrivals need not have an exit.
pub type Exits = BTreeMap<Cell, Location>;

/// One reference to a sibling source map or cooked map.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Level {
    /// Unique, case-sensitive ID used in saved addresses.
    pub id: String,
    /// Filename only, including the `.tmx` or `.ypack` extension.
    pub map: String,
}

/// A named cell. Level reordering leaves saved addresses intact.
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Address {
    /// ID of a level in this manifest.
    pub level: String,
    /// Coordinates relative to the origin of the level.
    pub cell: Cell,
}

fn valid_level_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 48
        && id
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
}

impl Address {
    /// Parse a named level and an unsigned `x,y` cell. Bounds are checked by the grid.
    ///
    /// # Errors
    /// Rejects invalid level IDs, signs, separators other than a comma and overflow.
    pub fn parse(level: &str, cell: &str) -> Result<Self> {
        if !valid_level_id(level) {
            return Err(WorldError::Invalid("invalid world level ID"));
        }
        let bad = || WorldError::Invalid("expected unsigned cell coordinates x,y");
        let (x, y) = cell.split_once(',').ok_or_else(bad)?;
        if !x.bytes().chain(y.bytes()).all(|byte| byte.is_ascii_digit()) {
            return Err(bad());
        }
        Ok(Self {
            level: level.to_owned(),
            cell: [x.parse().map_err(|_| bad())?, y.parse().map_err(|_| bad())?],
        })
    }
    /// Borrow this address for a query in a runtime navigation graph.
    #[must_use]
    pub fn point(&self) -> LevelCell2d<'_> {
        LevelCell2d::new(&self.level, self.cell)
    }
}

/// A transfer between two distinct floors.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Portal {
    /// Departure tile.
    pub from: Address,
    /// Arrival tile on a different level.
    pub to: Address,
    /// Add the reverse exit too. Omission means one-way travel.
    #[serde(default)]
    pub two_way: bool,
}

/// An optional path to validate and display.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Trip {
    /// First cell of the journey.
    pub start: Address,
    /// Last cell, which may be on the initial floor.
    pub goal: Address,
}

/// Editable world description. Validate and plan again after changes.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The supported file version is 1.
    pub version: u32,
    /// Display order. Each entry has a distinct ID.
    pub levels: Vec<Level>,
    /// Explicit connections between walkable cells.
    #[serde(default)]
    pub portals: Vec<Portal>,
    /// Optional route to compute using the same connections.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub route: Option<Trip>,
}

/// Endpoints and interactive exits for one level.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FloorPlan {
    /// All unique portal cells, including one-way arrivals.
    pub pins: BTreeSet<Cell>,
    /// Directed destinations by departure cell.
    pub exits: Exits,
}

/// Validated, indexed data independent of the source grids.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Plan {
    /// One floor per manifest entry in the original order.
    pub floors: Vec<FloorPlan>,
    /// Ordered cells, including both ends of each transfer.
    pub route: Option<Vec<Location>>,
}

impl Plan {
    /// Number of four-neighbour steps and portal transfers, or no query.
    #[must_use]
    pub fn steps(&self) -> Option<usize> {
        self.route.as_ref().map(|p| p.len().saturating_sub(1))
    }

    /// Consecutive visits to a floor. A detour never draws through a wall
    /// on the floor it temporarily leaves.
    pub fn segments(&self) -> impl Iterator<Item = &[Location]> {
        self.route
            .as_deref()
            .unwrap_or_default()
            .chunk_by(|a, b| a.0 == b.0)
    }
}

/// Format, grid or route failure.
#[derive(Debug)]
#[non_exhaustive]
pub enum WorldError {
    /// A source map, image, package or grid failed validation.
    #[cfg(feature = "packed-maps")]
    Asset(Box<dyn Error + Send + Sync>),
    /// Malformed JSON or an unknown field.
    Json(serde_json::Error),
    /// Unsupported input or a resource limit.
    Invalid(&'static str),
    /// A named level was not supplied in the manifest.
    UnknownLevel(String),
    /// A portal endpoint is outside its level, in a gap or on a wall.
    BlockedPortal(usize),
    /// Navigation rejected a level, link or cell.
    Navigation(LevelNavError2d),
    /// The requested trip cannot be completed on the supplied grids.
    NoPath,
}

impl fmt::Display for WorldError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(feature = "packed-maps")]
            Self::Asset(err) => err.fmt(out),
            Self::Json(err) => err.fmt(out),
            Self::Invalid(msg) => out.write_str(msg),
            Self::UnknownLevel(id) => write!(out, "unknown level {id:?}"),
            Self::BlockedPortal(i) => write!(
                out,
                "portal {} is outside the floor, in a gap or on a wall",
                i.saturating_add(1)
            ),
            Self::Navigation(err) => err.fmt(out),
            Self::NoPath => out.write_str("world route blocked or unreachable"),
        }
    }
}

impl Error for WorldError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            #[cfg(feature = "packed-maps")]
            Self::Asset(err) => Some(err.as_ref()),
            Self::Json(err) => Some(err),
            Self::Navigation(err) => Some(err),
            _ => None,
        }
    }
}

impl From<LevelNavError2d> for WorldError {
    fn from(value: LevelNavError2d) -> Self {
        Self::Navigation(value)
    }
}

type Result<T> = std::result::Result<T, WorldError>;

/// Accept a single filename with a permitted extension, including on Windows.
/// This lexical check cannot rule out filesystem links.
///
/// # Errors
/// Rejects paths, device names, unsuitable extensions and oversized components.
pub fn sibling_name<'a>(name: &'a str, extensions: &[&str]) -> Result<&'a str> {
    if name.encode_utf16().take(256).count() > 255 {
        return Err(WorldError::Invalid("sibling filename too long"));
    }
    let (stem, ext) = name
        .rsplit_once('.')
        .ok_or(WorldError::Invalid("missing file extension"))?;
    let first = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        first.as_str(),
        "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        first.strip_prefix(prefix).is_some_and(|tail| {
            matches!(
                tail,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    if ext.is_empty()
        || !ext.bytes().all(|b| b.is_ascii_alphanumeric())
        || !extensions.iter().any(|e| ext.eq_ignore_ascii_case(e))
        || first.is_empty()
        || device
        || !stem
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.'))
    {
        return Err(WorldError::Invalid("expected a local sibling filename"));
    }
    Ok(name)
}

impl Manifest {
    /// Decode version 1 and validate links before the caller opens any maps.
    ///
    /// # Errors
    /// Rejects oversized files, malformed JSON and invalid declarations.
    pub fn parse(bytes: &[u8]) -> Result<Self> {
        Self::check_size(bytes)?;
        let world: Self = serde_json::from_slice(bytes).map_err(WorldError::Json)?;
        world.validate()?;
        Ok(world)
    }

    /// Encode checked data. Use compact JSON so a valid large manifest can be
    /// saved even when formatting it with indentation would exceed the limit.
    ///
    /// # Errors
    /// Returns a validation, encoding or size error without writing any files.
    pub fn encode(&self) -> Result<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec(self).map_err(WorldError::Json)?;
        Self::check_size(&bytes)?;
        Ok(bytes)
    }

    fn check_size(bytes: &[u8]) -> Result<()> {
        if bytes.len() > MAX_FILE {
            return Err(WorldError::Invalid("world manifest exceeds 64 KiB"));
        }
        Ok(())
    }

    /// Find a level by stable ID.
    ///
    /// # Errors
    /// Returns an error for an invalid or unknown level.
    pub fn index(&self, id: &str) -> Result<usize> {
        if id.len() > 48 {
            return Err(WorldError::Invalid("world level ID exceeds 48 bytes"));
        }
        self.levels
            .iter()
            .position(|l| l.id == id)
            .ok_or_else(|| WorldError::UnknownLevel(id.to_owned()))
    }

    /// Check declarations without loading maps. Use [`Self::plan`] to check
    /// actual walkability and reachability before accepting a project.
    ///
    /// # Errors
    /// Rejects invalid files, unknown references, duplicate exits and self-links.
    pub fn validate(&self) -> Result<()> {
        if self.version != 1
            || !(1..=MAX_LEVELS).contains(&self.levels.len())
            || self.portals.len() > MAX_PORTALS
        {
            return Err(WorldError::Invalid(
                "expected world version 1, 1..8 levels and up to 256 portals",
            ));
        }
        let mut ids = BTreeSet::new();
        for level in &self.levels {
            if !valid_level_id(&level.id) || !ids.insert(&level.id) {
                return Err(WorldError::Invalid(
                    "world level IDs must be unique letters, digits, '-' or '_' up to 48 bytes",
                ));
            }
            sibling_name(&level.map, &["tmx", "ypack"])?;
        }
        let mut departures = BTreeSet::new();
        for portal in &self.portals {
            let from = self.index(&portal.from.level)?;
            let to = self.index(&portal.to.level)?;
            if from == to {
                return Err(LevelNavError2d::SameLevel.into());
            }
            if !departures.insert((from, portal.from.cell))
                || (portal.two_way && !departures.insert((to, portal.to.cell)))
            {
                return Err(WorldError::Invalid("only one outgoing portal per cell"));
            }
        }
        if let Some(trip) = &self.route {
            self.index(&trip.start.level)?;
            self.index(&trip.goal.level)?;
        }
        Ok(())
    }

    /// Bind one grid per ID, regardless of load order. Rebuild the plan when
    /// collision tiles or dynamic obstacles change. Grids are never cloned.
    ///
    /// # Errors
    /// Rejects missing or extra grids, excessive total area, blocked portals,
    /// invalid endpoints and unreachable routes.
    pub fn plan(&self, grids: &[(&str, &TileNavGrid2d)]) -> Result<Plan> {
        let plan = self.preview_plan(grids, &[])?;
        if self.route.is_some() && plan.route.is_none() {
            return Err(WorldError::NoPath);
        }
        Ok(plan)
    }

    /// Preview a route and usable crossings with temporary cells closed.
    /// This leaves the manifest and the borrowed grids unchanged. Both pins
    /// and directions of a closed portal are omitted. Pins shared with an
    /// active portal remain visible. If a trip was requested but no path
    /// remains, the returned plan has no route and can still be displayed.
    ///
    /// # Errors
    /// Rejects invalid grids, declarations and static portal endpoints, over
    /// [`MAX_BLOCKS`] closures, duplicate cells and edits outside walkable space.
    pub fn preview_plan(
        &self,
        grids: &[(&str, &TileNavGrid2d)],
        blocked: &[Address],
    ) -> Result<Plan> {
        let (nav, floors) = self.bind(grids, blocked)?;
        let route = if let Some(trip) = &self.route {
            let start = trip.start.point();
            let goal = trip.goal.point();
            let path = if blocked.is_empty() {
                nav.find_path(start, goal, MAX_CELLS)?
            } else {
                let mut field = nav.flow_to(goal, MAX_CELLS)?;
                let changes = blocked
                    .iter()
                    .map(|p| (p.point(), true))
                    .collect::<Vec<_>>();
                field.update_obstacles(&changes, MAX_CELLS)?;
                field.path_from(start)?
            };
            path.map(|cells| {
                cells
                    .into_iter()
                    .map(|p| self.index(p.level).map(|id| (id, p.cell)))
                    .collect::<Result<Vec<_>>>()
            })
            .transpose()?
        } else {
            None
        };
        Ok(Plan { floors, route })
    }

    /// Reuse the checked directed links and borrowed grids for new queries.
    /// The optional trip is not searched. For many starts at one destination,
    /// call [`LevelNav2d::flow_to`] on the returned network.
    ///
    /// # Errors
    /// Rejects invalid manifests, grid sets, budgets and blocked portals.
    pub fn navigation<'a>(&'a self, grids: &[(&str, &'a TileNavGrid2d)]) -> Result<LevelNav2d<'a>> {
        Ok(self.bind(grids, &[])?.0)
    }

    fn bind<'a>(
        &'a self,
        grids: &[(&str, &'a TileNavGrid2d)],
        blocked: &[Address],
    ) -> Result<(LevelNav2d<'a>, Vec<FloorPlan>)> {
        self.validate()?;
        if blocked.len() > MAX_BLOCKS {
            return Err(WorldError::Invalid("too many temporary obstacles"));
        }
        if grids.len() != self.levels.len() {
            return Err(WorldError::Invalid("expected one grid per level"));
        }
        let mut nav = LevelNav2d::default();
        let mut ordered = Vec::with_capacity(grids.len());
        let mut remaining = MAX_CELLS;
        for level in &self.levels {
            let (_, grid) = grids
                .iter()
                .find(|(id, _)| *id == level.id)
                .ok_or(WorldError::Invalid("missing grid for world level"))?;
            let [w, h] = grid.grid().map(|n| n as usize);
            remaining = remaining
                .checked_sub(w.saturating_mul(h))
                .ok_or(WorldError::Invalid("world grid budget exceeded"))?;
            nav.add_level(&level.id, grid)?;
            ordered.push(*grid);
        }
        let mut closed = BTreeSet::new();
        for address in blocked {
            let level = self.index(&address.level)?;
            let [x, y] = address.cell;
            let [w, h] = ordered[level].grid();
            if x >= w || y >= h {
                return Err(LevelNavError2d::OutsideMap.into());
            }
            if !ordered[level].is_walkable(address.cell) {
                return Err(LevelNavError2d::StaticObstacle.into());
            }
            if !closed.insert((level, address.cell)) {
                return Err(LevelNavError2d::DuplicateChange.into());
            }
        }
        let mut floors = vec![FloorPlan::default(); grids.len()];
        for (i, portal) in self.portals.iter().enumerate() {
            let from = portal.from.point();
            let to = portal.to.point();
            let (a, b) = (self.index(from.level)?, self.index(to.level)?);
            if !ordered[a].is_walkable(from.cell) || !ordered[b].is_walkable(to.cell) {
                return Err(WorldError::BlockedPortal(i));
            }
            if closed.contains(&(a, from.cell)) || closed.contains(&(b, to.cell)) {
                continue;
            }
            if portal.two_way {
                nav.connect_both(from, to)?;
                floors[b].exits.insert(to.cell, (a, from.cell));
            } else {
                nav.connect(from, to)?;
            }
            floors[a].exits.insert(from.cell, (b, to.cell));
            floors[a].pins.insert(from.cell);
            floors[b].pins.insert(to.cell);
        }
        Ok((nav, floors))
    }
}
