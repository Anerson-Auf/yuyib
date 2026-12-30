//! cargo run --release -p yuyib-game-2d --features rapier2d --example rapier_tiles_2d

use std::{error::Error, time::Instant};

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::{TileLevel2d, TileLevels2d, TileMapComposer2d, TileRapier2d, TileStamp2d};
use yuyib_physics::{
    CharacterMoveConfig2d, CollisionGroups2d, DynamicsBackend2d, DynamicsWorldConfig2d,
    RapierDynamicsWorld2d, Ray2d, Vec2,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut textures = Assets::new();
    let size = TextureSize::new(8, 8)?;
    let handle = textures.insert(Texture::new(size));
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    let wall = TileStamp2d::filled(0, true);
    let (map, collision) = TileMapComposer2d::new([1024; 2], [2.0, 1.5], vec![region])?
        .stamp([0, 0, 1024, 1024], |_, y| (y % 32 == 31).then_some(wall))?
        .build()?;
    let mut levels = TileLevels2d::default();
    levels.insert(TileLevel2d {
        id: "A".into(),
        name: "A".into(),
        map: map.with_position([-1024.0, -768.0]),
        collision,
    })?;
    let (map, collision) = TileMapComposer2d::new([8; 2], [2.0, 1.5], vec![region])?.build()?;
    levels.insert(TileLevel2d {
        id: "B".into(),
        name: "B".into(),
        map,
        collision,
    })?;
    levels.activate("A")?;

    let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz())?;
    let ball = world.insert_dynamic_ball([-10.0, 6.0], 0.25)?;
    // Скорость выше порога сна Rapier. За 1152 шага при 60 Гц шар пройдёт 19,2.
    world.set_linear_velocity(ball, [1.0, 0.0])?;
    let start = [-3.0, 0.75];
    let actor = world.insert_kinematic_position_cuboid(start, [0.25; 2])?;
    let mut walls = TileRapier2d::default();
    let timer = Instant::now();
    let full = walls.sync_active(&mut world, &levels)?;
    let elapsed = timer.elapsed();
    assert_eq!(
        (full.scanned_cells, full.updated_chunks),
        (1024 * 1024, 1024)
    );
    assert_eq!(walls.collider_count(), 1024);
    println!(
        "full {elapsed:?}, 32768 solid cells -> {} rectangles",
        walls.collider_count()
    );

    let ray = Ray2d::new(Vec2::new(-2.0, 0.75), Vec2::new(1.0, 0.0))?;
    let distance = |world: &RapierDynamicsWorld2d| {
        world
            .raycast(ray, 5.0, 8, CollisionGroups2d::all(), Some(actor), false)
            .map(|hit| hit.map(|(_, distance, _)| distance))
    };
    let walk = |world: &mut RapierDynamicsWorld2d| {
        world.move_kinematic_character(
            actor,
            [6.0, 0.0],
            1.0 / 60.0,
            CharacterMoveConfig2d::default(),
        )
    };
    let mut edit = levels.edit()?;
    edit.paint([512, 512], wall)?;
    let change = edit.commit()?;
    let patch = walls.apply_changes(&mut world, &levels, &change)?;
    assert_eq!((patch.scanned_cells, patch.updated_chunks), (1024, 1));
    assert_eq!(distance(&world)?, Some(2.0));
    let blocked = walk(&mut world)?.translation[0];
    assert!((2.7..2.76).contains(&blocked));
    world.set_translation(actor, start)?;

    let mut edit = levels.edit()?;
    edit.paint([512, 512], TileStamp2d::empty())?;
    edit.commit()?;
    walls.sync_active(&mut world, &levels)?;
    assert_eq!(distance(&world)?, None);
    let free = walk(&mut world)?.translation[0];
    assert!((free - 6.0).abs() < 1.0e-5);
    println!("ray 2 -> clear, travel {blocked:.3} -> {free:.3}");

    // Замеряем только синхронизацию, отдельно от истории, запросов и шага Rapier.
    let mut samples = Vec::new();
    for i in 0..(128 + 1024) {
        let solid = i % 2 == 0;
        let delta = if solid {
            levels.undo()?
        } else {
            levels.redo()?
        }
        .expect("edit");
        let timer = Instant::now();
        let report = walls.apply_changes(&mut world, &levels, &delta)?;
        let elapsed = timer.elapsed();
        if i >= 128 {
            samples.push(elapsed);
        }
        assert_eq!((report.updated_chunks, report.scanned_cells), (1, 1024));
        assert_eq!(distance(&world)?, solid.then_some(2.0));
        assert_eq!(world.body_count(), 1026);
        assert_eq!(world.collider_count(), 1026 + usize::from(solid));
        world.step(None)?;
    }
    samples.sort_unstable();
    println!(
        "1024 local updates after 128 warmups, median {:?}, p95 {:?}, {} bodies, {} colliders",
        samples[511],
        samples[972],
        world.body_count(),
        world.collider_count()
    );
    let pos = world.translation(ball).expect("live ball");
    assert!((pos[0] - 9.2).abs() < 0.01, "pos {pos:?}");
    levels.activate("B")?;
    walls.sync_active(&mut world, &levels)?;
    assert_eq!(world.body_count(), 2);
    levels.activate("A")?;
    walls.sync_active(&mut world, &levels)?;
    assert_eq!(world.body_count(), 1026);
    walls.release(&mut world)?;
    assert_eq!((world.body_count(), world.collider_count()), (2, 2));
    assert_eq!(world.translation(ball), Some(pos));
    assert_eq!(world.linear_velocity(ball), Some([1.0, 0.0]));
    println!("A -> B -> A -> release, ball {pos:?}, velocity [1, 0]");
    Ok(())
}
