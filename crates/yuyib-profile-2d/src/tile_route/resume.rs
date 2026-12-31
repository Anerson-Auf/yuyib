//! Validate an exact motion queue before resuming a saved trip.

use super::{Duration, Error, TileNavGrid2d, TileRoute2d, fmt};

/// Reasons to reject restoration without modifying the live route.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileRouteResumeError2d {
    /// Grid dimensions or active floor differ from this traveller's.
    WrongGrid,
    /// Queue length exceeds the node budget or there are too many waypoints.
    TooManySteps,
    /// A step is already complete, or a stationary route has elapsed time.
    InvalidTime,
    /// A cell is outside the grid, obstructed or excluded by the traversal policy.
    Blocked([u32; 2]),
    /// A step repeats a centre, skips tiles or moves diagonally, or the
    /// waypoint sequence disagrees with the saved steps.
    NonAdjacent([u32; 2]),
    /// The new queue could not be reserved.
    Allocation,
}

impl fmt::Display for TileRouteResumeError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongGrid => f.write_str("route belongs to a different grid or floor"),
            Self::TooManySteps => f.write_str("saved route exceeds step or waypoint limit"),
            Self::InvalidTime => f.write_str("invalid progress along saved segment"),
            Self::Blocked(cell) => write!(f, "saved route crosses a blocked cell {cell:?}"),
            Self::NonAdjacent(cell) => write!(f, "invalid saved step or waypoint {cell:?}"),
            Self::Allocation => f.write_str("failed to reserve route queue"),
        }
    }
}

impl Error for TileRouteResumeError2d {}

impl TileRoute2d {
    /// Elapsed time on the current edge. Zero at rest or at a cell centre.
    #[must_use]
    pub const fn segment_elapsed(&self) -> Duration {
        self.elapsed
    }

    /// Installs the queue and fractional progress saved by [`Self::remaining`]
    /// and [`Self::segment_elapsed`]. Start at the saved [`Self::cell`] with
    /// the original step duration. Restore obstacles and visibility first.
    /// This checks the entire route without running A* or replaying triggers.
    /// A deliberate U-turn after a mid-edge retarget is valid. Only the
    /// final cell becomes a goal. To keep intermediate goals for a later
    /// replan, use [`Self::resume_via_where`].
    ///
    /// The caller identifies the map revision and supplies a stable predicate.
    /// It is only called on in-bounds walkable cells, including the origin.
    /// For an unrestricted grid pass `|_| true`.
    ///
    /// # Errors
    ///
    /// Rejects different floors or dimensions, queues longer than `max_nodes`,
    /// invalid elapsed times, closed cells, non-cardinal edges and allocation
    /// failure. A rejected restore preserves the previous motion exactly.
    pub fn resume_where(
        &mut self,
        nav: &TileNavGrid2d,
        remaining: &[[u32; 2]],
        elapsed: Duration,
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<(), TileRouteResumeError2d> {
        self.restore(nav, remaining, elapsed, None, allowed)
    }

    /// Restores the [step queue](Self::remaining), [progress](Self::segment_elapsed)
    /// and [pending goals](Self::waypoints) saved together at [`Self::cell`].
    /// As with [`Self::resume_where`], restore the floor, obstacles and movement
    /// rule first. No search runs and nothing is consumed on restore.
    ///
    /// The first queued entry matching the next goal satisfies it. A later
    /// goal may be passed early, and returning to a previous goal is legal.
    /// The final match must end the queue. An idle snapshot has no steps,
    /// no goals and zero elapsed time.
    ///
    /// # Errors
    ///
    /// Rejects more than [`Self::MAX_WAYPOINTS`] goals with
    /// [`TileRouteResumeError2d::TooManySteps`] and consecutive duplicate
    /// goals or mismatched sequences with [`TileRouteResumeError2d::NonAdjacent`].
    /// Any error, including those from [`Self::resume_where`], preserves the trip.
    ///
    /// # Examples
    ///
    /// ```
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// use std::time::Duration;
    /// use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
    /// use yuyib_profile_2d::{TileRoute2d, TileRouteConfig2d};
    ///
    /// let tiles = TileCollision2d::new([3, 1], vec![false; 3])?;
    /// let nav = TileNavGrid2d::from_collision([3, 1], &tiles)?;
    /// let config = TileRouteConfig2d::default();
    /// let mut route = TileRoute2d::new(&nav, [0, 0], config)?;
    /// route.move_via_where(&nav, &[[2, 0], [0, 0]], |_| true)?;
    /// route.advance(&nav, Duration::from_millis(80))?;
    /// let steps = route.remaining().collect::<Vec<_>>();
    /// let goals = route.waypoints().collect::<Vec<_>>();
    /// let mut loaded = TileRoute2d::new(&nav, route.cell(), config)?;
    /// loaded.resume_via_where(&nav, &steps, route.segment_elapsed(), &goals, |_| true)?;
    /// assert_eq!(loaded.remaining_duration(), route.remaining_duration());
    /// assert!(loaded.waypoints().eq(goals));
    /// # Ok(())
    /// # }
    /// ```
    pub fn resume_via_where(
        &mut self,
        nav: &TileNavGrid2d,
        remaining: &[[u32; 2]],
        elapsed: Duration,
        goals: &[[u32; 2]],
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<(), TileRouteResumeError2d> {
        self.restore(nav, remaining, elapsed, Some(goals), allowed)
    }

    fn restore(
        &mut self,
        nav: &TileNavGrid2d,
        remaining: &[[u32; 2]],
        elapsed: Duration,
        goals: Option<&[[u32; 2]]>,
        allowed: impl Fn([u32; 2]) -> bool,
    ) -> Result<(), TileRouteResumeError2d> {
        use TileRouteResumeError2d as Rejected;
        self.validate(nav).map_err(|_| Rejected::WrongGrid)?;
        let stops = goals.unwrap_or_default();
        if remaining.len() > self.config.max_nodes || stops.len() > Self::MAX_WAYPOINTS {
            return Err(Rejected::TooManySteps);
        }
        if elapsed >= self.config.step || (remaining.is_empty() && !elapsed.is_zero()) {
            return Err(Rejected::InvalidTime);
        }
        if let Some(pair) = stops.windows(2).find(|pair| pair[0] == pair[1]) {
            return Err(Rejected::NonAdjacent(pair[1]));
        }
        let mut pending = stops;
        let mut previous: Option<[u32; 2]> = None;
        for cell in std::iter::once(self.cell).chain(remaining.iter().copied()) {
            if !nav.is_walkable(cell) || !allowed(cell) {
                return Err(Rejected::Blocked(cell));
            }
            if let Some([x, y]) = previous {
                if x.abs_diff(cell[0]).saturating_add(y.abs_diff(cell[1])) != 1 {
                    return Err(Rejected::NonAdjacent(cell));
                }
                if goals.is_some() {
                    match pending {
                        [] => return Err(Rejected::NonAdjacent(cell)),
                        [goal, rest @ ..] if *goal == cell => pending = rest,
                        _ => {}
                    }
                }
            }
            previous = Some(cell);
        }
        if let Some(&missing) = pending.first() {
            return Err(Rejected::NonAdjacent(missing));
        }
        // Reserve both buffers before replacing either queue. A lone goal
        // is implicit in the last step, as for an ordinary move request.
        let explicit = if stops.len() > 1 { stops } else { &[] };
        self.via
            .try_reserve_exact(explicit.len().saturating_sub(self.via.len()))
            .map_err(|_| Rejected::Allocation)?;
        self.remaining
            .try_reserve_exact(remaining.len().saturating_sub(self.remaining.len()))
            .map_err(|_| Rejected::Allocation)?;
        self.remaining.clear();
        self.remaining.extend(remaining.iter().copied());
        self.elapsed = elapsed;
        self.via.clear();
        self.via.extend_from_slice(explicit);
        Ok(())
    }
}
