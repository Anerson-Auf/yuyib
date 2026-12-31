//! Extend a trip without changing any step already queued.

use super::{
    Duration, TileNavGrid2d, TileNavOutcome2d, TileRoute2d, TileRouteError2d, TileRouteOutcome2d,
    TileRoutePlan2d, TileRoutePreview2d, VecDeque,
};
use yuyib_game_2d::TileNavStats2d;

struct Extension {
    // The plan covers the whole trip. Only the new steps are stored here.
    plan: TileRoutePlan2d,
    tail: VecDeque<[u32; 2]>,
}

impl Extension {
    fn without_search(outcome: TileRouteOutcome2d) -> Self {
        Self {
            plan: TileRoutePlan2d {
                outcome,
                stats: TileNavStats2d::default(),
            },
            tail: VecDeque::new(),
        }
    }
}

impl TileRoute2d {
    /// Predicts [`Self::append_where`] using the same stable movement rule.
    /// The snapshot includes the entire retained path and its partial step.
    /// Failed plans have no cells or duration. When idle, this is equivalent
    /// to [`Self::preview_where`].
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::append_where`].
    pub fn preview_append_where(
        &self,
        nav: &TileNavGrid2d,
        goal: [u32; 2],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileRoutePreview2d, TileRouteError2d> {
        let Some(from) = self.destination() else {
            return self.preview_where(nav, goal, allowed);
        };
        let Extension { plan, mut tail } = self.extension(nav, from, goal, allowed)?;
        let mut elapsed = Duration::ZERO;
        if matches!(plan.outcome, TileRouteOutcome2d::Ready(_)) {
            tail.reserve_exact(self.remaining.len());
            for cell in self.remaining().rev() {
                tail.push_front(cell);
            }
            elapsed = self.elapsed;
        }
        Ok(TileRoutePreview2d {
            plan,
            remaining: tail,
            step: self.config.step,
            elapsed,
        })
    }

    /// Adds a goal after the current destination, preserving the exact queued
    /// cells and partial progress. An idle trip uses [`Self::move_to_where`].
    /// Repeating the destination leaves the trip unchanged without checking
    /// the path or spending any search budget, even at the waypoint limit.
    ///
    /// For a new leg, checks the current centre and queued steps with the
    /// stable `allowed` rule and searches only from the old destination.
    /// Each retained step reduces the `max_nodes` budget by one. `Ready(n)`
    /// counts the entire queue. Statistics cover only the new search.
    ///
    /// A blocked prefix yields `Unreachable`. This also applies if a legacy
    /// [`Self::resume_where`] queue enters its final cell before the last step.
    /// Turning that cell into an intermediate goal would lose the intended
    /// visit on [restore](Self::resume_via_where). Use [`Self::move_via_where`]
    /// to replan the whole trip. All failures preserve the current route.
    ///
    /// # Errors
    ///
    /// Returns [`TileRouteError2d::WrongGrid`] on another grid or floor and
    /// [`TileRouteError2d::Outside`] for an out-of-bounds goal or a new leg
    /// exceeding [`Self::MAX_WAYPOINTS`].
    ///
    /// # Examples
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use std::time::Duration;
    /// use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
    /// use yuyib_profile_2d::TileRoute2d;
    ///
    /// let tiles = TileCollision2d::new([3, 2], vec![false; 6])?;
    /// let nav = TileNavGrid2d::from_collision([3, 2], &tiles)?;
    /// let mut route = TileRoute2d::new(&nav, [0, 0], Default::default())?;
    /// let detour = [[0, 1], [1, 1], [1, 0]];
    /// route.resume_where(&nav, &detour, Duration::from_millis(40), |_| true)?;
    /// let hint = route.preview_append_where(&nav, [2, 0], |_| true)?;
    /// assert_eq!(route.append_where(&nav, [2, 0], |_| true)?, hint.plan);
    /// assert!(route.remaining().eq(hint.remaining()));
    /// assert_eq!(route.pop_waypoint(), Some([2, 0]));
    /// assert!(route.remaining().eq(detour));
    /// # Ok(())
    /// # }
    /// ```
    pub fn append_where(
        &mut self,
        nav: &TileNavGrid2d,
        goal: [u32; 2],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileRoutePlan2d, TileRouteError2d> {
        let Some(from) = self.destination() else {
            return self.move_to_where(nav, goal, allowed);
        };
        let Extension { plan, mut tail } = self.extension(nav, from, goal, allowed)?;
        if !tail.is_empty() {
            if self.via.is_empty() {
                self.via.push(from);
            }
            self.via.push(goal);
            self.remaining.append(&mut tail);
        }
        Ok(plan)
    }

    fn extension(
        &self,
        nav: &TileNavGrid2d,
        from: [u32; 2],
        goal: [u32; 2],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<Extension, TileRouteError2d> {
        use TileRouteOutcome2d::{BudgetExhausted, Ready, Unreachable};
        self.validate(nav)?;
        let prefix = self.remaining.len();
        if from == goal {
            return Ok(Extension::without_search(Ready(prefix)));
        }
        if self.pending().len() >= Self::MAX_WAYPOINTS
            || goal[0] >= self.grid[0]
            || goal[1] >= self.grid[1]
        {
            return Err(TileRouteError2d::Outside);
        }
        if !self.valid_prefix(|cell| nav.is_walkable(cell) && allowed(cell)) {
            return Ok(Extension::without_search(Unreachable));
        }
        let result = nav
            .find_path_where(from, goal, self.config.max_nodes - prefix, allowed)
            .map_err(|_| TileRouteError2d::Outside)?;
        let mut tail = VecDeque::new();
        let outcome = match result.outcome {
            TileNavOutcome2d::Found(path) => {
                tail = path.into();
                tail.pop_front(); // The previous destination is already queued.
                Ready(prefix + tail.len())
            }
            TileNavOutcome2d::Unreachable => Unreachable,
            TileNavOutcome2d::BudgetExhausted => BudgetExhausted,
        };
        Ok(Extension {
            plan: TileRoutePlan2d {
                outcome,
                stats: result.stats,
            },
            tail,
        })
    }

    fn valid_prefix(&self, open: impl Fn([u32; 2]) -> bool) -> bool {
        if !open(self.cell) {
            return false;
        }
        // As on restore, only queued entries count. A future goal may be
        // crossed early, but the last ordered match must end the prefix.
        let mut pending = self.pending();
        for cell in self.remaining() {
            let Some((&goal, rest)) = pending.split_first() else {
                return false;
            };
            if !open(cell) {
                return false;
            }
            if cell == goal {
                pending = rest;
            }
        }
        pending.is_empty()
    }
}
