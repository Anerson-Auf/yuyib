//! Finite wheel momentum. No timers or host input dependencies.

use std::{fmt, time::Duration};

use super::{
    ScrollTarget, UiError, UiInputState, UiLayout, UiResponse, UiTree, WidgetId, intersect_rect,
    scroll_view_metrics, set_scroll_offset,
};

#[cfg(test)]
mod tests;

/// Opt-in deceleration after an immediate wheel step. One step adds at most
/// its accepted travel again, capped across repeated impulses. Coordinates
/// use the same units as the retained layout.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiScrollInertia {
    duration: Duration,
    max_distance: u32,
}

impl Default for UiScrollInertia {
    fn default() -> Self {
        Self {
            duration: Duration::from_millis(180),
            max_distance: 240,
        }
    }
}

impl UiScrollInertia {
    /// Longest accepted continuation.
    pub const MAX_DURATION: Duration = Duration::from_secs(2);
    /// Largest additional travel in layout units.
    pub const MAX_DISTANCE: u32 = 4096;

    /// Configures the continuation. Use [`UiInputState::set_scroll_inertia`]
    /// with `None` to disable it entirely.
    ///
    /// # Errors
    ///
    /// Rejects zero or values beyond [`Self::MAX_DURATION`] and [`Self::MAX_DISTANCE`].
    pub fn new(duration: Duration, max_distance: u32) -> Result<Self, UiScrollInertiaError> {
        if duration.is_zero() || duration > Self::MAX_DURATION {
            return Err(UiScrollInertiaError::Duration(duration));
        }
        if !(1..=Self::MAX_DISTANCE).contains(&max_distance) {
            return Err(UiScrollInertiaError::Distance(max_distance));
        }
        Ok(Self {
            duration,
            max_distance,
        })
    }

    /// Maximum time from the last impulse to rest.
    #[must_use]
    pub const fn duration(self) -> Duration {
        self.duration
    }

    /// Maximum remaining distance across wheel impulses.
    #[must_use]
    pub const fn max_distance(self) -> u32 {
        self.max_distance
    }
}

/// Invalid opt-in motion parameters.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiScrollInertiaError {
    /// Invalid continuation time.
    Duration(Duration),
    /// Invalid travel cap.
    Distance(u32),
}

impl fmt::Display for UiScrollInertiaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duration(v) => write!(
                f,
                "scroll duration {v:?} must be positive and at most {:?}",
                UiScrollInertia::MAX_DURATION
            ),
            Self::Distance(v) => write!(
                f,
                "scroll distance {v} must be in 1..={}",
                UiScrollInertia::MAX_DISTANCE
            ),
        }
    }
}

impl std::error::Error for UiScrollInertiaError {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Motion {
    target: ScrollTarget,
    start: u32,
    end: u32,
    elapsed: Duration,
}

impl Motion {
    fn offset(self, duration: Duration) -> u32 {
        // Integrate constant deceleration from the initial position. Using
        // total nanoseconds keeps subpixel progress independent of frame rate.
        // The configured time and distance bounds keep intermediates in u128.
        let total = duration.as_nanos().pow(2);
        let remaining = duration.saturating_sub(self.elapsed).as_nanos().pow(2);
        let distance = u128::from(self.start.abs_diff(self.end));
        let travel = ((distance * (total - remaining) + total / 2) / total) as u32;
        if self.end > self.start {
            self.start + travel
        } else {
            self.start - travel
        }
    }
}

impl UiInputState {
    /// Changes wheel momentum. Disabled by default. Changing the policy
    /// stops the current continuation without changing the visible offset.
    pub fn set_scroll_inertia(&mut self, policy: Option<UiScrollInertia>) {
        if self.inertia != policy {
            self.stop_scroll();
            self.inertia = policy;
        }
    }

    /// Current policy, including while stationary.
    #[must_use]
    pub const fn scroll_inertia(&self) -> Option<UiScrollInertia> {
        self.inertia
    }

    /// A frame is needed while this returns a viewport, including frames
    /// where rounding has not yet moved the content a whole layout unit.
    #[must_use]
    pub fn scroll_inertia_target(&self) -> Option<WidgetId> {
        self.motion.map(|motion| motion.target.id)
    }

    /// Cancels kinetic motion while retaining offset, focus and configuration.
    pub fn stop_scroll(&mut self) {
        self.motion = None;
    }

    pub(super) fn wheel_moved(&mut self, target: ScrollTarget, old: u32, next: u32, maximum: u32) {
        let Some(policy) = self.inertia else { return };
        let previous = self.motion.take();
        if old == next || self.scroll_dragging().is_some() {
            return;
        }
        let down = next > old;
        let carry = previous
            .filter(|m| {
                m.target == target && (m.end > m.start) == down && m.offset(policy.duration) == old
            })
            .map_or(0, |m| m.end.abs_diff(old));
        let extra = next
            .abs_diff(old)
            .saturating_add(carry)
            .min(policy.max_distance);
        let end = if down {
            next.saturating_add(extra).min(maximum)
        } else {
            next.saturating_sub(extra)
        };
        if end != next {
            self.motion = Some(Motion {
                target,
                start: next,
                end,
                elapsed: Duration::ZERO,
            });
        }
    }
}

/// Advances only the viewport that accepted the last wheel impulse. Dispatch
/// the returned [`super::UiAction::Scrolled`] like a regular scroll action,
/// then refresh layout or remount visible rows before drawing. A new wheel
/// step already moved the viewport, so start advancing on the next frame.
/// Keep the same IDs for the viewport, its content root and the enclosing
/// scroll view while remounting rows. Replacing any of them ends the motion.
///
/// # Errors
///
/// Returns [`UiError::UnknownLayoutWidget`] for an incomplete viewport layout.
pub fn advance_scroll(
    tree: &UiTree,
    layout: &UiLayout,
    state: &mut UiInputState,
    delta: Duration,
) -> Result<UiResponse, UiError> {
    let (Some(mut motion), Some(policy)) = (state.motion, state.inertia) else {
        return Ok(UiResponse::default());
    };
    let id = motion.target.id;
    let Some(metrics) = scroll_view_metrics(tree, layout, id)? else {
        state.stop_scroll();
        return Ok(UiResponse::default());
    };
    let maximum = metrics
        .content_height
        .saturating_sub(metrics.viewport.size.height);
    let current = state.scroll_offset(id);
    if current > maximum {
        state.stop_scroll();
        return set_scroll_offset(state, id, maximum);
    }
    let visible = layout.clip(id).unwrap_or(metrics.viewport);
    if motion.target != metrics.target
        || state.scroll_dragging().is_some()
        || motion.offset(policy.duration) != current
        || layout
            .viewport()
            .and_then(|view| intersect_rect(view, visible))
            .is_none()
    {
        state.stop_scroll();
        return Ok(UiResponse::default());
    }

    motion.elapsed = motion.elapsed.saturating_add(delta).min(policy.duration);
    let next = motion.offset(policy.duration).min(maximum);
    state.motion =
        (next != motion.end.min(maximum) && motion.elapsed < policy.duration).then_some(motion);
    set_scroll_offset(state, id, next)
}
