//! Кругу нужен более широкий проход, чем точке. Правки активного этажа и бюджеты.
//! `cargo run --release --locked -p yuyib-game-2d --example circle_nav_2d`

use std::{error::Error, hint::black_box, time::Instant};

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::{
    TileLevel2d, TileLevels2d, TileMapComposer2d, TileNavGrid2d, TileNavLimits2d, TileNavOutcome2d,
    TileNavSearch2d, TileNavUpdateError2d, TileStamp2d,
};

const START: [u32; 2] = [8, 512];
const GOAL: [u32; 2] = [1015, 512];
const NODES: usize = 32_768;
const CHECKS: usize = 2_000_000;
const WALL: TileStamp2d = TileStamp2d {
    tile: None,
    solid: true,
};

fn main() -> Result<(), Box<dyn Error>> {
    let mut textures = Assets::new();
    let size = TextureSize::new(8, 8)?;
    let handle = textures.insert(Texture::new(size));
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    let (map, collision) = TileMapComposer2d::new([1024, 1024], [8.0; 2], vec![region])?
        .stamp([0, 508, 1024, 17], |x, y| {
            (matches!(y, 508 | 524) || (x == 512 && !matches!(y, 512 | 519..=521))).then_some(WALL)
        })?
        .build()?;
    let mut levels = TileLevels2d::default();
    levels.insert(TileLevel2d {
        id: "a".into(),
        name: "Этаж".into(),
        map: map.with_position([-4104.0; 2]),
        collision,
    })?;
    levels.activate("a")?;
    let mut nav = TileNavGrid2d::from_active(&levels, TileNavLimits2d::default())?;
    let point = nav.find_path(START, GOAL).ok_or("нет пути для точки")?;
    assert_eq!(point.len(), 1008);
    assert!(point.contains(&[512, 512]));
    println!(
        "1024x1024, точка проходит через узкий проём, {} клеток",
        point.len()
    );

    let small = measure(&nav, 0.49)?;
    assert_eq!(small.outcome, TileNavOutcome2d::Found(vec![START, GOAL]));
    let wide = measure(&nav, 1.0)?;
    assert!(
        matches!(&wide.outcome, TileNavOutcome2d::Found(p) if p.len() > 2 && p.len() < point.len())
    );
    let mut left = CHECKS;
    let stopped = nav.find_path_for_circle(START, GOAL, 1.0, 64, &mut left)?;
    assert_eq!(stopped.outcome, TileNavOutcome2d::BudgetExhausted);
    assert_eq!(stopped.stats.processed, 64);
    assert_eq!(
        nav.find_path_for_circle(START, GOAL, 1.0, NODES, &mut 128),
        Err(TileNavUpdateError2d::CheckLimit { maximum: 128 })
    );

    let query = |nav: &TileNavGrid2d| {
        let mut left = CHECKS;
        nav.find_path_for_circle(START, GOAL, 1.0, NODES, &mut left)
    };
    nav.set_obstacle(7, [512, 520])?;
    nav.set_obstacle(9, [512, 520])?;
    nav.remove_obstacle(7);
    assert_eq!(query(&nav)?.outcome, TileNavOutcome2d::Unreachable);
    nav.remove_obstacle(9);
    assert_eq!(query(&nav)?, wide);

    let mut edit = levels.edit()?;
    edit.paint_world([-4.0, 60.0], WALL)?;
    nav.apply_changes(&edit.commit()?)?;
    assert_eq!(query(&nav)?.outcome, TileNavOutcome2d::Unreachable);
    nav.apply_changes(&levels.undo()?.ok_or("нет правки")?)?;
    assert_eq!(query(&nav)?, wide);
    levels.redo()?;
    nav.sync_active(&levels)?;
    assert_eq!(query(&nav)?.outcome, TileNavOutcome2d::Unreachable);
    println!("Проверены лимиты 64 узла и 128 клеток, два препятствия, закрытие, отмена и повтор");
    Ok(())
}

fn measure(nav: &TileNavGrid2d, radius: f32) -> Result<TileNavSearch2d, Box<dyn Error>> {
    let mut left = CHECKS;
    let expected = nav.find_path_for_circle(START, GOAL, radius, NODES, &mut left)?;
    let TileNavOutcome2d::Found(path) = &expected.outcome else {
        return Err("нет маршрута".into());
    };
    let mut validation = CHECKS;
    for edge in path.windows(2) {
        assert!(nav.is_segment_clear(edge[0], edge[1], radius, &mut validation)?);
    }
    let mut times = Vec::with_capacity(31);
    for i in 0..36 {
        let mut budget = CHECKS;
        let now = Instant::now();
        let route = black_box(nav.find_path_for_circle(START, GOAL, radius, NODES, &mut budget)?);
        let elapsed = now.elapsed();
        assert_eq!(route, expected);
        assert_eq!(budget, left);
        if i >= 5 {
            times.push(elapsed);
        }
    }
    times.sort_unstable();
    println!(
        "r={radius}, {path:?}, узлов {}, пик очереди {}, проверок {}, медиана {:?}, p95 {:?}",
        expected.stats.processed,
        expected.stats.peak_frontier,
        CHECKS - left,
        times[15],
        times[29]
    );
    Ok(expected)
}
