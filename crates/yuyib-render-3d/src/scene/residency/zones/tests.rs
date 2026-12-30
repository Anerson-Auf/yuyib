use super::{Fault, MAX_ENTRIES, MAX_ZONES, ModelPrefetchZone3d as Zone, ranked_zones};
use crate::{Game3dScene, Game3dSceneConfig};
use yuyib_assets::Assets;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::LocalBounds3dError;
use yuyib_model::Model;

#[test]
fn rejects_bad_limits_and_checks_corner_distance_without_overflow() {
    use LocalBounds3dError::{InvertedAxis, NegativeRadius, NonFinite};
    let point = |distance| Zone::new([0.0; 3], [0.0; 3], distance, &[]);
    for invalid in [f32::INFINITY, f32::NAN, f32::NEG_INFINITY] {
        assert_eq!(point(invalid).unwrap_err(), NonFinite);
        assert_eq!(
            Zone::new([invalid; 3], [1.0; 3], 0.0, &[]).unwrap_err(),
            NonFinite
        );
    }
    assert_eq!(point(-0.1).unwrap_err(), NegativeRadius);
    assert_eq!(
        Zone::new([0.0; 3], [0.0, -0.1, 0.0], 0.0, &[]).unwrap_err(),
        InvertedAxis { axis: 1 }
    );
    let far = Zone::new([f32::MIN; 3], [f32::MIN; 3], f32::MAX, &[]).unwrap();
    let square = far.distance_squared([f32::MAX; 3]);
    assert!(square.is_finite() && square > f64::from(f32::MAX).powi(2));
    assert!((point(5.0).unwrap().distance_squared([3.0, 4.0, 0.0]) - 25.0).abs() < f64::EPSILON);
}

#[test]
fn rank_uses_nearest_matching_view_then_input_order_and_inclusive_radius() {
    let mut scene = Game3dScene::new(".", Game3dSceneConfig::default()).unwrap();
    let mut world = World::new();
    let models = Assets::new();
    let mut views = [(0.0, 1), (10.0, 2)].map(|(x, mask)| {
        scene.camera_mut().position = [x, 0.0, 3.0];
        scene.camera_mut().target = [x, 0.0, 0.0];
        scene.set_view_mask(ViewMask::from_bits(mask));
        scene
            .extract_snapshot(&mut world, &models, [256, 128])
            .unwrap()
    });
    let zone = |x, y, radius, mask| {
        Zone::new([x, y, 2.0], [x, y, 4.0], radius, &[])
            .unwrap()
            .with_view_mask(ViewMask::from_bits(mask))
    };
    let zones = [
        zone(3.0, 4.0, 5.0, 1),
        zone(11.0, 0.0, 1.0, 3),
        zone(10.0, 0.0, 0.0, 1),
        zone(10.0, 0.0, 0.0, 2),
        zone(1.0, 0.0, 2.0, 1),
        zone(0.0, 0.0, 1.0, 0),
        zone(3.0, 4.0, 5.0_f32.next_down(), 1),
        Zone::new([-2.0; 3], [0.0, 0.0, 3.0], 0.0, &[]).unwrap(),
    ];
    assert_eq!(ranked_zones(&views, &zones).unwrap(), [3, 7, 1, 4, 0]);
    views.reverse();
    assert_eq!(ranked_zones(&views, &zones).unwrap(), [3, 7, 1, 4, 0]);
    assert_eq!(ranked_zones(&views[..1], &zones).unwrap(), [3, 1]);
    assert!(ranked_zones(&[], &zones).unwrap().is_empty());
}

#[test]
fn bounds_apply_even_to_hidden_zones_and_duplicate_handles() {
    let mut models = Assets::new();
    let id = models.insert(Model::cube(0.2).unwrap());
    let handles = [id; MAX_ENTRIES / MAX_ZONES];
    let zone = Zone::new([0.0; 3], [1.0; 3], 0.0, &handles)
        .unwrap()
        .with_view_mask(ViewMask::NONE);
    let mut zones = vec![zone; MAX_ZONES];
    assert!(ranked_zones(&[], &zones).unwrap().is_empty());
    zones.push(zone);
    assert_eq!(
        ranked_zones(&[], &zones),
        Err(Fault::TooManyZones(MAX_ZONES + 1))
    );
    zones.pop();
    let extra = [id; MAX_ENTRIES / MAX_ZONES + 1];
    zones[0].models = &extra;
    assert_eq!(
        ranked_zones(&[], &zones),
        Err(Fault::TooManyZoneEntries(MAX_ENTRIES + 1))
    );
}
