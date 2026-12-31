//! A hint is local to this game, never serialized or uploaded as terrain.
//! Preview and command share the terminal rule used by the simulation.

use super::{Cell, Game, TileRouteOutcome2d, TileVisibility2d};
use std::time::Duration;
use yuyib::prelude::TileNavOutcome2d;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Aim {
    Travel(Cell),
    Explore,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Query {
    aim: Aim,
    from: Cell,
    underway: Option<Cell>,
    raised: bool,
    explored: usize,
    lit: [bool; 3],
}

pub(super) struct Hint {
    key: Query,
    path: Vec<Cell>,
    outcome: TileRouteOutcome2d,
}

impl Game {
    pub fn suggest(&mut self, goal: Option<Cell>) -> bool {
        let Some(goal) = goal.filter(|&p| {
            !self.status.paused
                && !self.status.won()
                && self.fog.is_explored(p)
                && self.nav.is_walkable(p)
        }) else {
            self.hint = None;
            return false;
        };
        self.forecast(Aim::Travel(goal))
    }

    pub fn suggest_exploration(&mut self) -> bool {
        if self.status.paused || self.status.won() || self.moving() {
            self.hint = None;
            return false;
        }
        self.forecast(Aim::Explore)
    }

    /// Search once for a reachable chart edge. Even for a hidden neighbour
    /// the goal test reads visibility only. Off-map coordinates never count.
    fn frontier(&self) -> (TileRouteOutcome2d, Vec<Cell>) {
        let search = self
            .nav
            .find_nearest_where(
                self.route.cell(),
                self.tiles.len(),
                |p| self.fog.is_explored(p),
                |[x, y]| {
                    [[0, -1], [1, 0], [0, 1], [-1, 0]]
                        .into_iter()
                        .any(|[dx, dy]| {
                            let p = [x.wrapping_add_signed(dx), y.wrapping_add_signed(dy)];
                            self.fog.visibility(p) == Some(TileVisibility2d::Unknown)
                        })
                },
            )
            .expect("the traveller is on this island");
        match search.outcome {
            TileNavOutcome2d::Found(mut path) => {
                path.remove(0);
                (TileRouteOutcome2d::Ready(path.len()), path)
            }
            TileNavOutcome2d::Unreachable => (TileRouteOutcome2d::Unreachable, Vec::new()),
            TileNavOutcome2d::BudgetExhausted => (TileRouteOutcome2d::BudgetExhausted, Vec::new()),
        }
    }

    /// Returns true only for a new search. The island only gains known cells
    /// between resets. Loading a checkpoint constructs a fresh game.
    fn forecast(&mut self, aim: Aim) -> bool {
        let key = Query {
            aim,
            from: self.route.cell(),
            underway: if self.route.segment_elapsed().is_zero() {
                None
            } else {
                self.route.remaining().next()
            },
            raised: self.status.raised,
            explored: self.fog.stats().explored,
            lit: self.status.lit,
        };
        if self.hint.as_ref().is_some_and(|hint| hint.key == key) {
            return false;
        }
        let (mut outcome, mut path) = match aim {
            Aim::Travel(goal) => {
                let plan = self
                    .route
                    .preview_where(&self.nav, goal, |cell| self.fog.is_explored(cell))
                    .expect("known destination on this island");
                (plan.plan.outcome, plan.into_cells())
            }
            Aim::Explore => self.frontier(),
        };
        // Apply the same terminal trigger as advance_until. A click beyond
        // the final light stops at its door even if the request was longer.
        let mut status = self.status;
        if let Some(i) = path.iter().position(|&cell| {
            status.visit(cell);
            status.won()
        }) {
            path.truncate(i + 1);
            outcome = TileRouteOutcome2d::Ready(path.len());
        }
        self.hint = Some(Hint { key, path, outcome });
        true
    }

    pub(super) fn explore(&mut self) {
        self.suggest_exploration();
        let Some(hint) = self.hint.take() else {
            return;
        };
        let Some(&goal) = hint.path.last() else {
            self.status.message = match hint.outcome {
                TileRouteOutcome2d::BudgetExhausted => "Сузьте область поиска",
                _ => "Всё доступное разведано",
            };
            return;
        };
        // The idle traveller has no in-flight edge. Revalidate this exact
        // bounded queue rather than asking A* to break tied paths differently.
        if self
            .route
            .resume_where(&self.nav, &hint.path, Duration::ZERO, |p| {
                self.fog.is_explored(p)
            })
            .is_err()
        {
            self.status.message = "Не удалось проложить путь";
            return;
        }
        self.follow_target(goal);
        self.status.message = "Идём к границе тумана";
    }

    pub fn preview_cells(&self) -> impl Iterator<Item = Cell> + '_ {
        self.hint.iter().flat_map(|hint| hint.path.iter().copied())
    }

    pub fn preview_outcome(&self) -> Option<TileRouteOutcome2d> {
        self.hint.as_ref().map(|hint| hint.outcome)
    }

    pub fn preview_goal(&self) -> Option<Cell> {
        self.hint.as_ref()?.path.last().copied()
    }
}
