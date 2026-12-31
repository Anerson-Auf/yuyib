use std::collections::VecDeque;

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;

use super::*;
use crate::{TileFlip2d, TileLevel2d, TileStamp2d};

mod circle;
mod nearest;

const WALL: TileStamp2d = TileStamp2d {
    tile: None,
    solid: true,
};
const EMPTY: TileStamp2d = TileStamp2d::empty();

fn level(id: &str, grid: [u32; 2]) -> TileLevel2d {
    let size = TextureSize::new(8, 8).unwrap();
    let mut textures = Assets::new();
    let texture = textures.insert(Texture::new(size));
    let region = TextureRegion::new(texture, size, PixelPoint::default(), size).unwrap();
    let (map, collision) = TileMapComposer2d::new(grid, [8.0; 2], vec![region])
        .unwrap()
        .build()
        .unwrap();
    TileLevel2d {
        id: id.into(),
        name: "Этаж".into(),
        map: map.with_position([-32.0, -8.0]),
        collision,
    }
}

fn selected(grid: [u32; 2]) -> TileLevels2d {
    let mut levels = TileLevels2d::with_saves(11, Default::default(), Default::default());
    levels.insert(level("a", grid)).unwrap();
    levels.activate("a").unwrap();
    levels
}

fn paint(levels: &mut TileLevels2d, cell: [u32; 2], stamp: TileStamp2d) -> TileChanges2d {
    let mut edit = levels.edit().unwrap();
    edit.paint(cell, stamp).unwrap();
    edit.commit().unwrap()
}

#[test]
fn per_query_filter_covers_endpoints_and_leaves_the_grid_untouched() {
    let c = TileCollision2d::new([3, 2], vec![false; 6]).unwrap();
    let grid = TileNavGrid2d::from_collision([3, 2], &c).unwrap();
    let start = [0, 0];
    let end = [2, 0];
    for deny in [start, end] {
        let result = grid
            .find_path_where(start, end, 6, |cell| cell != deny)
            .unwrap();
        assert_eq!(result.outcome, TileNavOutcome2d::Unreachable);
        assert_eq!(result.stats.processed, 0);
    }
    let detour = |cell| cell != [1, 0];
    assert_eq!(
        grid.find_path_where(start, end, 4, detour).unwrap().outcome,
        TileNavOutcome2d::BudgetExhausted
    );
    assert_eq!(
        grid.find_path_where(start, end, 5, detour).unwrap().outcome,
        TileNavOutcome2d::Found(vec![start, [0, 1], [1, 1], [2, 1], end])
    );
    assert_eq!(grid.find_path(start, end).unwrap(), [start, [1, 0], end]);
    assert_eq!(
        grid.find_path_where(start, [3, 0], 5, |_| panic!("validate first")),
        Err(TileNavError2d::OutOfBounds)
    );
}

#[test]
fn finds_path_around_wall() {
    // 3x3 with center solid
    let solid = vec![
        false, false, false, //
        false, true, false, //
        false, false, false,
    ];
    let collision = TileCollision2d::new([3, 3], solid).expect("c");
    let nav = TileNavGrid2d::from_collision([3, 3], &collision).expect("nav");
    let path = nav.find_path([0, 1], [2, 1]).expect("path");
    // Прежний A* при равной оценке выбирал клетку с большим индексом.
    assert_eq!(path, [[0, 1], [0, 2], [1, 2], [2, 2], [2, 1]]);
}

#[test]
fn blocked_start_returns_none() {
    let collision = TileCollision2d::new([2, 1], vec![true, false]).expect("c");
    let nav = TileNavGrid2d::from_collision([2, 1], &collision).expect("nav");
    assert!(nav.find_path([0, 0], [1, 0]).is_none());
}

#[test]
fn search_distinguishes_blocked_unreachable_and_exact_node_limits() {
    use TileNavOutcome2d::{BudgetExhausted, Found, Unreachable};

    let grid = [5, 1];
    let collision = TileCollision2d::new(grid, vec![false; 5]).unwrap();
    assert_eq!(
        TileNavGrid2d::from_collision([4, 1], &collision),
        Err(TileNavError2d::Collision(TileCollisionError::CellCount {
            expected: 4,
            actual: 5
        }))
    );
    let mut nav = TileNavGrid2d::from_collision(grid, &collision).unwrap();
    let start = [0, 0];
    let goal = [4, 0];
    assert_eq!(
        nav.find_path_bounded([u32::MAX, 0], goal, 0),
        Err(TileNavError2d::OutOfBounds)
    );
    assert_eq!(nav.find_path(start, [5, 0]), None);
    assert_eq!(
        nav.find_path_bounded(start, start, 0).unwrap().outcome,
        BudgetExhausted
    );
    assert_eq!(
        nav.find_path_bounded(start, start, 1).unwrap().outcome,
        Found(vec![start])
    );
    for budget in 0..5 {
        let result = nav.find_path_bounded(start, goal, budget).unwrap();
        assert_eq!(result.outcome, BudgetExhausted);
        assert_eq!(result.stats.processed, budget);
    }
    let complete = nav.find_path_bounded(start, goal, 5).unwrap();
    assert_eq!(complete.outcome, Found(nav.find_path(start, goal).unwrap()));
    assert_eq!(
        complete.stats,
        TileNavStats2d {
            processed: 5,
            stale: 0,
            discovered: 5,
            peak_frontier: 1
        }
    );
    nav.set_obstacle(7, [2, 0]).unwrap();
    assert_eq!(
        nav.find_path_bounded(start, goal, 1).unwrap().outcome,
        BudgetExhausted
    );
    assert_eq!(
        nav.find_path_bounded(start, goal, 2).unwrap().outcome,
        Unreachable
    );
    nav.set_obstacle(7, goal).unwrap();
    let blocked = nav.find_path_bounded(start, goal, 0).unwrap();
    assert_eq!(blocked.outcome, Unreachable);
    assert_eq!(blocked.stats, TileNavStats2d::default());
}

#[test]
fn overlapping_obstacles_move_atomically_and_do_not_erase_static_walls() {
    let mut levels = selected([5, 1]);
    let mut nav = TileNavGrid2d::from_active(
        &levels,
        TileNavLimits2d {
            max_cells: 5,
            max_obstacles: 2,
        },
    )
    .unwrap();
    let cell = [2, 0];
    for id in [0, u64::MAX, u64::MAX] {
        nav.set_obstacle(id, cell).unwrap();
    }
    assert_eq!(nav.obstacle_count(cell), 2);
    assert!(!nav.is_walkable(cell));
    let before = nav.clone();
    assert_eq!(
        nav.set_obstacle(1, [3, 0]),
        Err(TileNavUpdateError2d::ObstacleLimit { maximum: 2 })
    );
    assert_eq!(
        nav.set_obstacle(0, [5, 0]),
        Err(TileNavUpdateError2d::OutOfBounds)
    );
    assert_eq!(nav, before);
    nav.set_obstacle(0, [3, 0]).unwrap();
    assert_eq!(
        (nav.obstacle_count(cell), nav.obstacle_count([3, 0])),
        (1, 1)
    );
    assert!(!nav.is_walkable(cell));
    nav.apply_changes(&paint(&mut levels, cell, WALL)).unwrap();
    assert!(nav.remove_obstacle(u64::MAX));
    assert!(!nav.remove_obstacle(u64::MAX));
    assert!(!nav.is_walkable(cell));
    nav.clear_obstacles();
    assert!(nav.is_walkable([3, 0]));
    assert!(!nav.is_walkable(cell));
    let undo = levels.undo().unwrap().unwrap();
    nav.set_obstacle(8, cell).unwrap();
    nav.apply_changes(&undo).unwrap();
    assert!(!nav.is_walkable(cell));
    assert!(nav.remove_obstacle(8));
    assert!(nav.is_walkable(cell));
    nav.apply_changes(&levels.redo().unwrap().unwrap()).unwrap();
    assert!(!nav.is_walkable(cell));
    assert_eq!(nav.obstacle_count([u32::MAX, u32::MAX]), 0);
    let mut disabled = TileNavGrid2d::from_active(
        &levels,
        TileNavLimits2d {
            max_obstacles: 0,
            max_cells: 5,
        },
    )
    .unwrap();
    assert_eq!(
        disabled.set_obstacle(0, cell),
        Err(TileNavUpdateError2d::ObstacleLimit { maximum: 0 })
    );
}

#[test]
fn sparse_edits_across_word_boundaries_follow_undo_redo_and_orientation() {
    use TileNavSync2d::{Patched, Unchanged};

    let mut levels = selected([65, 3]);
    let original = levels.active().unwrap();
    let mut nav = TileNavGrid2d::from_collision(original.map.grid(), &original.collision).unwrap();
    let mut wrong = TileNavGrid2d::from_collision([3, 65], &original.collision).unwrap();
    assert_eq!(nav.solid.len(), 4);
    let mut edit = levels.edit().unwrap();
    for cell in [[63, 0], [64, 0], [0, 1], [62, 1], [63, 1], [64, 2]] {
        edit.paint(cell, WALL).unwrap();
    }
    edit.paint_world([-28.0, -4.0], TileStamp2d::filled(0, false))
        .unwrap();
    edit.set_flip([2, 1], TileFlip2d::from_tiled_gid_flags(0xa000_0000))
        .unwrap();
    let changes = edit.commit().unwrap();
    assert_eq!(
        wrong.apply_changes(&changes),
        Err(TileNavUpdateError2d::WrongLevel)
    );
    let expected = Patched {
        examined: 8,
        updated: 6,
    };
    assert_eq!(nav.apply_changes(&changes).unwrap(), expected);
    assert_eq!(nav.level_id(), Some("a"));
    assert_eq!(nav.apply_changes(&changes).unwrap(), Unchanged);
    for y in 0..3 {
        for x in 0..65 {
            assert_eq!(
                nav.is_walkable([x, y]),
                !levels.active().unwrap().cell([x, y]).unwrap().solid
            );
        }
    }
    levels.undo().unwrap().unwrap();
    assert_eq!(nav.sync_active(&levels).unwrap(), expected);
    assert!(nav.solid.iter().all(|word| *word == 0));
    levels.redo().unwrap().unwrap();
    assert_eq!(nav.sync_active(&levels).unwrap(), expected);
    let visual = paint(&mut levels, [1, 0], TileStamp2d::filled(0, false));
    assert_eq!(
        nav.apply_changes(&visual).unwrap(),
        Patched {
            examined: 1,
            updated: 0
        }
    );
    let empty = paint(&mut levels, [1, 0], TileStamp2d::filled(0, false));
    assert_eq!(nav.apply_changes(&empty).unwrap(), Unchanged);
    assert_eq!(nav.sync_active(&levels).unwrap(), Unchanged);
    assert_eq!(
        nav.apply_changes(&paint(&mut levels, [1, 0], WALL))
            .unwrap(),
        Patched {
            examined: 1,
            updated: 1
        }
    );
}

#[test]
fn skipped_stale_and_replaced_levels_cannot_corrupt_a_live_snapshot() {
    use TileNavSync2d::{Patched, Rebuilt, Unchanged};
    use TileNavUpdateError2d::{StaleChanges, WrongLevel};

    let mut levels = selected([9, 2]);
    // Копия имеет те же версии сеток и ID, но зарегистрирована независимо.
    let mut other = TileLevels2d::default();
    other.insert(levels.active().unwrap().clone()).unwrap();
    other.activate("a").unwrap();
    let mut nav = TileNavGrid2d::from_active(&levels, Default::default()).unwrap();
    nav.set_obstacle(42, [4, 1]).unwrap();
    let foreign = paint(&mut other, [1, 0], WALL);
    let first = paint(&mut levels, [2, 0], WALL);
    let second = paint(&mut levels, [3, 0], WALL);
    let before = nav.clone();
    assert_eq!(nav.apply_changes(&foreign), Err(WrongLevel));
    assert_eq!(nav.apply_changes(&second), Err(StaleChanges));
    let mut forged = first.clone();
    forged.level_id = "another".into();
    assert_eq!(nav.apply_changes(&forged), Err(WrongLevel));
    assert_eq!(nav, before);
    assert!(Arc::ptr_eq(&nav.version, &before.version));
    assert_eq!(
        nav.sync_active(&levels).unwrap(),
        Rebuilt {
            cells: 18,
            cleared_obstacles: 0
        }
    );
    assert!(!nav.is_walkable([2, 0]) && !nav.is_walkable([3, 0]));
    assert_eq!(nav.obstacle_count([4, 1]), 1);
    assert_eq!(nav.apply_changes(&first), Err(StaleChanges));
    assert_eq!(nav.apply_changes(&second).unwrap(), Unchanged);
    assert_eq!(
        nav.sync_active(&other).unwrap(),
        Rebuilt {
            cells: 18,
            cleared_obstacles: 1
        }
    );
    assert!(!nav.is_walkable([1, 0]));
    assert!(nav.is_walkable([2, 0]) && nav.is_walkable([3, 0]));
    assert_eq!(nav.obstacle_count([4, 1]), 0);
    assert_eq!(
        nav.apply_changes(&paint(&mut other, [1, 0], EMPTY))
            .unwrap(),
        Patched {
            examined: 1,
            updated: 1
        }
    );
    assert!(nav.is_walkable([1, 0]));
}

#[test]
fn floor_switch_and_failed_transition_never_query_a_different_level() {
    use TileNavUpdateError2d::{CellLimit, NoActiveLevel, OutOfBounds};

    let mut levels = selected([6, 1]);
    levels.insert(level("b", [3, 2])).unwrap();
    levels.insert(level("huge", [7, 1])).unwrap();
    let mut nav = TileNavGrid2d::from_active(
        &levels,
        TileNavLimits2d {
            max_cells: 6,
            max_obstacles: 4,
        },
    )
    .unwrap();
    nav.set_obstacle(10, [1, 0]).unwrap();
    levels.set_visible("a", false).unwrap();
    assert_eq!(
        TileNavGrid2d::from_active(&levels, Default::default()),
        Err(NoActiveLevel)
    );
    let before = nav.clone();
    assert_eq!(
        nav.find_path_active(&levels, [0, 0], [2, 0], 64),
        Err(NoActiveLevel)
    );
    levels.activate("huge").unwrap();
    assert_eq!(
        nav.find_path_active(&levels, [0, 0], [2, 0], 64),
        Err(CellLimit {
            required: 7,
            maximum: 6
        })
    );
    levels.activate("b").unwrap();
    assert_eq!(
        nav.find_path_active(&levels, [0, 0], [4, 0], 64),
        Err(OutOfBounds)
    );
    assert_eq!(nav, before);
    let result = nav.find_path_active(&levels, [0, 0], [2, 0], 3).unwrap();
    assert_eq!(
        result.outcome,
        TileNavOutcome2d::Found(vec![[0, 0], [1, 0], [2, 0]])
    );
    assert_eq!(nav.level_id(), Some("b"));
    assert_eq!(nav.grid(), [3, 2]);
    assert!(!nav.remove_obstacle(10));
    nav.set_obstacle(10, [1, 0]).unwrap();
    levels.set_visible("a", true).unwrap();
    levels.activate("a").unwrap();
    assert_eq!(
        nav.sync_active(&levels).unwrap(),
        TileNavSync2d::Rebuilt {
            cells: 6,
            cleared_obstacles: 1
        }
    );
    assert!(nav.is_walkable([1, 0]));
}

#[test]
fn rejected_save_revisions_leave_the_route_and_live_edit_chain_intact() {
    use crate::TileSaveError2d::{RevisionMismatch, SourceMismatch};

    let grid = [5, 1];
    let mut levels = selected(grid);
    paint(&mut levels, [2, 0], WALL);
    let mut nav = TileNavGrid2d::from_active(&levels, Default::default()).unwrap();
    nav.set_obstacle(3, [4, 0]).unwrap();
    let before = nav.clone();
    for (revision, expected) in [(12, RevisionMismatch(12)), (11, SourceMismatch(0))] {
        let mut other = TileLevels2d::with_saves(revision, Default::default(), Default::default());
        let mut floor = level("a", grid);
        floor.collision = TileCollision2d::new(grid, vec![true; 5]).unwrap();
        other.insert(floor).unwrap();
        other.activate("a").unwrap();
        let saved = other.save_edits().unwrap();
        assert_eq!(levels.restore_edits(&saved), Err(expected));
        assert_eq!(nav.sync_active(&levels).unwrap(), TileNavSync2d::Unchanged);
        assert_eq!(nav, before);
        assert!(nav.find_path([0, 0], [3, 0]).is_none());
    }
    let undo = levels.undo().unwrap().unwrap();
    nav.apply_changes(&undo).unwrap();
    assert_eq!(nav.find_path([0, 0], [3, 0]).unwrap().len(), 4);
    assert_eq!(nav.obstacle_count([4, 0]), 1);
}

#[test]
fn hot_restore_updates_walkability_and_keeps_runtime_obstacles_until_a_floor_change() {
    let mut levels = selected([5, 1]);
    levels.insert(level("b", [5, 1])).unwrap();
    let original = levels.save_edits().unwrap();
    paint(&mut levels, [1, 0], WALL);
    let saved = levels.save_edits().unwrap();
    levels.restore_edits(&original).unwrap();
    let mut nav = TileNavGrid2d::from_active(&levels, Default::default()).unwrap();
    nav.set_obstacle(15, [3, 0]).unwrap();
    levels.restore_edits(&saved).unwrap();
    let update = TileNavSync2d::Patched {
        examined: 1,
        updated: 1,
    };
    assert_eq!(nav.sync_active(&levels).unwrap(), update);
    assert!(!nav.is_walkable([1, 0]));
    assert!(!nav.is_walkable([3, 0]));
    assert!(levels.undo().unwrap().is_none());
    assert!(
        levels
            .restore_edits(&original[..original.len() - 1])
            .is_err()
    );
    assert_eq!(nav.sync_active(&levels).unwrap(), TileNavSync2d::Unchanged);
    levels.restore_edits(&original).unwrap();
    assert_eq!(nav.sync_active(&levels).unwrap(), update);
    assert!(nav.is_walkable([1, 0]));
    assert!(!nav.is_walkable([3, 0]));
    levels.activate("b").unwrap();
    paint(&mut levels, [2, 0], WALL);
    let selected_b = levels.save_edits().unwrap();
    levels.restore_edits(&original).unwrap();
    levels.restore_edits(&selected_b).unwrap();
    assert_eq!(
        nav.sync_active(&levels).unwrap(),
        TileNavSync2d::Rebuilt {
            cells: 5,
            cleared_obstacles: 1
        }
    );
    assert_eq!(nav.level_id(), Some("b"));
    assert!(nav.is_walkable([3, 0]) && !nav.is_walkable([2, 0]));
}

// Независимый эталон. Читает исходные клетки и позиции препятствий без маски A*.
fn bfs(
    level: &TileLevel2d,
    occupied: &[[u32; 2]],
    start: [u32; 2],
    goal: [u32; 2],
) -> Option<usize> {
    let [width, height] = level.map.grid();
    let open = |cell| !level.cell(cell).unwrap().solid && !occupied.contains(&cell);
    if !open(start) || !open(goal) {
        return None;
    }
    let mut queue = VecDeque::from([(start, 0)]);
    let mut seen = vec![vec![false; width as usize]; height as usize];
    seen[start[1] as usize][start[0] as usize] = true;
    while let Some(([x, y], distance)) = queue.pop_front() {
        if [x, y] == goal {
            return Some(distance);
        }
        for (dx, dy) in [(0, 1), (0, -1), (1, 0), (-1, 0)] {
            let (Some(a), Some(b)) = (x.checked_add_signed(dx), y.checked_add_signed(dy)) else {
                continue;
            };
            if a >= width || b >= height || seen[b as usize][a as usize] || !open([a, b]) {
                continue;
            }
            seen[b as usize][a as usize] = true;
            queue.push_back(([a, b], distance + 1));
        }
    }
    None
}

#[test]
fn bounded_astar_matches_bfs_after_edits_moves_and_undo_on_irregular_grids() {
    let mut state = 0x7d24_c99a_u32;
    let mut sample = |n: u32| {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (state >> 8) % n
    };
    let (mut found, mut lost, mut stale) = (0, 0, 0);
    for [width, height] in [
        [1, 1],
        [2, 11],
        [9, 9],
        [17, 13],
        [64, 7],
        [65, 9],
        [129, 5],
    ] {
        let mut levels = selected([width, height]);
        let mut edit = levels.edit().unwrap();
        edit.stamp([0, 0, width, height], |_, _, _| {
            (sample(100) < 23).then_some(WALL)
        })
        .unwrap();
        edit.commit().unwrap();
        let mut nav = TileNavGrid2d::from_active(&levels, Default::default()).unwrap();
        let mut positions = [[0, 0]; 5];
        for (id, cell) in positions.iter_mut().enumerate() {
            *cell = [sample(width), sample(height)];
            nav.set_obstacle(id as u64, *cell).unwrap();
        }
        for step in 0..96 {
            let cell = [sample(width), sample(height)];
            match step % 6 {
                0 | 1 => {
                    paint(&mut levels, cell, if sample(2) == 0 { WALL } else { EMPTY });
                }
                2 => {
                    levels.undo().unwrap();
                }
                3 => {
                    levels.redo().unwrap();
                }
                _ => {
                    let id = sample(5);
                    nav.set_obstacle(id.into(), cell).unwrap();
                    positions[id as usize] = cell;
                }
            }
            let start = [sample(width), sample(height)];
            let goal = [sample(width), sample(height)];
            let level = levels.active().unwrap();
            let expected = bfs(level, &positions, start, goal);
            let result = nav
                .find_path_active(&levels, start, goal, usize::MAX)
                .unwrap();
            stale += result.stats.stale;
            let cost = result.stats.processed;
            assert!(result.stats.discovered <= 1 + cost * 4);
            assert!(result.stats.peak_frontier <= 1 + cost * 3);
            if cost > 0 {
                let one_short = nav.find_path_bounded(start, goal, cost - 1).unwrap();
                assert_eq!(one_short.outcome, TileNavOutcome2d::BudgetExhausted);
                assert_eq!(one_short.stats.processed, cost - 1);
            }
            assert_eq!(nav.find_path_bounded(start, goal, cost).unwrap(), result);
            match (expected, result.outcome) {
                (Some(steps), TileNavOutcome2d::Found(path)) => {
                    found += 1;
                    assert_eq!(path.len(), steps + 1);
                    assert_eq!(path.first(), Some(&start));
                    assert_eq!(path.last(), Some(&goal));
                    for &p in &path {
                        assert!(!level.cell(p).unwrap().solid && !positions.contains(&p));
                    }
                    assert!(
                        path.windows(2)
                            .all(|p| p[0][0].abs_diff(p[1][0]) + p[0][1].abs_diff(p[1][1]) == 1)
                    );
                    assert_eq!(nav.find_path(start, goal), Some(path));
                }
                (None, TileNavOutcome2d::Unreachable) => {
                    lost += 1;
                    assert!(nav.find_path(start, goal).is_none());
                }
                other => panic!("BFS mismatch {other:?}"),
            }
        }
    }
    assert!(found > 100 && lost > 100 && stale > 0);
}

#[test]
fn direct_and_sparse_search_agree_on_tie_breaks_predicates_and_circle_work() {
    use std::cell::RefCell;
    // The smaller budget forces sparse lookup while still covering each
    // detour. The larger one uses direct pages on this 8,643-cell grid.
    let mut levels = selected([129, 67]);
    let mut edit = levels.edit().unwrap();
    edit.fill_rect([41, 15, 2, 22], WALL).unwrap();
    edit.fill_rect([68, 27, 1, 16], WALL).unwrap();
    edit.commit().unwrap();
    let nav = TileNavGrid2d::from_active(&levels, Default::default()).unwrap();
    let small = 1920;
    let large = 8192;
    for (start, goal) in [
        ([24, 30], [60, 30]),
        ([28, 19], [70, 32]),
        ([70, 42], [30, 22]),
        ([24, 30], [24, 31]),
    ] {
        let run = |budget| {
            let visited = RefCell::new(Vec::new());
            let route = nav
                .find_path_where(start, goal, budget, |cell| {
                    visited.borrow_mut().push(cell);
                    cell[0] != 58 || cell[1] != 30
                })
                .unwrap();
            assert!(matches!(route.outcome, TileNavOutcome2d::Found(_)));
            (route, visited.into_inner())
        };
        assert_eq!(run(large), run(small));
        for radius in [0., 0.42, 0.65] {
            let circle = |budget| {
                let mut checks = 1_000_000;
                let path = nav
                    .find_path_for_circle(start, goal, radius, budget, &mut checks)
                    .unwrap();
                assert!(matches!(path.outcome, TileNavOutcome2d::Found(_)));
                (path, checks)
            };
            assert_eq!(circle(large), circle(small));
        }
    }
}
