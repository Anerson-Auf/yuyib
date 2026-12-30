use super::*;
use crate::{Ray2d, Vec2};

const CIRCLE: CastShape2d = CastShape2d::Circle { radius: 0.5 };
const CAPSULE: CastShape2d = CastShape2d::CapsuleY {
    half_height: 0.75,
    radius: 0.5,
};

fn world() -> RapierDynamicsWorld2d {
    RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap()
}

fn path(x: f32, y: f32, dx: f32, dy: f32) -> Ray2d {
    Ray2d::new(Vec2::new(x, y), Vec2::new(dx, dy)).unwrap()
}

fn near(a: f32, b: f32) {
    assert!((a - b).abs() <= 2.0e-4, "{a} expected {b}");
}

fn vector(actual: Vec2, x: f32, y: f32) {
    near(actual.x, x);
    near(actual.y, y);
}

fn hit(w: &RapierDynamicsWorld2d, path: Ray2d, shape: CastShape2d, max: f32) -> ShapeCastHit2d {
    let report = w
        .cast_shape(path, shape, max, ShapeCastOptions2d::default())
        .unwrap();
    report
        .hit
        .unwrap_or_else(|| panic!("miss {path:?} {shape:?} {max} {report:?}"))
}

#[test]
fn dimensions_distance_and_closed_endpoint_match_flat_floor() {
    let mut w = world();
    let floor = w.insert_fixed_cuboid([0.0, -1.0], [4.0, 1.0]).unwrap();
    let down = path(0.0, 5.0, 0.0, -17.0);
    for (shape, d) in [(CIRCLE, 4.5), (CAPSULE, 3.75)] {
        let h = hit(&w, down, shape, d);
        assert_eq!(h.body, floor);
        assert!(!h.is_sensor);
        near(h.distance, d);
        vector(h.normal, 0.0, 1.0);
        vector(h.point, 0.0, 0.0);
        assert_eq!(
            w.cast_shape(down, shape, d - 0.001, Default::default())
                .unwrap()
                .hit,
            None
        );
    }
}

#[test]
fn slope_matches_analytic_offset_and_tangent_point() {
    let mut w = world();
    let slope = w
        .insert_fixed_convex_hull([-8.0, 11.0], &[[0.0, 0.0], [6.0, 0.0], [6.0, 3.0]])
        .unwrap();
    let down = path(-5.0, 16.0, 0.0, -4.0);
    let scale = 5.0_f32.sqrt();
    for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
        let h = hit(&w, down, shape, 8.0);
        assert_eq!(h.body, slope);
        near(h.distance, 3.5 - half - 0.25 * scale);
        vector(h.normal, -1.0 / scale, 2.0 / scale);
        let x = -5.0 + 0.5 / scale;
        vector(h.point, x, 11.0 + (x + 8.0) * 0.5);
    }
}

#[test]
fn circle_ball_oblique_contact_and_long_paths_keep_the_radius() {
    for center in [4.0, 1_000_000.0] {
        let mut w = world();
        let body = w.insert_dynamic_ball([center, 0.6], 0.5).unwrap();
        let h = hit(&w, path(0.0, 0.0, 16.0, 0.0), CIRCLE, center + 2.0);
        assert_eq!(h.body, body);
        near(h.distance, center - 0.8);
        vector(h.normal, -0.8, -0.6);
        vector(h.point, center - 0.4, 0.3);
    }
}

#[test]
fn initial_overlap_yields_obstacle_witness_even_when_leaving() {
    let mut w = world();
    let obstacle = w.insert_dynamic_ball([1.0, 0.0], 1.0).unwrap();
    for x in [1.0, 1.5, 2.5] {
        let h = hit(&w, path(x, 0.0, 3.0, 0.0), CIRCLE, 2.0);
        assert_eq!(h.body, obstacle);
        assert_eq!(h.distance, 0.0);
        vector(h.point, 2.0, 0.0);
        vector(h.normal, 1.0, 0.0);
    }
    let mut w = world();
    w.insert_fixed_cuboid([-1.0, 0.0], [1.0, 3.0]).unwrap();
    for x in [0.25, 0.5] {
        for shape in [CIRCLE, CAPSULE] {
            let h = hit(&w, path(x, 0.0, 1.0, 0.0), shape, 2.0);
            assert_eq!(h.distance, 0.0);
            near(h.point.x, 0.0);
            vector(h.normal, 1.0, 0.0);
        }
    }
}

#[test]
fn rounded_jamb_matches_circle_corner_solution_at_multiple_offsets() {
    let mut w = world();
    w.insert_fixed_cuboid([6.0, 0.0], [1.0, 1.0]).unwrap();
    // Левая грань x = 5, верхний угол (5, 1). Для капсулы считаем
    // траекторию нижнего конца осевого отрезка, для круга берём его центр.
    for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
        for step in 0..=50 {
            let dy = step as f32 * 0.01;
            let dx = (0.25 - dy * dy).max(0.0).sqrt();
            let ray = path(-4.0, 1.0 + half + dy, 3.0, 0.0);
            let h = hit(&w, ray, shape, 20.0);
            assert!(
                (h.distance - (9.0 - dx)).abs() < 0.0002,
                "step {step} {shape:?} {h:?} dx {dx}"
            );
            vector(h.point, 5.0, 1.0);
            vector(h.normal, -2.0 * dx, 2.0 * dy);
        }
        let clear = path(-4.0, 1.501 + half, 1.0, 0.0);
        assert!(
            w.cast_shape(clear, shape, 20.0, Default::default())
                .unwrap()
                .hit
                .is_none()
        );
        let tangent = path(-4.0, 1.5 + half, 1.0, 0.0);
        assert!(
            w.cast_shape(tangent, shape, 8.9999, Default::default())
                .unwrap()
                .hit
                .is_none()
        );
    }
}

#[test]
fn diagonal_path_and_rotated_collider_use_world_coordinates() {
    let mut w = world();
    let id = w.insert_dynamic_cuboid([4.0, 3.0], [1.0, 2.0]).unwrap();
    let handle = handle_from_body_id(id).unwrap();
    let angle = 3.0_f32.atan2(4.0);
    w.bodies[handle].set_rotation(rapier2d::prelude::Rotation::new(angle), true);
    w.set_translation(id, [4.0, 3.0]).unwrap();
    let ray = path(0.0, 0.0, 12.0, 9.0);
    let h = hit(&w, ray, CIRCLE, 10.0);
    assert_eq!(h.body, id);
    near(h.distance, 3.5);
    vector(h.normal, -0.8, -0.6);
    vector(h.point, 3.2, 2.4);
}

#[test]
fn capsule_side_and_cap_hit_a_ball_even_when_the_center_ray_misses() {
    let mut w = world();
    let id = w.insert_dynamic_ball([4.0, 0.0], 0.5).unwrap();
    for (y, distance, nx, ny) in [(0.625, 3.0, -1.0, 0.0), (1.35, 3.2, -0.8, 0.6)] {
        let ray = path(0.0, y, 4.0, 0.0);
        assert_eq!(
            w.raycast(ray, 7.0, 1, CollisionGroups2d::all(), None, false)
                .unwrap(),
            None
        );
        let h = hit(&w, ray, CAPSULE, 7.0);
        assert_eq!(h.body, id);
        near(h.distance, distance);
        vector(h.normal, nx, ny);
        vector(h.point, 4.0 + 0.5 * nx, 0.5 * ny);
    }
}

#[test]
fn filters_are_reciprocal_and_counted_before_exact_tests() {
    let mut w = world();
    let own = w
        .insert_kinematic_position_capsule([0.0; 2], 0.75, 0.5)
        .unwrap();
    let zone = w.insert_trigger_ball([2.0, 0.0], 0.25).unwrap();
    let a = w.insert_fixed_cuboid([4.0, 0.0], [0.25; 2]).unwrap();
    let b = w.insert_fixed_cuboid([4.0, 0.0], [0.25; 2]).unwrap();
    w.set_collision_groups(a, CollisionGroups2d::new(1, 2))
        .unwrap();
    w.set_collision_groups(b, CollisionGroups2d::new(4, 8))
        .unwrap();
    let cast = |options| w.cast_shape(path(0.0, 0.0, 5.0, 0.0), CIRCLE, 6.0, options);
    let mut options = ShapeCastOptions2d {
        max_candidates: 4,
        ..Default::default()
    };
    assert_eq!(cast(options).unwrap().hit.unwrap().body, own);
    options.ignored = Some(own);
    let result = cast(options).unwrap();
    assert_eq!((result.candidates, result.tested), (4, 2));
    assert_eq!(result.hit.unwrap().body, a);
    options.include_sensors = true;
    let h = cast(options).unwrap().hit.unwrap();
    assert!(h.is_sensor);
    assert_eq!(h.body, zone);
    near(h.distance, 1.25);
    options.include_sensors = false;
    options.groups = CollisionGroups2d::new(8, 4);
    assert_eq!(cast(options).unwrap().hit.unwrap().body, b);
    for groups in [CollisionGroups2d::new(8, 1), CollisionGroups2d::new(2, 4)] {
        options.groups = groups;
        let miss = cast(options).unwrap();
        assert_eq!((miss.candidates, miss.tested, miss.hit), (4, 0, None));
    }
    options.max_candidates = 3;
    assert_eq!(
        cast(options),
        Err(ShapeCastError2d::CandidateLimit { limit: 3 })
    );
    let stale = BodyId2d::from_raw_parts(own.index(), own.generation() + 1);
    options.ignored = Some(stale);
    assert_eq!(
        cast(options),
        Err(ShapeCastError2d::Input(
            DynamicsBackendError2d::UnknownBody(stale)
        ))
    );
}

#[test]
fn traversal_budgets_include_pruned_branches_misses_and_hits_without_partial_results() {
    let mut w = world();
    let cast = |w: &RapierDynamicsWorld2d, nodes, candidates| {
        w.cast_shape(
            path(0.0, 0.0, 1.0, 0.0),
            CIRCLE,
            3.0,
            ShapeCastOptions2d {
                max_nodes: nodes,
                max_candidates: candidates,
                ..Default::default()
            },
        )
    };
    assert_eq!(cast(&w, 0, 0).unwrap(), ShapeCastResult2d::default());
    w.insert_fixed_cuboid([0.0, 100.0], [1.0; 2]).unwrap();
    assert_eq!(
        cast(&w, 0, 0),
        Err(ShapeCastError2d::NodeLimit { limit: 0 })
    );
    let clear = cast(&w, 1, 0).unwrap();
    assert_eq!(
        (clear.visited_nodes, clear.candidates, clear.hit),
        (1, 0, None)
    );
    w.insert_fixed_convex_hull([3.0, -2.0], &[[0.0, 0.0], [4.0, 0.0], [4.0, 3.0]])
        .unwrap();
    assert_eq!(
        cast(&w, 100, 0),
        Err(ShapeCastError2d::CandidateLimit { limit: 0 })
    );
    let miss = cast(&w, 100, 1).unwrap();
    assert_eq!((miss.candidates, miss.tested, miss.hit), (1, 1, None));
    let closest = w.insert_fixed_cuboid([0.0, 0.0], [0.25; 2]).unwrap();
    assert_eq!(
        cast(&w, 100, 1),
        Err(ShapeCastError2d::CandidateLimit { limit: 1 })
    );
    let report = cast(&w, 100, 2).unwrap();
    assert_eq!(report.hit.unwrap().body, closest);
    assert_eq!(report.hit.unwrap().distance, 0.0);
    let n = report.visited_nodes;
    assert_eq!(
        cast(&w, n - 1, 2),
        Err(ShapeCastError2d::NodeLimit { limit: n - 1 })
    );
    assert_eq!(cast(&w, n, 2).unwrap(), report);
}

#[test]
fn casts_read_current_pose_without_stepping_or_consuming_pending_motion() {
    let mut w = world();
    let platform = w
        .insert_kinematic_position_cuboid([3.0, 0.0], [0.5; 2])
        .unwrap();
    let ball = w.insert_dynamic_ball([2.0, 4.0], 0.25).unwrap();
    let sensor = w.insert_trigger_ball([2.0, 4.0], 0.5).unwrap();
    w.set_linear_velocity(ball, [1.0, 0.0]).unwrap();
    w.set_next_kinematic_translation(platform, [5.0, 0.0])
        .unwrap();
    let right = path(0.0, 0.0, 1.0, 0.0);
    for _ in 0..8 {
        let h = hit(&w, right, CAPSULE, 8.0);
        near(h.distance, 2.0);
        assert!(w.collect_trigger_overlaps().is_empty());
    }
    assert_eq!(w.translation(ball), Some([2.0, 4.0]));
    assert_eq!(w.linear_velocity(ball), Some([1.0, 0.0]));
    w.step(None).unwrap();
    assert_eq!(w.collect_trigger_overlaps(), [(sensor, ball)]);
    near(hit(&w, right, CAPSULE, 8.0).distance, 4.0);
    w.set_translation(platform, [6.0, 0.0]).unwrap();
    near(hit(&w, right, CAPSULE, 8.0).distance, 5.0);
    assert_eq!((w.body_count(), w.collider_count()), (3, 3));
}

#[test]
fn invalid_inputs_and_swept_extents_at_the_coordinate_limit() {
    use DynamicsBackendError2d::{GeometryOutOfRange, NonFiniteInput, NonPositiveExtent};
    use ShapeCastError2d::{Input, UnrepresentableShape};
    let w = world();
    let right = path(0.0, 0.0, 2.0, 0.0);
    let check = |ray, shape, d| {
        w.cast_shape(ray, shape, d, Default::default())
            .map(|r| r.hit)
    };
    for (v, err) in [
        (0.0, NonPositiveExtent),
        (-1.0, NonPositiveExtent),
        (f32::NAN, NonFiniteInput),
        (f32::INFINITY, NonFiniteInput),
    ] {
        assert_eq!(check(right, CIRCLE, v), Err(Input(err)));
        assert_eq!(
            check(right, CastShape2d::Circle { radius: v }, 1.0),
            Err(Input(err))
        );
        assert_eq!(
            check(
                right,
                CastShape2d::CapsuleY {
                    half_height: v,
                    radius: 1.0
                },
                1.0
            ),
            Err(Input(err))
        );
        assert_eq!(
            check(
                right,
                CastShape2d::CapsuleY {
                    half_height: 1.0,
                    radius: v
                },
                1.0
            ),
            Err(Input(err))
        );
    }
    assert!(Ray2d::new(Vec2::ZERO, Vec2::ZERO).is_err());
    assert!(Ray2d::new(Vec2::ZERO, Vec2::new(1.0, f32::INFINITY)).is_err());
    assert!(Ray2d::new(Vec2::new(f32::NAN, 1.0), Vec2::new(1.0, 0.0)).is_err());
    let bound = RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE;
    let outside = Err(Input(GeometryOutOfRange));
    assert_eq!(check(right, CIRCLE, f32::MAX), outside);
    assert_eq!(
        check(right, CastShape2d::Circle { radius: f32::MAX }, 1.0),
        outside
    );
    for sign in [-1.0, 1.0] {
        let along = path(0.0, 0.0, sign, 0.0);
        assert_eq!(check(along, CIRCLE, bound - 0.5), Ok(None));
        assert_eq!(check(along, CIRCLE, bound - 0.25), outside);
        let inward = path(0.0, sign * (bound - 1.25), 0.0, -sign);
        assert_eq!(check(inward, CAPSULE, 3.0), Ok(None));
        let bad = path(0.0, sign * (bound - 1.0), 0.0, -sign);
        assert_eq!(check(bad, CAPSULE, 3.0), outside);
        assert_eq!(
            check(inward, CastShape2d::Circle { radius: 0.001 }, 3.0),
            Err(UnrepresentableShape)
        );
    }
}

#[test]
fn same_chunk_ignores_every_collider_and_removal_takes_effect_before_step() {
    use crate::{Aabb2d, StaticAabb2d};
    let mut w = world();
    let mut blocks = RapierFixedChunks2d::default();
    let aabb = Aabb2d::new(Vec2::new(0.5, 0.25)).unwrap();
    let walls = [1.0, -1.0].map(|y| StaticAabb2d::new(0, Vec2::new(4.0, y), aabb).unwrap());
    blocks
        .replace(&mut w, Some(1), &[(0, walls.to_vec())])
        .unwrap();
    let cast = |w: &RapierDynamicsWorld2d, ignored, max_candidates| {
        w.cast_shape(
            path(0.0, 0.0, 1.0, 0.0),
            CAPSULE,
            6.0,
            ShapeCastOptions2d {
                ignored,
                max_candidates,
                ..Default::default()
            },
        )
    };
    let before = cast(&w, None, 2).unwrap();
    let h = before.hit.unwrap();
    assert_eq!((before.candidates, before.tested), (2, 2));
    near(h.distance, 3.0);
    assert!(h.point.y > 0.0);
    let ignored = cast(&w, Some(h.body), 2).unwrap();
    assert_eq!(
        (ignored.candidates, ignored.tested, ignored.hit),
        (2, 0, None)
    );
    blocks.release(&mut w).unwrap();
    let empty = cast(&w, None, 0).unwrap();
    assert_eq!((empty.candidates, empty.tested, empty.hit), (0, 0, None));
    blocks
        .replace(&mut w, Some(1), &[(0, walls.to_vec())])
        .unwrap();
    assert_eq!(
        cast(&w, Some(h.body), 2),
        Err(ShapeCastError2d::Input(
            DynamicsBackendError2d::UnknownBody(h.body)
        ))
    );
    let after = cast(&w, None, 2).unwrap().hit.unwrap();
    assert_ne!(h.body, after.body);
    w.step(None).unwrap();
    assert_eq!(cast(&w, None, 2).unwrap().hit, Some(after));
}

#[test]
fn movement_near_coordinate_extremes_keeps_first_hit_in_world_units() {
    let edge = RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE;
    for sign in [1.0, -1.0] {
        let mut w = world();
        let x = sign * (edge - 2.0);
        let y = -sign * (edge - 3.0);
        let wall = w.insert_fixed_cuboid([x, y], [0.5, 1.5]).unwrap();
        let ray = path(-x, y, sign * 11.0, 0.0);
        for shape in [CIRCLE, CAPSULE] {
            let d = 2.0 * x.abs() - 1.0;
            let h = hit(&w, ray, shape, d);
            assert_eq!(h.body, wall);
            near(h.distance, d);
            near(h.point.x, x - sign * 0.5);
            vector(h.normal, -sign, 0.0);
            assert!(
                w.cast_shape(ray, shape, d - 0.25, Default::default())
                    .unwrap()
                    .hit
                    .is_none()
            );
        }
    }
}

#[test]
fn small_round_obstacles_keep_their_radius_on_long_approaches() {
    for center in [1.0, 4.0, 16.0] {
        let mut w = world();
        let radius = 0.00005;
        w.insert_dynamic_ball([center, 0.0], radius).unwrap();
        let ray = path(0.0, 0.0, 1.0, 0.0);
        let shape = CastShape2d::Circle { radius };
        let h = hit(&w, ray, shape, center);
        assert!(
            (h.distance - (center - 2.0 * radius)).abs() < 0.000002,
            "{h:?}"
        );
        assert!((h.point.x - (center - radius)).abs() < 0.000002);
        vector(h.normal, -1.0, 0.0);
    }
}

#[test]
fn analytic_diagonal_entries_hit_exact_distance_and_miss_short_segments() {
    let mut w = world();
    let body = w.insert_dynamic_ball([3.0, 4.0], 0.5).unwrap();
    for (dx, dy) in [(3.0, 4.0), (12.0, 16.0), (0.6, 0.8)] {
        let ray = path(0.0, 0.0, dx, dy);
        let h = hit(&w, ray, CIRCLE, 4.0);
        assert_eq!(h.body, body);
        near(h.distance, 4.0);
        vector(h.normal, -0.6, -0.8);
        vector(h.point, 2.7, 3.6);
        assert!(
            w.cast_shape(ray, CIRCLE, 3.9999, Default::default())
                .unwrap()
                .hit
                .is_none()
        );
    }
}

#[test]
#[ignore = "builds 65,537 fixed Rapier colliders"]
fn hard_candidate_ceiling_applies_before_collision_groups() {
    use crate::{Aabb2d, StaticAabb2d};
    let mut w = world();
    let mut blocks = RapierFixedChunks2d::default();
    let half = Aabb2d::new(Vec2::new(0.25, 0.25)).unwrap();
    let limit = ShapeCastOptions2d::MAX_CANDIDATES;
    let mut chunks = Vec::new();
    for base in (0..=limit).step_by(32) {
        let rects = (base..(base + 32).min(limit + 1))
            .map(|i| {
                let x = ((i * 811) % (limit + 1)) as f32 * 2.0;
                StaticAabb2d::new(i as u64, Vec2::new(x, 0.0), half).unwrap()
            })
            .collect();
        chunks.push((base / 32, rects));
    }
    blocks.replace(&mut w, Some(chunks.len()), &chunks).unwrap();
    let options = ShapeCastOptions2d {
        groups: CollisionGroups2d::new(0, 0),
        max_nodes: usize::MAX,
        max_candidates: usize::MAX,
        ..Default::default()
    };
    let ray = path(-1.0, 0.0, 1.0, 0.0);
    let d = 2.0 * limit as f32;
    assert_eq!(
        w.cast_shape(ray, CIRCLE, d, options).unwrap().candidates,
        limit
    );
    assert_eq!(
        w.cast_shape(ray, CIRCLE, d + 2.0, options),
        Err(ShapeCastError2d::CandidateLimit { limit })
    );
}

#[test]
fn thin_or_collapsed_shapes_are_rejected_before_bvh_access() {
    let mut w = world();
    w.insert_fixed_cuboid([0.0; 2], [1.0; 2]).unwrap();
    let options = ShapeCastOptions2d {
        max_nodes: 0,
        ..Default::default()
    };
    let ray = path(0.0, 0.0, 1.0, 0.0);
    for shape in [
        CastShape2d::Circle { radius: 1.0e-30 },
        CastShape2d::CapsuleY {
            half_height: 1.0e-10,
            radius: 1.0,
        },
        CastShape2d::CapsuleY {
            half_height: 1.0,
            radius: 1.0e-10,
        },
    ] {
        assert_eq!(
            w.cast_shape(ray, shape, 1.0e-29, options),
            Err(ShapeCastError2d::UnrepresentableShape)
        );
    }
}

#[test]
fn nested_capsules_and_circles_start_blocked_without_nan() {
    for probe in [CIRCLE, CAPSULE] {
        let mut w = world();
        w.insert_dynamic_capsule([2.0, -3.0], 1.25, 1.0).unwrap();
        let h = hit(&w, path(2.0, -3.0, 1.0, 0.0), probe, 4.0);
        assert_eq!(h.distance, 0.0);
        near(h.normal.length_squared(), 1.0);
        let anchor = Vec2::new(2.0, h.point.y.clamp(-4.25, -1.75));
        near((h.point - anchor).length_squared(), 1.0);
        let mut w = world();
        w.insert_dynamic_ball([2.0, -3.0], 1.25).unwrap();
        let h = hit(&w, path(2.0, -3.0, 0.0, 1.0), probe, 4.0);
        assert_eq!(h.distance, 0.0);
        near(h.normal.length_squared(), 1.0);
        near(
            (h.point - Vec2::new(2.0, -3.0)).length_squared(),
            1.25 * 1.25,
        );
    }
}

#[test]
fn platforms_are_solid_from_both_sides_and_the_closest_shape_wins() {
    let mut w = world();
    w.insert_fixed_cuboid([0.0, 7.0], [1.0; 2]).unwrap();
    w.insert_fixed_cuboid([0.0, -7.0], [1.0; 2]).unwrap();
    let id = w
        .insert_one_way_platform_cuboid([0.0; 2], [2.0, 0.25])
        .unwrap();
    for sign in [-1.0, 1.0] {
        let h = hit(&w, path(0.0, sign * 4.0, 0.0, -sign), CAPSULE, 14.0);
        assert_eq!(h.body, id);
        near(h.distance, 2.5);
        vector(h.normal, 0.0, sign);
        vector(h.point, 0.0, sign * 0.25);
    }
}

#[test]
fn oblique_sweeps_agree_with_support_points_around_a_round_obstacle() {
    let mut w = world();
    let obstacle = w.insert_dynamic_ball([0.0, 0.0], 0.75).unwrap();
    // Строим путь от известной точки касания в обратную сторону.
    // 0,8 по нормали и 0,6 по касательной дают единичную скорость.
    for i in 0..64 {
        let angle = (i as f32 + 0.5) * std::f32::consts::TAU / 64.0;
        let (s, c) = angle.sin_cos();
        let normal = Vec2::new(c, s);
        let velocity = normal * -0.8 + Vec2::new(-s, c) * 0.6;
        for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
            let at = normal * 1.25 + Vec2::new(0.0, s.signum() * half);
            let ray = Ray2d::new(at - velocity * 5.0, velocity * 4.0).unwrap();
            let h = hit(&w, ray, shape, 5.001);
            assert_eq!(h.body, obstacle);
            near(h.distance, 5.0);
            vector(h.point, 0.75 * c, 0.75 * s);
            vector(h.normal, c, s);
            assert!(
                w.cast_shape(ray, shape, 4.999, Default::default())
                    .unwrap()
                    .hit
                    .is_none()
            );
        }
    }
}
