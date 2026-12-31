//! Ordered goals share a single planning budget and a single motion queue.

use super::{
    Duration, TileNavGrid2d, TileNavOutcome2d, TileRoute2d, TileRouteError2d, TileRouteOutcome2d,
    TileRoutePlan2d, TileRoutePreview2d, VecDeque, motion_duration,
};

#[path = "append.rs"]
mod append;

impl TileRoute2d {
    /// Maximum number of requested waypoints, including the final destination
    /// and any consecutive duplicates, before normalization.
    pub const MAX_WAYPOINTS: usize = 16;

    fn pending(&self) -> &[[u32; 2]] {
        if self.via.is_empty() {
            self.remaining.back().map_or(&[], std::slice::from_ref)
        } else {
            &self.via
        }
    }

    /// Pending goals in travel order, including the final destination.
    /// Empty when idle. A regular [single-goal move](Self::move_to) yields
    /// one goal while active. Passing a later goal early does not consume it.
    pub fn waypoints(&self) -> impl ExactSizeIterator<Item = [u32; 2]> + DoubleEndedIterator + '_ {
        self.pending().iter().copied()
    }

    /// Pairs each [pending goal](Self::waypoints) with cumulative motion time
    /// from the current position. Only the unfinished part of the current
    /// step counts. Pauses and dropped frame time are excluded.
    /// The last estimate equals [`Self::remaining_duration`]. Only durations
    /// beyond [`Duration::MAX`] yield `None`.
    ///
    /// Uses the current queue without allocating or replanning. A single goal
    /// takes constant time. Intermediate goals share one forward scan.
    pub fn waypoint_arrivals(
        &self,
    ) -> impl ExactSizeIterator<Item = ([u32; 2], Option<Duration>)> + '_ {
        self.waypoint_steps().map(move |(goal, steps)| {
            (goal, motion_duration(steps, self.config.step, self.elapsed))
        })
    }

    /// Removes and returns the final goal if at least two are pending.
    /// Otherwise returns `None` and leaves the trip unchanged. Use
    /// [`Self::cancel`] to stop a trip with just one goal.
    ///
    /// Keeps the exact queued cells through the first in-order visit to the
    /// preceding goal, including any saved detour and partial step. Scans
    /// the retained path once without allocating or replanning.
    pub fn pop_waypoint(&mut self) -> Option<[u32; 2]> {
        let penultimate = self.via.len().checked_sub(2)?;
        let (_, keep) = self.waypoint_steps().nth(penultimate)?;
        let removed = self.via.pop();
        self.remaining.truncate(keep);
        self.use_implicit_destination();
        removed
    }

    // Each goal's inclusive prefix length, measured from the current centre.
    fn waypoint_steps(&self) -> impl ExactSizeIterator<Item = ([u32; 2], usize)> + '_ {
        let goals = self.waypoints();
        let count = goals.len();
        let mut cells = self.remaining();
        goals.enumerate().map(move |(index, goal)| {
            // A legacy resume_where queue may pass the destination early.
            if index + 1 == count {
                return (goal, self.remaining.len());
            }
            let found = cells.any(|cell| cell == goal);
            debug_assert!(found, "intermediate goals occur in queue order");
            (goal, self.remaining.len() - cells.len())
        })
    }

    /// Predicts [travel through ordered goals](Self::move_via_where) with the
    /// same partial first step as [a single move](Self::preview_where).
    /// Neighbouring equal goals share one search. Each following leg omits
    /// its starting cell so a junction costs no extra motion or trigger.
    ///
    /// All searches share `max_nodes` queue pops. Counters sum the work of
    /// attempted legs, including a failed leg. The frontier peak is the
    /// largest individual peak. A failed preview has no cells or duration.
    ///
    /// # Errors
    ///
    /// Returns [`TileRouteError2d::WrongGrid`] on another grid or floor and
    /// [`TileRouteError2d::Outside`] for an empty list, more than
    /// [`Self::MAX_WAYPOINTS`] goals, or any out-of-bounds goal.
    pub fn preview_via_where(
        &self,
        nav: &TileNavGrid2d,
        goals: &[[u32; 2]],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileRoutePreview2d, TileRouteError2d> {
        if let &[goal] = goals {
            return self.preview_where(nav, goal, allowed);
        }
        self.validate(nav)?;
        if !(1..=Self::MAX_WAYPOINTS).contains(&goals.len())
            || goals
                .iter()
                .any(|&[x, y]| x >= self.grid[0] || y >= self.grid[1])
        {
            return Err(TileRouteError2d::Outside);
        }
        let mut preview = self.preview_where(nav, goals[0], &allowed)?;
        if !matches!(preview.plan.outcome, TileRouteOutcome2d::Ready(_)) {
            return Ok(preview);
        }
        for pair in goals.windows(2) {
            let (start, goal) = (pair[0], pair[1]);
            if start == goal {
                continue;
            }
            let stats = &mut preview.plan.stats;
            let result = nav
                .find_path_where(
                    start,
                    goal,
                    self.config.max_nodes - stats.processed,
                    &allowed,
                )
                .map_err(|_| TileRouteError2d::Outside)?;
            stats.processed += result.stats.processed;
            stats.stale += result.stats.stale;
            stats.discovered = stats.discovered.saturating_add(result.stats.discovered);
            stats.peak_frontier = stats.peak_frontier.max(result.stats.peak_frontier);
            preview.plan.outcome = match result.outcome {
                TileNavOutcome2d::Found(path) => {
                    preview.remaining.extend(path.into_iter().skip(1));
                    continue;
                }
                TileNavOutcome2d::Unreachable => TileRouteOutcome2d::Unreachable,
                TileNavOutcome2d::BudgetExhausted => TileRouteOutcome2d::BudgetExhausted,
            };
            preview.remaining = VecDeque::new();
            preview.elapsed = Duration::ZERO;
            return Ok(preview);
        }
        preview.plan.outcome = TileRouteOutcome2d::Ready(preview.remaining.len());
        Ok(preview)
    }

    /// Replaces the trip only if all goals are reachable within one budget.
    /// Use a stable rule with both planning and [motion](Self::advance_where).
    /// Consecutive duplicates collapse. A first goal at the current centre
    /// is satisfied immediately unless a partial step must finish first.
    /// A later return to the same cell is a distinct visit.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::preview_via_where`]. Errors and
    /// unsuccessful searches leave the previous trip and progress intact.
    ///
    /// # Examples
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
    /// use yuyib_profile_2d::{TileRoute2d, TileRouteOutcome2d};
    ///
    /// let tiles = TileCollision2d::new([3, 1], vec![false; 3])?;
    /// let nav = TileNavGrid2d::from_collision([3, 1], &tiles)?;
    /// let mut route = TileRoute2d::new(&nav, [0, 0], Default::default())?;
    /// let stops = [[2, 0], [1, 0]];
    /// let hint = route.preview_via_where(&nav, &stops, |_| true)?;
    /// assert_eq!(hint.plan.outcome, TileRouteOutcome2d::Ready(3));
    /// assert_eq!(route.move_via_where(&nav, &stops, |_| true)?, hint.plan);
    /// assert!(route.waypoints().eq(stops));
    /// assert!(route.remaining().eq([[1, 0], [2, 0], [1, 0]]));
    /// # Ok(())
    /// # }
    /// ```
    pub fn move_via_where(
        &mut self,
        nav: &TileNavGrid2d,
        goals: &[[u32; 2]],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileRoutePlan2d, TileRouteError2d> {
        let preview = self.preview_via_where(nav, goals, allowed)?;
        if matches!(preview.plan.outcome, TileRouteOutcome2d::Ready(_)) {
            self.remaining = preview.remaining;
            self.elapsed = preview.elapsed;
            self.via.clear();
            if goals.len() > 1 {
                self.via.extend_from_slice(goals);
                self.via.dedup();
                if self.elapsed.is_zero() {
                    self.consume_waypoint();
                }
            }
        }
        Ok(preview.plan)
    }

    pub(super) fn consume_waypoint(&mut self) {
        if self.via.first() == Some(&self.cell) {
            self.via.remove(0);
        }
        self.use_implicit_destination();
    }

    fn use_implicit_destination(&mut self) {
        if self.via.len() == 1 {
            // The final destination is already stored at the queue tail.
            self.via.clear();
        }
    }

    pub(super) fn replan_via(
        &mut self,
        nav: &TileNavGrid2d,
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileRoutePlan2d, TileRouteError2d> {
        self.elapsed = Duration::ZERO;
        let preview = self.preview_via_where(nav, self.pending(), allowed)?;
        if matches!(preview.plan.outcome, TileRouteOutcome2d::Ready(_)) {
            self.remaining = preview.remaining;
            // Losing a partial step may put us back on a pending U-turn goal.
            self.consume_waypoint();
        } else {
            self.cancel();
        }
        Ok(preview.plan)
    }
}
