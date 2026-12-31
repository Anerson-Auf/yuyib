use std::time::Duration;

use super::DAY;

/// Converts real frame deltas into a repeating 24-hour game clock.
///
/// The caller controls when time passes. Skip [`Self::advance`] while paused
/// and pass only the active part of the next frame. The clock keeps fractional
/// game nanoseconds across calls, so splitting a delta across frames preserves
/// both the displayed time and future progress.
///
/// # Examples
///
/// ```
/// use std::time::Duration;
/// use yuyib_profile_2d::{DaylightClock2d, DaylightCycle2d};
///
/// // One game day takes ten real minutes. Start at noon.
/// let mut clock = DaylightClock2d::new(Duration::from_secs(600)).unwrap();
/// clock.set_time_of_day(Duration::from_secs(12 * 3600));
/// let cycle = DaylightCycle2d::default();
/// for (paused, delta) in [(false, Duration::from_millis(16)), (true, Duration::MAX)] {
///     if !paused {
///         clock.advance(delta);
///     }
///     let light = cycle.sample(clock.time_of_day());
///     // Use light.ambient and light.intensity for this frame.
///     # let _ = light;
/// }
/// assert_eq!(clock.time_of_day(), Duration::from_millis(43_202_304));
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DaylightClock2d {
    period: Duration,
    time: Duration,
    // Fraction of one game nanosecond, with period.as_nanos() as denominator.
    remainder: u128,
}

impl DaylightClock2d {
    /// Starts at midnight. Every positive period through [`Duration::MAX`]
    /// is valid. Returns `None` for zero.
    #[must_use]
    pub const fn new(period: Duration) -> Option<Self> {
        if period.is_zero() {
            return None;
        }
        Some(Self {
            period,
            time: Duration::ZERO,
            remainder: 0,
        })
    }

    /// Real time required for a complete game day.
    #[must_use]
    pub const fn period(&self) -> Duration {
        self.period
    }

    /// Game time since midnight, rounded down to whole nanoseconds and always
    /// less than 24 hours. Pass directly to [`crate::DaylightCycle2d::sample`].
    #[must_use]
    pub const fn time_of_day(&self) -> Duration {
        self.time
    }

    /// Sets an exact game time, wrapping at midnight and clearing any fraction
    /// of a nanosecond carried from previous frames.
    pub fn set_time_of_day(&mut self, time: Duration) {
        self.time = wrap(time.as_nanos());
        self.remainder = 0;
    }

    /// Advances by a real-time delta and returns the new [`Self::time_of_day`].
    /// A zero delta or any whole number of periods preserves the exact state.
    pub fn advance(&mut self, delta: Duration) -> Duration {
        const NANOS_PER_SECOND: u128 = 1_000_000_000;

        let period = self.period.as_nanos();
        let elapsed = delta.as_nanos() % period;
        if elapsed == 0 {
            return self.time;
        }

        // Scaling directly by a day in nanoseconds could overflow u128.
        // Durations fit in 94 bits. Scaling by 86,400 needs at most 111 bits,
        // and scaling the division remainder by 10^9 with carry fits in 124.
        let scaled = elapsed * u128::from(DAY.as_secs());
        let seconds = scaled / period;
        let fraction = (scaled % period) * NANOS_PER_SECOND + self.remainder;
        self.remainder = fraction % period;
        let nanos = seconds * NANOS_PER_SECOND + fraction / period;
        self.time = wrap(self.time.as_nanos() + nanos);
        self.time
    }
}

fn wrap(nanos: u128) -> Duration {
    // A time within one day fits in 47 bits.
    #[allow(clippy::cast_possible_truncation)]
    let within_day = (nanos % DAY.as_nanos()) as u64;
    Duration::from_nanos(within_day)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TICK: Duration = Duration::from_nanos(1);

    #[test]
    fn exact_start_is_independent_of_the_period_and_wraps_at_midnight() {
        assert_eq!(DaylightClock2d::new(Duration::ZERO), None);
        let mut clock = DaylightClock2d::new(TICK).unwrap();
        assert_eq!(clock.period(), TICK);
        assert_eq!(clock.time_of_day(), Duration::ZERO);
        let time = Duration::new(44_321, 987_654_321);
        clock.set_time_of_day(DAY + time);
        assert_eq!(clock.time_of_day(), time);
        assert_eq!(clock.advance(Duration::MAX), time);
        clock.set_time_of_day(Duration::MAX);
        assert_eq!(clock.time_of_day(), Duration::new(25_215, 999_999_999));
        clock.set_time_of_day(DAY);
        assert_eq!(clock.time_of_day(), Duration::ZERO);
    }

    #[test]
    fn fractional_ticks_survive_pauses_and_whole_days_until_an_explicit_seek() {
        let mut clock = DaylightClock2d::new(DAY * 3).unwrap();
        assert_eq!(clock.advance(TICK * 2), Duration::ZERO);
        let partial = clock;
        clock.advance(Duration::ZERO);
        clock.advance(clock.period() * 5);
        assert_eq!(clock, partial);
        assert_eq!(clock.advance(TICK), TICK);

        clock.advance(TICK * 2);
        clock.set_time_of_day(DAY - TICK);
        assert_eq!(clock.advance(TICK), DAY - TICK);
        assert_eq!(clock.advance(TICK * 2), Duration::ZERO);
    }

    #[test]
    fn uneven_frames_match_one_exact_ratio_across_many_days() {
        let period = Duration::new(1, 37);
        let start = DAY - Duration::from_nanos(113);
        let mut split = DaylightClock2d::new(period).unwrap();
        split.set_time_of_day(start);
        let mut single = split;
        let mut elapsed = Duration::ZERO;
        for _ in 0..120 {
            for delta in [Duration::from_millis(17), TICK, Duration::new(2, 91)] {
                elapsed += delta;
                // This short input fits a direct, independent calculation.
                let scaled = elapsed.as_nanos() * DAY.as_nanos() / period.as_nanos();
                let expected = (start.as_nanos() + scaled) % DAY.as_nanos();
                assert_eq!(split.advance(delta).as_nanos(), expected);
            }
        }
        single.advance(elapsed);
        assert_eq!(split, single);
    }

    #[test]
    fn maximum_period_keeps_the_last_nanosecond_and_wraps_exactly() {
        let mut clock = DaylightClock2d::new(Duration::MAX).unwrap();
        let initial = clock;
        assert_eq!(clock.advance(Duration::MAX - TICK), DAY - TICK);
        assert_eq!(clock.advance(TICK), Duration::ZERO);
        assert_eq!(clock, initial);
    }

    #[test]
    fn maximum_delta_can_be_split_even_for_tiny_periods() {
        let mut fast = DaylightClock2d::new(TICK * 2).unwrap();
        assert_eq!(fast.advance(Duration::MAX), DAY / 2);
        assert_eq!(fast.advance(Duration::MAX), Duration::ZERO);

        for period in [TICK * 7, Duration::new(311, 7), DAY * 3, Duration::MAX] {
            let mut single = DaylightClock2d::new(period).unwrap();
            single.set_time_of_day(Duration::new(12_345, 67));
            let mut split = single;
            let first = Duration::MAX / 3;
            split.advance(first);
            split.advance(Duration::MAX - first);
            single.advance(Duration::MAX);
            assert_eq!(split, single);
        }
    }
}
