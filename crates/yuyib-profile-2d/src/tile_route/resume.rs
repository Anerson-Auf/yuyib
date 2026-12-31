//! Validate an exact motion queue before resuming a saved trip.

use super::{Duration, Error, TileNavGrid2d, TileRoute2d, fmt};

/// Reasons to reject restoration without modifying the live route.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileRouteResumeError2d {
    /// Grid dimensions or active floor differ from this traveller's.
    WrongGrid,
    /// Queue length exceeds the configured node budget.
    TooManySteps,
    /// A step is already complete, or a stationary route has elapsed time.
    InvalidTime,
    /// A cell is outside the grid, obstructed or excluded by the traversal policy.
    Blocked([u32; 2]),
    /// A queued step repeats a centre, skips tiles or moves diagonally.
    NonAdjacent([u32; 2]),
    /// The new queue could not be reserved.
    Allocation,
}

impl fmt::Display for TileRouteResumeError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongGrid => f.write_str("route belongs to a different grid or floor"),
            Self::TooManySteps => f.write_str("saved route exceeds node budget"),
            Self::InvalidTime => f.write_str("invalid progress along saved segment"),
            Self::Blocked(cell) => write!(f, "saved route crosses a blocked cell {cell:?}"),
            Self::NonAdjacent(cell) => write!(f, "saved route jumps to {cell:?}"),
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
    /// A deliberate U-turn after a mid-edge retarget is valid.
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
        use TileRouteResumeError2d as Rejected;
        self.validate(nav).map_err(|_| Rejected::WrongGrid)?;
        if remaining.len() > self.config.max_nodes {
            return Err(Rejected::TooManySteps);
        }
        if elapsed >= self.config.step || (remaining.is_empty() && !elapsed.is_zero()) {
            return Err(Rejected::InvalidTime);
        }
        let mut previous: Option<[u32; 2]> = None;
        for cell in std::iter::once(self.cell).chain(remaining.iter().copied()) {
            if !nav.is_walkable(cell) || !allowed(cell) {
                return Err(Rejected::Blocked(cell));
            }
            if let Some([x, y]) = previous
                && x.abs_diff(cell[0]).saturating_add(y.abs_diff(cell[1])) != 1
            {
                return Err(Rejected::NonAdjacent(cell));
            }
            previous = Some(cell);
        }
        self.remaining
            .try_reserve_exact(remaining.len().saturating_sub(self.remaining.len()))
            .map_err(|_| Rejected::Allocation)?;
        self.remaining.clear();
        self.remaining.extend(remaining.iter().copied());
        self.elapsed = elapsed;
        self.via.clear();
        Ok(())
    }
}
