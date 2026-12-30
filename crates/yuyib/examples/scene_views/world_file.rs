//! A local manifest links independent maps by tile coordinates.
use super::{
    Result,
    map::{self, Map},
    route::{self, Strip},
};

use std::{collections::BTreeSet, path::Path};
use yuyib::profile_2d::{
    world_file::{Address, Cell, Location, MAX_FILE, Manifest, Plan},
    world_maps::LoadedWorld,
};

#[cfg(test)]
#[path = "world_manifest_tests.rs"]
mod tests;

pub(super) use yuyib::profile_2d::world_file::Exits;

struct Overlay {
    pins: BTreeSet<Cell>,
    exits: Exits,
    path: Vec<Strip>,
}

pub(super) struct Floor {
    pub id: String,
    pub map: Map,
    pub exits: Exits,
}

pub(super) struct Building {
    pub levels: Vec<Floor>,
    pub current: usize,
    pub route: Vec<Location>,
    pub blocked_route: bool,
}

fn overlays(plan: Plan) -> Result<(Vec<Overlay>, Vec<Location>)> {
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
    Ok((views, plan.route.unwrap_or_default()))
}

fn read_input(path: &Path) -> Result<LoadedWorld> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
    {
        #[cfg(feature = "world-bundle")]
        {
            use yuyib::profile_2d::world_bundle;
            let bytes = map::read_file(path, world_bundle::MAX_BUNDLE_BYTES)?;
            return Ok(world_bundle::load(&bytes)?);
        }
        #[cfg(not(feature = "world-bundle"))]
        return Err("ZIP input requires --features world-bundle".into());
    }
    let manifest = Manifest::parse(&map::read_file(path, MAX_FILE)?)?;
    LoadedWorld::load_with(manifest, |name| {
        map::read_parts(&path.with_file_name(name))
            .map_err(|e| format!("map {name} failed to load, {e}").into())
    })
}

pub(super) fn load(path: &Path, initial: Option<&str>, blocked: &[Address]) -> Result<Building> {
    let LoadedWorld {
        manifest,
        levels: inputs,
        plan,
    } = read_input(path)?;
    let first = initial.or_else(|| manifest.route.as_ref().map(|r| r.start.level.as_str()));
    let current = first.map_or(Ok(0), |id| manifest.index(id))?;
    let plan = if blocked.is_empty() {
        plan
    } else {
        let grids = manifest
            .levels
            .iter()
            .zip(&inputs)
            .map(|(level, data)| (level.id.as_str(), &data.nav))
            .collect::<Vec<_>>();
        manifest.preview_plan(&grids, blocked)?
    };
    let blocked_route = manifest.route.is_some() && plan.route.is_none();
    let (mut overlays, route) = overlays(plan)?;
    for at in blocked {
        overlays[manifest.index(&at.level)?]
            .path
            .extend(Strip::closed(at.cell)?);
    }
    let mut levels = Vec::new();
    let mut entities = 0;
    for ((level, src), mut overlay) in manifest.levels.into_iter().zip(inputs).zip(overlays) {
        overlay.path.extend(
            overlay
                .pins
                .into_iter()
                .map(|p| Strip::portal(p, overlay.exits.contains_key(&p))),
        );
        let map = Map::assemble(src.map, src.atlas, src.terrain, overlay.path)?;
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
        route,
        blocked_route,
    })
}
