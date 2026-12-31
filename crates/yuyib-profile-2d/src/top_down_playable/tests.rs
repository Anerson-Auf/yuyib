mod checkpoint;
mod relocate;

use std::time::Duration;

use yuyib_game_2d::Game2dSceneConfig;
use yuyib_physics::TopDownMoveStatus2d;
use yuyib_render::{ClearColor, OffscreenRenderer};

use super::*;

const BALL: CastShape2d = CastShape2d::Circle { radius: 0.25 };
const CAPSULE: CastShape2d = CastShape2d::CapsuleY {
    half_height: 0.5,
    radius: 0.25,
};
const TICK: Duration = Duration::from_nanos(16_666_667);

fn setup(shape: CastShape2d) -> (Game2dProfile, TopDownPlayableDesc2d) {
    let mut profile = Game2dProfile::new(Game2dSceneConfig::default());
    let actor = profile.world_mut().spawn_empty().id();
    (profile, TopDownPlayableDesc2d::new(actor, [0.0; 2], shape))
}

#[test]
fn first_tick_syncs_pose_and_camera() {
    for shape in [BALL, CAPSULE] {
        let (mut profile, desc) = setup(shape);
        let mut player = profile.spawn_top_down(desc).unwrap();
        player.set_external_move_axis([1.0, 0.0]).unwrap();
        let frame = player.step(&mut profile, TICK).unwrap();
        assert_eq!(frame.ticks.len(), 1);
        assert_eq!(frame.ticks[0].status, TopDownMoveStatus2d::Free);
        let pose = player.pose(&profile).unwrap();
        assert!((pose.position[0] - 0.1).abs() < 1e-6);
        assert_eq!(
            player.dynamics().translation(player.body()),
            Some(pose.position)
        );
        assert_eq!(profile.scene_mut().camera_mut().position, pose.position);
    }
}

#[derive(Debug, PartialEq)]
struct Replay {
    ticks: Vec<TopDownMove2d>,
    pose: TopDownPose2d,
    camera: [f32; 2],
    marker: [f32; 2],
}

fn replay(shape: CastShape2d, fps: u32, mut target: Option<&mut OffscreenRenderer>) -> Replay {
    let (mut profile, mut desc) = setup(shape);
    desc.spawn = [-2.0, -3.0];
    desc.camera = CameraFollow2d::new()
        .with_smoothing(0.15)
        .with_look_ahead_scale(0.1)
        .with_offset([1.0, -2.0])
        .with_base_pixels_per_unit(32.0)
        .with_zoom(1.5)
        .with_bounds(crate::WorldBounds2d::new([-2.0, -4.0], [4.0, 2.0]).unwrap());
    let mut player = profile.spawn_top_down(desc).unwrap();
    let world = player.dynamics_mut();
    let wall = world.insert_fixed_cuboid([0.0, 0.0], [0.25, 10.0]).unwrap();
    let lower = CollisionGroups2d::new(1, 1);
    let upper = CollisionGroups2d::new(2, 2);
    world.set_collision_groups(wall, lower).unwrap();
    let marker = world.insert_dynamic_ball([40.0, -30.0], 0.2).unwrap();
    world.set_linear_velocity(marker, [3.0, 0.0]).unwrap();
    let delta = Duration::from_secs_f64(1.0 / f64::from(fps));
    let mut ticks = Vec::new();
    let mut return_point = desc.spawn;
    for (phase, axis) in [[1.0, 0.0], [1.0, 1.0], [0.0, 0.0], [1.0, 0.0], [0.0, -1.0]]
        .into_iter()
        .enumerate()
    {
        if phase == 2 {
            return_point = player.pose(&profile).unwrap().position;
            assert!(player.relocate(&mut profile, [0.0; 2], lower).is_err());
            player.relocate(&mut profile, [0.0; 2], upper).unwrap();
        } else if phase == 3 {
            player.relocate(&mut profile, return_point, lower).unwrap();
            player
                .dynamics_mut()
                .set_translation(wall, [0.0, 30.0])
                .unwrap();
        }
        player.set_external_move_axis(axis).unwrap();
        for _ in 0..fps / 2 {
            let frame = player.step(&mut profile, delta).unwrap();
            assert!(!frame.catch_up_limit_reached);
            ticks.extend(frame.ticks);
            if let Some(surface) = target.as_deref_mut() {
                let before = *profile.scene_mut().camera_mut();
                surface.render_frame(ClearColor::default(), |frame| {
                    player.render(&mut profile, frame).unwrap();
                });
                assert_eq!(*profile.scene_mut().camera_mut(), before);
            }
        }
        assert_eq!(ticks.len(), 30 * (phase + 1));
        let pose = player.pose(&profile).unwrap();
        let last = ticks.last().unwrap();
        assert_eq!(last.position, pose.position);
        assert_eq!(
            player.dynamics().translation(player.body()),
            Some(pose.position)
        );
        match phase {
            0 => {
                assert_eq!(last.status, TopDownMoveStatus2d::Stopped);
                assert_eq!(last.hits[0].body, wall);
                assert!(last.hits[0].normal.x < -0.99);
                assert!((pose.position[0] + 0.5).abs() < 0.001);
            }
            1 => {
                assert_eq!(last.status, TopDownMoveStatus2d::Slid);
                assert!((pose.position[0] + 0.5).abs() < 0.001);
                assert!((pose.position[1] + 3.0 - 3.0 / 2.0_f32.sqrt()).abs() < 0.001);
                assert!((pose.rotation_radians - std::f32::consts::FRAC_PI_2).abs() < 0.001);
            }
            2 => {
                assert_eq!(last.status, TopDownMoveStatus2d::Idle);
                assert_eq!(pose.position, [0.0; 2]);
                assert_eq!(pose.velocity, [0.0; 2]);
                assert!((pose.rotation_radians - std::f32::consts::FRAC_PI_2).abs() < 0.001);
            }
            3 => {
                assert_eq!(last.status, TopDownMoveStatus2d::Free);
                assert!((pose.position[0] - 2.5).abs() < 0.001);
            }
            _ => {
                assert!((pose.rotation_radians + std::f32::consts::FRAC_PI_2).abs() < 0.001);
                assert!((pose.velocity[1] + 6.0).abs() < 0.001);
            }
        }
    }
    let marker = player.dynamics().translation(marker).unwrap();
    assert!((marker[0] - 47.5).abs() < 0.003, "{marker:?}");
    let camera = *profile.scene_mut().camera_mut();
    assert!((camera.pixels_per_unit - 48.0).abs() < f32::EPSILON);
    Replay {
        ticks,
        pose: player.pose(&profile).unwrap(),
        camera: camera.position,
        marker,
    }
}

#[test]
fn same_route_and_exactly_one_integration_per_tick_at_30_and_120_fps() {
    for shape in [BALL, CAPSULE] {
        assert_eq!(replay(shape, 30, None), replay(shape, 120, None));
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn offscreen_replay_has_identical_physics_and_camera_with_zero_75_or_300_draws() {
    let mut surface = OffscreenRenderer::new(64, 40).unwrap();
    surface.with_raw_gpu(|device, _| {
        let adapter = device.adapter_info();
        println!("{} {:?}", adapter.name, adapter.backend);
    });
    let headless = replay(CAPSULE, 30, None);
    for fps in [30, 120] {
        let rendered = replay(CAPSULE, fps, Some(&mut surface));
        assert_eq!(rendered, headless);
        let image = surface.capture_rgba8().unwrap();
        assert_eq!(image.pixels().len(), 64 * 40 * 4);
        println!(
            "{fps} fps, {} draws, {} matching ticks",
            fps * 5 / 2,
            rendered.ticks.len()
        );
    }
}

#[test]
fn rejects_bad_settings_before_binding_or_touching_camera() {
    use TopDownPlayableError2d as Failure;

    let (mut profile, desc) = setup(BALL);
    profile.scene_mut().camera_mut().position = [17.0, -2.0];
    for speed in [f32::NAN, f32::INFINITY, -0.5] {
        assert!(matches!(
            profile.spawn_top_down(TopDownPlayableDesc2d { speed, ..desc }),
            Err(Failure::InvalidSpeed)
        ));
    }
    for camera in [
        desc.camera.with_smoothing(-0.2),
        desc.camera.with_look_ahead_scale(f32::NAN),
        desc.camera.with_offset([0.0, f32::INFINITY]),
        desc.camera.with_pan([f32::NAN, 1.0]),
        desc.camera.with_zoom(0.0),
        desc.camera
            .with_base_pixels_per_unit(f32::MAX)
            .with_zoom(2.0),
    ] {
        assert!(matches!(
            profile.spawn_top_down(TopDownPlayableDesc2d { camera, ..desc }),
            Err(Failure::InvalidCamera)
        ));
    }
    for motion in [
        TopDownMoveOptions2d {
            max_iterations: 0,
            ..desc.motion
        },
        TopDownMoveOptions2d {
            max_iterations: 17,
            ..desc.motion
        },
        TopDownMoveOptions2d {
            max_nodes: 0,
            ..desc.motion
        },
        TopDownMoveOptions2d {
            max_nodes: usize::MAX,
            ..desc.motion
        },
        TopDownMoveOptions2d {
            max_candidates: 0,
            ..desc.motion
        },
        TopDownMoveOptions2d {
            max_candidates: 65_537,
            ..desc.motion
        },
    ] {
        assert!(matches!(
            profile.spawn_top_down(TopDownPlayableDesc2d { motion, ..desc }),
            Err(Failure::InvalidBudget { .. })
        ));
    }
    for (spawn, shape) in [
        ([f32::NAN, 0.0], CAPSULE),
        ([1_048_576.0, 0.0], BALL),
        ([0.0; 2], CastShape2d::Circle { radius: 0.0 }),
        (
            [0.0; 2],
            CastShape2d::CapsuleY {
                half_height: -1.0,
                radius: 0.1,
            },
        ),
    ] {
        assert!(matches!(
            profile.spawn_top_down(TopDownPlayableDesc2d {
                spawn,
                shape,
                ..desc
            }),
            Err(Failure::InvalidSpawn(_))
        ));
    }
    assert!(profile.world().get::<TopDownPose2d>(desc.actor).is_none());
    assert_eq!(profile.scene_mut().camera_mut().position, [17.0, -2.0]);
    let _player = profile.spawn_top_down(desc).unwrap();
}

#[test]
fn same_entity_id_does_not_authorize_another_profile_or_a_second_clock() {
    use TopDownPlayableError2d as Failure;

    let (mut first, desc) = setup(BALL);
    let (mut second, other_desc) = setup(CAPSULE);
    assert_eq!(desc.actor, other_desc.actor);
    let mut a = first.spawn_top_down(desc).unwrap();
    let b = second.spawn_top_down(other_desc).unwrap();
    let next = first.world_mut().spawn_empty().id();
    assert!(matches!(
        first.spawn_top_down(TopDownPlayableDesc2d {
            actor: next,
            ..desc
        }),
        Err(Failure::AlreadyBound)
    ));
    let half = Duration::from_nanos(8_333_333);
    assert!(matches!(
        a.step(&mut second, half),
        Err(Failure::WrongProfile)
    ));
    assert_eq!(a.step(&mut first, half).unwrap(), TopDownFrame2d::default());
    assert_eq!(b.pose(&second).unwrap().position, other_desc.spawn);
    first
        .world_mut()
        .entity_mut(desc.actor)
        .remove::<TopDownPose2d>();
    assert!(matches!(
        a.step(&mut first, TICK),
        Err(Failure::MissingActor(_))
    ));
    drop(a);
    let replacement = first.spawn_top_down(desc).unwrap();
    first.world_mut().despawn(desc.actor);
    assert!(matches!(
        replacement.pose(&first),
        Err(Failure::MissingActor(_))
    ));
    drop(replacement);
    assert!(matches!(
        first.spawn_top_down(desc),
        Err(Failure::MissingActor(_))
    ));
}

#[test]
fn no_hidden_debt_or_partial_step_after_a_slide_exhausts_its_budget() {
    use yuyib_physics::TopDownMoveError2d;

    let (mut profile, mut desc) = setup(BALL);
    desc.speed = 12.0;
    desc.motion.max_iterations = 1;
    let mut player = profile.spawn_top_down(desc).unwrap();
    let world = player.dynamics_mut();
    world
        .insert_fixed_cuboid([0.625, 0.0], [0.125, 8.0])
        .unwrap();
    let marker = world.insert_dynamic_ball([0.0, -15.0], 0.1).unwrap();
    world.set_linear_velocity(marker, [0.0, 6.0]).unwrap();
    player.set_external_move_axis([1.0, 1.0]).unwrap();
    let error = player
        .step(&mut profile, Duration::from_millis(100))
        .unwrap_err();
    let TopDownPlayableError2d::Motion { source, completed } = error else {
        panic!("{error}");
    };
    assert_eq!(source, TopDownMoveError2d::IterationLimit { limit: 1 });
    assert_eq!(completed.ticks.len(), 1);
    let position = completed.ticks[0].position;
    assert_eq!(player.pose(&profile).unwrap().position, position);
    assert_eq!(player.dynamics().translation(player.body()), Some(position));
    assert_eq!(profile.scene_mut().camera_mut().position, position);
    assert!((player.dynamics().translation(marker).unwrap()[1] + 14.9).abs() < 0.0001);
    player.clear_external_move_axis();
    assert_eq!(
        player.step(&mut profile, Duration::ZERO).unwrap(),
        TopDownFrame2d::default()
    );
    assert_eq!(player.step(&mut profile, TICK).unwrap().ticks.len(), 1);
}

#[test]
fn node_and_candidate_failures_leave_actor_and_world_unmoved() {
    use yuyib_physics::{ShapeCastError2d, TopDownMoveError2d};

    for (nodes, candidates, expected) in [
        (1, 256, ShapeCastError2d::NodeLimit { limit: 1 }),
        (128, 1, ShapeCastError2d::CandidateLimit { limit: 1 }),
    ] {
        let (mut profile, mut desc) = setup(CAPSULE);
        desc.motion.max_nodes = nodes;
        desc.motion.max_candidates = candidates;
        let mut player = profile.spawn_top_down(desc).unwrap();
        let world = player.dynamics_mut();
        let marker = world.insert_dynamic_ball([1.0, -5.0], 0.1).unwrap();
        world.set_linear_velocity(marker, [1.0, 0.0]).unwrap();
        world.insert_fixed_cuboid([0.4, 0.0], [0.1, 0.1]).unwrap();
        player.set_external_move_axis([1.0, 0.0]).unwrap();
        let error = player.step(&mut profile, TICK).unwrap_err();
        let TopDownPlayableError2d::Motion { source, completed } = error else {
            panic!("{error}");
        };
        assert_eq!(source, TopDownMoveError2d::Cast(expected));
        assert_eq!(completed, TopDownFrame2d::default());
        assert_eq!(player.pose(&profile).unwrap().position, desc.spawn);
        assert_eq!(player.dynamics().translation(marker), Some([1.0, -5.0]));
    }
}

#[test]
fn overlap_is_reported_only_on_movement_and_opening_the_wall_releases_both_shapes() {
    for shape in [BALL, CAPSULE] {
        let (mut profile, desc) = setup(shape);
        let mut player = profile.spawn_top_down(desc).unwrap();
        let wall = player
            .dynamics_mut()
            .insert_fixed_cuboid([0.3, 0.0], [0.2, 1.0])
            .unwrap();
        let idle = player.step(&mut profile, TICK).unwrap();
        assert_eq!(idle.ticks[0].status, TopDownMoveStatus2d::Idle);
        player.set_external_move_axis([1.0, 0.0]).unwrap();
        let blocked = player.step(&mut profile, TICK).unwrap();
        assert_eq!(blocked.ticks[0].status, TopDownMoveStatus2d::InitialOverlap);
        assert_eq!(blocked.ticks[0].hits[0].body, wall);
        assert_eq!(player.pose(&profile).unwrap().position, desc.spawn);
        player
            .dynamics_mut()
            .set_translation(wall, [0.3, 5.0])
            .unwrap();
        let pass = player.step(&mut profile, TICK).unwrap();
        assert_eq!(pass.ticks[0].status, TopDownMoveStatus2d::Free);
        assert!(pass.ticks[0].position[0] > 0.09);
    }
}

#[test]
fn groups_and_sensors_reach_the_cast_and_slide_can_be_disabled() {
    for include_sensors in [false, true] {
        let (mut profile, mut desc) = setup(CAPSULE);
        desc.speed = 600.0;
        desc.groups = CollisionGroups2d::new(1, 2);
        desc.motion.include_sensors = include_sensors;
        desc.motion.slide = false;
        let mut player = profile.spawn_top_down(desc).unwrap();
        let world = player.dynamics_mut();
        let ignored = world.insert_fixed_cuboid([0.5, 0.0], [0.1, 10.0]).unwrap();
        world
            .set_collision_groups(ignored, CollisionGroups2d::new(4, 1))
            .unwrap();
        let sensor = world
            .insert_trigger_cuboid([1.5, 0.0], [0.1, 10.0])
            .unwrap();
        let wall = world.insert_fixed_cuboid([4.5, 0.0], [0.1, 10.0]).unwrap();
        player.set_external_move_axis([1.0, 1.0]).unwrap();
        let frame = player.step(&mut profile, TICK).unwrap();
        let tick = &frame.ticks[0];
        assert_eq!(tick.status, TopDownMoveStatus2d::Stopped);
        assert_eq!(tick.hits.len(), 1);
        assert_eq!(
            tick.hits[0].body,
            if include_sensors { sensor } else { wall }
        );
        assert_eq!(tick.hits[0].is_sensor, include_sensors);
        assert!((tick.position[0] - tick.position[1]).abs() < 0.001);
    }
}

#[test]
fn stick_focus_and_catch_up_do_not_disturb_fixed_camera() {
    let (mut profile, mut desc) = setup(BALL);
    let fixed = [-43.0, 6.0];
    profile.scene_mut().camera_mut().position = fixed;
    desc.camera = CameraFollow2d::disabled();
    let mut player = profile.spawn_top_down(desc).unwrap();
    player.set_external_move_axis([0.5, 0.0]).unwrap();
    assert!(matches!(
        player.set_external_move_axis([f32::NAN, 1.0]),
        Err(TopDownPlayableError2d::InvalidAxis)
    ));
    let half = player.step(&mut profile, TICK).unwrap();
    assert!((half.ticks[0].translation[0] - 0.05).abs() < 1e-6);
    player.set_external_move_axis([-2.0, 1.0]).unwrap();
    let frame = player.step(&mut profile, Duration::MAX).unwrap();
    assert!(frame.catch_up_limit_reached);
    assert_eq!(frame.ticks.len(), 8);
    for tick in frame.ticks {
        let [dx, dy] = tick.translation;
        assert!((dx.hypot(dy) - 0.1).abs() < 1e-6);
        assert!((dx + dy).abs() < 1e-6);
    }
    player.handle_window_event(&WindowEvent::Focused(false));
    assert_eq!(
        player.step(&mut profile, Duration::ZERO).unwrap(),
        TopDownFrame2d::default()
    );
    let idle = player.step(&mut profile, TICK).unwrap();
    assert_eq!(idle.ticks[0].status, TopDownMoveStatus2d::Idle);
    assert_eq!(profile.scene_mut().camera_mut().position, fixed);
}

#[test]
fn a_moving_body_can_enter_and_leave_the_actor_while_overlap_blocks_the_motor() {
    let (mut profile, mut desc) = setup(BALL);
    desc.camera = desc.camera.with_look_ahead_scale(0.5);
    let mut player = profile.spawn_top_down(desc).unwrap();
    let barrier = player
        .dynamics_mut()
        .insert_kinematic_position_ball([1.0, 0.0], 0.25)
        .unwrap();
    player
        .dynamics_mut()
        .set_next_kinematic_translation(barrier, [0.35, 0.0])
        .unwrap();
    player.set_external_move_axis([1.0, 0.0]).unwrap();
    let advance = player.step(&mut profile, TICK).unwrap();
    assert_eq!(advance.ticks[0].status, TopDownMoveStatus2d::Free);
    assert!((profile.scene_mut().camera_mut().position[0] - 3.1).abs() < 0.001);

    player
        .dynamics_mut()
        .set_next_kinematic_translation(barrier, [1.0, 0.0])
        .unwrap();
    let blocked = player.step(&mut profile, TICK).unwrap();
    assert_eq!(blocked.ticks[0].status, TopDownMoveStatus2d::InitialOverlap);
    assert_eq!(blocked.ticks[0].hits[0].body, barrier);
    assert_eq!(
        profile.scene_mut().camera_mut().position,
        advance.ticks[0].position
    );
    assert_eq!(player.dynamics().translation(barrier), Some([1.0, 0.0]));
    let pass = player.step(&mut profile, TICK).unwrap();
    assert_eq!(pass.ticks[0].status, TopDownMoveStatus2d::Free);
    assert!((pass.ticks[0].position[0] - 0.2).abs() < 0.001);
}

#[test]
fn one_second_partitioned_by_frame_timestamps_never_loses_the_last_tick() {
    for fps in [24, 30, 60, 75, 90, 120, 125, 144, 165, 240] {
        let (mut profile, desc) = setup(BALL);
        let mut player = profile.spawn_top_down(desc).unwrap();
        let mut last = Duration::ZERO;
        let mut ticks = 0;
        for i in 1..=fps {
            let time = Duration::from_secs_f64(f64::from(i) / f64::from(fps));
            let frame = player
                .step(&mut profile, time.checked_sub(last).unwrap())
                .unwrap();
            ticks += frame.ticks.len();
            last = time;
        }
        assert_eq!(ticks, 60, "{fps} fps");
    }
}

#[test]
fn short_frames_keep_their_remainder_and_nominal_rates_stay_in_phase() {
    let (mut profile, desc) = setup(BALL);
    let mut player = profile.spawn_top_down(desc).unwrap();
    assert_eq!(player.drain_ticks(Duration::from_micros(16_666)), 0);
    for _ in 0..500 {
        assert_eq!(player.drain_ticks(Duration::from_nanos(1)), 0);
    }
    assert_eq!(player.drain_ticks(Duration::from_nanos(167)), 1);
    assert_eq!(player.drain_ticks(Duration::MAX), MAX_TICKS);
    for fps in [24_u32, 30, 48, 60, 120, 125, 240] {
        let mut last = Duration::ZERO;
        let mut total = 0;
        for i in 1..=60 * fps {
            let time = Duration::from_secs_f64(f64::from(i) / f64::from(fps));
            total += player.drain_ticks(time.checked_sub(last).unwrap());
            if i % fps == 0 {
                assert_eq!(total, 60 * (i / fps), "{fps} fps");
            }
            last = time;
        }
        assert_eq!(player.rounding, NANOS_PER_SECOND / 2, "{fps} fps");
        assert_eq!(player.drain_ticks(Duration::from_millis(1)), 0);
        assert_eq!(player.drain_ticks(Duration::MAX), MAX_TICKS);
    }
    for fps in [30_u32, 120] {
        let delta = Duration::from_secs_f64(1.0 / f64::from(fps));
        for _ in 0..60 {
            let ticks: u32 = (0..fps).map(|_| player.drain_ticks(delta)).sum();
            assert_eq!(ticks, 60);
        }
    }
}
