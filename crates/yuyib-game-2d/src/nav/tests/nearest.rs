use std::cell::{Cell, RefCell};

use super::{EMPTY, WALL, paint, selected};
use crate::{
    TileCollision2d, TileNavGrid2d,
    TileNavOutcome2d::{BudgetExhausted, Found, Unreachable},
    TileNavSearch2d, TileNavStats2d, TileNavUpdateError2d,
};

fn grid(size: [u32; 2], mask: Vec<bool>) -> TileNavGrid2d {
    let collision = TileCollision2d::new(size, mask).unwrap();
    TileNavGrid2d::from_collision(size, &collision).unwrap()
}

#[test]
fn start_validation_precedes_budget_and_target_checks() {
    let mut nav = grid([3, 1], vec![false, true, false]);
    nav.set_obstacle(7, [2, 0]).unwrap();
    let never = |_| -> bool { panic!("unexpected callback") };
    for outside in [[3, 0], [0, 1], [u32::MAX; 2]] {
        assert_eq!(
            nav.find_nearest_where(outside, 0, never, never),
            Err(TileNavUpdateError2d::OutOfBounds)
        );
    }
    let rejected = TileNavSearch2d {
        outcome: Unreachable,
        stats: TileNavStats2d::default(),
    };
    let start = [0, 0];
    for budget in [0, 1] {
        for closed in [[1, 0], [2, 0]] {
            assert_eq!(
                nav.find_nearest_where(closed, budget, never, never)
                    .unwrap(),
                rejected
            );
        }
        assert_eq!(
            nav.find_nearest_where(start, budget, |_| false, never)
                .unwrap(),
            rejected
        );
    }
    let empty = nav.find_nearest_where(start, 0, |_| true, never).unwrap();
    assert_eq!(empty.outcome, BudgetExhausted);
    assert_eq!(empty.stats, TileNavStats2d::default());
    let here = nav
        .find_nearest_where(start, 1, |_| true, |_| true)
        .unwrap();
    assert_eq!(here, nav.find_path_bounded(start, start, 1).unwrap());
}

#[test]
fn only_popped_cells_are_tested_and_an_empty_queue_beats_the_budget() {
    let nav = grid([5, 1], vec![false; 5]);
    let start = [0, 0];
    let goal = [4, 0];
    for budget in 0..=5 {
        let visits = RefCell::new(Vec::new());
        let result = nav
            .find_nearest_where(
                start,
                budget,
                |_| true,
                |cell| {
                    visits.borrow_mut().push(cell);
                    cell == goal
                },
            )
            .unwrap();
        assert_eq!(result, nav.find_path_bounded(start, goal, budget).unwrap());
        assert_eq!(
            visits.into_inner(),
            [[0, 0], [1, 0], [2, 0], [3, 0], goal][..budget]
        );
    }
    let missed = nav
        .find_nearest_where(start, 5, |_| true, |_| false)
        .unwrap();
    assert_eq!(missed.outcome, Unreachable);
    assert_eq!(missed.stats.processed, 5);
    assert_eq!(missed.stats.discovered, 5);
}

#[test]
fn ties_preserve_fifo_and_the_first_parent_in_sparse_and_direct_storage() {
    let nav = grid([17, 17], vec![false; 17 * 17]);
    let start = [8, 8];
    // Seven pops force a sparse table. A larger budget enables direct pages.
    for budget in [7, usize::MAX] {
        let visited = RefCell::new(Vec::new());
        let result = nav
            .find_nearest_where(
                start,
                budget,
                |_| true,
                |cell| {
                    visited.borrow_mut().push(cell);
                    matches!(cell, [7, 7] | [9, 7] | [8, 6])
                },
            )
            .unwrap();
        assert_eq!(
            visited.into_inner(),
            [start, [7, 8], [9, 8], [8, 7], [8, 9], [6, 8], [7, 7]]
        );
        assert_eq!(result.outcome, Found(vec![start, [7, 8], [7, 7]]));
        assert_eq!(
            result.stats,
            TileNavStats2d {
                processed: 7,
                discovered: 16,
                peak_frontier: 10,
                stale: 0,
            }
        );
    }
}

#[test]
fn denied_blocked_and_disconnected_cells_never_reach_the_target_predicate() {
    let mut walls = vec![false; 16];
    walls[1] = true;
    let mut nav = grid([8, 2], walls);
    nav.set_obstacle(1, [2, 0]).unwrap();
    let seen = RefCell::new(Vec::new());
    let result = nav
        .find_nearest_where(
            [0, 0],
            4,
            |cell| {
                assert!(nav.is_walkable(cell));
                cell[0] != 3
            },
            |cell| {
                seen.borrow_mut().push(cell);
                cell[0] >= 3
            },
        )
        .unwrap();
    assert_eq!(result.outcome, Unreachable);
    assert_eq!(seen.into_inner(), [[0, 0], [0, 1], [1, 1], [2, 1]]);
    assert_eq!(result.stats.processed, 4);
}

#[test]
fn shortest_walk_changes_after_edits_and_moving_an_obstacle() {
    let mut levels = selected([6, 2]);
    let mut nav = TileNavGrid2d::from_active(&levels, Default::default()).unwrap();
    let start = [2, 0];
    let left = [0, 0];
    let right = [5, 0];
    let route = |nav: &TileNavGrid2d| {
        nav.find_nearest_where(start, 12, |_| true, |p| p == left || p == right)
            .unwrap()
            .outcome
    };
    let direct = Found(vec![start, [1, 0], left]);
    let farther = Found(vec![start, [3, 0], [4, 0], right]);
    assert_eq!(route(&nav), direct);
    nav.apply_changes(&paint(&mut levels, [1, 0], WALL))
        .unwrap();
    assert_eq!(route(&nav), farther);
    nav.set_obstacle(1, [4, 0]).unwrap();
    assert_eq!(
        route(&nav),
        Found(vec![start, [2, 1], [1, 1], [0, 1], left])
    );
    nav.set_obstacle(1, left).unwrap();
    assert_eq!(route(&nav), farther);
    assert!(nav.remove_obstacle(1));
    nav.apply_changes(&paint(&mut levels, [1, 0], EMPTY))
        .unwrap();
    assert_eq!(route(&nav), direct);
}

#[test]
fn small_budget_on_a_large_floor_stops_before_a_queued_target() {
    let nav = grid([1024; 2], vec![false; 1024 * 1024]);
    let start = [1022, 1022];
    let goal = [1023, 1022];
    for (budget, outcome) in [(2, BudgetExhausted), (3, Found(vec![start, goal]))] {
        let probes = Cell::new(0);
        let targets = Cell::new(0);
        let result = nav
            .find_nearest_where(
                start,
                budget,
                |_| {
                    probes.set(probes.get() + 1);
                    true
                },
                |cell| {
                    targets.set(targets.get() + 1);
                    cell == goal
                },
            )
            .unwrap();
        assert_eq!(result.outcome, outcome);
        assert_eq!(
            result.stats,
            TileNavStats2d {
                processed: budget,
                discovered: 8,
                peak_frontier: 6,
                stale: 0,
            }
        );
        assert_eq!(targets.get(), budget);
        assert_eq!(probes.get(), 8);
    }
}

#[test]
fn all_three_by_three_masks_match_independent_distance_relaxation() {
    let cells = [
        [0_u32, 0_u32],
        [1, 0],
        [2, 0],
        [0, 1],
        [1, 1],
        [2, 1],
        [0, 2],
        [1, 2],
        [2, 2],
    ];
    let adjacent = |[x, y]: [u32; 2], [a, b]: [u32; 2]| x.abs_diff(a) + y.abs_diff(b) == 1;
    let goal = |[x, y]: [u32; 2]| x == y;
    for mask in 0..512_u16 {
        // Split closed cells between physical walls and the per-query rule.
        let bit = |[x, y]: [u32; 2]| 1_u16 << (y * 3 + x);
        let blocked = |cell| mask & bit(cell) != 0;
        let walls = cells.map(|cell| blocked(cell) && bit(cell) & 0x155 != 0);
        let allowed = |cell| !blocked(cell) || bit(cell) & 0x155 != 0;
        let nav = grid([3, 3], walls.to_vec());

        // Propagate distances backwards from every open goal without a queue,
        // packed grid, navigation queries or the production neighbour iterator.
        let mut distance = cells.map(|p| if goal(p) && !blocked(p) { 0_usize } else { 9 });
        for _ in 0..8 {
            let previous = distance;
            for (i, &cell) in cells.iter().enumerate() {
                if !blocked(cell) {
                    for (j, &other) in cells.iter().enumerate() {
                        if adjacent(cell, other) {
                            distance[i] = distance[i].min(previous[j] + 1);
                        }
                    }
                }
            }
        }
        for (start, steps) in cells.into_iter().zip(distance) {
            let result = nav.find_nearest_where(start, 9, allowed, goal).unwrap();
            assert_eq!(result.stats.stale, 0);
            assert!(result.stats.processed <= result.stats.discovered);
            assert!(result.stats.discovered <= 9);
            if steps == 9 {
                assert_eq!(result.outcome, Unreachable, "{mask} {start:?}");
            } else {
                let Found(path) = result.outcome else {
                    panic!("{mask} {start:?}")
                };
                assert_eq!(path.len(), steps + 1, "{mask} {start:?}");
                assert_eq!(path.first(), Some(&start));
                assert!(goal(*path.last().unwrap()));
                assert!(path.iter().all(|&p| !blocked(p)));
                assert!(path.windows(2).all(|pair| adjacent(pair[0], pair[1])));
            }
        }
    }
}
