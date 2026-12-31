//! Cardinal navigation from a sampled stick or directional pad.

use std::time::Duration;

use yuyib_ui::components::Navigation;

const PRESS: f32 = 0.55;
const RELEASE: f32 = 0.35;
const SWITCH_MARGIN: f32 = 0.12;
const FIRST_REPEAT: Duration = Duration::from_millis(350);
const PERIOD: Duration = Duration::from_millis(100);

/// Converts one player's directional input into steps for a menu or map.
/// Takes one sample per frame and requires no hardware backend.
///
/// A new direction steps immediately, then repeats after 350 ms and every
/// 100 ms thereafter. Call [`Self::reset`] on focus loss or disconnection.
///
/// ```
/// use std::time::Duration;
/// use yuyib_input::GamepadNavigation2d;
/// use yuyib_ui::components::Navigation;
///
/// let mut pad = GamepadNavigation2d::default();
/// let right = [0.8, 0.0];
/// assert_eq!(pad.update(right, [0, 0], Duration::ZERO), Some(Navigation::Right));
/// assert_eq!(pad.update(right, [0, 0], Duration::from_millis(16)), None);
/// assert_eq!(pad.update(right, [0, 0], Duration::from_millis(334)), Some(Navigation::Right));
/// assert_eq!(pad.update(right, [0, -1], Duration::ZERO), Some(Navigation::Up));
/// pad.reset();
/// ```
#[derive(Clone, Debug, Default)]
pub struct GamepadNavigation2d {
    held: Option<Navigation>,
    using_dpad: bool,
    until_repeat: Duration,
}

impl GamepadNavigation2d {
    /// Clears the direction and repeat timer. On focus loss or device removal,
    /// also discard stale samples in the host. The next active direction gets
    /// an immediate step, even if it matches the last one before the reset.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Samples X right, Y down. A nonzero `dpad` overrides the entire stick
    /// using only the sign of each component. On a diagonal, keep a held
    /// D-pad direction if still pressed, otherwise prefer X. Switching sources
    /// in the same direction continues its repeat timer. A non-finite stick
    /// is neutral.
    ///
    /// On a normalized stick the dominant axis engages at 0.55. A fresh tie
    /// selects X. A held direction stays active down to 0.35 and wins near
    /// diagonals until the other axis reaches 0.55 and leads by more than 0.12.
    ///
    /// `elapsed` is the time since the previous sample. Only a continuing
    /// direction consumes it. Returns at most one step and drops missed repeats
    /// after a stall, including for [`Duration::MAX`].
    pub fn update(
        &mut self,
        stick: [f32; 2],
        dpad: [i8; 2],
        elapsed: Duration,
    ) -> Option<Navigation> {
        let digital = dpad != [0, 0];
        let axes = if digital {
            dpad.map(|v| f32::from(v.signum()))
        } else {
            stick
        };
        // A new source must engage independently of the old source's axis.
        let previous = if self.using_dpad == digital {
            self.held
        } else {
            None
        };
        let Some(direction) = pick_direction(axes, previous) else {
            self.reset();
            return None;
        };
        self.using_dpad = digital;
        if self.held != Some(direction) {
            self.held = Some(direction);
            self.until_repeat = FIRST_REPEAT;
            return Some(direction);
        }
        if elapsed < self.until_repeat {
            self.until_repeat -= elapsed;
            return None;
        }
        // Preserve sub-period frame overshoot for a steady cadence. If an
        // entire repeat was missed, wait a full period from this sample.
        let late = elapsed - self.until_repeat;
        self.until_repeat = if late < PERIOD { PERIOD - late } else { PERIOD };
        Some(direction)
    }
}

fn pick_direction([x, y]: [f32; 2], previous: Option<Navigation>) -> Option<Navigation> {
    use Navigation::{Down, Left, Right, Up};

    if !x.is_finite() || !y.is_finite() {
        return None;
    }
    let horizontal = if x < 0.0 { Left } else { Right };
    let vertical = if y < 0.0 { Up } else { Down };
    let (x, y) = (x.abs(), y.abs());
    let retain = |dir, strength, other| {
        previous == Some(dir)
            && strength >= RELEASE
            && (other < PRESS || other <= strength + SWITCH_MARGIN)
    };
    if retain(horizontal, x, y) {
        return Some(horizontal);
    }
    if retain(vertical, y, x) {
        return Some(vertical);
    }
    if x.max(y) < PRESS {
        return None;
    }
    Some(if x >= y { horizontal } else { vertical })
}

#[cfg(test)]
mod tests {
    use super::*;
    use Navigation::{Down, Left, Right, Up};

    const ZERO: Duration = Duration::ZERO;
    const CENTER: [f32; 2] = [0.0; 2];
    const RIGHT: [f32; 2] = [1.0, 0.0];
    const IDLE: [i8; 2] = [0; 2];

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn both_sources_use_screen_coordinates_and_change_direction_immediately() {
        let mut stick = GamepadNavigation2d::default();
        let mut pad = GamepadNavigation2d::default();
        for (axes, expected) in [
            ([1_i8, 0], Right),
            ([-1, 0], Left),
            ([0, 1], Down),
            ([0, -1], Up),
        ] {
            assert_eq!(
                stick.update(axes.map(f32::from), IDLE, ZERO),
                Some(expected)
            );
            assert_eq!(pad.update(CENTER, axes, ZERO), Some(expected));
        }
    }

    #[test]
    fn activation_hold_and_reversal_use_distinct_thresholds() {
        let mut pad = GamepadNavigation2d::default();
        assert_eq!(pad.update([0.54, 0.54], IDLE, ms(500)), None);
        assert_eq!(pad.update([0.55, 0.0], IDLE, ZERO), Some(Right));
        // A stronger but inactive second axis must not drop a held direction.
        assert_eq!(pad.update([0.35, 0.54], IDLE, ms(350)), Some(Right));
        assert_eq!(pad.update([0.34, 0.0], IDLE, ms(100)), None);
        assert_eq!(pad.update([0.50, 0.0], IDLE, ms(500)), None);
        assert_eq!(pad.update([-0.55, 0.0], IDLE, ZERO), Some(Left));
        assert_eq!(pad.update([0.45, 0.0], IDLE, ms(350)), None);
        assert_eq!(pad.update([-0.45, 0.0], IDLE, ms(350)), None);
    }

    #[test]
    fn diagonal_jitter_keeps_the_axis_and_its_repeat_clock() {
        let mut pad = GamepadNavigation2d::default();
        assert_eq!(pad.update([-0.7, 0.7], IDLE, ZERO), Some(Left));
        for _ in 0..3 {
            assert_eq!(pad.update([-0.67, 0.73], IDLE, ms(50)), None);
            assert_eq!(pad.update([-0.73, 0.67], IDLE, ms(50)), None);
        }
        assert_eq!(pad.update([-0.67, 0.73], IDLE, ms(50)), Some(Left));
        assert_eq!(pad.update([-0.50, 0.61], IDLE, ZERO), None);
        assert_eq!(pad.update([-0.50, 0.63], IDLE, ZERO), Some(Down));
        assert_eq!(pad.update([-0.72, 0.68], IDLE, ms(350)), Some(Down));
        assert_eq!(pad.update([-0.80, 0.50], IDLE, ZERO), Some(Left));
    }

    #[test]
    fn dpad_uses_signs_and_wins_even_with_a_noisy_or_invalid_stick() {
        let mut pad = GamepadNavigation2d::default();
        assert_eq!(pad.update(RIGHT, [0, i8::MIN], ZERO), Some(Up));
        assert_eq!(pad.update(RIGHT, [1, -1], ms(350)), Some(Up));
        assert_eq!(pad.update([f32::NAN; 2], [0, i8::MAX], ZERO), Some(Down));
        assert_eq!(pad.update([0.0, -1.0], [i8::MIN, 0], ZERO), Some(Left));
        assert_eq!(pad.update(RIGHT, IDLE, ZERO), Some(Right));
        // A fresh digital diagonal ignores both magnitudes and the stick's axis.
        assert_eq!(pad.update([0.0, 1.0], IDLE, ZERO), Some(Down));
        assert_eq!(pad.update([0.0, 1.0], [-1, i8::MAX], ZERO), Some(Left));
    }

    #[test]
    fn source_changes_preserve_direction_timing_but_do_not_share_hysteresis() {
        let mut pad = GamepadNavigation2d::default();
        assert_eq!(pad.update(RIGHT, IDLE, ZERO), Some(Right));
        assert_eq!(pad.update([-1.0, 0.0], [1, 0], ms(300)), None);
        assert_eq!(pad.update(RIGHT, IDLE, ms(50)), Some(Right));
        assert_eq!(pad.update(CENTER, [1, 0], ms(99)), None);
        assert_eq!(pad.update([0.45, 0.0], IDLE, ms(1)), None);
        assert_eq!(pad.update(RIGHT, IDLE, ZERO), Some(Right));
    }

    #[test]
    fn invalid_samples_release_both_axes_and_cancel_pending_repeats() {
        let mut pad = GamepadNavigation2d::default();
        for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for axes in [[bad, 1.0], [1.0, bad]] {
                assert_eq!(pad.update(RIGHT, IDLE, ZERO), Some(Right));
                assert_eq!(pad.update(axes, IDLE, Duration::MAX), None);
                assert_eq!(pad.update([0.4, 0.0], IDLE, ms(350)), None);
            }
        }
    }

    #[test]
    fn repeats_preserve_fractional_frame_time_and_restart_on_a_turn() {
        let mut pad = GamepadNavigation2d::default();
        assert_eq!(pad.update(RIGHT, IDLE, ms(900)), Some(Right));
        assert_eq!(pad.update(RIGHT, IDLE, ms(349)), None);
        assert_eq!(pad.update(RIGHT, IDLE, ms(17)), Some(Right));
        assert_eq!(pad.update(RIGHT, IDLE, ms(83)), None);
        assert_eq!(pad.update(RIGHT, IDLE, ms(1)), Some(Right));
        assert_eq!(pad.update(RIGHT, IDLE, ms(99)), None);
        assert_eq!(pad.update(CENTER, [0, 1], ms(1)), Some(Down));
        assert_eq!(pad.update(CENTER, [0, 1], ms(349)), None);
        assert_eq!(pad.update(CENTER, [0, 1], ms(1)), Some(Down));
    }

    #[test]
    fn huge_deltas_emit_once_and_never_leave_a_repeat_backlog() {
        let mut pad = GamepadNavigation2d::default();
        assert_eq!(pad.update(CENTER, IDLE, Duration::MAX), None);
        assert_eq!(pad.update(RIGHT, IDLE, Duration::MAX), Some(Right));
        assert_eq!(pad.update(RIGHT, IDLE, ms(349)), None);
        for gap in [Duration::MAX, ms(250), Duration::MAX] {
            assert_eq!(pad.update(RIGHT, IDLE, gap), Some(Right));
            assert_eq!(pad.update(RIGHT, IDLE, ZERO), None);
            assert_eq!(pad.update(RIGHT, IDLE, ms(99)), None);
            assert_eq!(pad.update(RIGHT, IDLE, ms(1)), Some(Right));
        }
    }

    #[test]
    fn release_and_focus_reset_make_the_same_direction_a_fresh_press() {
        let mut pad = GamepadNavigation2d::default();
        assert_eq!(pad.update(RIGHT, IDLE, ZERO), Some(Right));
        assert_eq!(pad.update(RIGHT, IDLE, ms(349)), None);
        pad.reset();
        assert_eq!(pad.update(RIGHT, IDLE, ms(1)), Some(Right));
        assert_eq!(pad.update(RIGHT, IDLE, ms(349)), None);
        assert_eq!(pad.update(CENTER, IDLE, ms(1)), None);
        assert_eq!(pad.update(RIGHT, IDLE, ZERO), Some(Right));
        assert_eq!(pad.update(RIGHT, IDLE, ZERO), None);
    }
}
