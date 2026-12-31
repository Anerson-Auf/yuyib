//! Click-to-move on a single tile grid. Time, traversal and rendering stay separate.

use std::{collections::VecDeque, error::Error, fmt, time::Duration};

use yuyib_game_2d::{TileNavGrid2d, TileNavOutcome2d, TileNavStats2d};

mod resume;
mod via;
pub use resume::TileRouteResumeError2d;

#[cfg(test)]
mod tests;

/// Policy for a point traveller on a four-connected grid.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileRouteConfig2d {
    /// Time between adjacent cell centres. Must be positive.
    pub step: Duration,
    /// Maximum A* queue pops per preview, request or automatic replan.
    /// Also bounds the number of queued steps accepted on resume.
    pub max_nodes: usize,
    /// Maximum completed steps per advance. Excess frame time is dropped.
    pub max_steps: u16,
}

impl Default for TileRouteConfig2d {
    fn default() -> Self {
        Self {
            step: Duration::from_millis(160),
            max_nodes: 8192,
            max_steps: 4,
        }
    }
}

/// A rejected route request preserves the current destination and progress.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileRouteError2d {
    /// The duration or per-frame step limit was zero.
    InvalidTiming,
    /// The spawn cell is outside the grid or blocked.
    InvalidStart,
    /// The supplied grid changed dimensions or registered floor.
    WrongGrid,
    /// Destination outside the grid or waypoint count outside the request limits.
    Outside,
}

impl fmt::Display for TileRouteError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidTiming => "route step and step budget must be positive",
            Self::InvalidStart => "cannot start a route on a closed or missing cell",
            Self::WrongGrid => "route belongs to a different grid or floor",
            Self::Outside => "destination or waypoint count outside route limits",
        })
    }
}

impl Error for TileRouteError2d {}

/// Result of planning. Only a successful move request replaces a running route.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileRouteOutcome2d {
    /// Number of steps in the planned route. Zero means the traveller is already there.
    Ready(usize),
    /// Blocked endpoint or no route satisfying the current movement rule.
    Unreachable,
    /// Reaching the search budget does not prove that the target is blocked.
    BudgetExhausted,
}

/// Route request outcome and work done by A*.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileRoutePlan2d {
    /// Whether a route was found and how many steps it contains.
    pub outcome: TileRouteOutcome2d,
    /// Work spent planning, including unsuccessful searches.
    pub stats: TileNavStats2d,
}

/// An owned snapshot of one route request. Later movement or changes to
/// the grid do not update this snapshot. Refresh it when inputs change.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TileRoutePreview2d {
    /// Outcome and search work, including unsuccessful attempts.
    pub plan: TileRoutePlan2d,
    remaining: VecDeque<[u32; 2]>,
    step: Duration,
    elapsed: Duration,
}

impl TileRoutePreview2d {
    /// Takes the predicted cells in travel order, reusing the search allocation.
    /// Use [`Self::truncate_at_first`] before taking the cells to stop at a trigger.
    #[must_use]
    pub fn into_cells(self) -> Vec<[u32; 2]> {
        self.remaining.into()
    }

    /// Cells the traveller would enter, in order, including the endpoint
    /// of any retained partial step. For `Ready(n)` there are exactly `n`
    /// cells. Both unsuccessful outcomes yield an empty iterator.
    pub fn remaining(&self) -> impl ExactSizeIterator<Item = [u32; 2]> + DoubleEndedIterator + '_ {
        self.remaining.iter().copied()
    }

    /// Keeps the path through the first cell where `stop_at` returns true,
    /// mirroring [`TileRoute2d::advance_until`]. Visits cells in travel order,
    /// including the destination, and stops testing at the first match.
    ///
    /// Returns true only if cells were removed. The updated `Ready(n)` and
    /// [`Self::remaining_duration`] describe the retained path, including any
    /// partial first step. Search statistics still describe the original request.
    /// Empty and failed previews skip the callback. Each call inspects only
    /// the cells still present, without allocating or running another search.
    ///
    /// # Examples
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
    /// use yuyib_profile_2d::{TileRoute2d, TileRouteOutcome2d};
    ///
    /// let tiles = TileCollision2d::new([5, 1], vec![false; 5])?;
    /// let nav = TileNavGrid2d::from_collision([5, 1], &tiles)?;
    /// let route = TileRoute2d::new(&nav, [0, 0], Default::default())?;
    /// let mut hint = route.preview(&nav, [4, 0])?;
    /// let portal = [2, 0];
    /// assert!(hint.truncate_at_first(|cell| cell == portal));
    /// assert_eq!(hint.plan.outcome, TileRouteOutcome2d::Ready(2));
    /// assert_eq!(hint.into_cells(), [[1, 0], portal]);
    /// # Ok(())
    /// # }
    /// ```
    pub fn truncate_at_first(&mut self, stop_at: impl FnMut([u32; 2]) -> bool) -> bool {
        if !matches!(self.plan.outcome, TileRouteOutcome2d::Ready(_)) {
            return false;
        }
        let Some(index) = self.remaining().position(stop_at) else {
            return false;
        };
        let keep = index + 1;
        if keep == self.remaining.len() {
            return false;
        }
        self.remaining.truncate(keep);
        self.plan.outcome = TileRouteOutcome2d::Ready(keep);
        true
    }

    /// Motion time for the predicted path, counting only the unfinished part
    /// of a retained step. Excludes pauses and discarded frame time.
    ///
    /// Returns `Some(Duration::ZERO)` for `Ready(0)`. Returns `None` if planning
    /// failed or the duration exceeds [`Duration::MAX`]. Check [`Self::plan`]
    /// to distinguish the two. Later movement leaves this prediction unchanged.
    ///
    /// When caching a preview that retains a partial step, record
    /// [`TileRoute2d::segment_elapsed`] at capture. Deduct only subsequent
    /// progress on that same step and refresh the preview when the step changes.
    #[must_use]
    pub fn remaining_duration(&self) -> Option<Duration> {
        if !matches!(self.plan.outcome, TileRouteOutcome2d::Ready(_)) {
            return None;
        }
        motion_duration(self.remaining.len(), self.step, self.elapsed)
    }
}

fn motion_duration(steps: usize, step: Duration, elapsed: Duration) -> Option<Duration> {
    const NANOS_PER_SECOND: u128 = 1_000_000_000;

    // The full path may exceed Duration::MAX even when its unfinished part fits.
    // Keep the full queue length and subtract progress before narrowing to seconds.
    let nanos = step
        .as_nanos()
        .checked_mul(steps as u128)?
        .checked_sub(elapsed.as_nanos())?;
    let seconds = u64::try_from(nanos / NANOS_PER_SECOND).ok()?;
    let subsecond = u32::try_from(nanos % NANOS_PER_SECOND).ok()?;
    Some(Duration::new(seconds, subsecond))
}

/// Results of one frame. Use every entry in [`Self::entered`] for triggers,
/// pickups and exploration even when several steps run together.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TileRouteUpdate2d {
    /// Newly reached cell centres in traversal order.
    pub entered: Vec<[u32; 2]>,
    /// An invalidated segment required one new plan through the pending
    /// waypoints, with one shared search budget. Failure stops travel.
    pub replan: Option<TileRoutePlan2d>,
    /// The destination was reached in this call. A zero-step replan can
    /// return to the goal without adding a cell to [`Self::entered`].
    pub arrived: bool,
    /// For an active route, the part of this frame's delta unused by motion.
    /// Includes time above the catch-up limit and any remaining time after
    /// arrival, a stop trigger or a failed replan. Partial steps consume time.
    /// If the route was already idle, the entire update is empty and this is zero.
    pub dropped: Duration,
}

/// Owns a route from the last reached centre through ordered goals. It never
/// mutates the navigation grid. Use one instance per agent on each floor.
/// For standalone grids the caller owns level identity beyond grid size.
///
/// This is a point traveller, with no physics or radius. Use
/// [`TileNavGrid2d::find_path_for_circle`] for clearance-sensitive queries.
#[derive(Clone, Debug)]
pub struct TileRoute2d {
    grid: [u32; 2],
    level: Option<Box<str>>,
    config: TileRouteConfig2d,
    cell: [u32; 2],
    remaining: VecDeque<[u32; 2]>,
    elapsed: Duration,
    // Only multi-goal trips need storage. Otherwise the queue tail is the goal.
    via: Vec<[u32; 2]>,
}

impl TileRoute2d {
    /// Starts at the centre of an open cell.
    ///
    /// # Errors
    ///
    /// Rejects invalid timing or an unwalkable origin.
    pub fn new(
        nav: &TileNavGrid2d,
        cell: [u32; 2],
        config: TileRouteConfig2d,
    ) -> Result<Self, TileRouteError2d> {
        if config.step.is_zero() || config.max_steps == 0 {
            return Err(TileRouteError2d::InvalidTiming);
        }
        if !nav.is_walkable(cell) {
            return Err(TileRouteError2d::InvalidStart);
        }
        Ok(Self {
            grid: nav.grid(),
            level: nav.level_id().map(Into::into),
            config,
            cell,
            remaining: VecDeque::new(),
            elapsed: Duration::ZERO,
            via: Vec::new(),
        })
    }

    /// The last centre reached by the simulation.
    #[must_use]
    pub const fn cell(&self) -> [u32; 2] {
        self.cell
    }

    /// Cells still to enter, beginning with the current segment's endpoint.
    pub fn remaining(&self) -> impl ExactSizeIterator<Item = [u32; 2]> + DoubleEndedIterator + '_ {
        self.remaining.iter().copied()
    }

    /// Motion time left on the current route, excluding pauses and
    /// [discarded frame time](TileRouteUpdate2d::dropped). The current step
    /// contributes only its unfinished part. This constant-time query assumes
    /// the queued path stays unchanged until arrival.
    ///
    /// Returns `Some(Duration::ZERO)` when idle, cancelled or finished, and
    /// `None` only if the remaining duration exceeds [`Duration::MAX`].
    #[must_use]
    pub fn remaining_duration(&self) -> Option<Duration> {
        motion_duration(self.remaining.len(), self.config.step, self.elapsed)
    }

    /// Current destination. Idle, stopped and completed routes have none.
    #[must_use]
    pub fn destination(&self) -> Option<[u32; 2]> {
        self.remaining.back().copied()
    }

    /// Smooth position in tile units, with cell (0,0) centred at (0.5,0.5).
    /// Multiply per axis by tile dimensions and add the authored map origin.
    #[must_use]
    pub fn position(&self) -> [f64; 2] {
        let next = self.remaining.front().unwrap_or(&self.cell);
        let t = self.elapsed.div_duration_f64(self.config.step);
        std::array::from_fn(|i| {
            let from = f64::from(self.cell[i]);
            from + 0.5 + (f64::from(next[i]) - from) * t
        })
    }

    /// Stops at the last completed centre, dropping fractional progress.
    pub fn cancel(&mut self) {
        self.remaining.clear();
        self.elapsed = Duration::ZERO;
        self.via.clear();
    }

    fn validate(&self, nav: &TileNavGrid2d) -> Result<(), TileRouteError2d> {
        if self.grid != nav.grid() || self.level.as_deref() != nav.level_id() {
            return Err(TileRouteError2d::WrongGrid);
        }
        Ok(())
    }

    /// Plans from the current cell. A new click partway through an open
    /// segment keeps that segment and starts the new route at its endpoint.
    /// No path, invalid input and an exhausted budget leave travel intact.
    ///
    /// # Errors
    ///
    /// Returns an error on a different floor or an out-of-bounds destination.
    pub fn move_to(
        &mut self,
        nav: &TileNavGrid2d,
        goal: [u32; 2],
    ) -> Result<TileRoutePlan2d, TileRouteError2d> {
        self.move_to_where(nav, goal, |_| true)
    }

    /// As [`Self::move_to`] with a stable movement rule, for example
    /// `|cell| fog.is_explored(cell)`. Use the same rule with [`Self::advance_where`].
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::move_to`].
    pub fn move_to_where(
        &mut self,
        nav: &TileNavGrid2d,
        goal: [u32; 2],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileRoutePlan2d, TileRouteError2d> {
        self.move_via_where(nav, &[goal], allowed)
    }

    /// Predicts [`Self::move_to`] without changing the route, destination or
    /// fractional progress. Uses the same node budget and at most one search.
    ///
    /// # Errors
    ///
    /// Returns [`TileRouteError2d::WrongGrid`] for a different floor or grid
    /// size and [`TileRouteError2d::Outside`] for an out-of-bounds destination.
    pub fn preview(
        &self,
        nav: &TileNavGrid2d,
        goal: [u32; 2],
    ) -> Result<TileRoutePreview2d, TileRouteError2d> {
        self.preview_where(nav, goal, |_| true)
    }

    /// Predicts [`Self::move_to_where`] without changing the route. Use a stable
    /// rule such as `|cell| fog.is_explored(cell)`. A partial step is retained
    /// only if both endpoints remain walkable and allowed. Otherwise the search
    /// starts at the last reached centre. A failed search yields no preview cells.
    ///
    /// With unchanged inputs, the move request produces the same plan, search
    /// counters and, on success, sequence of cells. Each call plans independently.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::preview`].
    ///
    /// # Examples
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
    /// use yuyib_profile_2d::{TileRoute2d, TileRouteOutcome2d};
    ///
    /// let tiles = TileCollision2d::new([3, 2], vec![false; 6])?;
    /// let nav = TileNavGrid2d::from_collision([3, 2], &tiles)?;
    /// let mut route = TileRoute2d::new(&nav, [0, 0], Default::default())?;
    /// let known = |cell| cell != [1, 0];
    /// let hint = route.preview_where(&nav, [2, 0], known)?;
    /// assert_eq!(hint.plan.outcome, TileRouteOutcome2d::Ready(4));
    /// assert_eq!(route.destination(), None);
    /// assert_eq!(route.move_to_where(&nav, [2, 0], known)?, hint.plan);
    /// assert!(route.remaining().eq(hint.remaining()));
    /// assert_eq!(route.remaining_duration(), hint.remaining_duration());
    /// # Ok(())
    /// # }
    /// ```
    pub fn preview_where(
        &self,
        nav: &TileNavGrid2d,
        goal: [u32; 2],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileRoutePreview2d, TileRouteError2d> {
        self.validate(nav)?;
        let in_flight = self.remaining.front().copied().filter(|&next| {
            !self.elapsed.is_zero()
                && nav.is_walkable(self.cell)
                && allowed(self.cell)
                && nav.is_walkable(next)
                && allowed(next)
        });
        let result = nav
            .find_path_where(
                in_flight.unwrap_or(self.cell),
                goal,
                self.config.max_nodes,
                allowed,
            )
            .map_err(|_| TileRouteError2d::Outside)?;
        let mut remaining = VecDeque::new();
        let mut elapsed = Duration::ZERO;
        let outcome = match result.outcome {
            TileNavOutcome2d::Found(path) => {
                // A* includes its origin. Only a retained step still needs to enter it.
                remaining = path.into();
                if in_flight.is_some() {
                    elapsed = self.elapsed;
                } else {
                    remaining.pop_front();
                }
                TileRouteOutcome2d::Ready(remaining.len())
            }
            TileNavOutcome2d::Unreachable => TileRouteOutcome2d::Unreachable,
            TileNavOutcome2d::BudgetExhausted => TileRouteOutcome2d::BudgetExhausted,
        };
        Ok(TileRoutePreview2d {
            plan: TileRoutePlan2d {
                outcome,
                stats: result.stats,
            },
            remaining,
            step: self.config.step,
            elapsed,
        })
    }

    /// Applies a bounded frame delta, automatically routing around new blockers.
    ///
    /// # Errors
    ///
    /// Rejects a different floor or grid size before advancing.
    pub fn advance(
        &mut self,
        nav: &TileNavGrid2d,
        delta: Duration,
    ) -> Result<TileRouteUpdate2d, TileRouteError2d> {
        self.advance_where(nav, delta, |_| true)
    }

    /// Checks the current and next cell before every segment, including
    /// partial steps. On obstruction, discard partial motion and replan
    /// once from the last reached centre through every pending waypoint.
    /// With a stable predicate all remaining segments of that new route
    /// are valid for this call.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::advance`].
    pub fn advance_where(
        &mut self,
        nav: &TileNavGrid2d,
        delta: Duration,
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<TileRouteUpdate2d, TileRouteError2d> {
        self.advance_until(nav, delta, allowed, |_| false)
    }

    /// Like [`Self::advance_where`], but tests `stop_at` on entry to each
    /// completed cell, including the destination. A true result ends the
    /// route at that centre immediately, even during a catch-up frame.
    /// Useful for portals, dialogue or an objective on the way to a goal.
    ///
    /// The triggering cell is the last in [`TileRouteUpdate2d::entered`].
    /// `arrived` reports whether it was the requested destination. The
    /// unused frame tail is included in [`TileRouteUpdate2d::dropped`].
    /// A replan that finds the goal at the last reached centre reports
    /// arrival without calling `stop_at` again for that cell.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::advance`] before any callbacks.
    pub fn advance_until(
        &mut self,
        nav: &TileNavGrid2d,
        delta: Duration,
        allowed: impl Fn([u32; 2]) -> bool,
        mut stop_at: impl FnMut([u32; 2]) -> bool,
    ) -> Result<TileRouteUpdate2d, TileRouteError2d> {
        self.validate(nav)?;
        let mut frame = TileRouteUpdate2d::default();
        if self.remaining.is_empty() {
            return Ok(frame);
        }
        let cap = self
            .config
            .step
            .saturating_mul(u32::from(self.config.max_steps));
        let mut time = delta.min(cap);
        frame.dropped = delta - time;
        while let Some(&next) = self.remaining.front() {
            if [self.cell, next]
                .into_iter()
                .any(|cell| !nav.is_walkable(cell) || !allowed(cell))
            {
                if frame.replan.is_some() {
                    self.cancel();
                    break;
                }
                let plan = self.replan_via(nav, &allowed)?;
                frame.arrived = plan.outcome == TileRouteOutcome2d::Ready(0);
                frame.replan = Some(plan);
                continue;
            }
            let left = self.config.step - self.elapsed;
            if time < left {
                self.elapsed += time;
                return Ok(frame);
            }
            time -= left;
            self.elapsed = Duration::ZERO;
            self.cell = next;
            self.remaining.pop_front();
            self.consume_waypoint();
            frame.entered.push(next);
            frame.arrived = self.remaining.is_empty();
            if stop_at(next) {
                self.cancel();
                break;
            }
        }
        // Travel ended. Only the unused part of the capped delta remains.
        frame.dropped += time;
        Ok(frame)
    }
}
