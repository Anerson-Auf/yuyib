//! A local manifest links independent maps by tile coordinates.
use super::{
    Result,
    map::{self, Map, Terrain},
    route::{self, Strip},
};

use std::{collections::BTreeSet, path::Path};
use yuyib::{
    game_2d::TileNavGrid2d,
    profile_2d::world_file::{MAX_CELLS, MAX_FILE, Manifest},
    tiled::ImportedTiledMap,
};

#[cfg(test)]
#[path = "world_manifest_tests.rs"]
mod tests;

use yuyib::profile_2d::world_file::Cell;
pub(super) use yuyib::profile_2d::world_file::Exits;

struct Overlay {
    pins: BTreeSet<Cell>,
    exits: Exits,
    path: Vec<Strip>,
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

fn overlays(
    manifest: &Manifest,
    grids: &[(&str, &TileNavGrid2d)],
) -> Result<(Vec<Overlay>, Option<usize>)> {
    let plan = manifest.plan(grids)?;
    let steps = plan.steps();
    let mut paths = (0..plan.floors.len())
        .map(|_| Vec::new())
        .collect::<Vec<_>>();
    for visit in plan.segments() {
        let path = &mut paths[visit[0].0];
        let cells = visit.iter().map(|(_, p)| *p).collect::<Vec<_>>();
        path.extend(route::strips(&cells, map::MAX_MODELS - path.len())?);
    }
    let views = plan
        .floors
        .into_iter()
        .zip(paths)
        .map(|(floor, path)| Overlay {
            pins: floor.pins,
            exits: floor.exits,
            path,
        })
        .collect();
    Ok((views, steps))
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
    let grids = manifest
        .levels
        .iter()
        .zip(&inputs)
        .map(|(level, data)| (level.id.as_str(), &data.nav))
        .collect::<Vec<_>>();
    let (overlays, steps) = overlays(&manifest, &grids)?;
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
