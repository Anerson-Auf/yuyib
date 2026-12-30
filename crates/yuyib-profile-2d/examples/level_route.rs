//! Cross a blocked floor by taking stairs down, then a one-way lift up.
//! Add `--bench` to time local routes on two 1024 by 1024 levels.
use std::{env, error::Error, hint::black_box, time::Instant};
use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};
use yuyib_profile_2d::{LevelCell2d, LevelNav2d, LevelNavError2d};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn grid(size: [u32; 2], walls: Vec<bool>) -> Result<TileNavGrid2d> {
    Ok(TileNavGrid2d::from_collision(
        size,
        &TileCollision2d::new(size, walls)?,
    )?)
}

fn main() -> Result<()> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [flag] if flag == "--bench" => return bench(),
        [] => {}
        _ => return Err("usage: level_route [--bench]".into()),
    }
    let hall = grid([7, 3], (0..21).map(|i| i % 7 == 3).collect())?;
    let tunnel = grid([4, 1], vec![false; 4])?;
    let top = |x| LevelCell2d::new("hall", [x, 1]);
    let lower = |x| LevelCell2d::new("tunnel", [x, 0]);

    let mut network = LevelNav2d::default();
    network.add_level("hall", &hall)?;
    network.add_level("tunnel", &tunnel)?;
    network.connect_both(top(2), lower(0))?;
    network.connect(lower(3), top(4))?;
    let path = network.find_path(top(0), top(6), 25)?.ok_or("no path")?;
    assert_eq!(path.len() - 1, 9);
    assert_eq!(network.find_path(top(6), top(0), 25)?, None);
    assert_eq!(
        network.find_path(top(0), top(6), 3),
        Err(LevelNavError2d::SearchLimit)
    );
    for at in path {
        println!("{} ({}, {})", at.level, at.cell[0], at.cell[1]);
    }
    println!("9 steps, reverse blocked, low budget reported separately");
    Ok(())
}

fn bench() -> Result<()> {
    let first = grid([1024; 2], vec![false; 1024 * 1024])?;
    let second = grid([1024; 2], vec![false; 1024 * 1024])?;
    let mut network = LevelNav2d::default();
    network.add_level("A", &first)?;
    network.add_level("B", &second)?;
    let start = LevelCell2d::new("A", [505, 512]);
    let goal = LevelCell2d::new("B", [530, 512]);
    network.connect_both(
        LevelCell2d::new("A", [512; 2]),
        LevelCell2d::new("B", [512; 2]),
    )?;
    let mut timings = Vec::new();
    for i in 0..110 {
        let began = Instant::now();
        let path = black_box(network.find_path(start, goal, 4096)?).ok_or("no route")?;
        let elapsed = began.elapsed();
        assert_eq!(path.len(), 27);
        if i >= 10 {
            timings.push(elapsed);
        }
    }
    timings.sort_unstable();
    println!(
        "2 levels of 1024 x 1024, 26 steps, 4096 cell budget, 100 searches, p50 {:?}, p95 {:?}",
        timings[49], timings[94]
    );
    Ok(())
}
