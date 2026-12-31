//! Passive tooltip state and placement in logical layout coordinates.

use std::time::{Duration, Instant};

use crate::{Insets, Point, Rect, Size, WidgetId, intersect_rect};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum State {
    Idle,
    Waiting { target: WidgetId, since: Instant },
    Visible(WidgetId),
    Dismissed(WidgetId),
}

/// One tooltip for the active input layer. The host owns the text, anchor
/// and paint pass. No widget is added to hit testing or keyboard traversal.
///
/// Feed **one** target per event. Use [`Self::hover`] for pointer motion
/// and [`Self::focus`] for keyboard navigation. A click can also set retained
/// focus, so do not feed both snapshots after every event. Pass `None` for
/// an empty hit or a control without a tooltip. Use [`Self::dismiss`] for
/// Escape and [`Self::clear`] on window blur, pointer exit or layer removal.
///
/// Mutations return whether the state changed, including a timer starting or
/// stopping. Arm a single wake-up using [`Self::remaining`]. At wake-up call
/// [`Self::advance`] before painting. Recheck the delay after an early wake.
///
/// ```
/// use std::time::{Duration, Instant};
/// use yuyib_ui::{Point, Rect, Size, WidgetId, components::{Tooltip, TooltipPlacement}};
///
/// let mut tip = Tooltip::new(Duration::from_millis(400));
/// let now = Instant::now();
/// let id = WidgetId::from_key("map.zoom");
/// tip.hover(Some(id), now);
/// let wake = now + tip.remaining(now).unwrap();
/// assert!(tip.advance(wake));
/// if let Some(target) = tip.visible() {
///     // Resolve the current anchor with layout.visible_bounds(target)
///     // or project the world object into the same logical viewport.
///     let anchor = Rect { origin: Point::new(44, 30), size: Size::new(24, 24) };
///     let viewport = Size::new(200, 120);
///     let bounds = TooltipPlacement::default().place(anchor, Size::new(96, 28), viewport);
///     assert_eq!(target, id);
///     assert!(bounds.is_some()); // Paint background and clipped text last.
/// }
/// tip.dismiss();
/// tip.focus(Some(id));
/// assert_eq!(tip.visible(), None);
/// ```
#[derive(Clone, Debug)]
pub struct Tooltip {
    delay: Duration,
    state: State,
}

impl Default for Tooltip {
    fn default() -> Self {
        Self::new(Duration::from_millis(500))
    }
}

impl Tooltip {
    /// Sets the hover delay (500 ms by default). Zero shows immediately.
    #[must_use]
    pub const fn new(delay: Duration) -> Self {
        Self {
            delay,
            state: State::Idle,
        }
    }

    /// The current target, including pending and dismissed targets.
    /// Clear it if it disappears during a rebuild or scroll.
    #[must_use]
    pub const fn target(&self) -> Option<WidgetId> {
        match self.state {
            State::Idle => None,
            State::Waiting { target, .. } | State::Visible(target) | State::Dismissed(target) => {
                Some(target)
            }
        }
    }

    /// Target to paint, if any. Resolve its current bounds on each draw.
    #[must_use]
    pub const fn visible(&self) -> Option<WidgetId> {
        match self.state {
            State::Visible(target) => Some(target),
            _ => None,
        }
    }

    /// A different hit hides the old tooltip and starts a fresh delay.
    /// Motion within the same target never restarts its timer.
    pub fn hover(&mut self, target: Option<WidgetId>, now: Instant) -> bool {
        let Some(target) = target else {
            return self.clear();
        };
        if self.target() == Some(target) {
            return self.advance(now);
        }
        self.state = if self.delay.is_zero() {
            State::Visible(target)
        } else {
            State::Waiting { target, since: now }
        };
        true
    }

    /// Shows a keyboard target immediately, including a pending hover.
    /// Pass `None` when keyboard focus leaves the control without a new target.
    pub fn focus(&mut self, target: Option<WidgetId>) -> bool {
        let Some(target) = target else {
            return self.clear();
        };
        match self.state {
            State::Dismissed(id) | State::Visible(id) if id == target => false,
            _ => {
                self.state = State::Visible(target);
                true
            }
        }
    }

    /// Escape suppresses the current target across both input methods until
    /// the target changes or is left, even if its timer has not fired yet.
    pub fn dismiss(&mut self) -> bool {
        match self.state {
            State::Waiting { target, .. } | State::Visible(target) => {
                self.state = State::Dismissed(target);
                true
            }
            State::Idle | State::Dismissed(_) => false,
        }
    }

    /// Hides the tooltip and forgets the target, timer and Escape suppression.
    pub fn clear(&mut self) -> bool {
        let changed = self.state != State::Idle;
        self.state = State::Idle;
        changed
    }

    /// Time until the next transition. `Some(Duration::ZERO)` means it is
    /// due now. `None` means no wake-up is needed. Use `Instant::checked_add`
    /// if scheduling an absolute deadline from an arbitrary delay.
    #[must_use]
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        let State::Waiting { since, .. } = self.state else {
            return None;
        };
        Some(
            self.delay
                .saturating_sub(now.saturating_duration_since(since)),
        )
    }

    /// Reveals a due hover exactly once. Stale and early wake-ups are harmless.
    pub fn advance(&mut self, now: Instant) -> bool {
        if let State::Waiting { target, .. } = self.state
            && self.remaining(now) == Some(Duration::ZERO)
        {
            self.state = State::Visible(target);
            return true;
        }
        false
    }
}

/// Geometry for a paint-only tooltip. Use the same logical viewport and
/// coordinates as layout and input. At fractional DPI, scale the two edges
/// of the final rectangle once in the renderer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TooltipPlacement {
    /// Reserved viewport edges, in logical pixels (default 8 on each side).
    pub margin: Insets,
    /// Preferred separation from the visible anchor (default 4).
    pub gap: u32,
}

impl Default for TooltipPlacement {
    fn default() -> Self {
        Self {
            margin: Insets::all(8),
            gap: 4,
        }
    }
}

impl TooltipPlacement {
    /// Maximum outer size for measuring wrapped text, including any padding.
    /// An unrepresentable viewport has no available space.
    #[must_use]
    pub fn max_size(self, viewport: Size) -> Size {
        if i32::try_from(viewport.width.max(viewport.height)).is_err() {
            return Size::default();
        }
        Rect {
            origin: Point::default(),
            size: viewport,
        }
        .inset(self.margin)
        .size
    }

    /// Fits the requested outer size inside the margins. Try below, above,
    /// right and left, in that order. In tight spaces minimise overlap with
    /// the visible anchor, then sacrifice as little of the gap as possible.
    /// Clip text to the result. Returns `None` for an invisible anchor,
    /// empty tooltip or unusable viewport.
    #[must_use]
    pub fn place(self, anchor: Rect, desired: Size, viewport: Size) -> Option<Rect> {
        let space = self.max_size(viewport);
        let size = Size::new(
            desired.width.min(space.width),
            desired.height.min(space.height),
        );
        if size.width == 0 || size.height == 0 {
            return None;
        }
        let anchor = intersect_rect(
            anchor,
            Rect {
                origin: Point::default(),
                size: viewport,
            },
        )?;

        // Widen before adding edges or subtracting extents. Even the product
        // of two overlapping extents fits after the signed viewport check.
        let left = i64::from(anchor.origin.x);
        let top = i64::from(anchor.origin.y);
        let right = left + i64::from(anchor.size.width);
        let bottom = top + i64::from(anchor.size.height);
        let width = i64::from(size.width);
        let height = i64::from(size.height);
        let gap = i64::from(self.gap);
        let min_x = i64::from(self.margin.left);
        let min_y = i64::from(self.margin.top);
        let max_x = min_x + i64::from(space.width - size.width);
        let max_y = min_y + i64::from(space.height - size.height);
        let center_x = (left + right - width).div_euclid(2).clamp(min_x, max_x);
        let center_y = (top + bottom - height).div_euclid(2).clamp(min_y, max_y);

        let candidates = [
            (center_x, bottom + gap),
            (center_x, top - height - gap),
            (right + gap, center_y),
            (left - width - gap, center_y),
        ];
        let (_, (x, y)) = candidates
            .into_iter()
            .map(|(x, y)| {
                let px = x.clamp(min_x, max_x);
                let py = y.clamp(min_y, max_y);
                let overlap_x = (right.min(px + width) - left.max(px)).max(0);
                let overlap_y = (bottom.min(py + height) - top.max(py)).max(0);
                let score = (overlap_x * overlap_y, px.abs_diff(x) + py.abs_diff(y));
                (score, (px, py))
            })
            .min_by_key(|(score, _)| *score)?;
        Some(Rect {
            origin: Point::new(i32::try_from(x).ok()?, i32::try_from(y).ok()?),
            size,
        })
    }
}
