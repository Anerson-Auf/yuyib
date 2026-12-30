//! Движение сверху, смена положения стены и стоимость фиксированного такта.
//! `cargo run -p yuyib-profile-2d --features character-2d --example top_down_profile_2d --release`

#[cfg(not(feature = "character-2d"))]
fn main() -> std::process::ExitCode {
    eprintln!("Добавьте --features character-2d");
    std::process::ExitCode::from(2)
}

#[cfg(feature = "character-2d")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::time::Duration;

    use yuyib_game_2d::Game2dSceneConfig;
    use yuyib_physics::{CastShape2d, TopDownMoveStatus2d};
    use yuyib_profile_2d::{CameraFollow2d, Game2dProfile, TopDownPlayableDesc2d};

    for shape in [
        CastShape2d::Circle { radius: 0.25 },
        CastShape2d::CapsuleY {
            half_height: 0.5,
            radius: 0.25,
        },
    ] {
        let mut reference = None;
        for fps in [30_u32, 120] {
            let mut profile = Game2dProfile::new(Game2dSceneConfig::default());
            let actor = profile.world_mut().spawn_empty().id();
            let mut desc = TopDownPlayableDesc2d::new(actor, [-1.0, -2.0], shape);
            desc.camera = CameraFollow2d::new()
                .with_smoothing(0.1)
                .with_look_ahead_scale(0.15);
            let mut player = profile.spawn_top_down(desc)?;
            let wall = player
                .dynamics_mut()
                .insert_fixed_cuboid([0.0, 0.0], [0.25, 6.0])?;
            let frame = Duration::from_secs_f64(1.0 / f64::from(fps));
            let mut trace = Vec::new();
            for (axis, expected) in [
                ([1.0, 1.0], TopDownMoveStatus2d::Slid),
                ([1.0, 0.0], TopDownMoveStatus2d::Stopped),
                ([0.0, 0.0], TopDownMoveStatus2d::Idle),
                ([1.0, 0.0], TopDownMoveStatus2d::Free),
            ] {
                if expected == TopDownMoveStatus2d::Free {
                    player.dynamics_mut().set_translation(wall, [0.0, 12.0])?;
                }
                player.set_external_move_axis(axis)?;
                for _ in 0..fps / 2 {
                    trace.extend(player.step(&mut profile, frame)?.ticks);
                }
                assert_eq!(trace.last().unwrap().status, expected);
            }
            let pose = player.pose(&profile)?;
            let camera = profile.scene_mut().camera_mut().position;
            assert_eq!(trace.len(), 120);
            assert!(pose.position[0] > 2.4);
            let hits = trace.iter().map(|tick| tick.hits.len()).sum::<usize>();
            println!(
                "{shape:?} {fps} fps, 120 ticks, {hits} contacts, center {:?}, camera {camera:?}",
                pose.position
            );
            let state = (trace, pose, camera);
            if let Some(first) = reference {
                assert_eq!(first, state);
            }
            reference = Some(state);
        }
        measure(shape)?;
    }
    Ok(())
}

#[cfg(feature = "character-2d")]
fn measure(shape: yuyib_physics::CastShape2d) -> Result<(), Box<dyn std::error::Error>> {
    use std::time::{Duration, Instant};

    use yuyib_game_2d::Game2dSceneConfig;
    use yuyib_physics::TopDownMoveStatus2d;
    use yuyib_profile_2d::{Game2dProfile, TopDownPlayableDesc2d};

    let mut profile = Game2dProfile::new(Game2dSceneConfig::default());
    let actor = profile.world_mut().spawn_empty().id();
    let mut player = profile.spawn_top_down(TopDownPlayableDesc2d::new(actor, [0.0; 2], shape))?;
    let world = player.dynamics_mut();
    world.insert_fixed_cuboid([1.0, 0.0], [0.25, 8.0])?;
    for y in 0..64_u16 {
        for x in 0..64_u16 {
            world.insert_fixed_cuboid(
                [32.0 + 2.0 * f32::from(x), 2.0 * f32::from(y) - 64.0],
                [0.5; 2],
            )?;
        }
    }

    let mut samples = Vec::with_capacity(1024);
    let mut max_candidates = 0;
    for i in 0..(128 + 1024) {
        let vertical = if (i / 32) % 2 == 0 { 1.0 } else { -1.0 };
        player.set_external_move_axis([1.0, vertical])?;
        let start = Instant::now();
        let frame = player.step(&mut profile, Duration::from_nanos(16_666_667))?;
        let elapsed = start.elapsed();
        if i >= 128 {
            assert_eq!(frame.ticks.len(), 1);
            let tick = &frame.ticks[0];
            assert_eq!(tick.status, TopDownMoveStatus2d::Slid);
            max_candidates = max_candidates.max(tick.candidates);
            samples.push(elapsed);
        }
    }
    samples.sort_unstable();
    println!(
        "4097 fixed, 128 warmup, {} ticks, step median {:?}, p95 {:?}, max candidates {max_candidates}",
        samples.len(),
        samples[samples.len() / 2],
        samples[samples.len() * 95 / 100]
    );
    Ok(())
}
