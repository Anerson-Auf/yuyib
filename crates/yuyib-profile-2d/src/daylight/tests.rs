use super::*;
use DaylightError2d::{
    AmbientOutOfRange, DuplicateMinute, Empty, IntensityOutOfRange, MinuteOutOfRange, NonFinite,
    OutOfOrder, TooManyKeys,
};

fn at(minute: u16) -> Duration {
    Duration::from_secs(u64::from(minute) * 60)
}

fn key(minute: u16, light: f32) -> DaylightKey2d {
    DaylightKey2d::new(minute, [light; 3], 1.0 - light)
}

#[test]
fn default_has_exact_keys_neutral_noon_and_cool_nights() {
    let cycle = DaylightCycle2d::default();
    assert_eq!(DaylightCycle2d::new(cycle.keys()).unwrap(), cycle);
    for k in cycle.keys() {
        assert_eq!(
            cycle.sample(at(k.minute)),
            DaylightSample2d {
                ambient: k.ambient,
                intensity: k.intensity
            }
        );
    }
    assert_eq!(
        cycle.sample(at(12 * 60)),
        DaylightSample2d {
            ambient: [1.0; 3],
            intensity: 0.0
        }
    );
    let midnight = cycle.sample(Duration::ZERO);
    assert_eq!(midnight, cycle.sample(at(1440)));
    assert!(midnight.ambient[2] > midnight.ambient[0]);
    let dusk = cycle.sample(at(18 * 60 + 30));
    assert!(dusk.ambient[0] > dusk.ambient[2]);
    assert!(0.0 < dusk.intensity && dusk.intensity < midnight.intensity);
}

#[test]
fn midnight_inside_a_short_interval_blends_across_days() {
    let cycle = DaylightCycle2d::new(&[
        DaylightKey2d::new(1, [1.0, 0.5, 0.0], 1.0),
        DaylightKey2d::new(1439, [0.0, 0.5, 1.0], 0.0),
    ])
    .unwrap();
    // At 1/4 and 3/4 of the two-minute interval, smoothstep is 5/32 and 27/32.
    for (time, weight) in [
        (at(1439), 0.0),
        (at(1439) + Duration::from_secs(30), 0.15625),
        (Duration::ZERO, 0.5),
        (Duration::from_secs(30), 0.84375),
        (at(1), 1.0),
    ] {
        let expected = DaylightSample2d {
            ambient: [weight, 0.5, 1.0 - weight],
            intensity: weight,
        };
        assert_eq!(cycle.sample(time), expected);
        assert_eq!(cycle.sample(time + at(1440)), expected);
    }
    let half_second = Duration::from_millis(500);
    assert!(cycle.sample(at(1440) - half_second).intensity < 0.5);
    assert!(cycle.sample(half_second).intensity > 0.5);
}

#[test]
fn adjacent_minute_keys_ease_in_and_out_of_midnight() {
    let cycle = DaylightCycle2d::new(&[key(0, 1.0), key(1, 0.0), key(1439, 0.0)]).unwrap();
    // One second away from the minimum, linear interpolation would give 1/60.
    for time in [Duration::from_secs(1), Duration::from_secs(86_399)] {
        let intensity = cycle.sample(time).intensity;
        assert!(0.0 < intensity && intensity < 0.001);
    }
}

#[test]
fn huge_times_retain_subseconds_before_interpolation() {
    // u64::MAX seconds falls at 07:00:15, inside this one-minute transition.
    let cycle = DaylightCycle2d::new(&[key(420, 0.0), key(421, 1.0)]).unwrap();
    let huge = Duration::new(u64::MAX, 250_000_000);
    assert_eq!(
        cycle.sample(huge),
        cycle.sample(Duration::from_millis(25_215_250))
    );
    assert_ne!(
        cycle.sample(huge),
        cycle.sample(Duration::from_secs(25_215))
    );
    assert_eq!(
        cycle.sample(Duration::MAX),
        cycle.sample(Duration::new(25_215, 999_999_999))
    );
}

#[test]
fn a_single_key_is_constant_and_the_cycle_owns_custom_keys() {
    let mut keys = [key(700, 0.25)];
    let cycle = DaylightCycle2d::new(&keys).unwrap();
    keys[0] = key(700, 0.75);
    assert_ne!(cycle.keys(), &keys);
    for time in [Duration::ZERO, at(700), at(1439), Duration::MAX] {
        assert_eq!(
            cycle.sample(time),
            DaylightSample2d {
                ambient: [0.25; 3],
                intensity: 0.75
            }
        );
    }
}

#[test]
fn palette_limits_and_minute_errors_are_explicit() {
    let limit = DaylightCycle2d::MAX_KEYS;
    let keys: Vec<_> = (0..=u16::try_from(limit).unwrap())
        .map(|m| key(m, 0.5))
        .collect();
    assert_eq!(DaylightCycle2d::new(&[]), Err(Empty));
    assert_eq!(
        DaylightCycle2d::new(&keys[..limit]).unwrap().keys(),
        &keys[..limit]
    );
    assert_eq!(DaylightCycle2d::new(&keys), Err(TooManyKeys(limit + 1)));
    for (minute, error) in [
        (1440, MinuteOutOfRange(1)),
        (u16::MAX, MinuteOutOfRange(1)),
        (1, OutOfOrder(1)),
        (2, DuplicateMinute(1)),
    ] {
        assert_eq!(
            DaylightCycle2d::new(&[key(2, 0.0), key(minute, 1.0)]),
            Err(error)
        );
    }
}

#[test]
fn rejects_non_finite_and_out_of_range_light_on_every_channel() {
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.01, 1.01] {
        let error = |range| {
            if value.is_finite() {
                range
            } else {
                NonFinite(1)
            }
        };
        let mut keys = [key(0, 0.0), key(1, 1.0)];
        for channel in 0..3 {
            keys[1].ambient[channel] = value;
            assert_eq!(
                DaylightCycle2d::new(&keys),
                Err(error(AmbientOutOfRange(1)))
            );
            keys[1].ambient[channel] = 1.0;
        }
        keys[1].intensity = value;
        assert_eq!(
            DaylightCycle2d::new(&keys),
            Err(error(IntensityOutOfRange(1)))
        );
    }
}
