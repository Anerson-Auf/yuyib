//! The saved route and animation time do not own the lighting preference.
//! One second of actual travel advances the optional clock by one hour.
use super::{DaylightClock2d, Duration, Game};

const DAY: Duration = Duration::from_secs(24);
const QUARTER: u64 = 15 * 60;

impl Game {
    pub fn automatic(&self) -> bool {
        self.clock.is_some()
    }

    fn after_travel(&self, travel: Duration) -> Option<DaylightClock2d> {
        let mut clock = self.clock?;
        let start = self.sky_time();
        if start != clock.time_of_day() {
            clock.set_time_of_day(start);
        }
        clock.advance(travel);
        Some(clock)
    }

    pub fn arrival_time(&self, travel: Duration) -> Option<Duration> {
        Some(self.after_travel(travel)?.time_of_day())
    }

    pub fn set_automatic(&mut self, automatic: bool) {
        if self.daylight.dragging() || automatic == self.automatic() {
            return;
        }
        self.clock = automatic.then(|| {
            let mut clock = DaylightClock2d::new(DAY).expect("positive day length");
            clock.set_time_of_day(self.sky_time());
            clock
        });
    }

    // Moving the handle overrides the running quarter immediately. During
    // a drag, cancellation simply restores the slider and its old fraction.
    pub fn sky_time(&self) -> Duration {
        let step = u64::from(self.daylight.value());
        if let Some(clock) = self.clock
            && clock.time_of_day().as_secs() / QUARTER == step
        {
            return clock.time_of_day();
        }
        Duration::from_secs(step * QUARTER)
    }

    pub(super) fn travel_time(&mut self, delta: Duration) {
        if !delta.is_zero()
            && let Some(clock) = self.after_travel(delta)
        {
            self.clock = Some(clock);
            self.daylight
                .set_value((clock.time_of_day().as_secs() / QUARTER) as u32);
        }
    }

    pub fn cycle_daylight(&mut self) {
        if self.daylight.dragging() {
            return;
        }
        // Jump to the next distinct lighting preset from any slider position.
        let next = match self.daylight.value() {
            20..=33 => 48, // noon
            34..=65 => 74, // sunset
            66..=83 => 0,  // midnight
            _ => 25,       // sunrise
        };
        self.daylight.set_value(next);
    }
}
