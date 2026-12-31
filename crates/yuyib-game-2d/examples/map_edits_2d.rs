//! Правки карты и поиск пути без окна. Для замеров добавьте `--release` и `-- --bench`.
//! `cargo run --locked -p yuyib-game-2d --example map_edits_2d`
//! Для полного кадра с ожиданием GPU передайте `-- --frames`.

#[path = "map_edits_2d/frames.rs"]
mod frames;

use std::{
    error::Error,
    time::{Duration, Instant},
};

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::{
    TileChanges2d, TileChunkConfig2d, TileLevel2d, TileLevels2d, TileMapComposer2d, TileNavGrid2d,
    TileNavLimits2d, TileNavOutcome2d, TileNavSearch2d, TileNavSync2d, TileStamp2d,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const GRID: [u32; 2] = [128, 64];
const START: [u32; 2] = [16, 32];
const GOAL: [u32; 2] = [112, 32];
const GATE: [u32; 2] = [48, 32];
const STRIP: [u32; 4] = [64, 0, 32, GRID[1]];
const FLOOR: TileStamp2d = TileStamp2d::filled(0, false);
const WALL: TileStamp2d = TileStamp2d::filled(1, true);
const NODE_LIMIT: usize = 32_768;

fn make_levels() -> Result<TileLevels2d> {
    let mut textures = Assets::new();
    let size = TextureSize::new(16, 8)?;
    let handle = textures.insert(Texture::new(size));
    let tile = TextureSize::new(8, 8)?;
    let region = |x| TextureRegion::new(handle, size, PixelPoint { x, y: 0 }, tile);
    levels_from_regions(vec![region(0)?, region(8)?])
}

fn levels_from_regions(regions: Vec<TextureRegion>) -> Result<TileLevels2d> {
    // В перегородке два прохода. Нижний добавляет к маршруту 8 шагов в каждую сторону.
    let (map, collision) = TileMapComposer2d::new(GRID, [8.0; 2], regions)?
        .stamp([GATE[0], 0, 1, GRID[1]], |_, y| {
            (y != GATE[1] && y != GATE[1] + 8).then_some(WALL)
        })?
        .build()?;
    let mut levels = TileLevels2d::default();
    levels.insert(TileLevel2d {
        id: "hall".into(),
        name: "Зал".into(),
        map,
        collision,
    })?;
    levels.activate("hall")?;
    Ok(levels)
}

#[derive(Clone, Copy)]
enum Action {
    Paint([u32; 2], TileStamp2d),
    Fill([u32; 4], TileStamp2d),
    Undo,
    Redo,
}

impl Action {
    fn apply(self, levels: &mut TileLevels2d) -> Result<TileChanges2d> {
        match self {
            Self::Paint(cell, value) => {
                let mut edit = levels.edit()?;
                edit.paint(cell, value)?;
                Ok(edit.commit()?)
            }
            Self::Fill(rect, value) => {
                let mut edit = levels.edit()?;
                edit.fill_rect(rect, value)?;
                Ok(edit.commit()?)
            }
            Self::Undo => Ok(levels.undo()?.ok_or("нечего отменять")?),
            Self::Redo => Ok(levels.redo()?.ok_or("нечего повторять")?),
        }
    }
}

// Ожидаемые длины заданы геометрией карты, независимо от результата A*.
const SERIES: [(&str, Action, Option<usize>); 7] = [
    ("close_gate", Action::Paint(GATE, WALL), Some(112)),
    ("paint_floor", Action::Fill(STRIP, FLOOR), Some(112)),
    ("build_wall", Action::Fill(STRIP, WALL), None),
    ("undo_wall", Action::Undo, Some(112)),
    ("redo_wall", Action::Redo, None),
    (
        "cut_passage",
        Action::Fill([STRIP[0], START[1], STRIP[2], 1], FLOOR),
        Some(112),
    ),
    (
        "open_gate",
        Action::Paint(GATE, TileStamp2d::empty()),
        Some(96),
    ),
];

#[derive(Debug, Eq, PartialEq)]
struct Work {
    examined: usize,
    updated: usize,
    chunks: usize,
    steps: Option<usize>,
    nodes: usize,
}

struct Sample {
    work: Work,
    times: [Duration; 3],
}

fn path_length(outcome: &TileNavOutcome2d) -> Result<Option<usize>> {
    match outcome {
        TileNavOutcome2d::Found(path) => Ok(Some(path.len() - 1)),
        TileNavOutcome2d::Unreachable => Ok(None),
        TileNavOutcome2d::BudgetExhausted => {
            Err("исчерпан бюджет A*, достижимость неизвестна".into())
        }
    }
}

struct Update {
    changes: TileChanges2d,
    sync: TileNavSync2d,
    route: TileNavSearch2d,
    times: [Duration; 3],
}

impl Update {
    fn apply(action: Action, levels: &mut TileLevels2d, nav: &mut TileNavGrid2d) -> Result<Self> {
        let start = Instant::now();
        let changes = action.apply(levels)?;
        let edited = Instant::now();
        let sync = nav.apply_changes(&changes)?;
        let patched = Instant::now();
        let route = nav.find_path_bounded(START, GOAL, NODE_LIMIT)?;
        let searched = Instant::now();
        Ok(Self {
            changes,
            sync,
            route,
            times: [edited - start, patched - edited, searched - patched],
        })
    }

    fn check(
        &self,
        name: &str,
        expected: Option<usize>,
        levels: &TileLevels2d,
        nav: &mut TileNavGrid2d,
    ) -> Result<Work> {
        // Сначала сравниваем весь снимок, чтобы sync_active не мог скрыть пропуск.
        let rebuilt = TileNavGrid2d::from_active(levels, TileNavLimits2d::default())?;
        assert!(
            *nav == rebuilt,
            "сетка расходится с полным пересчётом на шаге {name}"
        );
        assert_eq!(
            self.route,
            rebuilt.find_path_bounded(START, GOAL, NODE_LIMIT)?,
            "{name}"
        );
        assert_eq!(nav.sync_active(levels)?, TileNavSync2d::Unchanged, "{name}");
        let steps = path_length(&self.route.outcome)?;
        assert_eq!(steps, expected, "{name}");
        let examined = self.changes.cells().len();
        let updated = self
            .changes
            .cells()
            .filter(|c| c.before.solid != c.after.solid)
            .count();
        assert_eq!(
            self.sync,
            TileNavSync2d::Patched { examined, updated },
            "{name}"
        );
        let chunks = TileChunkConfig2d::new([16, 16], 8192)?;
        Ok(Work {
            examined,
            updated,
            chunks: self.changes.chunks(chunks).count(),
            steps,
            nodes: self.route.stats.processed,
        })
    }
}

fn replay() -> Result<Vec<Sample>> {
    let mut levels = make_levels()?;
    let mut nav = TileNavGrid2d::from_active(&levels, TileNavLimits2d::default())?;
    let initial = nav.find_path_bounded(START, GOAL, NODE_LIMIT)?;
    assert_eq!(path_length(&initial.outcome)?, Some(96));

    let mut samples = Vec::with_capacity(SERIES.len());
    for (name, action, expected) in SERIES {
        let update = Update::apply(action, &mut levels, &mut nav)?;
        samples.push(Sample {
            work: update.check(name, expected, &levels, &mut nav)?,
            times: update.times,
        });
    }
    Ok(samples)
}

fn percentiles(mut times: Vec<Duration>) -> [u128; 2] {
    times.sort_unstable();
    [50_usize, 95].map(|p| times[(p * times.len()).div_ceil(100) - 1].as_nanos())
}

fn benchmark(reference: &[Sample]) -> Result<()> {
    const WARMUPS: usize = 3;
    const SAMPLES: usize = 31;
    let mut runs = Vec::with_capacity(SAMPLES);
    for i in 0..WARMUPS + SAMPLES {
        let run = replay()?;
        for ((name, _, _), (sample, original)) in SERIES.iter().zip(run.iter().zip(reference)) {
            assert_eq!(sample.work, original.work, "{name}");
        }
        if i >= WARMUPS {
            runs.push(run);
        }
    }
    println!("CPU warmups={WARMUPS} samples={SAMPLES}");
    for (index, (name, _, _)) in SERIES.iter().enumerate() {
        for (column, stage) in ["edit", "apply_changes", "astar"].into_iter().enumerate() {
            let [p50, p95] = percentiles(runs.iter().map(|run| run[index].times[column]).collect());
            println!("{name} stage={stage} p50_ns={p50} p95_ns={p95}");
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let bench = match args.as_slice() {
        [] => false,
        [arg] if arg == "--check" => false,
        [arg] if arg == "--bench" => true,
        [arg] if arg == "--frames" => return frames::run(),
        _ => return Err("допустимые аргументы map_edits_2d [--check | --bench | --frames]".into()),
    };
    let checked = replay()?;
    println!("grid=128x64 chunk=16x16 initial_steps=96");
    for ((name, _, _), sample) in SERIES.iter().zip(&checked) {
        let Work {
            examined,
            updated,
            chunks,
            steps,
            nodes,
        } = &sample.work;
        let path = steps.map_or_else(|| "blocked".to_string(), |n| n.to_string());
        println!(
            "{name} examined={examined} updated={updated} chunks={chunks} steps={path} nodes={nodes}"
        );
    }
    if bench {
        benchmark(&checked)?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "map_edits_2d/tests.rs"]
mod tests;
