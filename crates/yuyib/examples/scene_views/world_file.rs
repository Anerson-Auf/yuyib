//! A local manifest links independent maps by tile coordinates.
use super::{
    Result,
    map::{self, Map, Terrain},
    route::{self, Strip},
};
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};
use yuyib::{
    game_2d::TileNavGrid2d,
    profile_2d::{LevelCell2d, LevelNav2d},
    tiled::ImportedTiledMap,
};

#[cfg(test)]
#[path = "world_manifest_tests.rs"]
mod tests;

type Cell = [u32; 2];
pub(super) type Exits = BTreeMap<Cell, (usize, Cell)>;
const MAX_FILE: usize = 64 * 1024;
const MAX_LEVELS: usize = 8;
const MAX_CELLS: usize = 128 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Level {
    id: String,
    map: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Address {
    level: String,
    cell: Cell,
}

impl Address {
    fn point(&self) -> LevelCell2d<'_> {
        LevelCell2d::new(&self.level, self.cell)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Portal {
    from: Address,
    to: Address,
    #[serde(default)]
    two_way: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Trip {
    start: Address,
    goal: Address,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    levels: Vec<Level>,
    #[serde(default)]
    portals: Vec<Portal>,
    route: Option<Trip>,
}

#[derive(Default)]
struct Overlay {
    pins: BTreeSet<Cell>,
    exits: Exits,
    path: Vec<Strip>,
}

impl Overlay {
    fn exit(&mut self, from: Cell, to: (usize, Cell)) -> Result<()> {
        if self.exits.insert(from, to).is_some() {
            return Err("only one outgoing portal per cell in the preview".into());
        }
        Ok(())
    }
}

struct Loaded {
    map: ImportedTiledMap,
    png: Vec<u8>,
    terrain: Terrain,
    nav: TileNavGrid2d,
}

pub(super) struct Floor {
    pub id: String,
    pub map: Map,
    pub exits: Exits,
}

pub(super) struct Building {
    pub levels: Vec<Floor>,
    pub current: usize,
    pub steps: Option<usize>,
}

impl Manifest {
    fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_FILE {
            return Err("world manifest exceeds 64 KiB".into());
        }
        let manifest: Self = serde_json::from_slice(bytes)?;
        if manifest.version != 1
            || !(1..=MAX_LEVELS).contains(&manifest.levels.len())
            || manifest.portals.len() > 256
        {
            return Err("expected world version 1, 1..8 levels and up to 256 portals".into());
        }
        let mut ids = BTreeSet::new();
        for level in &manifest.levels {
            if level.id.is_empty()
                || level.id.len() > 48
                || !level
                    .id
                    .chars()
                    .all(|ch| ch.is_alphanumeric() || matches!(ch, '-' | '_'))
                || !ids.insert(&level.id)
            {
                return Err(
                    "world level IDs must be unique letters, digits, '-' or '_' up to 48 bytes"
                        .into(),
                );
            }
            map::sibling_name(&level.map, &["tmx", "ypack"])?;
        }
        Ok(manifest)
    }

    fn index(&self, id: &str) -> Result<usize> {
        self.levels
            .iter()
            .position(|l| l.id == id)
            .ok_or_else(|| format!("unknown level {id:?}").into())
    }

    fn plan(&self, grids: &[&TileNavGrid2d]) -> Result<(Vec<Overlay>, Option<usize>)> {
        let mut nav = LevelNav2d::default();
        for (level, grid) in self.levels.iter().zip(grids) {
            nav.add_level(&level.id, grid)?;
        }
        let mut views = (0..grids.len())
            .map(|_| Overlay::default())
            .collect::<Vec<_>>();
        for portal in &self.portals {
            let from = portal.from.point();
            let to = portal.to.point();
            let (a, b) = (self.index(from.level)?, self.index(to.level)?);
            if !grids[a].is_walkable(from.cell) || !grids[b].is_walkable(to.cell) {
                return Err("a portal lies outside a level, in a gap or on a wall".into());
            }
            if portal.two_way {
                nav.connect_both(from, to)?;
                views[b].exit(to.cell, (a, from.cell))?;
            } else {
                nav.connect(from, to)?;
            }
            views[a].exit(from.cell, (b, to.cell))?;
            views[a].pins.insert(from.cell);
            views[b].pins.insert(to.cell);
        }
        let Some(query) = &self.route else {
            return Ok((views, None));
        };
        let path = nav
            .find_path(query.start.point(), query.goal.point(), MAX_CELLS)?
            .ok_or("world route blocked or unreachable")?;
        // Never join the two ends of a detour through a different floor.
        for segment in path.chunk_by(|a, b| a.level == b.level) {
            let overlay = &mut views[self.index(segment[0].level)?];
            let cells = segment.iter().map(|p| p.cell).collect::<Vec<_>>();
            overlay
                .path
                .extend(route::strips(&cells, map::MAX_MODELS - overlay.path.len())?);
        }
        Ok((views, Some(path.len() - 1)))
    }
}

#[derive(Default)]
struct Budget {
    cells: usize,
    layer_cells: usize,
    pixels: u64,
    encoded: usize,
}

impl Budget {
    fn include(&mut self, map: &ImportedTiledMap, encoded: usize) -> Result<()> {
        let [w, h] = map.grid().map(|n| n as usize);
        let [x, y] = map.image_pixel_size();
        if x > 4096 || y > 4096 {
            return Err("world atlas exceeds 4096 pixels per side".into());
        }
        self.cells += w * h;
        self.layer_cells += w * h * map.visual_layers().len();
        self.pixels += u64::from(x) * u64::from(y);
        self.encoded += encoded;
        if self.cells > MAX_CELLS
            || self.layer_cells > 512 * 1024
            || self.pixels > 32 * 1024 * 1024
            || self.encoded > 32 * 1024 * 1024
        {
            return Err("world grid or atlas budget exceeded".into());
        }
        Ok(())
    }
}

pub(super) fn load(path: &Path, initial: Option<&str>) -> Result<Building> {
    let manifest = Manifest::parse(&map::read_file(path, MAX_FILE)?)?;
    let first = initial.or_else(|| manifest.route.as_ref().map(|r| r.start.level.as_str()));
    let current = first.map_or(Ok(0), |id| manifest.index(id))?;
    let mut budget = Budget::default();
    let mut inputs = Vec::new();
    for level in &manifest.levels {
        let (map, png) = map::read_parts(&path.with_file_name(&level.map))
            .map_err(|e| format!("level {} ({}) failed to load, {e}", level.id, level.map))?;
        budget.include(&map, png.len())?;
        let terrain = Terrain::new(&map, true)?;
        let nav = terrain.nav(map.grid())?;
        inputs.push(Loaded {
            map,
            png,
            terrain,
            nav,
        });
    }
    let grids = inputs.iter().map(|v| &v.nav).collect::<Vec<_>>();
    let (overlays, steps) = manifest.plan(&grids)?;
    let mut levels = Vec::new();
    let mut entities = 0;
    for ((level, src), mut overlay) in manifest.levels.into_iter().zip(inputs).zip(overlays) {
        overlay.path.extend(
            overlay
                .pins
                .into_iter()
                .map(|p| Strip::portal(p, overlay.exits.contains_key(&p))),
        );
        let map = Map::assemble(src.map, &src.png, src.terrain, overlay.path)?;
        entities += map.world.entities().len();
        if entities > 131_072 {
            return Err("world preview exceeds 131072 entities".into());
        }
        levels.push(Floor {
            id: level.id,
            map,
            exits: overlay.exits,
        });
    }
    Ok(Building {
        levels,
        current,
        steps,
    })
}
