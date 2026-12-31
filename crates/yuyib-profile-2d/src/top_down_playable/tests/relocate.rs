use bevy_ecs::change_detection::DetectChanges;
use yuyib_physics::{ShapeCastError2d, TopDownMoveError2d};

use super::*;

const HALF: Duration = Duration::from_nanos(8_333_333);
const LOWER: CollisionGroups2d = CollisionGroups2d::new(1, 1);
const UPPER: CollisionGroups2d = CollisionGroups2d::new(2, 2);

#[test]
fn refusal_keeps_group_pose_camera_change_tick_and_pending_motion() {
    for shape in [BALL, CAPSULE] {
        let (mut profile, mut desc) = setup(shape);
        desc.groups = LOWER;
        desc.camera = desc.camera.with_smoothing(0.5).with_look_ahead_scale(0.25);
        let mut player = profile.spawn_top_down(desc).unwrap();
        player.set_external_move_axis([0.0, 1.0]).unwrap();
        let _ = player.step(&mut profile, TICK).unwrap();
        let world = player.dynamics_mut();
        let wall = world.insert_fixed_cuboid([0.55, 0.0], [0.25, 2.0]).unwrap();
        world.set_collision_groups(wall, LOWER).unwrap();
        let blocker = world.insert_dynamic_ball([-4.0, 3.0], 0.25).unwrap();
        world.set_collision_groups(blocker, UPPER).unwrap();
        world.set_linear_velocity(blocker, [3.0, 0.0]).unwrap();

        player.set_external_move_axis([1.0, 0.0]).unwrap();
        assert_eq!(
            player.step(&mut profile, HALF).unwrap(),
            TopDownFrame2d::default()
        );
        let pose = player.pose(&profile).unwrap();
        let camera = *profile.scene_mut().camera_mut();
        let runtime = player.camera_runtime;
        let time = (player.clock, player.rounding);
        profile.world_mut().clear_trackers();
        assert!(matches!(
            player.relocate(&mut profile, [-4.0, 3.0], UPPER),
            Err(TopDownPlayableError2d::Relocation(TopDownMoveError2d::DestinationBlocked {
                body, is_sensor: false
            })) if body == blocker
        ));
        assert_eq!(player.pose(&profile).unwrap(), pose);
        assert!(
            !profile
                .world()
                .entity(desc.actor)
                .get_ref::<TopDownPose2d>()
                .unwrap()
                .is_changed()
        );
        assert_eq!(*profile.scene_mut().camera_mut(), camera);
        assert_eq!(player.camera_runtime, runtime);
        assert_eq!((player.clock, player.rounding), time);
        assert_eq!(
            player.dynamics().translation(player.body()),
            Some(pose.position)
        );
        assert_eq!(player.dynamics().translation(blocker), Some([-4.0, 3.0]));
        assert_eq!(player.dynamics().linear_velocity(blocker), Some([3.0, 0.0]));
        let frame = player.step(&mut profile, HALF).unwrap();
        assert_eq!(frame.ticks.len(), 1);
        assert_eq!(frame.ticks[0].hits[0].body, wall);
        assert!((player.dynamics().translation(blocker).unwrap()[0] + 3.95).abs() < 1e-5);
    }
}

#[test]
fn round_trip_reuses_the_body_keeps_input_and_restarts_the_clock() {
    for shape in [BALL, CAPSULE] {
        let (mut profile, mut desc) = setup(shape);
        desc.groups = LOWER;
        desc.camera = desc
            .camera
            .with_offset([2.0, 1.0])
            .with_smoothing(0.5)
            .with_look_ahead_scale(0.25);
        let mut player = profile.spawn_top_down(desc).unwrap();
        let body = player.body();
        let world = player.dynamics_mut();
        let lower_wall = world.insert_fixed_cuboid([5.0, -2.0], [0.5; 2]).unwrap();
        world.set_collision_groups(lower_wall, LOWER).unwrap();
        let upper_wall = world
            .insert_fixed_cuboid([5.55, -2.0], [0.25, 2.0])
            .unwrap();
        world.set_collision_groups(upper_wall, UPPER).unwrap();
        let marker = world.insert_dynamic_ball([10.0, 10.0], 0.1).unwrap();
        world.set_linear_velocity(marker, [3.0, 0.0]).unwrap();
        player.set_external_move_axis([0.0, -1.0]).unwrap();
        let _ = player.step(&mut profile, TICK + HALF).unwrap();
        let before = player.pose(&profile).unwrap();
        let marker_position = player.dynamics().translation(marker).unwrap();
        player.set_external_move_axis([1.0, 0.0]).unwrap();
        let pose = player.relocate(&mut profile, [5.0, -2.0], UPPER).unwrap();
        assert_eq!(
            pose,
            TopDownPose2d {
                position: [5.0, -2.0],
                velocity: [0.0; 2],
                rotation_radians: before.rotation_radians,
            }
        );
        assert_eq!(player.pose(&profile).unwrap(), pose);
        assert_eq!(player.dynamics().translation(body), Some(pose.position));
        assert_eq!(profile.scene_mut().camera_mut().position, [7.0, -1.0]);
        assert_eq!(
            player.step(&mut profile, HALF).unwrap(),
            TopDownFrame2d::default()
        );
        assert_eq!(player.dynamics().translation(marker), Some(marker_position));
        let frame = player.step(&mut profile, HALF).unwrap();
        assert_eq!(frame.ticks.len(), 1);
        assert_eq!(frame.ticks[0].hits[0].body, upper_wall);
        assert!(
            (player.dynamics().translation(marker).unwrap()[0] - marker_position[0] - 0.05).abs()
                < 1e-5
        );

        assert!(player.relocate(&mut profile, [5.0, -2.0], LOWER).is_err());
        let pose = player
            .relocate(&mut profile, before.position, LOWER)
            .unwrap();
        assert_eq!(pose.position, before.position);
        assert_eq!((player.actor(), player.body()), (desc.actor, body));
        assert_eq!(
            (
                player.dynamics().body_count(),
                player.dynamics().collider_count()
            ),
            (4, 4)
        );
        assert_eq!(player.dynamics().translation(lower_wall), Some([5.0, -2.0]));
        assert_eq!(
            player.dynamics().translation(upper_wall),
            Some([5.55, -2.0])
        );
        assert_eq!(
            player.step(&mut profile, TICK).unwrap().ticks[0].status,
            TopDownMoveStatus2d::Free
        );
    }
}

#[test]
fn incomplete_query_cannot_commit_a_partial_result() {
    let (mut profile, mut desc) = setup(CAPSULE);
    desc.groups = LOWER;
    desc.motion.max_candidates = 1;
    let mut player = profile.spawn_top_down(desc).unwrap();
    let target = [4.0, -2.0];
    let world = player.dynamics_mut();
    let a = world.insert_fixed_cuboid(target, [0.5; 2]).unwrap();
    let b = world.insert_dynamic_ball(target, 0.25).unwrap();
    world.set_collision_groups(a, LOWER).unwrap();
    world.set_collision_groups(b, UPPER).unwrap();
    let result = player.relocate(&mut profile, target, UPPER);
    assert!(matches!(
        result,
        Err(TopDownPlayableError2d::Relocation(
            TopDownMoveError2d::Cast(ShapeCastError2d::CandidateLimit { limit: 1 })
        ))
    ));
    assert_eq!(player.pose(&profile).unwrap().position, desc.spawn);
    assert_eq!(
        player.dynamics().translation(player.body()),
        Some(desc.spawn)
    );
    assert_eq!(profile.scene_mut().camera_mut().position, desc.spawn);
    player.dynamics_mut().set_translation(b, [6.0; 2]).unwrap();
    assert_eq!(
        player
            .relocate(&mut profile, target, UPPER)
            .unwrap()
            .position,
        target
    );
}

#[test]
fn relocate_rejects_bad_bindings_and_coordinates_without_spending_time() {
    use TopDownPlayableError2d as Failure;

    let (mut profile, mut desc) = setup(BALL);
    let (mut other, other_desc) = setup(CAPSULE);
    let other_player = other.spawn_top_down(other_desc).unwrap();
    desc.camera = CameraFollow2d::disabled();
    let mut player = profile.spawn_top_down(desc).unwrap();
    let camera = *profile.scene_mut().camera_mut();
    let body = player.body();
    let pose = player.pose(&profile).unwrap();
    assert!(matches!(
        player.relocate(&mut other, [3.0; 2], UPPER),
        Err(Failure::WrongProfile)
    ));
    assert_eq!(
        other_player.pose(&other).unwrap().position,
        other_desc.spawn
    );
    for value in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1_048_576.0] {
        assert!(matches!(
            player.relocate(&mut profile, [1.0, value], UPPER),
            Err(Failure::Relocation(TopDownMoveError2d::Cast(
                ShapeCastError2d::Input(_)
            )))
        ));
    }
    let mut empty = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap();
    std::mem::swap(player.dynamics_mut(), &mut empty);
    let result = player.relocate(&mut profile, [3.0; 2], UPPER);
    assert!(matches!(
        result,
        Err(Failure::Relocation(TopDownMoveError2d::Cast(
            ShapeCastError2d::Input(yuyib_physics::DynamicsBackendError2d::UnknownBody(id))
        ))) if id == body
    ));
    std::mem::swap(player.dynamics_mut(), &mut empty);
    assert_eq!(player.pose(&profile).unwrap(), pose);
    profile
        .world_mut()
        .entity_mut(desc.actor)
        .remove::<TopDownPose2d>();
    assert!(matches!(
        player.relocate(&mut profile, [3.0; 2], UPPER),
        Err(Failure::MissingActor(_))
    ));
    assert_eq!(player.dynamics().translation(body), Some(desc.spawn));
    profile.world_mut().entity_mut(desc.actor).insert(pose);
    player.relocate(&mut profile, [3.0; 2], UPPER).unwrap();
    assert_eq!(*profile.scene_mut().camera_mut(), camera);
    profile.world_mut().despawn(desc.actor);
    assert!(matches!(
        player.relocate(&mut profile, [2.0; 2], LOWER),
        Err(Failure::MissingActor(_))
    ));
    assert_eq!(player.dynamics().translation(body), Some([3.0; 2]));
}
