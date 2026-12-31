//! Независимая сверка публичных запросов с геометрией всех стен и обходом в ширину.

use std::collections::VecDeque;

use yuyib_game_2d::{TileCollision2d, TileNavGrid2d, TileNavOutcome2d};

type Cell = [u32; 2];

fn intersects_box(a: [f64; 2], b: [f64; 2], lo: [f64; 2], hi: [f64; 2]) -> bool {
    let (mut enter, mut exit) = (0.0_f64, 1.0_f64);
    for i in 0..2 {
        let v = b[i] - a[i];
        if v == 0.0 {
            if a[i] < lo[i] || a[i] > hi[i] {
                return false;
            }
        } else {
            let from = (lo[i] - a[i]) / v;
            let to = (hi[i] - a[i]) / v;
            enter = enter.max(from.min(to));
            exit = exit.min(from.max(to));
        }
    }
    enter <= exit
}

// Расширенная стена состоит из двух прямоугольников и четырёх кругов.
// Координаты отсчитываются от границ клеток, перебираются все стены карты.
fn clear(size: Cell, walls: &[Cell], a: Cell, b: Cell, radius: f32) -> bool {
    let center = |p: Cell| p.map(|x| f64::from(x) + 0.5);
    let (a, b, radius) = (center(a), center(b), f64::from(radius));
    for i in 0..2 {
        if a[i].min(b[i]) <= radius || a[i].max(b[i]) + radius >= f64::from(size[i]) {
            return false;
        }
    }
    let dx = b[0] - a[0];
    let dy = b[1] - a[1];
    let length2 = dx * dx + dy * dy;
    for cell in walls {
        let [x, y] = cell.map(f64::from);
        if intersects_box(a, b, [x - radius, y], [x + 1.0 + radius, y + 1.0])
            || intersects_box(a, b, [x, y - radius], [x + 1.0, y + 1.0 + radius])
        {
            return false;
        }
        for corner_x in [x, x + 1.0] {
            for corner_y in [y, y + 1.0] {
                let fraction = if length2 == 0.0 {
                    0.0
                } else {
                    (((corner_x - a[0]) * dx + (corner_y - a[1]) * dy) / length2).clamp(0.0, 1.0)
                };
                let distance2 = (a[0] + fraction * dx - corner_x).powi(2)
                    + (a[1] + fraction * dy - corner_y).powi(2);
                if distance2 <= radius * radius + 1e-12 {
                    return false;
                }
            }
        }
    }
    true
}

#[test]
fn every_segment_on_a_small_grid_matches_rounded_boxes() {
    let size = [10, 9];
    let mask = TileCollision2d::new(size, vec![false; 90]).unwrap();
    let mut nav = TileNavGrid2d::from_collision(size, &mask).unwrap();
    let cells = (2..7)
        .flat_map(|y| (2..8).map(move |x| [x, y]))
        .collect::<Vec<_>>();
    let mut compared = 0;
    for wall in (0..9).flat_map(|y| (0..10).map(move |x| [x, y])) {
        nav.set_obstacle(17, wall).unwrap();
        for &a in &cells {
            for &b in &cells {
                for r in [
                    0.0,
                    0.12,
                    0.5_f32.next_down(),
                    0.5,
                    0.6,
                    0.71,
                    1.0,
                    1.5,
                    2.2,
                ] {
                    let actual = nav.is_segment_clear(a, b, r, &mut 90).unwrap();
                    assert_eq!(
                        actual,
                        clear(size, &[wall], a, b, r),
                        "{a:?} {b:?} {r} {wall:?}"
                    );
                    compared += 1;
                }
            }
        }
    }
    assert_eq!(compared, 729_000);
}

fn reachable(size: Cell, walls: &[Cell], start: Cell, goal: Cell, r: f32) -> bool {
    if !clear(size, walls, start, start, r) || !clear(size, walls, goal, goal, r) {
        return false;
    }
    let mut queue = VecDeque::from([start]);
    let index = |[x, y]: Cell| (y * size[0] + x) as usize;
    let mut seen = vec![false; (size[0] * size[1]) as usize];
    seen[index(start)] = true;
    while let Some(p) = queue.pop_front() {
        if p == goal {
            return true;
        }
        for x in p[0].saturating_sub(1)..=(p[0] + 1).min(size[0] - 1) {
            for y in p[1].saturating_sub(1)..=(p[1] + 1).min(size[1] - 1) {
                let next = [x, y];
                if !seen[index(next)] && clear(size, walls, p, next, r) {
                    seen[index(next)] = true;
                    queue.push_back(next);
                }
            }
        }
    }
    false
}

#[test]
fn paths_match_bfs_and_every_shortcut_stays_clear_with_overlapping_obstacles() {
    let mut seed = 0xe9f3_8b4e_u32;
    let mut random = |bound: u32| {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (seed >> 8) % bound
    };
    let (mut direct, mut detours, mut blocked) = (0, 0, 0);
    for size @ [width, height] in [[7, 9], [13, 11], [17, 7], [8, 15]] {
        for density in [3, 10, 19, 32] {
            let mask = (0..width * height)
                .map(|_| random(100) < density)
                .collect::<Vec<_>>();
            let fixed = (0..width * height)
                .filter(|&i| mask[i as usize])
                .map(|i| [i % width, i / width])
                .collect::<Vec<_>>();
            let mut nav =
                TileNavGrid2d::from_collision(size, &TileCollision2d::new(size, mask).unwrap())
                    .unwrap();
            for run in 0..48 {
                let mut walls = fixed.clone();
                let mut cell = || [1 + random(width - 2), 1 + random(height - 2)];
                let (a, b) = (cell(), cell());
                let first = cell();
                for (id, p) in [first, if run % 2 == 0 { first } else { cell() }, cell()]
                    .into_iter()
                    .enumerate()
                {
                    nav.set_obstacle(id as u64, p).unwrap();
                    walls.push(p);
                }
                let radius = [0.0, 0.13, 0.49, 0.5, 0.65, 0.71, 1.0, 1.3][run % 8];
                let visible = clear(size, &walls, a, b, radius);
                assert_eq!(
                    nav.is_segment_clear(a, b, radius, &mut 1000).unwrap(),
                    visible
                );
                let exists = visible || reachable(size, &walls, a, b, radius);
                let query = || {
                    let mut left = 200_000;
                    let result = nav
                        .find_path_for_circle(a, b, radius, 2000, &mut left)
                        .unwrap();
                    (result, left)
                };
                let result = query();
                assert_eq!(result, query());
                let stats = result.0.stats;
                assert!(stats.discovered <= 1 + 8 * stats.processed);
                assert!(stats.peak_frontier <= 1 + 7 * stats.processed);
                match result.0.outcome {
                    TileNavOutcome2d::Found(path) if exists => {
                        assert_eq!(path.first(), Some(&a));
                        assert_eq!(path.last(), Some(&b));
                        for edge in path.windows(2) {
                            assert_ne!(edge[0], edge[1]);
                            assert!(clear(size, &walls, edge[0], edge[1], radius));
                        }
                        for turn in path.windows(3) {
                            assert!(
                                !clear(size, &walls, turn[0], turn[2], radius),
                                "redundant waypoint {turn:?} in {path:?} at r={radius}, {walls:?}"
                            );
                        }
                        if visible {
                            direct += 1;
                            assert_eq!(stats.processed, 0);
                            assert_eq!(path.len(), if a == b { 1 } else { 2 });
                        } else {
                            detours += 1;
                            assert!(path.len() > 2);
                        }
                    }
                    TileNavOutcome2d::Unreachable if !exists => blocked += 1,
                    other => panic!("BFS mismatch {a:?} {b:?} {radius} {walls:?} {other:?}"),
                }
            }
        }
    }
    assert_eq!(direct + detours + blocked, 768);
    assert!(direct > 40 && detours > 40 && blocked > 100);
}

#[test]
fn long_segments_visit_a_band_and_share_a_caller_budget() {
    let size = [1024; 2];
    let collision = TileCollision2d::new(size, vec![false; 1024 * 1024]).unwrap();
    let mut nav = TileNavGrid2d::from_collision(size, &collision).unwrap();
    let mut left = 5 * 1024 + 1024;
    assert!(
        nav.is_segment_clear([0, 0], [1023, 1023], 0.49, &mut left)
            .unwrap()
    );
    assert!(left >= 1024);
    assert!(
        nav.is_segment_clear([12, 0], [12, 1023], 0.49, &mut left)
            .unwrap()
    );
    assert!(left < 10);
    nav.set_obstacle(17, [512, 511]).unwrap();
    assert!(
        !nav.is_segment_clear([0, 0], [1023, 1023], 0.0, &mut 3072)
            .unwrap()
    );
}

#[test]
fn hard_limits_hold_even_for_unlimited_callers() {
    // Снимок из исходной маски допускает площадь больше лимита компоновщика.
    let size = [4097; 2];
    let mask = TileCollision2d::new(size, vec![false; 4097 * 4097]).unwrap();
    let nav = TileNavGrid2d::from_collision(size, &mask).unwrap();
    let mut left = usize::MAX;
    assert_eq!(
        nav.is_segment_clear([2048; 2], [2048; 2], 2048.0, &mut left),
        Err(yuyib_game_2d::TileNavUpdateError2d::CheckLimit {
            maximum: TileNavGrid2d::MAX_CIRCLE_CHECKS,
        })
    );
    assert_eq!(usize::MAX - left, TileNavGrid2d::MAX_CIRCLE_CHECKS);

    let mut solid = vec![false; 1024 * 1024];
    for row in solid.chunks_mut(1024) {
        row[512] = true;
    }
    let mask = TileCollision2d::new([1024; 2], solid).unwrap();
    let nav = TileNavGrid2d::from_collision([1024; 2], &mask).unwrap();
    let limited = nav
        .find_path_for_circle([1, 512], [1022, 512], 0.1, usize::MAX, &mut left)
        .unwrap();
    assert_eq!(limited.outcome, TileNavOutcome2d::BudgetExhausted);
    assert_eq!(limited.stats.processed, TileNavGrid2d::MAX_CIRCLE_NODES);
    assert!(limited.stats.discovered <= 1 + 8 * limited.stats.processed);
    assert!(limited.stats.peak_frontier <= 1 + 7 * limited.stats.processed);
}
