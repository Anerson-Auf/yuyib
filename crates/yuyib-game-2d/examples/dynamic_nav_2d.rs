//! Редкие правки большой карты, пересекающиеся препятствия и точный лимит A*.
//! `cargo run --locked --release -p yuyib-game-2d --example dynamic_nav_2d`

use std::{error::Error, hint::black_box, time::Instant};

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::{
    TileLevel2d, TileLevels2d, TileMapComposer2d, TileNavGrid2d, TileNavLimits2d, TileNavOutcome2d,
    TileNavSync2d, TileStamp2d,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut textures = Assets::new();
    let size = TextureSize::new(8, 8)?;
    let handle = textures.insert(Texture::new(size));
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    let wall = TileStamp2d {
        tile: None,
        solid: true,
    };
    let (map, collision) = TileMapComposer2d::new([1024, 1024], [8.0; 2], vec![region])?
        .stamp([478, 508, 69, 9], |x, y| {
            (matches!(x, 478 | 512 | 546) || matches!(y, 508 | 516)).then_some(wall)
        })?
        .build()?;
    let mut levels = TileLevels2d::with_saves(11, Default::default(), Default::default());
    levels.insert(TileLevel2d {
        id: "upper".into(),
        name: "Этаж".into(),
        map: map.with_position([-4104.0; 2]),
        collision,
    })?;
    levels.activate("upper")?;
    let limits = TileNavLimits2d {
        max_cells: 1024 * 1024,
        max_obstacles: 2,
    };
    let mut nav = TileNavGrid2d::from_active(&levels, limits)?;
    let distant = nav.find_path_bounded([0, 0], [1023, 1023], 128)?;
    assert_eq!(distant.outcome, TileNavOutcome2d::BudgetExhausted);
    assert_eq!(distant.stats.processed, 128);
    assert!(distant.stats.discovered <= 1 + 4 * distant.stats.processed);
    let (start, gap, goal) = ([480, 512], [512, 512], [544, 512]);
    let mut edit = levels.edit()?;
    edit.paint_world([-4.0, -4.0], TileStamp2d::empty())?;
    let changed = edit.commit()?;
    nav.apply_changes(&changed)?;
    let stopped = nav.find_path_bounded(start, goal, 64)?;
    assert_eq!(stopped.outcome, TileNavOutcome2d::BudgetExhausted);
    let route = nav.find_path_bounded(start, goal, 65)?;
    assert!(
        matches!(route.outcome, TileNavOutcome2d::Found(path) if path.len() == 65 && path.contains(&gap))
    );
    nav.set_obstacle(1, gap)?;
    nav.set_obstacle(2, gap)?;
    nav.remove_obstacle(1);
    let blocked = nav.find_path_bounded(start, goal, 2048)?;
    assert_eq!(blocked.outcome, TileNavOutcome2d::Unreachable);
    nav.remove_obstacle(2);
    levels.undo()?.ok_or("нет правки")?;
    assert_eq!(
        nav.find_path_active(&levels, start, goal, 2048)?.outcome,
        TileNavOutcome2d::Unreachable
    );
    levels.redo()?.ok_or("нет повтора")?;
    nav.sync_active(&levels)?;
    assert!(nav.is_walkable(gap));
    let original = levels.save_edits()?;

    // Измеряем обработку готовых изменений отдельно от работы кисти.
    let mut operations = Vec::new();
    for i in 0..4096 {
        let mut edit = levels.edit()?;
        edit.paint([i % 256, (i / 256) * 61], wall)?;
        operations.push(edit.commit()?);
    }
    let clock = Instant::now();
    for operation in &operations {
        assert_eq!(
            nav.apply_changes(black_box(operation))?,
            TileNavSync2d::Patched {
                examined: 1,
                updated: 1
            }
        );
    }
    let patches = clock.elapsed();
    assert_eq!(nav.sync_active(&levels)?, TileNavSync2d::Unchanged);
    let clock = Instant::now();
    for _ in 0..32 {
        black_box(TileNavGrid2d::from_active(black_box(&levels), limits)?);
    }
    let build = clock.elapsed() / 32;
    let active = levels.active().ok_or("не выбран этаж")?;
    for (i, &solid) in active.collision.solid().iter().enumerate() {
        assert_eq!(
            nav.is_walkable([(i % 1024) as u32, (i / 1024) as u32]),
            !solid
        );
    }
    levels.restore_edits(&original)?;
    assert_eq!(
        nav.sync_active(&levels)?,
        TileNavSync2d::Patched {
            examined: 4096,
            updated: 4096
        }
    );
    assert!(nav.is_walkable([0, 0]) && nav.is_walkable(gap));

    println!(
        "1024 x 1024, полное построение {} мкс, 4096 одиночных правок {} мкс",
        build.as_micros(),
        patches.as_micros()
    );
    println!(
        "Узлы A* при остановке {}, на пути {}, при закрытом проходе {}",
        stopped.stats.processed, route.stats.processed, blocked.stats.processed
    );
    println!(
        "Поиск по диагонали карты, обработано {} узлов, открыто {} клеток, пик очереди {}",
        distant.stats.processed, distant.stats.discovered, distant.stats.peak_frontier
    );
    Ok(())
}
