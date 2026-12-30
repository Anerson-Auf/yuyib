//! Запустите сначала с `write actor.ytdc`, затем с `read actor.ytdc`.
#[cfg(not(feature = "character-2d"))]
fn main() -> std::process::ExitCode {
    eprintln!("Добавьте --features character-2d");
    std::process::ExitCode::from(2)
}

#[cfg(feature = "character-2d")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        fs::File,
        io::{Read, Write},
        time::Duration,
    };
    use yuyib_game_2d::Game2dSceneConfig;
    use yuyib_physics::{CastShape2d, CollisionGroups2d};
    use yuyib_profile_2d::{Game2dProfile, TopDownPlayableDesc2d};

    const KEY: u64 = 0x0200_0001;
    let [mode, file]: [std::ffi::OsString; 2] = std::env::args_os()
        .skip(1)
        .collect::<Vec<_>>()
        .try_into()
        .map_err(|_| "write|read <file>")?;
    let make = |fresh| -> Result<_, Box<dyn std::error::Error>> {
        let mut profile = Game2dProfile::new(Game2dSceneConfig::default());
        if fresh {
            profile.world_mut().spawn_empty();
        }
        let actor = profile.world_mut().spawn_empty().id();
        let shape = CastShape2d::CapsuleY {
            half_height: 0.4,
            radius: 0.25,
        };
        let mut desc = TopDownPlayableDesc2d::new(actor, [-3.0, -2.0], shape);
        desc.camera = desc.camera.with_smoothing(0.2).with_look_ahead_scale(0.1);
        let mut player = profile.spawn_top_down(desc)?;
        let world = player.dynamics_mut();
        let wall = world.insert_fixed_cuboid([0.0, 0.0], [0.25, 8.0])?;
        world.set_collision_groups(wall, CollisionGroups2d::new(2, 2))?;
        Ok((profile, player))
    };

    let (mut original, mut a) = make(false)?;
    a.relocate(&mut original, [-2.0, -1.0], CollisionGroups2d::new(2, 2))?;
    a.set_external_move_axis([1.0, 1.0])?;
    let _ = a.step(&mut original, Duration::from_millis(59))?;
    let expected = a.save_checkpoint(&original, KEY)?;
    if mode == "write" {
        File::create_new(file)?.write_all(&expected)?;
        println!("YTDC v1, {} bytes", expected.len());
    } else if mode == "read" {
        let mut bytes = Vec::new();
        File::open(file)?.take(81).read_to_end(&mut bytes)?;
        let (mut restored, mut b) = make(true)?;
        b.restore_checkpoint(&mut restored, KEY, &bytes)?;
        assert_eq!(b.save_checkpoint(&restored, KEY)?, expected);
        b.set_external_move_axis([1.0, 1.0])?;
        let mut contacts = 0;
        for _ in 0..30 {
            let frame = a.step(&mut original, Duration::from_nanos(33_333_333))?;
            contacts += frame.ticks.iter().map(|t| t.hits.len()).sum::<usize>();
            for _ in 0..4 {
                let _ = b.step(&mut restored, Duration::from_nanos(8_333_333))?;
            }
            assert_eq!(
                a.save_checkpoint(&original, KEY)?,
                b.save_checkpoint(&restored, KEY)?
            );
        }
        assert!(contacts > 0);
        println!("30/120 fps, 60 ticks, {contacts} contacts, actor and camera match");
    } else {
        return Err("write|read <file>".into());
    }
    Ok(())
}
