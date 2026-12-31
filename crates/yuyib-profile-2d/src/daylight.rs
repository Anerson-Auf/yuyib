//! Daily light curves driven entirely by the caller's simulation time.

use std::{borrow::Cow, error::Error, fmt, time::Duration};

mod clock;
pub use clock::DaylightClock2d;

#[cfg(test)]
mod tests;

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

/// One lighting setting at an exact minute of the day.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DaylightKey2d {
    /// Minutes since midnight, from 0 to 1439 inclusive.
    pub minute: u16,
    /// Linear RGB ambient multipliers, each in `0..=1`.
    pub ambient: [f32; 3],
    /// Local light intensity multiplier in `0..=1`.
    pub intensity: f32,
}

impl DaylightKey2d {
    /// Defines a key. [`DaylightCycle2d::new`] validates the complete palette.
    #[must_use]
    pub const fn new(minute: u16, ambient: [f32; 3], intensity: f32) -> Self {
        Self {
            minute,
            ambient,
            intensity,
        }
    }

    fn time(self) -> Duration {
        Duration::from_secs(u64::from(self.minute) * 60)
    }
}

/// Interpolated lighting for a single instant.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DaylightSample2d {
    /// Multiply the scene's linear RGB by these factors before adding local light.
    pub ambient: [f32; 3],
    /// Scale local lights by this factor, from zero (off) to one (full strength).
    pub intensity: f32,
}

/// Invalid daylight palette. Key indices are zero-based.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DaylightError2d {
    /// At least one key is required.
    Empty,
    /// The supplied count exceeds [`DaylightCycle2d::MAX_KEYS`].
    TooManyKeys(usize),
    /// Index of a key outside the day.
    MinuteOutOfRange(usize),
    /// Index of a key earlier than its predecessor.
    OutOfOrder(usize),
    /// Index of a key at the same minute as its predecessor.
    DuplicateMinute(usize),
    /// Index of a key with a non-finite ambient channel or intensity.
    NonFinite(usize),
    /// Index of a key with an ambient channel outside `0..=1`.
    AmbientOutOfRange(usize),
    /// Index of a key with an intensity outside `0..=1`.
    IntensityOutOfRange(usize),
}

impl fmt::Display for DaylightError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a daylight cycle needs at least one key"),
            Self::TooManyKeys(count) => write!(
                f,
                "daylight cycle has {count} keys, maximum is {}",
                DaylightCycle2d::MAX_KEYS
            ),
            Self::MinuteOutOfRange(i) => {
                write!(f, "daylight key {i} has a minute outside 0..=1439")
            }
            Self::OutOfOrder(i) => write!(f, "daylight key {i} precedes the previous key"),
            Self::DuplicateMinute(i) => write!(f, "daylight key {i} repeats the previous minute"),
            Self::NonFinite(i) => write!(f, "daylight key {i} contains a non-finite value"),
            Self::AmbientOutOfRange(i) => {
                write!(f, "daylight key {i} has ambient RGB outside 0..=1")
            }
            Self::IntensityOutOfRange(i) => {
                write!(f, "daylight key {i} has intensity outside 0..=1")
            }
        }
    }
}

impl Error for DaylightError2d {}

/// A repeating 24-hour palette. The caller owns the clock, including pauses
/// and time scaling. The default cycle has cool nights, warm dawn and dusk,
/// and neutral white light at noon.
///
/// # Examples
///
/// ```
/// # fn main() -> Result<(), yuyib_profile_2d::DaylightError2d> {
/// use std::time::Duration;
/// use yuyib_profile_2d::{DaylightCycle2d, DaylightKey2d};
///
/// let night = DaylightCycle2d::default().sample(Duration::from_secs(60 * 90));
/// assert!(night.ambient[2] > night.ambient[0]);
/// assert!(night.intensity > 0.9);
///
/// let cycle = DaylightCycle2d::new(&[
///     DaylightKey2d::new(6 * 60, [0.5, 0.4, 0.3], 1.0),
///     DaylightKey2d::new(12 * 60, [1.0; 3], 0.0),
/// ])?;
/// assert_eq!(cycle.sample(Duration::from_secs(9 * 3600)).intensity, 0.5);
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Debug, PartialEq)]
pub struct DaylightCycle2d {
    keys: Cow<'static, [DaylightKey2d]>,
}

impl Default for DaylightCycle2d {
    fn default() -> Self {
        const KEYS: &[DaylightKey2d] = &[
            DaylightKey2d::new(0, [0.12, 0.18, 0.36], 1.0),
            DaylightKey2d::new(4 * 60 + 45, [0.18, 0.23, 0.43], 0.96),
            DaylightKey2d::new(6 * 60 + 15, [0.82, 0.48, 0.33], 0.45),
            DaylightKey2d::new(8 * 60 + 30, [1.0, 0.92, 0.80], 0.0),
            DaylightKey2d::new(12 * 60, [1.0; 3], 0.0),
            DaylightKey2d::new(16 * 60, [1.0, 0.96, 0.88], 0.0),
            DaylightKey2d::new(18 * 60 + 30, [1.0, 0.55, 0.32], 0.40),
            DaylightKey2d::new(20 * 60, [0.28, 0.28, 0.52], 0.84),
            DaylightKey2d::new(22 * 60, [0.12, 0.18, 0.36], 1.0),
        ];
        Self {
            keys: Cow::Borrowed(KEYS),
        }
    }
}

impl DaylightCycle2d {
    /// Maximum number of keys per day, including any key at midnight.
    pub const MAX_KEYS: usize = 32;

    /// Copies a validated palette in strictly increasing minute order.
    /// A single key gives constant lighting. Midnight is optional.
    ///
    /// # Errors
    ///
    /// Returns [`DaylightError2d`] for an empty or oversized palette, invalid
    /// or repeated minutes, incorrect order, or non-finite or out-of-range light.
    pub fn new(keys: &[DaylightKey2d]) -> Result<Self, DaylightError2d> {
        use DaylightError2d as Invalid;

        if keys.is_empty() {
            return Err(Invalid::Empty);
        }
        if keys.len() > Self::MAX_KEYS {
            return Err(Invalid::TooManyKeys(keys.len()));
        }
        for (i, key) in keys.iter().enumerate() {
            if key.minute >= 24 * 60 {
                return Err(Invalid::MinuteOutOfRange(i));
            }
            if i > 0 {
                let previous = keys[i - 1].minute;
                if key.minute == previous {
                    return Err(Invalid::DuplicateMinute(i));
                }
                if key.minute < previous {
                    return Err(Invalid::OutOfOrder(i));
                }
            }
            if !key.intensity.is_finite() || !key.ambient.into_iter().all(f32::is_finite) {
                return Err(Invalid::NonFinite(i));
            }
            if !key.ambient.into_iter().all(|v| (0.0..=1.0).contains(&v)) {
                return Err(Invalid::AmbientOutOfRange(i));
            }
            if !(0.0..=1.0).contains(&key.intensity) {
                return Err(Invalid::IntensityOutOfRange(i));
            }
        }
        Ok(Self {
            keys: Cow::Owned(keys.to_vec()),
        })
    }

    /// Returns the validated palette in time order.
    #[must_use]
    pub fn keys(&self) -> &[DaylightKey2d] {
        &self.keys
    }

    /// Samples elapsed simulation time since midnight, wrapping every 24 hours.
    /// Adjacent keys blend in linear light with cubic smoothstep, giving zero
    /// slope at each key. The last key blends into the first across midnight.
    /// Sampling allocates nothing and accepts the full [`Duration`] range.
    #[must_use]
    pub fn sample(&self, elapsed: Duration) -> DaylightSample2d {
        let mut now = Duration::new(elapsed.as_secs() % DAY.as_secs(), elapsed.subsec_nanos());
        let first = self.keys[0];
        // Put times before the first key on the same timeline as the last key.
        if now < first.time() {
            now += DAY;
        }
        let next = self.keys.partition_point(|key| key.time() <= now);
        let from = self.keys[next - 1];
        let (to, end) = match self.keys.get(next) {
            Some(&key) => (key, key.time()),
            None => (first, first.time() + DAY),
        };
        let start = from.time();
        let t = (now - start).div_duration_f64(end - start);
        let weight = (t * t * (3.0 - 2.0 * t)).clamp(0.0, 1.0);
        #[allow(clippy::cast_possible_truncation)]
        let blend = |a: f32, b: f32| ((1.0 - weight) * f64::from(a) + weight * f64::from(b)) as f32;
        DaylightSample2d {
            ambient: std::array::from_fn(|i| blend(from.ambient[i], to.ambient[i])),
            intensity: blend(from.intensity, to.intensity),
        }
    }
}
