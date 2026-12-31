//! Reverse distances for many starting cells sharing one destination.

use super::{LevelCell2d, LevelNav2d, LevelNavError2d, Node};
use std::collections::{HashMap, HashSet, VecDeque};

#[path = "obstacles.rs"]
mod obstacles;
pub use obstacles::LevelFlowUpdate2d;

#[cfg(test)]
#[path = "flow_tests.rs"]
mod tests;

/// One reverse breadth-first search shared by agents on multiple floors.
/// The network and its grids stay borrowed. Use [`Self::update_obstacles`]
/// for temporary doors or blockers specific to this field. Rebuild the network
/// after editing the source grids or links.
///
/// Use [`LevelNav2d::find_path`] for an isolated start and goal. This field
/// is useful when many callers need the same destination, such as a level exit.
#[derive(Debug)]
pub struct LevelFlow2d<'a> {
    nav: &'a LevelNav2d<'a>,
    goal: Node,
    costs: Costs,
    reachable: usize,
    incoming: HashMap<Node, Vec<Node>>,
    blocked: HashSet<Node>,
}

#[derive(Debug)]
enum Costs {
    Dense(Vec<Floor>),
    Sparse(HashMap<Node, u32>),
}

#[derive(Debug)]
struct Floor {
    width: usize,
    costs: Vec<u32>,
}

impl Floor {
    fn index(&self, [x, y]: [u32; 2]) -> usize {
        y as usize * self.width + x as usize
    }
}

impl Costs {
    fn new(nav: &LevelNav2d<'_>, budget: usize) -> Self {
        // Only use dense storage when *all* cells fit the caller's budget.
        // On very large disconnected grids a tiny reachable island still works.
        let fits = nav.levels.iter().try_fold(budget, |remaining, (_, g)| {
            let [w, h] = g.grid().map(|n| n as usize);
            remaining.checked_sub(w.checked_mul(h)?)
        });
        if fits.is_none() {
            return Self::Sparse(HashMap::new());
        }
        let floors = nav
            .levels
            .iter()
            .map(|(_, grid)| {
                let [width, height] = grid.grid().map(|n| n as usize);
                Floor {
                    width,
                    costs: vec![u32::MAX; width * height],
                }
            })
            .collect();
        Self::Dense(floors)
    }

    fn get(&self, node: Node) -> Option<u32> {
        match self {
            Self::Dense(floors) => {
                let floor = &floors[node.level];
                let cost = floor.costs[floor.index(node.cell)];
                (cost != u32::MAX).then_some(cost)
            }
            Self::Sparse(costs) => costs.get(&node).copied(),
        }
    }

    fn fill(
        &mut self,
        nav: &LevelNav2d<'_>,
        goal: Node,
        incoming: &HashMap<Node, Vec<Node>>,
        budget: usize,
    ) -> Result<usize, LevelNavError2d> {
        if self.get(goal).is_some() {
            return Ok(0);
        }
        self.set(goal, 0);
        let mut reachable = 1;
        let mut frontier = VecDeque::from([(goal, 0u32)]);
        while let Some((at, cost)) = frontier.pop_front() {
            let links = incoming.get(&at).into_iter().flatten().copied();
            for before in LevelNav2d::adjacent(at).chain(links) {
                if !nav.open(before) || self.get(before).is_some() {
                    continue;
                }
                if reachable == budget {
                    return Err(LevelNavError2d::SearchLimit);
                }
                self.set(before, cost + 1);
                reachable += 1;
                frontier.push_back((before, cost + 1));
            }
        }
        Ok(reachable)
    }

    fn clear(&mut self, node: Node) {
        match self {
            Self::Dense(_) => self.set(node, u32::MAX),
            Self::Sparse(costs) => {
                costs.remove(&node);
            }
        }
    }

    fn set(&mut self, node: Node, depth: u32) {
        match self {
            Self::Dense(floors) => {
                let floor = &mut floors[node.level];
                let idx = floor.index(node.cell);
                floor.costs[idx] = depth;
            }
            Self::Sparse(costs) => {
                costs.insert(node, depth);
            }
        }
    }
}

impl LevelNav2d<'_> {
    /// Build distances to one goal, following portals in their allowed direction.
    /// Each grid step and each crossing costs one. A blocked goal produces an
    /// empty field. The budget counts distinct reachable cells, including the goal.
    /// At most `budget` distances are stored. Storage is dense when all registered
    /// grids fit and sparse otherwise. The field retains reverse links for edits.
    ///
    /// # Errors
    /// Rejects invalid goals and budgets outside `1..=MAX_VISITS`. Returns
    /// [`LevelNavError2d::SearchLimit`] instead of publishing a partial field.
    pub fn flow_to(
        &self,
        goal: LevelCell2d<'_>,
        budget: usize,
    ) -> Result<LevelFlow2d<'_>, LevelNavError2d> {
        if !(1..=Self::MAX_VISITS).contains(&budget) {
            return Err(LevelNavError2d::InvalidBudget);
        }
        let goal = self.resolve(goal)?;
        if !self.open(goal) {
            return Ok(LevelFlow2d {
                nav: self,
                goal,
                costs: Costs::Sparse(HashMap::new()),
                reachable: 0,
                incoming: HashMap::new(),
                blocked: HashSet::new(),
            });
        }
        let mut incoming = HashMap::<Node, Vec<Node>>::new();
        for (&from, destinations) in &self.edges {
            for &to in destinations {
                incoming.entry(to).or_default().push(from);
            }
        }
        let mut costs = Costs::new(self, budget);
        let reachable = costs.fill(self, goal, &incoming, budget)?;
        Ok(LevelFlow2d {
            nav: self,
            goal,
            costs,
            reachable,
            incoming,
            blocked: HashSet::new(),
        })
    }
}

impl<'a> LevelFlow2d<'a> {
    /// Destination used to build the field.
    #[must_use]
    pub fn goal(&self) -> LevelCell2d<'a> {
        self.nav.address(self.goal)
    }

    /// Count of cells from which the destination can be reached.
    #[must_use]
    pub const fn reachable_cells(&self) -> usize {
        self.reachable
    }

    /// Minimum number of moves, including transfers. Returns zero at an open
    /// goal and `None` on blocked or unreachable cells.
    ///
    /// # Errors
    /// Rejects unknown levels and coordinates outside their grid.
    pub fn distance(&self, start: LevelCell2d<'_>) -> Result<Option<usize>, LevelNavError2d> {
        Ok(self.costs.get(self.nav.resolve(start)?).map(|n| n as usize))
    }

    fn next(&self, at: Node) -> Option<Node> {
        let nearer = self.costs.get(at)?.checked_sub(1)?;
        // Forward order makes ties identical to find_path regardless of the
        // hash order used to visit incoming portals during the reverse search.
        self.nav
            .neighbors(at)
            .find(|&node| self.costs.get(node) == Some(nearer))
    }

    /// First step without allocating a route. A different level means a portal.
    /// Returns `None` at the goal and when no route exists. Use [`Self::distance`]
    /// to distinguish the two cases.
    ///
    /// # Errors
    /// Rejects unknown levels and coordinates outside their grid.
    pub fn next_cell(
        &self,
        start: LevelCell2d<'_>,
    ) -> Result<Option<LevelCell2d<'a>>, LevelNavError2d> {
        Ok(self
            .next(self.nav.resolve(start)?)
            .map(|node| self.nav.address(node)))
    }

    /// Build one path in the same order as [`LevelNav2d::find_path`].
    /// The returned path includes both endpoints. No new search is performed.
    ///
    /// # Errors
    /// Rejects unknown levels and coordinates outside their grid.
    pub fn path_from(
        &self,
        start: LevelCell2d<'_>,
    ) -> Result<Option<Vec<LevelCell2d<'a>>>, LevelNavError2d> {
        let mut node = self.nav.resolve(start)?;
        let Some(cost) = self.costs.get(node) else {
            return Ok(None);
        };
        let mut path = Vec::with_capacity(cost as usize + 1);
        path.push(self.nav.address(node));
        while let Some(next) = self.next(node) {
            path.push(self.nav.address(next));
            node = next;
        }
        debug_assert_eq!(node, self.goal);
        Ok(Some(path))
    }
}
