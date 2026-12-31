use super::*;
use crate::{DynamicsBackend2d, DynamicsWorldConfig2d, Ray2d, Vec2};
use TopDownMoveError2d::{Cast, IterationLimit, UnsupportedBody};
use TopDownMoveStatus2d::{Free, Idle, InitialOverlap, Slid, Stopped};

const CIRCLE: CastShape2d = CastShape2d::Circle { radius: 0.5 };
const CAPSULE: CastShape2d = CastShape2d::CapsuleY {
    half_height: 0.75,
    radius: 0.5,
};

fn world() -> RapierDynamicsWorld2d {
    RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap()
}

fn actor(w: &mut RapierDynamicsWorld2d, shape: CastShape2d, start: [f32; 2]) -> BodyId2d {
    match shape {
        CastShape2d::Circle { radius } => w.insert_kinematic_position_ball(start, radius),
        CastShape2d::CapsuleY {
            half_height,
            radius,
        } => w.insert_kinematic_position_capsule(start, half_height, radius),
    }
    .unwrap()
}

fn options() -> TopDownMoveOptions2d {
    TopDownMoveOptions2d::default()
}

fn query(
    w: &RapierDynamicsWorld2d,
    shape: CastShape2d,
    start: [f32; 2],
    delta: [f32; 2],
) -> TopDownMove2d {
    w.resolve_top_down_motion(
        start,
        shape,
        delta,
        CollisionGroups2d::all(),
        None,
        options(),
    )
    .unwrap()
}

fn near(actual: [f32; 2], expected: [f32; 2]) {
    assert!(
        Vector::from_array(actual).distance(Vector::from_array(expected)) <= 2.0e-4,
        "{actual:?} expected {expected:?}",
    );
}

#[test]
fn preview_matches_body_and_updates_queries_without_stepping_other_bodies() {
    for shape in [CIRCLE, CAPSULE] {
        let mut w = world();
        let wall = w.insert_fixed_cuboid([3.0, 0.0], [1.0, 10.0]).unwrap();
        let id = actor(&mut w, shape, [0.0; 2]);
        let ball = w.insert_dynamic_ball([-10.0, -5.0], 0.25).unwrap();
        w.set_linear_velocity(ball, [6.0, 0.0]).unwrap();
        let preview = |options| {
            w.resolve_top_down_motion(
                [0.0; 2],
                shape,
                [4.0, 3.0],
                CollisionGroups2d::all(),
                Some(id),
                options,
            )
            .unwrap()
        };
        let stop = preview(TopDownMoveOptions2d {
            slide: false,
            ..options()
        });
        near(stop.position, [1.5, 1.125]);
        assert_eq!((stop.status, stop.iterations), (Stopped, 1));
        assert_eq!(stop.hits[0].body, wall);
        assert!((stop.hits[0].distance - 1.875).abs() < 0.0002);
        let prediction = preview(options());
        near(w.translation(id).unwrap(), [0.0; 2]);
        assert_eq!(
            query(&w, shape, [0.0; 2], [4.0, 3.0]).status,
            InitialOverlap
        );
        let actual = w
            .move_kinematic_top_down(id, [4.0, 3.0], options())
            .unwrap();
        assert_eq!(prediction, actual);
        assert_eq!(
            (actual.status, actual.iterations, actual.hits.len()),
            (Slid, 2, 1)
        );
        near(actual.translation, [1.5, 3.0]);
        near(w.translation(id).unwrap(), actual.position);
        near(w.translation(ball).unwrap(), [-10.0, -5.0]);
        near(w.linear_velocity(ball).unwrap(), [6.0, 0.0]);
        let ray = Ray2d::new(Vec2::new(0.0, 3.0), Vec2::new(1.0, 0.0)).unwrap();
        let hit = w
            .raycast(ray, 2.0, 8, CollisionGroups2d::all(), None, false)
            .unwrap()
            .unwrap();
        assert_eq!(hit.0, id);
        assert!((hit.1 - 1.0).abs() < 0.0002);
        w.step(None).unwrap();
        near(w.translation(id).unwrap(), actual.position);
        near(w.translation(ball).unwrap(), [-9.9, -5.0]);
    }
}

#[test]
fn touching_allows_tangent_and_departure_while_overlap_blocks_even_escape() {
    for shape in [CIRCLE, CAPSULE] {
        let mut w = world();
        let wall = w.insert_fixed_cuboid([1.0, 0.0], [1.0, 4.0]).unwrap();
        let start = [-0.5, 0.0];
        let ray = Ray2d::new(Vec2::new(-0.5, 0.0), Vec2::new(-1.0, 0.0)).unwrap();
        let probe = w
            .cast_shape(ray, shape, 2.0, ShapeCastOptions2d::default())
            .unwrap();
        assert_eq!(probe.hit.unwrap().body, wall);
        for delta in [[-2.0, 0.0], [0.0, -2.0], [-1.0, 1.0]] {
            let away = query(&w, shape, start, delta);
            assert_eq!(away.status, Free, "{shape:?} {away:?}");
            near(away.translation, delta);
        }
        let into = query(&w, shape, start, [2.0, 0.0]);
        assert_eq!(into.status, Stopped);
        near(into.position, start);
        let along = query(&w, shape, start, [1.0, 2.0]);
        assert_eq!(along.status, Slid);
        near(along.position, [-0.5, 2.0]);
        let overlapping = w.insert_fixed_cuboid([-1.9, 0.0], [1.0, 3.0]).unwrap();
        let id = actor(&mut w, shape, start);
        let result = w
            .move_kinematic_top_down(id, [2.0, 0.0], options())
            .unwrap();
        assert_eq!(result.status, InitialOverlap);
        assert_eq!(result.hits[0].body, overlapping);
        near(result.translation, [0.0; 2]);
        near(w.translation(id).unwrap(), start);
    }
}

#[test]
fn simultaneous_and_successive_hits_stop_at_a_corner_without_drift() {
    for (shape, stop_y) in [(CIRCLE, 1.5), (CAPSULE, 0.75)] {
        let mut w = world();
        let vertical = w.insert_fixed_cuboid([3.0, 0.0], [1.0, 10.0]).unwrap();
        let horizontal = w.insert_fixed_cuboid([0.0, 3.0], [10.0, 1.0]).unwrap();
        let id = actor(&mut w, shape, [0.0; 2]);
        for delta in [[4.0, 2.0], [4.0, 4.0], [2.0, 4.0]] {
            w.set_translation(id, [0.0; 2]).unwrap();
            let result = w.move_kinematic_top_down(id, delta, options()).unwrap();
            assert_eq!(result.status, Stopped, "{shape:?} {result:?}");
            near(result.position, [1.5, stop_y]);
            assert_eq!(result.hits.len(), 2, "{result:?}");
            for obstacle in [vertical, horizontal] {
                assert!(result.hits.iter().any(|hit| hit.body == obstacle));
            }
            for _ in 0..96 {
                let step = w.move_kinematic_top_down(id, delta, options()).unwrap();
                assert_eq!(step.status, Stopped, "{step:?}");
                near(step.position, result.position);
                w.step(None).unwrap();
                near(w.translation(id).unwrap(), result.position);
            }
        }
    }
}

#[test]
fn swept_motion_cannot_jump_a_thin_wall_in_either_direction() {
    for shape in [CIRCLE, CAPSULE] {
        for sign in [-1.0, 1.0] {
            let mut w = world();
            let wall = w.insert_fixed_cuboid([0.0; 2], [0.015_625, 5.0]).unwrap();
            let id = actor(&mut w, shape, [-sign * 1_000_000.0, 0.0]);
            let motion = w
                .move_kinematic_top_down(id, [sign * 2_000_000.0, 0.0], options())
                .unwrap();
            assert_eq!(motion.status, Stopped);
            assert_eq!(motion.hits[0].body, wall);
            assert!(
                (0.515_625..0.65).contains(&(-sign * motion.position[0])),
                "{motion:?}"
            );
            assert!(motion.position[1].abs() < 0.0001);
            w.set_translation(id, [-sign * 1_000_000.0, -750_000.0])
                .unwrap();
            let diagonal = w
                .move_kinematic_top_down(id, [sign * 2_000_000.0, 1_500_000.0], options())
                .unwrap();
            assert_eq!(diagonal.status, Slid, "{diagonal:?}");
            assert_eq!(diagonal.hits[0].body, wall);
            assert!(
                (0.515_625..0.75).contains(&(-sign * diagonal.position[0])),
                "{diagonal:?}"
            );
            assert!((diagonal.position[1] - 750_000.0).abs() <= 0.0625);
        }
    }
}

#[test]
fn filters_use_both_group_masks_and_count_self_and_sensors_before_filtering() {
    let mut w = world();
    let id = actor(&mut w, CAPSULE, [0.0; 2]);
    let groups = CollisionGroups2d::new(1, 2);
    w.set_collision_groups(id, groups).unwrap();
    let excluded = w.insert_fixed_cuboid([1.0, 0.0], [0.25, 2.0]).unwrap();
    w.set_collision_groups(excluded, CollisionGroups2d::new(4, 1))
        .unwrap();
    let other = w.insert_fixed_cuboid([2.0, 0.0], [0.25, 2.0]).unwrap();
    w.set_collision_groups(other, CollisionGroups2d::new(2, 4))
        .unwrap();
    let sensor = w.insert_trigger_cuboid([3.0, 0.0], [0.25, 2.0]).unwrap();
    let wall = w.insert_fixed_cuboid([5.0, 0.0], [0.25, 2.0]).unwrap();
    for body in [wall, sensor] {
        w.set_collision_groups(body, CollisionGroups2d::new(2, 1))
            .unwrap();
    }
    for (include_sensors, expected, x, tested) in [(false, wall, 4.25, 1), (true, sensor, 2.25, 2)]
    {
        let config = TopDownMoveOptions2d {
            include_sensors,
            ..options()
        };
        w.set_translation(id, [0.0; 2]).unwrap();
        let delta = [8.0, 0.0];
        let preview = w
            .resolve_top_down_motion([0.0; 2], CAPSULE, delta, groups, Some(id), config)
            .unwrap();
        let actual = w.move_kinematic_top_down(id, delta, config).unwrap();
        assert_eq!(preview, actual);
        assert_eq!((actual.candidates, actual.tested), (5, tested));
        assert_eq!(actual.hits[0].is_sensor, include_sensors);
        assert_eq!(actual.hits[0].body, expected);
        near(actual.position, [x, 0.0]);
    }
}

#[test]
fn exhausting_any_shared_budget_on_the_second_leg_leaves_the_world_unchanged() {
    let mut w = world();
    let start = [0.0; 2];
    let id = actor(&mut w, CIRCLE, start);
    w.insert_fixed_cuboid([3.0, 0.0], [1.0, 4.0]).unwrap();
    w.insert_fixed_cuboid([1.5, 3.0], [1.0, 0.25]).unwrap();
    let delta = [6.0, 4.0];
    let preview = |options| {
        w.resolve_top_down_motion(
            start,
            CIRCLE,
            delta,
            CollisionGroups2d::all(),
            Some(id),
            options,
        )
        .unwrap()
    };
    let one = preview(TopDownMoveOptions2d {
        slide: false,
        ..options()
    });
    let all = preview(options());
    assert_eq!((one.iterations, all.iterations), (1, 2));
    assert!(all.candidates > one.candidates && all.visited_nodes > one.visited_nodes);
    let exact = TopDownMoveOptions2d {
        max_iterations: all.iterations,
        max_candidates: all.candidates,
        max_nodes: all.visited_nodes,
        ..options()
    };
    for (options, error) in [
        (
            TopDownMoveOptions2d {
                max_iterations: 0,
                ..exact
            },
            IterationLimit { limit: 0 },
        ),
        (
            TopDownMoveOptions2d {
                max_iterations: 1,
                ..exact
            },
            IterationLimit { limit: 1 },
        ),
        (
            TopDownMoveOptions2d {
                max_nodes: one.visited_nodes,
                ..exact
            },
            Cast(ShapeCastError2d::NodeLimit {
                limit: one.visited_nodes,
            }),
        ),
        (
            TopDownMoveOptions2d {
                max_candidates: one.candidates,
                ..exact
            },
            Cast(ShapeCastError2d::CandidateLimit {
                limit: one.candidates,
            }),
        ),
    ] {
        assert_eq!(w.move_kinematic_top_down(id, delta, options), Err(error));
        near(w.translation(id).unwrap(), start);
    }
    assert_eq!(w.move_kinematic_top_down(id, delta, exact).unwrap(), all);
    near(w.translation(id).unwrap(), [1.5, 2.25]);
}

#[test]
fn invalid_motion_is_rejected_before_publication_and_idle_costs_no_sweeps() {
    use DynamicsBackendError2d::{
        GeometryOutOfRange, NonFiniteInput, NonPositiveExtent, UnknownBody,
    };
    let mut w = world();
    let start = [1.0, -0.5];
    assert_eq!(
        w.insert_kinematic_position_ball(start, 0.0),
        Err(NonPositiveExtent)
    );
    assert_eq!(
        w.insert_kinematic_position_ball([f32::NAN, 1.0], 0.5),
        Err(NonFiniteInput)
    );
    let id = actor(&mut w, CIRCLE, start);
    let missing = BodyId2d::from_raw_parts(id.index(), id.generation() + 1);
    let idle = TopDownMoveOptions2d {
        max_iterations: 0,
        max_nodes: 0,
        max_candidates: 0,
        ..options()
    };
    let stopped = w.move_kinematic_top_down(id, [0.0, -0.0], idle).unwrap();
    assert_eq!(stopped.status, Idle);
    assert_eq!(
        (
            stopped.iterations,
            stopped.visited_nodes,
            stopped.candidates,
            stopped.hits.len()
        ),
        (0, 0, 0, 0)
    );
    assert_eq!(
        w.move_kinematic_top_down(missing, [0.0; 2], idle),
        Err(UnknownBody(missing).into())
    );
    assert_eq!(
        w.resolve_top_down_motion(
            start,
            CIRCLE,
            [0.0; 2],
            CollisionGroups2d::all(),
            Some(missing),
            idle
        ),
        Err(UnknownBody(missing).into())
    );
    for shape in [
        CastShape2d::Circle { radius: -1.0 },
        CastShape2d::CapsuleY {
            half_height: 0.0,
            radius: 1.0,
        },
    ] {
        assert_eq!(
            w.resolve_top_down_motion(start, shape, [0.0; 2], CollisionGroups2d::all(), None, idle),
            Err(NonPositiveExtent.into())
        );
    }
    for invalid in [f32::INFINITY, f32::NAN, f32::NEG_INFINITY] {
        assert_eq!(
            w.move_kinematic_top_down(id, [0.0, invalid], options()),
            Err(NonFiniteInput.into())
        );
    }
    for invalid in [RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE, f32::MAX] {
        assert_eq!(
            w.move_kinematic_top_down(id, [invalid; 2], options()),
            Err(GeometryOutOfRange.into())
        );
    }
    near(w.translation(id).unwrap(), start);
    let collapsed = CastShape2d::Circle { radius: 1.0e-8 };
    assert_eq!(
        w.resolve_top_down_motion(
            start,
            collapsed,
            [1.0, 0.0],
            CollisionGroups2d::all(),
            None,
            options()
        ),
        Err(Cast(ShapeCastError2d::UnrepresentableShape))
    );
    for other in [
        w.insert_kinematic_cuboid(start, [1.0; 2]).unwrap(),
        w.insert_kinematic_position_cuboid(start, [1.0; 2]).unwrap(),
        w.insert_dynamic_ball(start, 0.5).unwrap(),
        w.insert_fixed_cuboid(start, [0.5; 2]).unwrap(),
    ] {
        assert_eq!(
            w.move_kinematic_top_down(other, [1.0; 2], options()),
            Err(UnsupportedBody(other))
        );
        near(w.translation(other).unwrap(), start);
    }
}

#[test]
fn mirrored_convex_slopes_project_to_the_tangent_for_both_shapes() {
    for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
        for sign in [-1.0, 1.0] {
            let mut w = world();
            let wall = w
                .insert_fixed_convex_hull(
                    [0.0; 2],
                    &[
                        [-20.0 * sign, -10.0],
                        [20.0 * sign, -10.0],
                        [20.0 * sign, 10.0],
                    ],
                )
                .unwrap();
            let id = actor(&mut w, shape, [0.0, 3.0 + half]);
            let first = w
                .move_kinematic_top_down(id, [0.0, -4.0], options())
                .unwrap();
            let tangent_height = 0.25 * 5.0_f32.sqrt();
            let dx = -(1.0 + tangent_height) * 0.4;
            assert_eq!(first.status, Slid, "{first:?}");
            assert_eq!(first.hits[0].body, wall);
            near(
                first.position,
                [sign * dx, tangent_height + half + dx * 0.5],
            );
            for i in 1..=64_u16 {
                let step = w
                    .move_kinematic_top_down(id, [sign * 0.125, 0.0], options())
                    .unwrap();
                assert_eq!(step.status, Slid, "{shape:?} {sign} {i} {step:?}");
                let x = dx + f32::from(i) * 0.1;
                near(step.position, [sign * x, tangent_height + half + 0.5 * x]);
            }
        }
    }
}

#[test]
fn acute_corner_does_not_bounce_between_normals() {
    for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
        let mut w = world();
        w.insert_fixed_cuboid([3.0, 0.0], [1.0, 10.0]).unwrap();
        w.insert_fixed_convex_hull([0.0; 2], &[[-5.0, -5.0], [5.0, 5.0], [-5.0, 5.0]])
            .unwrap();
        let id = actor(&mut w, shape, [0.0, -3.0 - half]);
        for _ in 0..32 {
            let step = w
                .move_kinematic_top_down(id, [4.0, 8.0], options())
                .unwrap();
            assert_eq!(step.status, Stopped, "{shape:?} {step:?}");
            assert!(step.iterations <= 3);
            near(
                step.position,
                [1.5, 1.5 - half - std::f32::consts::FRAC_1_SQRT_2],
            );
        }
    }
}

#[test]
fn touching_a_row_of_tiles_never_blocks_motion_across_seams() {
    let mut w = world();
    for y in -16..=16_i16 {
        w.insert_fixed_cuboid([0.0, f32::from(y)], [0.5; 2])
            .unwrap();
    }
    for shape in [CIRCLE, CAPSULE] {
        let start = [-1.0, -12.0];
        let slide = query(&w, shape, start, [0.0, 24.0]);
        assert_eq!(slide.status, Free, "{slide:?}");
        near(slide.position, [-1.0, 12.0]);
        let id = actor(&mut w, shape, start);
        for tick in 1..=192_u16 {
            let step = w
                .move_kinematic_top_down(id, [0.25, 0.125], options())
                .unwrap();
            assert_eq!(step.status, Slid, "{shape:?} {tick} {step:?}");
            near(step.position, [-1.0, -12.0 + f32::from(tick) * 0.125]);
        }
        w.set_translation(id, [-5.0, 0.0]).unwrap();
    }
}

#[test]
fn round_obstacles_redirect_at_the_analytic_tangent_without_impulse() {
    for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
        let mut w = world();
        let other = w.insert_dynamic_ball([3.0, half + 0.6], 0.5).unwrap();
        let id = actor(&mut w, shape, [0.0; 2]);
        let slide = w
            .move_kinematic_top_down(id, [5.0, 0.0], options())
            .unwrap();
        assert_eq!((slide.status, slide.hits.len()), (Slid, 1));
        assert_eq!(slide.hits[0].body, other);
        let hit = slide.hits[0];
        near([hit.normal.x, hit.normal.y], [-0.8, -0.6]);
        near([hit.point.x, hit.point.y], [2.6, half + 0.3]);
        near(slide.position, [3.208, -1.344]);
        near(w.translation(other).unwrap(), [3.0, half + 0.6]);
        near(w.linear_velocity(other).unwrap(), [0.0; 2]);
        w.set_translation(other, [0.0; 2]).unwrap();
        for offset in [0.0, 0.000_1, 0.01] {
            let start = [-3.0, half + 1.0 + offset];
            w.set_translation(id, start).unwrap();
            let pass = w
                .move_kinematic_top_down(id, [6.0, 0.0], options())
                .unwrap();
            assert_eq!(pass.status, Free, "{shape:?} {offset} {pass:?}");
            near(pass.position, [3.0, start[1]]);
        }
    }
}

#[test]
fn successive_slopes_share_a_hard_iteration_limit_even_with_unlimited_input() {
    let mut w = world();
    let start = [0.0, 0.75];
    let id = actor(&mut w, CIRCLE, start);
    // Нижняя огибающая свободного пространства меняет наклон каждые четыре единицы.
    let mut intercept = 0.0;
    for i in 0..17_u16 {
        let slope = f32::from(i + 1) / 8.0;
        intercept -= 0.5 * f32::from(i);
        w.insert_fixed_convex_hull(
            [0.0; 2],
            &[
                [-2.0, intercept - 2.0 * slope],
                [100.0, intercept + 100.0 * slope],
                [100.0, -100.0],
                [-2.0, -100.0],
            ],
        )
        .unwrap();
    }
    let unlimited = TopDownMoveOptions2d {
        max_iterations: usize::MAX,
        max_nodes: usize::MAX,
        max_candidates: usize::MAX,
        ..options()
    };
    assert_eq!(
        w.move_kinematic_top_down(id, [240.0, 0.0], unlimited),
        Err(IterationLimit {
            limit: TopDownMoveOptions2d::MAX_ITERATIONS
        })
    );
    near(w.translation(id).unwrap(), start);
    let slide = w
        .move_kinematic_top_down(id, [12.0, 0.0], unlimited)
        .unwrap();
    assert_eq!(slide.status, Slid);
    assert!(slide.hits.len() >= 3, "{slide:?}");
    assert_eq!(slide.iterations, slide.hits.len() + 1);
    assert!(slide.position[0] > 10.0 && slide.position[1] > start[1]);
}

#[test]
fn idle_and_failed_moves_do_not_replace_a_scheduled_kinematic_pose() {
    let mut w = world();
    let id = actor(&mut w, CAPSULE, [0.0; 2]);
    w.insert_fixed_cuboid([3.0, 0.0], [1.0, 10.0]).unwrap();
    w.set_next_kinematic_translation(id, [-1.0, 0.0]).unwrap();
    let idle = w.move_kinematic_top_down(id, [0.0; 2], options()).unwrap();
    assert_eq!(idle.status, Idle);
    let limited = TopDownMoveOptions2d {
        max_iterations: 1,
        ..options()
    };
    assert_eq!(
        w.move_kinematic_top_down(id, [5.0, 2.0], limited),
        Err(IterationLimit { limit: 1 })
    );
    near(w.translation(id).unwrap(), [0.0; 2]);
    w.step(None).unwrap();
    near(w.translation(id).unwrap(), [-1.0, 0.0]);
}

#[test]
fn grazing_a_convex_tip_does_not_deflect_a_free_path() {
    let mut w = world();
    w.insert_fixed_convex_hull([0.0; 2], &[[-1.0, -1.0], [1.0, -1.0], [0.0; 2]])
        .unwrap();
    for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
        for gap in [0.0, 0.000_1, 0.001, 0.01] {
            let from = [-1.0, half + 0.5 + gap];
            let step = query(&w, shape, from, [2.0, 0.0]);
            assert_eq!(step.status, Free, "{shape:?} {gap} {step:?}");
            near(step.position, [1.0, from[1]]);
        }
        let step = query(&w, shape, [-1.0, half + 0.499], [2.0, 0.0]);
        assert_eq!(step.status, Slid, "{shape:?} {step:?}");
        assert!((step.hits[0].distance - (1.0 - (0.25 - 0.499_f32.powi(2)).sqrt())).abs() < 0.0002);
    }
}

#[test]
fn oblique_approaches_match_the_support_plane() {
    for k in -32..=32_i16 {
        let slope = f32::from(k) / 16.0;
        let mut w = world();
        w.insert_fixed_convex_hull(
            [0.0; 2],
            &[
                [-50.0, -50.0 * slope],
                [50.0, 50.0 * slope],
                [50.0, -110.0],
                [-50.0, -110.0],
            ],
        )
        .unwrap();
        let normal = Vector::new(-slope, 1.0).normalize();
        for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
            let height = half + 0.5 / normal.y;
            for x in [2.0, 32.0] {
                let from = [0.0, height + 0.25];
                let delta = [x, x * slope - 0.5];
                let step = query(&w, shape, from, delta);
                assert_eq!(step.status, Slid, "{shape:?} {slope} {x} {step:?}");
                assert_eq!(step.hits.len(), 1, "{shape:?} {slope} {x} {step:?}");
                let hit = step.hits[0];
                assert!(
                    (hit.distance - 0.5 * delta[0].hypot(delta[1])).abs() < 0.002,
                    "{slope} {x} {step:?}"
                );
                near([hit.normal.x, hit.normal.y], normal.to_array());
                let end = Vector::from_array(from) + Vector::from_array(delta);
                near(step.position, (end + normal * (0.25 * normal.y)).to_array());
            }
        }
    }
}

#[test]
fn grazing_a_tile_corner_keeps_the_requested_tangent() {
    let mut w = world();
    w.insert_fixed_cuboid([1.0; 2], [1.0; 2]).unwrap();
    // В середине пути радиус 5 касается угла в начале координат.
    for (shape, half) in [
        (CastShape2d::Circle { radius: 5.0 }, 0.0),
        (
            CastShape2d::CapsuleY {
                half_height: 0.75,
                radius: 5.0,
            },
            0.75,
        ),
    ] {
        for gap in [0.0, 0.0001, 0.01] {
            let from = [-7.0, -1.0 - half - gap];
            let step = query(&w, shape, from, [8.0, -6.0]);
            assert_eq!(step.status, Free, "{shape:?} {gap} {step:?}");
            near(step.position, [1.0, from[1] - 6.0]);
        }
        let step = query(&w, shape, [-7.0, -0.999 - half], [8.0, -6.0]);
        assert_eq!(step.status, Slid, "{shape:?} {step:?}");
    }
}

#[test]
fn tangent_capsule_ends_do_not_catch_at_round_obstacles() {
    let mut w = world();
    w.insert_kinematic_position_capsule([0.0; 2], 0.75, 0.5)
        .unwrap();
    for (shape, half) in [(CIRCLE, 0.0), (CAPSULE, 0.75)] {
        for gap in [0.0, 0.0001, 0.01] {
            let from = [-3.0, half + 1.75 + gap];
            let step = query(&w, shape, from, [6.0, 0.0]);
            assert_eq!(step.status, Free, "{shape:?} {gap} {step:?}");
            near(step.position, [3.0, from[1]]);
        }
        let step = query(&w, shape, [-3.0, half + 1.749], [6.0, 0.0]);
        assert_eq!(step.status, Slid, "{shape:?} {step:?}");
        let hit = step.hits[0];
        let x = (1.0 - 0.999_f32.powi(2)).sqrt();
        assert!((hit.distance - (3.0 - x)).abs() < 0.0002);
        near([hit.normal.x, hit.normal.y], [-x, 0.999]);
        near([hit.point.x, hit.point.y], [-0.5 * x, 1.2495]);
    }
}
