//! Проверка проёма сразу после правки активного этажа.
//! `cargo run --release -p yuyib-game-2d --features rapier2d --example shape_cast_2d`

#[cfg(not(feature = "rapier2d"))]
fn main() -> std::process::ExitCode {
    eprintln!("Для примера shape_cast_2d включите --features rapier2d");
    std::process::ExitCode::from(2)
}

#[cfg(feature = "rapier2d")]
#[path = "shape_cast_2d/measure.rs"]
mod measure;

#[cfg(feature = "rapier2d")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    check_doors(true)
}

#[cfg(feature = "rapier2d")]
fn check_doors(benchmark: bool) -> Result<(), Box<dyn std::error::Error>> {
    use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
    use yuyib_assets::Assets;
    use yuyib_game_2d::{TileLevel2d, TileLevels2d, TileMapComposer2d, TileRapier2d, TileStamp2d};
    use yuyib_physics::{
        CastShape2d, CollisionGroups2d, DynamicsBackend2d, DynamicsWorldConfig2d,
        RapierDynamicsWorld2d, Ray2d, ShapeCastOptions2d, Vec2,
    };

    let mut textures = Assets::new();
    let size = TextureSize::new(8, 6)?;
    let handle = textures.insert(Texture::new(size));
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    let origin = [-1035.25, -775.5];
    let cell = [2.0, 1.5];
    let solid = TileStamp2d::filled(0, true);
    let (map, collision) = TileMapComposer2d::new([1024; 2], cell, vec![region])?
        .stamp([0, 0, 1024, 1024], |x, y| {
            (x == 512 || (x % 8 == 4 && y % 8 == 4)).then_some(solid)
        })?
        .build()?;
    let mut levels = TileLevels2d::default();
    levels.insert(TileLevel2d {
        id: "A".into(),
        name: "A".into(),
        map: map.with_position(origin),
        collision,
    })?;
    let (map, collision) = TileMapComposer2d::new([8; 2], cell, vec![region])?.build()?;
    levels.insert(TileLevel2d {
        id: "B".into(),
        name: "B".into(),
        map,
        collision,
    })?;
    levels.activate("A")?;

    let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz())?;
    let mut walls = TileRapier2d::default();
    walls.sync_active(&mut world, &levels)?;
    assert_eq!(walls.collider_count(), 16_384 + 32);
    let x = origin[0] + 512.0 * cell[0];
    let start = Vec2::new(x - 4.0, origin[1] + 512.5 * cell[1]);
    let ray = Ray2d::new(start, Vec2::new(7.0, 0.0))?;
    let capsule = CastShape2d::CapsuleY {
        half_height: 1.0,
        radius: 0.5,
    };
    let small = CastShape2d::Circle { radius: 0.5 };
    let large = CastShape2d::Circle { radius: 1.0 };
    let own = world.insert_kinematic_position_capsule([start.x, start.y], 1.0, 0.5)?;
    let options = ShapeCastOptions2d {
        ignored: Some(own),
        max_candidates: 4,
        ..Default::default()
    };
    let cast = |w: &RapierDynamicsWorld2d, shape| w.cast_shape(ray, shape, 10.0, options);
    let closed = cast(&world, capsule)?.hit.ok_or("нет стены")?;
    assert!((closed.distance - 3.5).abs() < 0.0002);
    assert!((closed.point.x - x).abs() < 0.0002);
    assert!(closed.normal.x < -0.999);

    // Высота проёма 1,5. Луч и малый круг проходят, большой круг и капсула задевают стену.
    let mut edit = levels.edit()?;
    edit.paint([512, 512], TileStamp2d::empty())?;
    let change = edit.commit()?;
    assert_eq!(
        walls
            .apply_changes(&mut world, &levels, &change)?
            .updated_chunks,
        1
    );
    assert!(
        world
            .raycast(ray, 10.0, 4, CollisionGroups2d::all(), Some(own), false)?
            .is_none()
    );
    assert!(cast(&world, small)?.hit.is_none());
    let corner = cast(&world, large)?.hit.ok_or("нет касания угла")?;
    let expected = 4.0 - (1.0_f32 - 0.75 * 0.75).sqrt();
    assert!((corner.distance - expected).abs() < 0.0002);
    let narrow = cast(&world, capsule)?;
    let blocked = narrow.hit.ok_or("капсула прошла узкую дверь")?;
    assert!((blocked.distance - 3.5).abs() < 0.0002);
    println!(
        "gap=1.5 ray=clear circle_r0.5=clear circle_r1={:.5} capsule={:.5} candidates={} tested={}",
        corner.distance, blocked.distance, narrow.candidates, narrow.tested
    );

    // Высота 4,5. Две изменившиеся клетки находятся в соседних чанках.
    let mut edit = levels.edit()?;
    edit.fill_rect([512, 511, 1, 3], TileStamp2d::empty())?;
    let change = edit.commit()?;
    let patch = walls.apply_changes(&mut world, &levels, &change)?;
    assert_eq!((patch.updated_chunks, patch.scanned_cells), (2, 2048));
    for shape in [small, large, capsule] {
        assert!(cast(&world, shape)?.hit.is_none());
    }
    let undo = levels.undo()?.ok_or("нет отмены")?;
    walls.apply_changes(&mut world, &levels, &undo)?;
    let previous = cast(&world, capsule)?.hit.ok_or("нет стены после отмены")?;
    assert!((previous.distance - blocked.distance).abs() < 0.0002);
    let again = levels.redo()?.ok_or("нет повтора")?;
    walls.apply_changes(&mut world, &levels, &again)?;
    assert!(cast(&world, capsule)?.hit.is_none());
    assert_eq!(world.translation(own), Some([start.x, start.y]));
    println!(
        "gap=4.5 clear, undo blocked, redo clear, changed_chunks={}",
        patch.updated_chunks
    );

    world.step(None)?;
    assert!(cast(&world, capsule)?.hit.is_none());
    if benchmark {
        measure::run(&world, origin, cell)?;
    }
    let undo = levels.undo()?.ok_or("нет узкого прохода")?;
    walls.apply_changes(&mut world, &levels, &undo)?;
    levels.activate("B")?;
    walls.sync_active(&mut world, &levels)?;
    let empty = cast(&world, capsule)?;
    assert_eq!((empty.candidates, empty.tested, empty.hit), (1, 0, None));
    levels.activate("A")?;
    walls.sync_active(&mut world, &levels)?;
    let restored = cast(&world, capsule)?;
    assert!(restored.hit.is_some());
    assert_eq!((restored.candidates, restored.tested), (3, 2));
    assert!(restored.visited_nodes < 1024);
    walls.release(&mut world)?;
    assert!(cast(&world, capsule)?.hit.is_none());
    assert_eq!((world.body_count(), world.collider_count()), (1, 1));
    println!(
        "A blocked, B clear, A blocked ({} nodes), release clear",
        restored.visited_nodes
    );
    Ok(())
}

#[cfg(all(test, feature = "rapier2d"))]
#[test]
fn live_clearance_after_edits_undo_redo_and_floor_switch() -> Result<(), Box<dyn std::error::Error>>
{
    check_doors(false)
}
