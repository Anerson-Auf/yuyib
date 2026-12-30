//! Два запуска с одним файлом. Для записи требуется новое имя.
//! `cargo run -p yuyib-game-2d --example save_levels_2d -- write target/levels.ytlv`
//! `cargo run -p yuyib-game-2d --example save_levels_2d -- read target/levels.ytlv`

use std::{
    error::Error,
    fs::File,
    io::{Read, Write},
    path::Path,
    time::{Duration, Instant},
};

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{
    TileChunkConfig2d, TileCollisionLimits, TileFlip2d, TileLevel2d, TileLevels2d,
    TileMapComposer2d, TileNavGrid2d, TileNavOutcome2d, TileNavSync2d, TileQueryCache2d,
    TileSaveLimits2d, TileStamp2d, TileViewport2d, extract_tile_collisions_in_2d,
    extract_tiles_chunked_2d,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const REVISION: u64 = 17;
const WALL: TileStamp2d = TileStamp2d::filled(1, true);
const ORIENTATION: TileFlip2d = TileFlip2d {
    horizontal: false,
    vertical: true,
    diagonal: true,
};

fn edit_floors(levels: &mut TileLevels2d) -> Result<()> {
    levels.activate("lower")?;
    let mut lower = levels.edit()?;
    lower.fill_rect([480, 480, 64, 64], WALL)?;
    lower.commit()?;
    levels.set_visible("lower", false)?;
    levels.activate("upper")?;
    let mut upper = levels.edit()?;
    upper.fill_rect([480, 480, 64, 64], TileStamp2d::filled(0, false))?;
    upper.paint_world([-4.0, -4.0], WALL)?;
    upper.set_flip([511, 511], ORIENTATION)?;
    upper.paint(
        [510, 511],
        TileStamp2d {
            tile: None,
            solid: true,
        },
    )?;
    upper.commit()?;
    Ok(())
}

fn read_levels(path: &Path, levels: TileLevels2d, wall: TextureRegion, limit: usize) -> Result<()> {
    let source = File::open(path)?;
    if !source.metadata()?.is_file() {
        return Err("нужен обычный файл".into());
    }
    let mut bytes = Vec::new();
    source
        .take((limit as u64).saturating_add(1))
        .read_to_end(&mut bytes)?;
    let mut nav = TileNavGrid2d::from_active(&levels, Default::default())?;
    let (start_cell, goal) = ([509, 511], [512, 511]);
    assert_eq!(nav.find_path(start_cell, goal).unwrap().len(), 4);
    let mut world = World::new();
    let id = world.spawn((levels, TileQueryCache2d::default())).id();
    let view = TileViewport2d::new([-32.0; 2], [32.0; 2])?;
    let tiles =
        |world: &mut World| extract_tiles_chunked_2d(world, view, TileChunkConfig2d::default());
    let walls = |world: &mut World| {
        extract_tile_collisions_in_2d(world, view, TileCollisionLimits::default())
    };
    assert!(tiles(&mut world)?.is_empty());
    let elapsed = {
        let mut levels = world.get_mut::<TileLevels2d>(id).ok_or("нет уровней")?;
        let start = Instant::now();
        levels.restore_edits(&bytes)?;
        let elapsed = start.elapsed();
        assert_eq!(levels.save_edits()?, bytes);
        assert_eq!(
            nav.sync_active(&levels)?,
            TileNavSync2d::Patched {
                examined: 4096,
                updated: 2
            }
        );
        // Сохранение вернуло две стены, одна из них без изображения.
        let route = nav.find_path_active(&levels, start_cell, goal, 32)?;
        assert!(matches!(route.outcome, TileNavOutcome2d::Found(path) if path.len() == 6));
        assert!(levels.undo()?.is_none() && levels.redo()?.is_none());
        let active = levels.active().ok_or("не выбран этаж")?;
        assert_eq!(active.id, "upper");
        assert_eq!(active.sample([-4.0; 2]).unwrap().stamp, WALL);
        assert!(!levels.get("lower").unwrap().map.visible);
        elapsed
    };
    let draws = tiles(&mut world)?;
    assert_eq!(draws.len(), 15);
    let last = draws.draws().last().unwrap();
    assert_eq!(last.region, wall);
    assert_eq!(
        (last.size, last.rotation_radians),
        ORIENTATION.to_draw_size_rotation([8.0; 2])
    );
    assert_eq!(walls(&mut world)?.len(), 2);
    let stats = world.get::<TileQueryCache2d>(id).unwrap().stats();
    assert_eq!((stats.rebuilds, stats.patched_cells), (1, 4096));
    {
        let mut levels = world.get_mut::<TileLevels2d>(id).ok_or("нет уровней")?;
        levels.set_visible("lower", true)?;
        levels.activate("lower")?;
        assert_eq!(
            nav.find_path_active(&levels, start_cell, goal, 32)?.outcome,
            TileNavOutcome2d::Unreachable
        );
        assert_eq!(nav.level_id(), Some("lower"));
    }
    assert_eq!(walls(&mut world)?.len(), 16);
    assert_eq!(tiles(&mut world)?.len(), 16);
    println!(
        "Восстановление {} мкс, проверены два этажа, кэш и обход стен",
        elapsed.as_micros()
    );
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let [mode, file] = args.as_slice() else {
        return Err("укажите write или read и путь к файлу".into());
    };
    let read = match mode.to_str() {
        Some("read") => true,
        Some("write") => false,
        _ => return Err("неизвестный режим".into()),
    };
    let mut textures = Assets::new();
    let size = TextureSize::new(16, 8)?;
    if read {
        // При повторном запуске другой ресурс занимает первый слот.
        let _ = textures.insert(Texture::new(size));
    }
    let handle = textures.insert(Texture::new(size));
    let tile = TextureSize::new(8, 8)?;
    let region = |x| TextureRegion::new(handle, size, PixelPoint { x, y: 0 }, tile);
    let regions = vec![region(0)?, region(8)?];
    let limits = TileSaveLimits2d::default();
    let mut levels = TileLevels2d::with_saves(REVISION, Default::default(), limits);
    let mut registration = Duration::ZERO;
    let ids = if read {
        ["upper", "lower"]
    } else {
        ["lower", "upper"]
    };
    for id in ids {
        let (map, collision) =
            TileMapComposer2d::new([1024, 1024], [8.0; 2], regions.clone())?.build()?;
        let start = Instant::now();
        levels.insert(TileLevel2d {
            id: id.into(),
            name: "Этаж".into(),
            map: map.with_position([-4096.0; 2]),
            collision,
        })?;
        registration += start.elapsed();
    }
    println!(
        "Регистрация 2097152 клеток за {} мкс",
        registration.as_micros()
    );
    if read {
        levels.activate("upper")?;
        return read_levels(Path::new(file), levels, regions[1], limits.max_bytes);
    }
    let base_size = levels.save_edits()?.len();
    edit_floors(&mut levels)?;
    let start = Instant::now();
    let bytes = levels.save_edits()?;
    let elapsed = start.elapsed();
    assert_eq!(bytes.len(), base_size + 8192 * 9);
    let mut destination = File::create_new(file)?;
    destination.write_all(&bytes)?;
    destination.sync_all()?;
    println!(
        "Кодирование {} мкс, 8192 клетки, {} байт",
        elapsed.as_micros(),
        bytes.len()
    );
    Ok(())
}
