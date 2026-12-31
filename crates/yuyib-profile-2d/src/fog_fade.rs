//! Sparse terrain colour transitions driven by visibility changes.

use std::{
    collections::{BTreeMap, btree_map::Entry},
    time::Duration,
};

use yuyib_game_2d::TileVisibility2d;

#[cfg(test)]
mod tests;

#[derive(Clone, Debug)]
struct Fade {
    // Position on the same curve in both directions. Zero is remembered terrain.
    phase: Duration,
    toward_visible: bool,
}

impl Fade {
    fn remaining(&self, duration: Duration) -> Duration {
        if self.toward_visible {
            duration - self.phase
        } else {
            self.phase
        }
    }

    // Both update paths retire the entry when this returns false. Checking
    // the distance first also bounds the arithmetic for Duration::MAX.
    fn advance(&mut self, delta: Duration, duration: Duration) -> bool {
        if delta >= self.remaining(duration) {
            return false;
        }
        if self.toward_visible {
            self.phase += delta;
        } else {
            self.phase -= delta;
        }
        true
    }
}

fn weight(phase: Duration, duration: Duration) -> f32 {
    let t = phase.div_duration_f64(duration);
    #[allow(clippy::cast_possible_truncation)]
    let amount = (t * t * (3.0 - 2.0 * t)) as f32;
    amount.clamp(0.0, 1.0)
}

/// Blends remembered and visible **terrain colours** for one team and floor.
/// Only cells in transition occupy storage. Feed each batch of
/// [`TileFog2d::changes`](yuyib_game_2d::TileFog2d::changes) before the next
/// observer update, including when several updates share a frame.
///
/// Always hide unknown tiles. Draw actors and live objects only when the fog
/// itself reports [`TileVisibility2d::Visible`], even during a fade to memory.
/// Use the same visibility rule for targeting and hit testing.
///
/// # Examples
///
/// ```
/// # fn main() -> Result<(), Box<dyn std::error::Error>> {
/// use std::time::Duration;
/// use yuyib_game_2d::{TileFog2d, TileVisibility2d, TileVision2d};
/// use yuyib_profile_2d::FogFade2d;
///
/// let mut fog = TileFog2d::new([2, 1], Default::default())?;
/// let mut fade = FogFade2d::new(Duration::from_millis(160), 256).unwrap();
/// fog.update_with(&[TileVision2d { cell: [0, 0], radius: 0 }], |_| false)?;
/// for (cell, state) in fog.changes() {
///     fade.change(cell, state);
/// }
///
/// fade.advance(Duration::from_millis(80));
/// for cell in [[0, 0], [1, 0]] {
///     let state = fog.visibility(cell).unwrap_or_default();
///     if state == TileVisibility2d::Unknown {
///         continue;
///     }
///     let weight = fade.amount(cell, state);
///     let show_actors = state == TileVisibility2d::Visible;
///     assert!((weight - 0.5).abs() < f32::EPSILON);
///     assert!(show_actors);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug)]
pub struct FogFade2d {
    duration: Duration,
    max_active: usize,
    active: BTreeMap<[u32; 2], Fade>,
}

impl FogFade2d {
    /// Hard upper bound on the number of simultaneous cell transitions.
    pub const MAX_ACTIVE: usize = 4096;

    /// Starts with no transitions. A full fade in either direction takes
    /// `duration`. Returns `None` for zero duration or a cell budget outside
    /// `1..=Self::MAX_ACTIVE`. No grid or transition slots are preallocated.
    #[must_use]
    pub fn new(duration: Duration, max_active: usize) -> Option<Self> {
        if duration.is_zero() || !(1..=Self::MAX_ACTIVE).contains(&max_active) {
            return None;
        }
        Some(Self {
            duration,
            max_active,
            active: BTreeMap::new(),
        })
    }

    /// Accepts the new state of a **changed** cell once per fog update.
    /// Visibility starts a fade from memory, and exploration starts one from
    /// full light. A reversal retraces the curve at the same rate, so reversing
    /// a fade after 40 ms takes 40 ms to return to its starting point.
    /// Unknown cells lose their transition immediately.
    ///
    /// At capacity, existing fades can still reverse. Other cells display
    /// their target immediately, with no deferred work when slots free up.
    /// For an incremental map, apply [`Self::amount`] right after each change
    /// and hide unknown cells. An immediate transition leaves no later callback.
    pub fn change(&mut self, cell: [u32; 2], state: TileVisibility2d) {
        if state == TileVisibility2d::Unknown {
            self.active.remove(&cell);
            return;
        }
        let toward_visible = state == TileVisibility2d::Visible;
        let has_room = self.active.len() < self.max_active;
        match self.active.entry(cell) {
            Entry::Occupied(mut slot) => {
                let fade = slot.get_mut();
                fade.toward_visible = toward_visible;
                if fade.remaining(self.duration).is_zero() {
                    slot.remove();
                }
            }
            Entry::Vacant(slot) if has_room => {
                slot.insert(Fade {
                    phase: if toward_visible {
                        Duration::ZERO
                    } else {
                        self.duration
                    },
                    toward_visible,
                });
            }
            Entry::Vacant(_) => {}
        }
    }

    /// Advances only active transitions, retiring finished cells. Skip this
    /// call or pass zero while paused. Any delta through [`Duration::MAX`] is valid.
    pub fn advance(&mut self, delta: Duration) {
        if delta.is_zero() {
            return;
        }
        if delta >= self.duration {
            self.clear();
            return;
        }
        self.active
            .retain(|_, fade| fade.advance(delta, self.duration));
    }

    /// Advances like [`Self::advance`] and reports new terrain weights in one
    /// pass, at most once per cell. Use one of these methods per frame.
    ///
    /// A zero delta emits nothing. Intermediate weights that round to the same
    /// `f32` are skipped. A finishing cell always emits its exact target once
    /// before removal, even when the frame skips the rest of the transition.
    /// Apply [`Self::change`] separately for new fog states.
    ///
    /// # Examples
    ///
    /// ```
    /// use std::time::Duration;
    /// use yuyib_game_2d::TileVisibility2d::Visible;
    /// use yuyib_profile_2d::FogFade2d;
    ///
    /// let mut fade = FogFade2d::new(Duration::from_millis(160), 256).unwrap();
    /// let tile = [3, 5];
    /// fade.change(tile, Visible);
    /// let mut edits = vec![(tile, fade.amount(tile, Visible))];
    /// fade.advance_with(Duration::from_millis(200), |cell, weight| {
    ///     edits.push((cell, weight));
    /// });
    /// assert_eq!(edits, [(tile, 0.0), (tile, 1.0)]);
    /// assert_eq!(fade.remaining(), Duration::ZERO);
    /// ```
    pub fn advance_with(&mut self, delta: Duration, mut changed: impl FnMut([u32; 2], f32)) {
        if delta.is_zero() {
            return;
        }
        self.active.retain(|&cell, fade| {
            let previous = fade.phase;
            if !fade.advance(delta, self.duration) {
                changed(cell, if fade.toward_visible { 1.0 } else { 0.0 });
                return false;
            }
            let current = weight(fade.phase, self.duration);
            if current.to_bits() != weight(previous, self.duration).to_bits() {
                changed(cell, current);
            }
            true
        });
    }

    /// Time until the last current transition finishes, or zero when idle.
    /// Scans only active cells and accounts for their current directions.
    #[must_use]
    pub fn remaining(&self) -> Duration {
        self.active
            .values()
            .map(|fade| fade.remaining(self.duration))
            .max()
            .unwrap_or_default()
    }

    /// Weight of visible terrain colour between memory (0) and full light (1).
    /// Always pass the current fog state. Unknown returns zero and must be
    /// hidden by the caller. Missing or mismatched fades use the current target.
    #[must_use]
    pub fn amount(&self, cell: [u32; 2], state: TileVisibility2d) -> f32 {
        if state == TileVisibility2d::Unknown {
            return 0.0;
        }
        let visible = state == TileVisibility2d::Visible;
        if let Some(fade) = self.active.get(&cell)
            && fade.toward_visible == visible
        {
            return weight(fade.phase, self.duration);
        }
        if visible { 1.0 } else { 0.0 }
    }

    /// Whether another animation frame is needed.
    #[must_use]
    pub fn is_active(&self) -> bool {
        !self.is_empty()
    }

    /// Number of cells still fading.
    #[must_use]
    pub fn len(&self) -> usize {
        self.active.len()
    }

    /// Whether all cells are displaying their current target.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    /// Drops every transition. Call after loading, changing floors or resetting
    /// fog so the first frame uses the restored visibility immediately.
    pub fn clear(&mut self) {
        self.active.clear();
    }
}
