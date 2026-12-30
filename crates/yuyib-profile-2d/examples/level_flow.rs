//! Many 2D start cells, one exit. Run with `cargo run -p yuyib-profile-2d --release --example level_flow`.
#![forbid(unsafe_code)]

use std::{error::Error, hint::black_box, time::Instant};
use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
use yuyib_profile_2d::{LevelCell2d, LevelNav2d, LevelNavError2d};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SIDE: u32 = 128;
const LEVELS: [&str; 4] = ["lower", "service", "hall", "upper"];
const BUDGET: usize = 65_536;
const GOAL: LevelCell2d<'static> = LevelCell2d::new("upper", [124, 124]);

fn make_floor(door: u32) -> Result<TileNavGrid2d> {
    let mut walls = vec![false; (SIDE * SIDE) as usize];
    for y in 0..SIDE {
        walls[(y * SIDE + 64) as usize] = y != door;
    }
    let mask = TileCollision2d::new([SIDE; 2], walls)?;
    Ok(TileNavGrid2d::from_collision([SIDE; 2], &mask)?)
}

fn network(grids: &[TileNavGrid2d]) -> Result<LevelNav2d<'_>> {
    let mut nav = LevelNav2d::default();
    for (&level, grid) in LEVELS.iter().zip(grids) {
        nav.add_level(level, grid)?;
    }
    for pair in LEVELS.windows(2) {
        nav.connect(
            LevelCell2d::new(pair[0], [120, 90]),
            LevelCell2d::new(pair[1], [7, 15]),
        )?;
    }
    Ok(nav)
}

fn update_routes(nav: &LevelNav2d<'_>, source: LevelCell2d<'_>) -> Result<()> {
    let mut field = nav.flow_to(GOAL, BUDGET)?;
    let original = field.path_from(source)?.ok_or("missing route")?;
    let blocked = LevelCell2d::new("lower", [28, 32]);
    let door = LevelCell2d::new("upper", [64, 95]);
    let start = Instant::now();
    let mut touched = 0;
    for closed in [true, false].into_iter().cycle().take(1024) {
        let changed = field.update_obstacles(&[(blocked, closed)], 32)?;
        assert!(!changed.rebuilt);
        touched += changed.touched;
        black_box(field.next_cell(source)?);
    }
    let elapsed = start.elapsed();
    assert_eq!(
        field.path_from(source)?.as_deref(),
        Some(original.as_slice())
    );
    assert_eq!(field.obstacle_count(), 0);
    assert!(matches!(
        field.update_obstacles(&[(door, true)], 32),
        Err(LevelNavError2d::SearchLimit)
    ));
    assert_eq!(
        field.path_from(source)?.as_deref(),
        Some(original.as_slice())
    );
    let start = Instant::now();
    let shut = field.update_obstacles(&[(door, true)], BUDGET)?;
    let close = start.elapsed();
    let reachable = field.reachable_cells();
    assert_eq!(reachable, 63 * 128);
    assert_eq!(field.distance(source)?, None);
    let start = Instant::now();
    let opened = field.update_obstacles(&[(door, false)], BUDGET)?;
    let reopen = start.elapsed();
    assert_eq!(field.path_from(source)?, Some(original));
    assert!(shut.rebuilt && opened.rebuilt);
    assert_eq!(shut.distances_changed, opened.distances_changed);
    println!(
        "local_edits=1024 touched={touched} repair_us={} closed_reachable={reachable} changed={} close_us={} reopen_us={}",
        elapsed.as_micros(),
        shut.distances_changed,
        close.as_micros(),
        reopen.as_micros()
    );
    Ok(())
}

fn main() -> Result<()> {
    let floors = [
        make_floor(32)?,
        make_floor(80)?,
        make_floor(3)?,
        make_floor(95)?,
    ];
    let nav = network(&floors)?;
    let start = Instant::now();
    let flow = nav.flow_to(GOAL, BUDGET)?;
    let built = start.elapsed();
    let visited = flow.reachable_cells();
    assert_eq!(visited, BUDGET - 4 * 127);
    assert!(matches!(
        nav.flow_to(GOAL, visited - 1),
        Err(LevelNavError2d::SearchLimit)
    ));
    let sources: Vec<_> = LEVELS
        .iter()
        .flat_map(|&id| (0..256).map(move |i| LevelCell2d::new(id, [i % 32, (i / 32) * 15])))
        .collect();
    let mut expected = 0;
    for &source in sources.iter().step_by(128) {
        let path = nav
            .find_path(source, GOAL, BUDGET)?
            .ok_or("example route blocked")?;
        assert_eq!(flow.distance(source)?, Some(path.len() - 1));
        assert_eq!(flow.next_cell(source)?, path.get(1).copied());
        assert_eq!(flow.path_from(source)?.as_deref(), Some(path.as_slice()));
        expected += 1;
    }
    let first = flow.path_from(sources[0])?.ok_or("missing route")?;
    let transfers = first
        .windows(2)
        .filter(|pair| pair[0].level != pair[1].level)
        .count();
    assert_eq!(transfers, 3);
    assert_eq!(nav.flow_to(sources[0], BUDGET)?.distance(GOAL)?, None);
    let start = Instant::now();
    let mut queries = 0;
    for _ in 0..64 {
        for &source in &sources {
            let next = flow.next_cell(black_box(source))?.ok_or("missing move")?;
            black_box(next);
            queries += 1;
        }
    }
    let elapsed = start.elapsed();
    println!(
        "reachable={visited} agents={} transfers={transfers} checked_paths={expected}",
        sources.len()
    );
    println!(
        "build_us={} queries={queries} next_cells_us={}",
        built.as_micros(),
        elapsed.as_micros()
    );
    update_routes(&nav, LevelCell2d::new("lower", [0, 32]))
}
