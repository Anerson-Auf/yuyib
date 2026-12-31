use super::*;
use crate::post_process::state::intersection;

#[test]
fn fixed_and_adaptive_preserve_the_selected_threshold() {
    let fixed = BloomConfig::street_city();
    assert_eq!(fixed.threshold_mode(), BloomThresholdMode::Fixed);
    let mode = BloomThresholdMode::Adaptive {
        multiplier: 2.0,
        maximum: 4.0,
    };
    let adaptive = fixed.with_threshold_mode(mode).unwrap();
    assert_eq!(adaptive.threshold_mode(), mode);
    assert_eq!(
        adaptive
            .with_threshold_mode(BloomThresholdMode::Fixed)
            .unwrap(),
        fixed
    );
}

#[test]
fn invalid_adaptive_parameters_are_rejected_without_narrowing_fixed() {
    let mode = |multiplier, maximum| BloomThresholdMode::Adaptive {
        multiplier,
        maximum,
    };
    let fixed = |threshold: f32, intensity| BloomConfig::new(threshold, 0.5, intensity).unwrap();
    let baseline = fixed(1.0, 0.25);
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.5] {
        assert!(BloomConfig::new(value, 0.5, 1.0).is_err());
        assert!(BloomConfig::new(1.0, value, 1.0).is_err());
        assert!(BloomConfig::new(1.0, 0.5, value).is_err());
    }
    for floor in [0.0, (1.0_f32 / 256.0).next_down(), 64.0, f32::MAX] {
        let config = fixed(floor, 1.0);
        assert_eq!(
            config.with_threshold_mode(BloomThresholdMode::Fixed),
            Ok(config)
        );
        assert_eq!(
            config.with_threshold_mode(mode(2.0, 64.0)),
            Err(BloomError::InvalidMinimum)
        );
    }
    for ceiling in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        1.0,
        64.0_f32.next_up(),
    ] {
        assert_eq!(
            baseline.with_threshold_mode(mode(2.0, ceiling)),
            Err(BloomError::InvalidMaximum)
        );
    }
    for multiplier in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        1.0_f32.next_down(),
        16.0_f32.next_up(),
    ] {
        assert_eq!(
            baseline.with_threshold_mode(mode(multiplier, 4.0)),
            Err(BloomError::InvalidMultiplier)
        );
    }
    assert_eq!(
        fixed(1.0, 16.0_f32.next_up()).with_threshold_mode(mode(2.0, 4.0)),
        Err(BloomError::InvalidIntensity)
    );
    assert!(
        fixed(1.0 / 256.0, 16.0)
            .with_threshold_mode(mode(16.0, 64.0))
            .is_ok()
    );
    assert!(
        fixed(1.0, 0.0)
            .with_threshold_mode(mode(1.0, 1.0_f32.next_up()))
            .is_ok()
    );
}

#[test]
fn adjacent_rectangles_fit_and_invalid_registration_keeps_prior_views() {
    let area = |x, y, w, h| RenderViewport::new(x, y, w, h).unwrap();
    let mut views = Vec::new();
    for rect in [
        area(0, 0, 3, 5),
        area(3, 0, 4, 5),
        area(0, 5, 7, 1),
        area(u32::MAX - 1, 0, 1, 1),
    ] {
        register(&mut views, rect).unwrap();
    }
    assert_eq!(views.len(), MAX_BLOOM_VIEWS);
    let previous = views.clone();
    assert_eq!(
        register(&mut views, area(2, 4, 2, 2)),
        Err(BloomError::OverlappingViews)
    );
    assert_eq!(
        register(&mut views, area(0, 6, 1, 1)),
        Err(BloomError::TooManyViews)
    );
    assert_eq!(views, previous);
    assert_eq!(
        intersection(area(0, 0, 4, 4), area(3, 3, 5, 5)),
        Some(area(3, 3, 1, 1))
    );
    assert_eq!(intersection(area(0, 0, 4, 4), area(4, 0, 1, 1)), None);
}
