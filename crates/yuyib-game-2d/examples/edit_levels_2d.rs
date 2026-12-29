//! Два пересекающихся уровня, один компонент ECS, независимая отмена правок.
//! `cargo run -p yuyib-game-2d --example edit_levels_2d`

use std::error::Error;

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{
    TileChunkConfig2d, TileCollisionLimits, TileLevel2d, TileLevels2d, TileMapComposer2d,
    TileStamp2d, TileViewport2d, extract_tile_collisions_2d, extract_tiles_chunked_2d,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut textures = Assets::new();
    let size = TextureSize::new(16, 8)?;
    let handle = textures.insert(Texture::new(size));
    let tile = TextureSize::new(8, 8)?;
    let atlas = vec![
        TextureRegion::new(handle, size, PixelPoint::default(), tile)?,
        TextureRegion::new(handle, size, PixelPoint { x: 8, y: 0 }, tile)?,
    ];
    let mut levels = TileLevels2d::default();
    for (id, origin, grid, step) in [
        ("west", [-32.0, 0.0], [8, 4], 16.0),
        ("east", [0.0, 0.0], [5, 3], 8.0),
    ] {
        let (map, collision) = TileMapComposer2d::new(grid, [step; 2], atlas.clone())?.build()?;
        levels.insert(TileLevel2d {
            id: id.into(),
            name: "Зал".into(),
            map: map.with_position(origin),
            collision,
        })?;
    }

    let point = levels.activate_at("west", [40.0, 8.0])?;
    assert_eq!(point, [8.0, 8.0]);
    assert_eq!(levels.visible_at(point).count(), 2);

    let mut world = World::new();
    let entity = world.spawn(levels).id();
    let chunks = TileChunkConfig2d::new([2, 2], 32)?;
    let viewport = TileViewport2d::new([-32.0, 0.0], [128.0, 64.0])?;
    let check = |world: &mut World, draws, solids| -> Result<(), Box<dyn Error>> {
        let tiles = extract_tiles_chunked_2d(world, viewport, chunks)?;
        let collisions = extract_tile_collisions_2d(world, TileCollisionLimits::default())?;
        assert_eq!((tiles.len(), collisions.len()), (draws, solids));
        assert!(collisions.iter().all(|rect| rect.entity == entity));
        Ok(())
    };

    let changes = {
        let mut levels = world
            .get_mut::<TileLevels2d>(entity)
            .ok_or("missing levels")?;
        let mut edit = levels.edit()?;
        let wall = TileStamp2d::filled(1, true);
        edit.fill_rect([3, 0, 1, 4], wall)?;
        edit.flood_fill([0, 1], TileStamp2d::filled(0, false))?;
        edit.paint_world(point, wall)?;
        edit.stamp([0, 2, 2, 1], |x, _, old| {
            (x == 0).then_some(TileStamp2d { solid: true, ..old })
        })?;
        edit.commit()?
    };
    assert_eq!(changes.cells().len(), 16);
    assert_eq!(changes.chunks(chunks).count(), 4);
    check(&mut world, 16, 6)?;

    {
        let mut levels = world
            .get_mut::<TileLevels2d>(entity)
            .ok_or("missing levels")?;
        levels.activate("east")?;
        let mut edit = levels.edit()?;
        edit.paint_world(
            point,
            TileStamp2d {
                tile: None,
                solid: true,
            },
        )?;
        let patch = edit.commit()?;
        assert_eq!(patch.cells().next().ok_or("missing change")?.cell, [1, 1]);
    }
    check(&mut world, 0, 1)?;
    {
        let mut levels = world
            .get_mut::<TileLevels2d>(entity)
            .ok_or("missing levels")?;
        levels.activate("west")?;
        let undo = levels.undo()?.ok_or("missing west history")?;
        assert_eq!(undo.level_id, "west");
        assert_eq!(undo.cells().len(), 16);
    }
    check(&mut world, 0, 0)?;
    world
        .get_mut::<TileLevels2d>(entity)
        .ok_or("missing levels")?
        .redo()?
        .ok_or("missing redo")?;
    check(&mut world, 16, 6)?;
    world
        .get_mut::<TileLevels2d>(entity)
        .ok_or("missing levels")?
        .set_visible("west", false)?;
    check(&mut world, 0, 0)?;
    world
        .get_mut::<TileLevels2d>(entity)
        .ok_or("missing levels")?
        .activate("east")?;
    check(&mut world, 0, 1)?;
    println!("16 изменённых клеток, 4 чанка. Отмена, повтор и смена уровня проверены.");
    Ok(())
}
