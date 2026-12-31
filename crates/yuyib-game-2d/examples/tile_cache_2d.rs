//! Сравнение выборки тайлов и движения с полным обходом без окна.
//! `cargo run --locked -p yuyib-game-2d --example tile_cache_2d`

use std::{error::Error, hint::black_box, time::Instant};

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{
    TileChunkConfig2d, TileCollisionLimits, TileKinematicAabbLimits2d, TileLevel2d, TileLevels2d,
    TileMapComposer2d, TileQueryCache2d, TileStamp2d, TileViewport2d,
    build_tile_static_colliders_2d, extract_tile_collisions_2d, extract_tile_collisions_in_2d,
    extract_tiles_chunked_2d, resolve_kinematic_tilemap_aabb_2d,
};
use yuyib_physics::{Aabb2d, Vec2};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn measure<T>(repeats: u32, mut run: impl FnMut() -> Result<T>) -> Result<f64> {
    black_box(run()?);
    let start = Instant::now();
    for _ in 0..repeats {
        black_box(run()?);
    }
    Ok(start.elapsed().as_secs_f64() * 1_000_000.0 / f64::from(repeats))
}

fn main() -> Result<()> {
    let mut textures = Assets::new();
    let size = TextureSize::new(8, 8)?;
    let handle = textures.insert(Texture::new(size));
    let tile = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    let wall = TileStamp2d::filled(0, true);
    let (map, collision) = TileMapComposer2d::new([2048, 1024], [1.0; 2], vec![tile])?
        .stamp([0, 0, 2048, 1024], |x, y| {
            (x % 64 == 4 && y % 64 == 31).then_some(wall)
        })?
        .build()?;
    let mut levels = TileLevels2d::default();
    levels.insert(TileLevel2d {
        id: "west".into(),
        name: "Запад".into(),
        map: map.with_position([-1024.0, -512.0]),
        collision,
    })?;
    levels.activate("west")?;
    let mut edit = levels.edit()?;
    edit.paint_world([4.5, -0.5], wall)?;
    edit.commit()?;

    let mut world = World::new();
    let id = world.spawn(levels).id();
    let view = TileViewport2d::new([-512.0, -256.0], [1024.0, 512.0])?;
    let center = Vec2::new(-0.5, -0.5);
    let shape = Aabb2d::new(Vec2::new(0.25, 0.25))?;
    let delta = Vec2::new(12.0, 0.0);
    let query = |world: &mut World| -> Result<_> {
        let tiles = extract_tiles_chunked_2d(world, view, TileChunkConfig2d::default())?;
        let nearby = extract_tile_collisions_in_2d(world, view, TileCollisionLimits::default())?;
        let movement = resolve_kinematic_tilemap_aabb_2d(
            world,
            center,
            shape,
            delta,
            TileKinematicAabbLimits2d::default(),
        )?;
        Ok((tiles, nearby, movement))
    };
    let expected = query(&mut world)?;
    assert_eq!(expected.2.contacts().len(), 1);
    let all = extract_tile_collisions_2d(&mut world, TileCollisionLimits::default())?;
    let scan = measure(8, || query(&mut world))?;

    // Индекс можно построить при загрузке, до первого шага симуляции.
    let mut cache = TileQueryCache2d::default();
    let active = world
        .get::<TileLevels2d>(id)
        .and_then(TileLevels2d::active)
        .ok_or("missing map")?;
    let start = Instant::now();
    cache.rebuild(&active.map, Some(&active.collision))?;
    let build = start.elapsed().as_secs_f64() * 1_000.0;
    world.entity_mut(id).insert(cache);
    assert_eq!(query(&mut world)?, expected);
    let work = world
        .get::<TileQueryCache2d>(id)
        .ok_or("missing cache")?
        .stats();
    assert_eq!(work.indexed_cells, 2048 * 1024);
    assert_eq!(work.visited_cells, 129 + 129 + 1);
    let indexed = measure(128, || query(&mut world))?;

    // Для собственного решателя достаточно ограничить выборку областью интереса.
    let bounds = TileViewport2d::new([-1.0, -1.0], [14.0, 1.0])?;
    let nearby = extract_tile_collisions_in_2d(
        &mut world,
        bounds,
        TileCollisionLimits { max_rectangles: 1 },
    )?;
    let colliders = build_tile_static_colliders_2d(&nearby, TileKinematicAabbLimits2d::new(1)?)?;
    assert_eq!(colliders[0].source(), expected.2.contacts()[0].tile);

    let changed = {
        let mut levels = world.get_mut::<TileLevels2d>(id).ok_or("missing levels")?;
        let mut edit = levels.edit()?;
        edit.paint_world([4.5, -0.5], TileStamp2d::empty())?;
        edit.commit()?
    };
    world
        .get_mut::<TileQueryCache2d>(id)
        .ok_or("missing cache")?
        .apply_changes(&changed)?;
    assert!(query(&mut world)?.2.contacts().is_empty());
    world
        .get_mut::<TileLevels2d>(id)
        .ok_or("missing levels")?
        .undo()?
        .ok_or("nothing to undo")?;
    assert_eq!(query(&mut world)?, expected);
    world
        .get_mut::<TileLevels2d>(id)
        .ok_or("missing levels")?
        .redo()?
        .ok_or("nothing to redo")?;
    assert!(query(&mut world)?.2.contacts().is_empty());
    let stats = world
        .get::<TileQueryCache2d>(id)
        .ok_or("missing cache")?
        .stats();
    assert_eq!((stats.rebuilds, stats.patched_cells), (1, 3));
    println!(
        "{} клеток, {} стен, {} видимых плиток, 1 кандидат движения",
        work.indexed_cells,
        all.len(),
        expected.0.len()
    );
    println!(
        "За запрос проверено {} блоков, извлечено {} клеток",
        work.visited_chunks, work.visited_cells
    );
    println!("Построение {build:.3} мс, без индекса {scan:.2} мкс, с индексом {indexed:.2} мкс");
    Ok(())
}
