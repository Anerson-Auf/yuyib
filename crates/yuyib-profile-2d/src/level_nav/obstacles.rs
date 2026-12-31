//! Incremental repair of reverse distances for a batch of temporary blockers.

use super::{Costs, LevelCell2d, LevelFlow2d, LevelNav2d, LevelNavError2d, Node};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap, VecDeque},
};

#[cfg(test)]
#[path = "obstacle_tests.rs"]
mod tests;

/// Work published by one successful [`LevelFlow2d::update_obstacles`] call.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LevelFlowUpdate2d {
    /// Cells whose temporary occupancy actually changed.
    pub obstacles_changed: usize,
    /// Distinct cells edited, invalidated or assigned a shorter distance.
    /// For a full rebuild this counts the entire dense field.
    pub touched: usize,
    /// Cells with a new distance, including arrivals and losses of reachability.
    pub distances_changed: usize,
    /// The batch triggered a full breadth-first search in a dense field.
    pub rebuilt: bool,
}

impl LevelFlow2d<'_> {
    /// Number of temporary blockers. Static walls are excluded.
    #[must_use]
    pub fn obstacle_count(&self) -> usize {
        self.blocked.len()
    }

    /// Check local occupancy. An open cell may still have no path to the goal.
    ///
    /// # Errors
    /// Returns an error for an unknown level or an out-of-bounds cell.
    pub fn is_blocked(&self, cell: LevelCell2d<'_>) -> Result<bool, LevelNavError2d> {
        let node = self.nav.resolve(cell)?;
        Ok(!self.nav.open(node) || self.blocked.contains(&node))
    }

    /// Atomically close (`true`) or reopen (`false`) cells in this field only.
    ///
    /// Each address may appear once per call. Repeating its current state is a
    /// no-op. A blocked endpoint disables every crossing through that cell.
    /// Closing the goal clears all distances. Reopening it also respects any
    /// changes made while it was closed. The source grids, other fields and
    /// [`LevelNav2d::find_path`] are unaffected. Apply physical collisions separately.
    ///
    /// Both the number of input entries and the number of distinct cells touched
    /// must fit `budget`. Neighbour checks do not consume separate cells. A field
    /// holds at most [`LevelNav2d::MAX_VISITS`] temporary obstacles. For broad
    /// changes a dense field may rebuild if its entire area fits `budget`.
    /// Smaller budgets force local propagation, as do sparse fields.
    ///
    /// # Errors
    /// Rejects invalid addresses, repeated entries, static walls, invalid budgets
    /// and excess obstacles. [`LevelNavError2d::SearchLimit`] means the batch or its
    /// propagation exceeded the budget. Any error leaves the field unchanged.
    pub fn update_obstacles(
        &mut self,
        changes: &[(LevelCell2d<'_>, bool)],
        budget: usize,
    ) -> Result<LevelFlowUpdate2d, LevelNavError2d> {
        if !(1..=LevelNav2d::MAX_VISITS).contains(&budget) {
            return Err(LevelNavError2d::InvalidBudget);
        }
        if changes.len() > budget {
            return Err(LevelNavError2d::SearchLimit);
        }
        let mut edits = HashMap::new();
        for &(cell, closed) in changes {
            let at = self.nav.resolve(cell)?;
            if !self.nav.open(at) {
                return Err(LevelNavError2d::StaticObstacle);
            }
            if edits.insert(at, closed).is_some() {
                return Err(LevelNavError2d::DuplicateChange);
            }
        }
        edits.retain(|at, closed| self.blocked.contains(at) != *closed);
        if edits.is_empty() {
            return Ok(LevelFlowUpdate2d::default());
        }
        let adding = edits.values().filter(|&&closed| closed).count();
        let removing = edits.len() - adding;
        if self.blocked.len() - removing + adding > LevelNav2d::MAX_VISITS {
            return Err(LevelNavError2d::ObstacleLimit);
        }
        // For widespread changes a dense breadth-first pass costs less than
        // allocating a hash entry for every isolated cell. Only consider that
        // path when the caller has budgeted for the entire grid.
        let local = match &self.costs {
            Costs::Dense(floors) => {
                let area = floors.iter().map(|floor| floor.costs.len()).sum::<usize>();
                if area <= budget {
                    budget.min((area / 128).max(64))
                } else {
                    budget
                }
            }
            Costs::Sparse(_) => budget,
        };
        if edits.len() > local {
            return self.rebuild(edits);
        }
        let mut repair = Repair {
            costs: edits.keys().copied().map(|at| (at, None)).collect(),
            edits,
            budget: local,
        };
        match repair.invalidate(self).and_then(|()| repair.relax(self)) {
            Ok(()) => Ok(repair.commit(self)),
            Err(LevelNavError2d::SearchLimit) if local < budget => self.rebuild(repair.edits),
            Err(error) => Err(error),
        }
    }

    fn rebuild(
        &mut self,
        edits: HashMap<Node, bool>,
    ) -> Result<LevelFlowUpdate2d, LevelNavError2d> {
        let Costs::Dense(previous) = &self.costs else {
            return Err(LevelNavError2d::SearchLimit);
        };
        let area = previous
            .iter()
            .map(|floor| floor.costs.len())
            .sum::<usize>();
        let mut next = Costs::new(self.nav, area);
        let occupied = self
            .blocked
            .iter()
            .copied()
            .filter(|node| !edits.contains_key(node))
            .chain(
                edits
                    .iter()
                    .filter_map(|(&node, &closed)| closed.then_some(node)),
            );
        // Reserve blockers as visited during the private search. Erase these
        // markers before distance comparisons or publication.
        for at in occupied.clone() {
            next.set(at, 0);
        }
        let reachable = next.fill(self.nav, self.goal, &self.incoming, area)?;
        for at in occupied {
            next.clear(at);
        }
        let Costs::Dense(updated) = &next else {
            return Err(LevelNavError2d::SearchLimit);
        };
        let distances_changed = previous
            .iter()
            .zip(updated)
            .map(|(old, new)| {
                old.costs
                    .iter()
                    .zip(&new.costs)
                    .filter(|(l, r)| l != r)
                    .count()
            })
            .sum();
        let report = LevelFlowUpdate2d {
            obstacles_changed: edits.len(),
            touched: area,
            distances_changed,
            rebuilt: true,
        };
        self.apply_edits(edits);
        self.reachable = reachable;
        self.costs = next;
        Ok(report)
    }

    fn apply_edits(&mut self, edits: HashMap<Node, bool>) {
        for (node, closed) in edits {
            if closed {
                self.blocked.insert(node);
            } else {
                self.blocked.remove(&node);
            }
        }
    }

    fn predecessors(&self, node: Node) -> impl Iterator<Item = Node> + '_ {
        LevelNav2d::adjacent(node)
            .chain(self.incoming.get(&node).into_iter().flatten().copied())
            .filter(|&before| self.nav.open(before))
    }
}

struct Repair {
    edits: HashMap<Node, bool>,
    // Missing keys keep the old distance. None explicitly removes a distance.
    costs: HashMap<Node, Option<u32>>,
    budget: usize,
}

impl Repair {
    fn set(&mut self, node: Node, cost: Option<u32>) -> Result<(), LevelNavError2d> {
        if self.costs.len() == self.budget && !self.costs.contains_key(&node) {
            return Err(LevelNavError2d::SearchLimit);
        }
        self.costs.insert(node, cost);
        Ok(())
    }

    fn blocked(&self, field: &LevelFlow2d<'_>, at: Node) -> bool {
        self.edits
            .get(&at)
            .copied()
            .unwrap_or_else(|| field.blocked.contains(&at))
    }

    // Only invalidate predecessors that lost every shortest successor. This
    // also cuts off disconnected cycles without repeatedly raising their costs.
    fn invalidate(&mut self, field: &LevelFlow2d<'_>) -> Result<(), LevelNavError2d> {
        let old = &field.costs;
        let mut lost: VecDeque<_> = self
            .edits
            .keys()
            .filter_map(|&node| old.get(node).map(|d| (node, d)))
            .collect();
        while let Some((at, depth)) = lost.pop_front() {
            for before in field.predecessors(at) {
                if self.costs.contains_key(&before) || old.get(before) != Some(depth + 1) {
                    continue;
                }
                if field
                    .nav
                    .neighbors(before)
                    .any(|n| old.get(n) == Some(depth) && !self.costs.contains_key(&n))
                {
                    continue;
                }
                self.set(before, None)?;
                lost.push_back((before, depth + 1));
            }
        }
        Ok(())
    }

    // The boundary can contain several distances. Propagate its shortest
    // proposals first, including shortcuts through newly reopened cells.
    fn relax(&mut self, field: &LevelFlow2d<'_>) -> Result<(), LevelNavError2d> {
        let mut pending = BinaryHeap::new();
        for &at in self.costs.keys() {
            if self.blocked(field, at) {
                continue;
            }
            let best = if at == field.goal {
                Some(0)
            } else {
                field
                    .nav
                    .neighbors(at)
                    .filter(|n| !self.costs.contains_key(n))
                    .filter_map(|n| field.costs.get(n))
                    .min()
                    .map(|cost| cost + 1)
            };
            if let Some(depth) = best {
                pending.push(Reverse((depth, at)));
            }
        }
        for &Reverse((depth, at)) in &pending {
            self.costs.insert(at, Some(depth));
        }
        while let Some(Reverse((depth, at))) = pending.pop() {
            if self.costs[&at] != Some(depth) {
                continue;
            }
            for before in field.predecessors(at) {
                if self.blocked(field, before) {
                    continue;
                }
                let current = self
                    .costs
                    .get(&before)
                    .copied()
                    .unwrap_or_else(|| field.costs.get(before));
                if current.is_none_or(|cost| cost > depth + 1) {
                    self.set(before, Some(depth + 1))?;
                    pending.push(Reverse((depth + 1, before)));
                }
            }
        }
        Ok(())
    }

    fn commit(self, field: &mut LevelFlow2d<'_>) -> LevelFlowUpdate2d {
        let mut report = LevelFlowUpdate2d {
            obstacles_changed: self.edits.len(),
            touched: self.costs.len(),
            distances_changed: 0,
            rebuilt: false,
        };
        field.apply_edits(self.edits);
        for (at, new) in self.costs {
            let old = field.costs.get(at);
            if old == new {
                continue;
            }
            report.distances_changed += 1;
            if let Some(depth) = new {
                field.costs.set(at, depth);
                field.reachable += usize::from(old.is_none());
            } else {
                field.costs.clear(at);
                field.reachable -= 1;
            }
        }
        report
    }
}
