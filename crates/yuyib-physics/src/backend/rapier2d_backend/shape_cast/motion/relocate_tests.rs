use crate::{DynamicsBackend2d, DynamicsBackendError2d, DynamicsWorldConfig2d};

use super::*;

fn world() -> RapierDynamicsWorld2d {
    RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap()
}

fn blocked(body: BodyId2d) -> TopDownMoveError2d {
    TopDownMoveError2d::DestinationBlocked {
        body,
        is_sensor: false,
    }
}

#[test]
fn relocate_matches_integer_clearance_for_static_and_moving_obstacles() {
    for half in [0_i16, 8] {
        let center = [-5.0, -2.0];
        let mut scene = world();
        let tile = scene.insert_fixed_cuboid(center, [0.375, 0.75]).unwrap();
        check_grid(scene, tile, half, [6, 12], 0);
        let mut scene = world();
        let hull = scene
            .insert_fixed_convex_hull(
                center,
                &[
                    [-0.375, -0.75],
                    [-0.375, 0.75],
                    [0.375, 0.75],
                    [0.375, -0.75],
                ],
            )
            .unwrap();
        check_grid(scene, hull, half, [6, 12], 0);
        let mut scene = world();
        let ball = scene.insert_dynamic_ball(center, 0.25).unwrap();
        check_grid(scene, ball, half, [0, 0], 4);
        let mut scene = world();
        let capsule = scene.insert_dynamic_capsule(center, 0.5, 0.25).unwrap();
        check_grid(scene, capsule, half, [0, 8], 4);
    }
}

fn check_grid(
    mut world: RapierDynamicsWorld2d,
    obstacle: BodyId2d,
    half: i16,
    extent: [i16; 2],
    radius: i16,
) {
    let actor = if half == 0 {
        world.insert_kinematic_position_ball([0.0; 2], 0.25)
    } else {
        world.insert_kinematic_position_capsule([0.0; 2], f32::from(half) / 16.0, 0.25)
    }
    .unwrap();
    let mut position = [0.0; 2];
    for i in -12_i16..=12 {
        for j in -28_i16..=28 {
            let x = f32::from(i) / 16.0;
            let y = f32::from(j) / 16.0;
            let target = [x - 5.0, y - 2.0];
            // Эталон в целых шестнадцатых долях клетки.
            let dx = (i.abs() - extent[0]).max(0);
            let dy = (j.abs() - half - extent[1]).max(0);
            let result = world.relocate_kinematic_top_down(
                actor,
                target,
                CollisionGroups2d::all(),
                TopDownMoveOptions2d::default(),
            );
            if dx * dx + dy * dy <= (4 + radius).pow(2) {
                assert_eq!(
                    result,
                    Err(blocked(obstacle)),
                    "{target:?} half {half} vs {extent:?} radius {radius}"
                );
            } else {
                result.unwrap();
                position = target;
            }
            assert_eq!(world.translation(actor), Some(position));
        }
    }
    assert_eq!((world.body_count(), world.collider_count()), (2, 2));
}

#[test]
fn relocate_tests_both_masks_round_shapes_sensors_and_convex_faces() {
    let mut world = world();
    let actor = world
        .insert_kinematic_position_capsule([0.0; 2], 0.5, 0.25)
        .unwrap();
    let dynamic = world.insert_dynamic_ball([2.0, 0.0], 0.25).unwrap();
    world
        .set_collision_groups(dynamic, CollisionGroups2d::new(4, 2))
        .unwrap();
    let groups = CollisionGroups2d::new(2, 4);
    let options = TopDownMoveOptions2d::default();
    for skip in [CollisionGroups2d::new(2, 1), CollisionGroups2d::new(1, 4)] {
        world
            .relocate_kinematic_top_down(actor, [2.0, 0.0], skip, options)
            .unwrap();
    }
    for y in [0.0, 0.75, 1.0] {
        assert_eq!(
            world.relocate_kinematic_top_down(actor, [2.0, y], groups, options),
            Err(blocked(dynamic))
        );
    }
    let sensor = world.insert_trigger_ball([3.0, 0.0], 0.5).unwrap();
    world
        .relocate_kinematic_top_down(actor, [3.0, 0.0], groups, options)
        .unwrap();
    assert_eq!(
        world.relocate_kinematic_top_down(
            actor,
            [3.0, 0.0],
            groups,
            TopDownMoveOptions2d {
                include_sensors: true,
                ..options
            }
        ),
        Err(TopDownMoveError2d::DestinationBlocked {
            body: sensor,
            is_sensor: true
        })
    );

    let slope = world
        .insert_fixed_convex_hull([4.0, 0.0], &[[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]])
        .unwrap();
    assert_eq!(
        world.relocate_kinematic_top_down(actor, [6.0, -0.75], groups, options),
        Err(blocked(slope))
    );
    assert_eq!(
        world.relocate_kinematic_top_down(actor, [6.0, 2.75], groups, options),
        Err(blocked(slope))
    );
    world
        .relocate_kinematic_top_down(actor, [6.0, 3.0], groups, options)
        .unwrap();
}

#[test]
fn relocate_preserves_pending_target_on_failure_and_replaces_it_on_success() {
    let mut world = world();
    let actor = world
        .insert_kinematic_position_ball([0.0; 2], 0.25)
        .unwrap();
    let first = world.insert_fixed_cuboid([4.0, 0.0], [0.5; 2]).unwrap();
    let second = world.insert_dynamic_capsule([4.0, 0.0], 0.5, 0.25).unwrap();
    let groups = CollisionGroups2d::new(2, 2);
    let options = TopDownMoveOptions2d::default();
    world
        .set_next_kinematic_translation(actor, [1.0, 0.0])
        .unwrap();
    assert_eq!(
        world.relocate_kinematic_top_down(actor, [4.0, 0.0], groups, options),
        Err(blocked(first))
    );
    for (limits, expected) in [
        (
            TopDownMoveOptions2d {
                max_iterations: 0,
                ..options
            },
            TopDownMoveError2d::IterationLimit { limit: 0 },
        ),
        (
            TopDownMoveOptions2d {
                max_nodes: 1,
                ..options
            },
            ShapeCastError2d::NodeLimit { limit: 1 }.into(),
        ),
        (
            TopDownMoveOptions2d {
                max_candidates: 1,
                ..options
            },
            ShapeCastError2d::CandidateLimit { limit: 1 }.into(),
        ),
    ] {
        assert_eq!(
            world.relocate_kinematic_top_down(actor, [4.0, 0.0], groups, limits),
            Err(expected)
        );
        assert_eq!(world.translation(actor), Some([0.0; 2]));
    }
    world.set_translation(first, [2.0, 0.0]).unwrap();
    assert_eq!(
        world.relocate_kinematic_top_down(actor, [4.0, 0.0], groups, options),
        Err(blocked(second))
    );
    world.step(None).unwrap();
    assert_eq!(world.translation(actor), Some([1.0, 0.0]));
    world
        .set_next_kinematic_translation(actor, [9.0, 0.0])
        .unwrap();
    world
        .relocate_kinematic_top_down(actor, [1.0, 0.0], groups, options)
        .unwrap();
    world.step(None).unwrap();
    assert_eq!(world.translation(actor), Some([1.0, 0.0]));
}

#[test]
fn relocate_rejects_bad_handles_and_geometry_before_mutation() {
    let mut world = world();
    let options = TopDownMoveOptions2d::default();
    let groups = CollisionGroups2d::all();
    let actor = world
        .insert_kinematic_position_ball([1.0; 2], 0.25)
        .unwrap();
    let stale = BodyId2d::from_raw_parts(actor.index(), actor.generation() + 1);
    let invalid = world.insert_dynamic_ball([2.0; 2], 0.25).unwrap();
    assert_eq!(
        world.relocate_kinematic_top_down(stale, [0.0; 2], groups, options),
        Err(DynamicsBackendError2d::UnknownBody(stale).into())
    );
    assert_eq!(
        world.relocate_kinematic_top_down(invalid, [0.0; 2], groups, options),
        Err(TopDownMoveError2d::UnsupportedBody(invalid))
    );
    let edge = RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE;
    assert_eq!(
        world.relocate_kinematic_top_down(actor, [0.0, -edge], groups, options),
        Err(DynamicsBackendError2d::GeometryOutOfRange.into())
    );
    let tiny = world
        .insert_kinematic_position_ball([3.0; 2], 0.001)
        .unwrap();
    assert_eq!(
        world.relocate_kinematic_top_down(tiny, [edge * 0.5, 0.0], groups, options),
        Err(ShapeCastError2d::UnrepresentableShape.into())
    );
    assert_eq!(world.translation(actor), Some([1.0; 2]));
    assert_eq!(world.translation(tiny), Some([3.0; 2]));
}
