//! Reachability diagnostics share the route planner with the runtime.
use super::{Address, MAX_BLOCKS, WorldDocument, WorldError};
use serde::Serialize;
use yuyib_profile_2d::{
    LevelCell2d,
    world_file::{Cell, MAX_CELLS},
};

/// Counts open cells only. Coordinates are local to the named floor.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct FloorReach {
    pub id: String,
    pub grid: [u32; 2],
    pub walkable: usize,
    pub reachable: usize,
    pub first_unreachable: Option<Cell>,
    pub max_steps: Option<usize>,
    pub farthest: Option<Cell>,
    #[serde(skip)]
    distances: Vec<Option<u32>>,
}

impl FloorReach {
    /// Steps from this cell, including all transfers.
    /// Returns None outside the grid, on blocked cells and on isolated islands.
    pub fn distance(&self, [x, y]: Cell) -> Option<u32> {
        if x >= self.grid[0] || y >= self.grid[1] {
            return None;
        }
        let index = u64::from(y) * u64::from(self.grid[0]) + u64::from(x);
        self.distances
            .get(usize::try_from(index).ok()?)
            .copied()
            .flatten()
    }
}

/// One goal on a directed world graph. The selected trip is not a constraint.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct WorldReach {
    pub goal: Address,
    /// Temporary closures used by this query, in the order supplied.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub blocked: Vec<Address>,
    pub goal_open: bool,
    pub walkable: usize,
    pub reachable: usize,
    pub levels: Vec<FloorReach>,
}

impl WorldReach {
    /// True only when the goal is open and every walkable cell can reach it.
    pub fn complete(&self) -> bool {
        self.goal_open && self.walkable == self.reachable
    }
}

impl WorldDocument {
    /// Build one reverse field for all floors, even when the authored trip
    /// itself is unreachable. Invalid portals and out-of-bounds goals fail.
    pub fn reach(&self, goal: &Address) -> std::result::Result<WorldReach, WorldError> {
        self.reach_with_obstacles(goal, &[])
    }

    /// Probe closed doors without modifying the project or the collision grids.
    /// Temporary closures are excluded from the walkable count. Closing either
    /// end of a portal disables it without invalidating the authored link.
    pub fn reach_with_obstacles(
        &self,
        goal: &Address,
        blocked: &[Address],
    ) -> std::result::Result<WorldReach, WorldError> {
        if blocked.len() > MAX_BLOCKS {
            return Err(WorldError::Invalid("too many temporary obstacles"));
        }
        let world = self.manifest();
        let grids = world
            .levels
            .iter()
            .map(|l| (l.id.as_str(), &self.state.sheets[&l.map].nav))
            .collect::<Vec<_>>();
        let nav = world.navigation(&grids)?;
        let mut flow = nav.flow_to(goal.point(), MAX_CELLS)?;
        let changes = blocked
            .iter()
            .map(|p| (p.point(), true))
            .collect::<Vec<_>>();
        flow.update_obstacles(&changes, MAX_CELLS)?;
        let mut report = WorldReach {
            goal: goal.clone(),
            blocked: blocked.to_vec(),
            goal_open: flow.distance(goal.point())?.is_some(),
            walkable: 0,
            reachable: flow.reachable_cells(),
            levels: Vec::with_capacity(grids.len()),
        };
        for (id, grid) in grids {
            let [w, h] = grid.grid();
            let mut floor = FloorReach {
                id: id.to_owned(),
                grid: [w, h],
                walkable: 0,
                reachable: 0,
                first_unreachable: None,
                max_steps: None,
                farthest: None,
                distances: Vec::with_capacity((w * h) as usize),
            };
            for y in 0..h {
                for x in 0..w {
                    let cell = [x, y];
                    let at = LevelCell2d::new(id, cell);
                    let step = flow.distance(at)?;
                    // At most MAX_CELLS cells are included in a valid project.
                    floor.distances.push(step.map(|n| n as u32));
                    if !grid.is_walkable(cell) || (!blocked.is_empty() && flow.is_blocked(at)?) {
                        continue;
                    }
                    floor.walkable += 1;
                    if let Some(n) = step {
                        floor.reachable += 1;
                        if floor.max_steps.is_none_or(|old| n > old) {
                            floor.max_steps = Some(n);
                            floor.farthest = Some(cell);
                        }
                    } else {
                        floor.first_unreachable.get_or_insert(cell);
                    }
                }
            }
            report.walkable += floor.walkable;
            report.levels.push(floor);
        }
        Ok(report)
    }
}
