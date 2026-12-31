use super::*;
use crate::{DynamicsFixedStepper2d, Ray2d, Vec2};

const RAMP: [[f32; 2]; 3] = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0]];
const DT: f32 = 1.0 / 60.0;

fn world() -> RapierDynamicsWorld2d {
    RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap()
}

#[test]
fn rejects_bad_clouds_before_creating_a_body_or_bvh_leaf() {
    use DynamicsBackendError2d::*;
    let max = RapierDynamicsWorld2d::MAX_CONVEX_POINTS;
    let limit = RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE;
    let mut world = world();
    for insert in [
        RapierDynamicsWorld2d::insert_fixed_convex_hull,
        RapierDynamicsWorld2d::insert_dynamic_convex_hull,
        RapierDynamicsWorld2d::insert_trigger_convex_hull,
    ] {
        for n in [0, 1, 2, max + 1] {
            assert_eq!(
                insert(&mut world, [0.0; 2], &vec![[f32::NAN; 2]; n]),
                Err(ConvexPointCount { count: n, max })
            );
        }
        for points in [
            [[1.0; 2]; 3],
            [[2.0, 0.0], [2.0, 3.0], [2.0, 4.0]],
            [[0.0; 2], [1.0; 2], [2.0; 2]],
            [[0.0; 2], [1.0; 2], [0.0; 2]],
            [[0.0; 2], [f32::MIN_POSITIVE, 0.0], [0.0, f32::MIN_POSITIVE]],
            [[0.0; 2], [1000.0, 0.0], [1000.0, 0.0001]],
        ] {
            assert_eq!(insert(&mut world, [0.0; 2], &points), Err(ConvexHullFailed));
        }
        for v in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
            assert_eq!(insert(&mut world, [v, 0.0], &RAMP), Err(NonFiniteInput));
            assert_eq!(
                insert(&mut world, [0.0; 2], &[RAMP[0], RAMP[1], [1.0, v]]),
                Err(NonFiniteInput)
            );
        }
        assert_eq!(
            insert(&mut world, [limit, 0.0], &RAMP),
            Err(GeometryOutOfRange)
        );
        assert_eq!(
            insert(&mut world, [0.0; 2], &[RAMP[0], RAMP[1], [0.0, f32::MAX]]),
            Err(GeometryOutOfRange)
        );
        assert_eq!(
            insert(
                &mut world,
                [-limit, 0.0],
                &[[0.0; 2], [0.01, 0.0], [0.0, 1.0]]
            ),
            Err(ConvexHullFailed)
        );
    }
    assert!(world.bodies.is_empty() && world.colliders.is_empty());
    let ray = Ray2d::new(Vec2::ZERO, Vec2::new(1.0, 0.0)).unwrap();
    assert_eq!(
        world.raycast(ray, 2.0, 0, CollisionGroups2d::all(), None, true),
        Ok(None)
    );
    let circle: Vec<_> = (0..max)
        .map(|i| {
            let angle = std::f32::consts::TAU * i as f32 / max as f32;
            [angle.cos(), angle.sin()]
        })
        .collect();
    let id = world.insert_dynamic_convex_hull([0.0; 2], &circle).unwrap();
    assert_eq!(id.index(), 0);
    world.step(None).unwrap();
    assert_eq!(world.translation(id), Some([0.0; 2]));
}

#[test]
fn slope_matches_analytic_intersections_for_both_windings_and_unordered_points() {
    for points in [
        RAMP.as_slice(),
        &[RAMP[2], RAMP[1], RAMP[0]],
        &[RAMP[2], [3.0, 0.5], RAMP[0], [2.0, 1.0], RAMP[1], RAMP[2]],
    ] {
        let mut world = world();
        let body = world
            .insert_fixed_convex_hull([-6.0, -3.0], points)
            .unwrap();
        for i in 1..64 {
            let x = i as f32 / 16.0;
            let ray = Ray2d::new(Vec2::new(x - 6.0, -1.0), Vec2::new(0.0, -7.0)).unwrap();
            let expected = 2.0 - 0.5 * x;
            let cast = |d| {
                world
                    .raycast(ray, d, 1, CollisionGroups2d::all(), None, false)
                    .unwrap()
            };
            assert!(cast(expected - 0.01).is_none());
            let (id, distance, normal) = cast(expected + 0.01).unwrap();
            assert_eq!(id, body);
            assert!((distance - expected).abs() < 1.0e-4, "{x} {distance}");
            assert!(
                (normal.x + 1.0 / 5.0_f32.sqrt()).abs() < 1.0e-4,
                "{x} {normal:?}"
            );
            assert!((normal.y - 2.0 / 5.0_f32.sqrt()).abs() < 1.0e-4);
        }
    }
}

#[test]
fn triangle_corner_is_empty_and_groups_control_real_contacts() {
    let mut world = world();
    let ramp = world.insert_fixed_convex_hull([0.0; 2], &RAMP).unwrap();
    let ball = world.insert_dynamic_ball([1.0, 1.5], 0.2).unwrap();
    world.step(None).unwrap();
    assert!(world.collect_contact_pairs().is_empty());
    world.set_translation(ball, [1.0, 0.65]).unwrap();
    world
        .set_collision_groups(ramp, CollisionGroups2d::new(1, 2))
        .unwrap();
    world
        .set_collision_groups(ball, CollisionGroups2d::new(2, 2))
        .unwrap();
    world.step(None).unwrap();
    assert!(world.collect_contact_pairs().is_empty());
    world
        .set_collision_groups(ball, CollisionGroups2d::new(2, 1))
        .unwrap();
    world.set_linear_velocity(ball, [0.0, -2.0]).unwrap();
    world.step(None).unwrap();
    let contacts = world.collect_contact_pairs();
    assert_eq!(contacts.len(), 1);
    let contact = contacts[0];
    assert_eq!((contact.body_a, contact.body_b), (ramp, ball));
    assert!(contact.impulse_magnitude > 0.0);
    assert!(
        contact.normal[0] < -0.4 && contact.normal[1] > 0.8,
        "{contact:?}"
    );
}

#[test]
fn resting_touch_keeps_a_normal_even_without_an_impulse() {
    let mut world = world();
    let ball = world.insert_dynamic_ball([2.0, -0.5], 0.5).unwrap();
    let ramp = world.insert_fixed_convex_hull([0.0; 2], &RAMP).unwrap();
    world.step(None).unwrap();
    let pairs = world.collect_contact_pairs();
    assert_eq!(pairs.len(), 1);
    let pair = pairs[0];
    assert_eq!((pair.body_a, pair.body_b), (ball, ramp));
    assert_eq!(pair.impulse_magnitude, 0.0);
    assert!(pair.normal[1] > 0.99, "{pair:?}");
}

#[test]
fn ray_follows_a_rotating_dynamic_hull_after_a_step() {
    let mut world = world();
    let points = [[-1.0, -0.25], [1.0, -0.25], [1.0, 0.25], [-1.0, 0.25]];
    let body = world
        .insert_dynamic_convex_hull([2.0, 0.0], &points)
        .unwrap();
    let handle = handle_from_body_id(body).unwrap();
    world.bodies[handle].set_angvel(std::f32::consts::FRAC_PI_2, true);
    world.set_linear_velocity(body, [1.0, 0.0]).unwrap();
    let ray = Ray2d::new(Vec2::ZERO, Vec2::new(1.0, 0.0)).unwrap();
    let cast = |w: &RapierDynamicsWorld2d| {
        w.raycast(ray, 4.0, 1, CollisionGroups2d::all(), None, false)
            .unwrap()
            .unwrap()
    };
    assert!((cast(&world).1 - 1.0).abs() < 1.0e-5);
    for _ in 0..30 {
        world.step(None).unwrap();
    }
    let (id, distance, normal) = cast(&world);
    assert_eq!(id, body);
    let diag = std::f32::consts::FRAC_1_SQRT_2;
    assert!((distance - (2.5 - 0.25 / diag)).abs() < 0.001, "{distance}");
    assert!(
        (normal.x + diag).abs() < 0.001 && (normal.y - diag).abs() < 0.001,
        "{normal:?}"
    );
}

#[test]
fn gentle_slope_reaches_the_steep_tile_within_one_move_on_either_side() {
    for sign in [1.0, -1.0] {
        let mut world = world();
        world
            .insert_fixed_convex_hull([0.0; 2], &[[0.0; 2], [sign * 2.0, 0.0], [sign * 2.0, 1.0]])
            .unwrap();
        world
            .insert_fixed_convex_hull([sign * 2.0, 1.0], &[[0.0; 2], [sign, 0.0], [sign, 2.0]])
            .unwrap();
        let actor = world
            .insert_kinematic_position_capsule([sign, 0.987], 0.25, 0.2)
            .unwrap();
        let motion = world
            .move_kinematic_character(
                actor,
                [sign * 2.0, 0.0],
                DT,
                CharacterMoveConfig2d::platformer(),
            )
            .unwrap();
        assert!(
            (0.7..0.95).contains(&(sign * motion.translation[0])),
            "{sign} {motion:?}"
        );
    }
}

#[test]
fn dynamic_hull_settles_identically_with_different_frame_rates() {
    fn settle(frames: usize, delta: f32) -> [f32; 2] {
        let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::earth_60hz()).unwrap();
        let floor = world
            .insert_fixed_convex_hull(
                [0.0; 2],
                &[[-5.0, -1.0], [5.0, -1.0], [5.0, 0.0], [-5.0, 0.0]],
            )
            .unwrap();
        let body = world
            .insert_dynamic_convex_hull(
                [0.0, 2.0],
                &[[-0.4, -0.3], [0.4, -0.3], [0.4, 0.3], [-0.4, 0.3]],
            )
            .unwrap();
        let mut stepper = DynamicsFixedStepper2d::hz60();
        let mut ticks = 0;
        for _ in 0..frames {
            ticks += stepper.step_backend(&mut world, delta).unwrap();
        }
        assert_eq!(ticks, 120);
        let at = world.translation(body).unwrap();
        assert!((at[1] - 0.3).abs() < 0.015, "{at:?}");
        assert!(world.rotation(body).unwrap().abs() < 0.01);
        assert!(
            world
                .collect_contact_pairs()
                .iter()
                .any(|p| p.body_a == floor && p.body_b == body)
        );
        at
    }
    assert_eq!(settle(60, DT * 2.0), settle(240, DT * 0.5));
}

#[test]
fn convex_zone_detects_dynamic_and_kinematic_bodies_without_blocking_them() {
    let mut world = world();
    let zone = world.insert_trigger_convex_hull([0.0; 2], &RAMP).unwrap();
    let probe = world.insert_dynamic_ball([0.5, 1.25], 0.1).unwrap();
    let filtered = world.insert_dynamic_ball([2.0, 0.4], 0.1).unwrap();
    world
        .set_collision_groups(filtered, CollisionGroups2d::new(1, 0))
        .unwrap();
    let actor = world
        .insert_kinematic_position_capsule([0.5, 0.8], 0.1, 0.1)
        .unwrap();
    world.step(None).unwrap();
    assert!(world.collect_trigger_overlaps().is_empty());
    world.set_linear_velocity(probe, [3.0, 0.0]).unwrap();
    for inside in [true, false] {
        let dx = world
            .move_kinematic_character(actor, [2.5, 0.0], DT, CharacterMoveConfig2d::default())
            .unwrap()
            .translation[0];
        assert!((dx - 2.5).abs() < 1.0e-5);
        for _ in 0..60 {
            world.step(None).unwrap();
        }
        let pairs = world.collect_trigger_overlaps();
        assert_eq!(pairs.contains(&(zone, actor)), inside, "{pairs:?}");
        assert_eq!(pairs.contains(&(zone, probe)), inside, "{pairs:?}");
        assert!(!pairs.contains(&(zone, filtered)));
        assert!(world.collect_contact_pairs().is_empty());
    }
    assert!((world.translation(probe).unwrap()[0] - 6.5).abs() < 0.001);
}

#[test]
fn kinematic_capsule_follows_the_ramp() {
    let mut world = world();
    world.insert_fixed_convex_hull([0.0; 2], &RAMP).unwrap();
    let actor = world
        .insert_kinematic_position_capsule([0.5, 2.0], 0.25, 0.2)
        .unwrap();
    let config = CharacterMoveConfig2d::platformer();
    let landing = world
        .move_kinematic_character(actor, [0.0, -2.0], DT, config)
        .unwrap();
    assert!(landing.grounded);
    let start = world.translation(actor).unwrap();
    for _ in 0..40 {
        let motion = world
            .move_kinematic_character(actor, [0.05, 0.0], DT, config)
            .unwrap();
        assert!(motion.grounded && !motion.sliding_down_slope, "{motion:?}");
        world.step(None).unwrap();
        let [x, y] = world.translation(actor).unwrap();
        let expected = 0.5 * x + 0.25 + 0.2 * 1.25_f32.sqrt();
        assert!((y - expected).abs() < 0.02, "{x} {y} {expected}");
    }
    let end = world.translation(actor).unwrap();
    assert!(
        end[0] > start[0] + 1.5 && end[1] > start[1] + 0.75,
        "{start:?} {end:?}"
    );
}

#[test]
fn steep_slopes_limit_climb_and_allow_sliding_in_both_directions() {
    for sign in [1.0, -1.0] {
        let mut world = world();
        let steep = [[0.0, 0.0], [sign * 2.0, 0.0], [sign * 2.0, 4.0]];
        world.insert_fixed_convex_hull([0.0; 2], &steep).unwrap();
        let actor = world
            .insert_kinematic_position_capsule([sign, 2.71], 0.25, 0.2)
            .unwrap();
        let config = CharacterMoveConfig2d::platformer();
        let push = world
            .move_kinematic_character(actor, [sign * 0.3, 0.0], DT, config)
            .unwrap();
        assert!(
            push.translation[1] < 0.01 && !push.sliding_down_slope,
            "{sign} {push:?}"
        );
        let slide = world
            .move_kinematic_character(actor, [0.0, -0.3], DT, config)
            .unwrap();
        assert!(
            slide.translation[0] * sign < -0.05
                && slide.translation[1] < -0.1
                && slide.sliding_down_slope,
            "{sign} {slide:?}"
        );
        world.set_translation(actor, [sign, 2.71]).unwrap();
        let climb = world
            .move_kinematic_character(
                actor,
                [sign * 0.3, 0.0],
                DT,
                CharacterMoveConfig2d {
                    max_slope_climb_angle: 70_f32.to_radians(),
                    ..config
                },
            )
            .unwrap();
        assert!(
            climb.translation[1] > 0.1 && !climb.sliding_down_slope,
            "{sign} {climb:?}"
        );
    }
}

#[test]
#[ignore = "локальное измерение в release"]
fn measure_convex_tile_queries() {
    use std::time::Instant;

    for side in [32, 128] {
        let mut world = world();
        let count = side * side;
        let origin = |i: usize| {
            [
                (i % side) as f32 * 2.0 - side as f32,
                (i / side) as f32 * 2.0 - side as f32,
            ]
        };
        let triangle = [[0.0, 0.0], [1.0, 0.0], [1.0, 0.5]];
        let start = Instant::now();
        let ids: Vec<_> = (0..count)
            .map(|i| {
                world
                    .insert_fixed_convex_hull(origin(i), &triangle)
                    .unwrap()
            })
            .collect();
        let build = start.elapsed();
        let start = Instant::now();
        world.step(None).unwrap();
        let step = start.elapsed();

        let rays: Vec<_> = (0..1024)
            .map(|i| {
                let tile = i * 337 % count;
                let [x, y] = origin(tile);
                let ray = Ray2d::new(Vec2::new(x + 0.5, y + 0.75), Vec2::new(0.0, -1.0)).unwrap();
                (ray, ids[tile])
            })
            .collect();
        let mut samples = Vec::with_capacity(31);
        for batch in 0..36 {
            let start = Instant::now();
            for &(ray, expected) in &rays {
                let (body, distance, _) = world
                    .raycast(ray, 1.0, 1, CollisionGroups2d::all(), None, false)
                    .unwrap()
                    .unwrap();
                assert_eq!(body, expected);
                assert!((distance - 0.5).abs() < 1.0e-4);
            }
            if batch >= 5 {
                samples.push(start.elapsed());
            }
        }
        samples.sort_unstable();
        println!(
            "tiles={count} build={build:?} step={step:?} rays=1024 samples=31 median={:?} p95={:?}",
            samples[15], samples[29]
        );
    }
}
