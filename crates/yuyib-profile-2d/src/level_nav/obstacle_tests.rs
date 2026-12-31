use super::*;
use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};

fn grid(size: [u32; 2], walls: Vec<bool>) -> TileNavGrid2d {
    TileNavGrid2d::from_collision(size, &TileCollision2d::new(size, walls).unwrap()).unwrap()
}

fn at(i: u32) -> LevelCell2d<'static> {
    LevelCell2d::new(if i < 4 { "A" } else { "B" }, [i % 2, (i / 2) % 2])
}

fn network(floors: &[TileNavGrid2d; 2]) -> LevelNav2d<'_> {
    let mut nav = LevelNav2d::default();
    nav.add_level("B", &floors[1]).unwrap();
    nav.add_level("A", &floors[0]).unwrap();
    nav.connect_both(at(0), at(7)).unwrap();
    nav.connect(at(5), at(2)).unwrap();
    nav.connect(at(0), at(4)).unwrap();
    nav.connect(at(3), at(4)).unwrap();
    nav
}

#[test]
fn every_directed_route_matches_forward_search_after_mixed_batches() {
    let grids = [0, 1].map(|_| grid([2, 2], vec![false; 4]));
    let nav = network(&grids);
    for goal in (0..8).map(at) {
        let mut field = nav.flow_to(goal, 8).unwrap();
        let mut previous = 0u32;
        // Visit all 256 masks in a permutation with simultaneous removals and additions.
        for n in 1u32..=256 {
            let mask = n * 157 % 256;
            let edits: Vec<_> = (0..8)
                .filter(|&i| (mask ^ previous) & (1 << i) != 0)
                .map(|i| (at(i), mask & (1 << i) != 0))
                .collect();
            let before = [0, 1, 2, 3, 4, 5, 6, 7].map(|i| field.distance(at(i)).unwrap());
            let update = field.update_obstacles(&edits, 8).unwrap();
            assert_eq!(update.obstacles_changed, edits.len());
            assert!((edits.len()..=8).contains(&update.touched));
            assert_eq!(field.obstacle_count(), mask.count_ones() as usize);
            let fresh = [0, 4].map(|base| {
                grid(
                    [2, 2],
                    (0..4).map(|i| mask & (1 << (base + i)) != 0).collect(),
                )
            });
            let expected = network(&fresh);
            let mut found = 0;
            let mut changed = 0;
            for (i, start) in (0..8).map(at).enumerate() {
                let route = expected.find_path(start, goal, 8).unwrap();
                found += usize::from(route.is_some());
                let distance = route.as_ref().map(|p| p.len() - 1);
                changed += usize::from(distance != before[i]);
                assert_eq!(field.is_blocked(start), Ok(mask & (1 << i) != 0));
                assert_eq!(field.distance(start), Ok(distance));
                assert_eq!(
                    field.next_cell(start),
                    Ok(route.as_ref().and_then(|p| p.get(1)).copied())
                );
                assert_eq!(
                    field.path_from(start),
                    Ok(route),
                    "mask {mask} at {start:?} to {goal:?}"
                );
            }
            assert_eq!(update.distances_changed, changed);
            assert_eq!(field.reachable_cells(), found);
            previous = mask;
        }
    }
}

#[test]
fn a_door_can_disconnect_an_entire_floor_without_affecting_other_fields() {
    let lower = grid([5, 1], vec![false; 5]);
    let upper = grid([2, 1], vec![false; 2]);
    let mut nav = LevelNav2d::default();
    nav.add_level("Низ", &lower).unwrap();
    nav.add_level("Верх", &upper).unwrap();
    let pos = |x| LevelCell2d::new("Низ", [x, 0]);
    let entrance = LevelCell2d::new("Верх", [0, 0]);
    let goal = LevelCell2d::new("Верх", [1, 0]);
    nav.connect(pos(4), entrance).unwrap();
    let mut route = nav.flow_to(goal, 7).unwrap();
    let other = nav.flow_to(goal, 7).unwrap();
    let original = route.path_from(pos(0)).unwrap();
    assert_eq!(
        route.update_obstacles(&[(entrance, true)], 5),
        Err(LevelNavError2d::SearchLimit)
    );
    assert_eq!(route.path_from(pos(0)).unwrap(), original);
    assert_eq!(route.obstacle_count(), 0);
    assert_eq!(
        route
            .update_obstacles(&[(entrance, true)], 6)
            .unwrap()
            .distances_changed,
        6
    );
    assert_eq!(route.next_cell(pos(4)), Ok(None));
    assert_eq!(route.is_blocked(pos(0)), Ok(false));
    assert_eq!(route.reachable_cells(), 1);
    assert_eq!(
        route.update_obstacles(&[(entrance, false)], 5),
        Err(LevelNavError2d::SearchLimit)
    );
    assert_eq!(route.is_blocked(entrance), Ok(true));
    assert_eq!(route.reachable_cells(), 1);
    assert_eq!(other.path_from(pos(0)).unwrap(), original);
    assert_eq!(nav.find_path(pos(0), goal, 7).unwrap(), original);
    assert_eq!(
        route
            .update_obstacles(&[(entrance, false)], 6)
            .unwrap()
            .touched,
        6
    );
    assert_eq!(route.path_from(pos(0)).unwrap(), original);
}

#[test]
fn sparse_island_closes_goal_and_remembers_offline_edits() {
    let mut walls = vec![true; 8192];
    walls[8188..].fill(false);
    let island = grid([8192, 1], walls);
    let mut nav = LevelNav2d::default();
    nav.add_level("I", &island).unwrap();
    let at = |i| LevelCell2d::new("I", [i, 0]);
    let mut field = nav.flow_to(at(8191), 4).unwrap();
    field.update_obstacles(&[(field.goal(), true)], 4).unwrap();
    assert_eq!(field.distance(field.goal()), Ok(None));
    assert_eq!(field.reachable_cells(), 0);
    let edit = [(at(8189), true)];
    let report = field.update_obstacles(&edit, 1).unwrap();
    assert_eq!(report.distances_changed, 0);
    assert_eq!(report.obstacles_changed, 1);
    assert_eq!(
        field.update_obstacles(&edit, 1),
        Ok(LevelFlowUpdate2d::default())
    );
    assert_eq!(
        field
            .update_obstacles(&[(field.goal(), false)], 2)
            .unwrap()
            .touched,
        2
    );
    assert_eq!(field.distance(at(8188)), Ok(None));
    assert_eq!(
        field
            .update_obstacles(&[(at(8189), false)], 2)
            .unwrap()
            .touched,
        2
    );
    assert_eq!(field.distance(at(8188)), Ok(Some(3)));
    assert_eq!(field.obstacle_count(), 0);
    assert!(matches!(field.costs, super::super::Costs::Sparse(_)));
}

#[test]
fn invalid_batches_never_publish_their_prefix() {
    use LevelNavError2d as E;
    let floor = grid([3, 1], vec![false, false, true]);
    let mut nav = LevelNav2d::default();
    nav.add_level("A", &floor).unwrap();
    let mut field = nav.flow_to(at(1), 3).unwrap();
    let first = (at(0), true);
    for (second, error) in [
        (at(4), E::UnknownLevel),
        (at(0), E::DuplicateChange),
        (at(2), E::OutsideMap),
        (LevelCell2d::new("A", [2, 0]), E::StaticObstacle),
    ] {
        assert_eq!(
            field.update_obstacles(&[first, (second, false)], 2),
            Err(error)
        );
    }
    for limit in [0, LevelNav2d::MAX_VISITS + 1] {
        assert_eq!(
            field.update_obstacles(&[first], limit),
            Err(E::InvalidBudget)
        );
    }
    assert_eq!(
        field.update_obstacles(&[first, (at(1), true)], 1),
        Err(E::SearchLimit)
    );
    assert_eq!(
        field.update_obstacles(&[], 1),
        Ok(LevelFlowUpdate2d::default())
    );
    assert_eq!(field.is_blocked(LevelCell2d::new("A", [2, 0])), Ok(true));
    assert_eq!(field.is_blocked(at(2)), Err(E::OutsideMap));
    assert_eq!(field.obstacle_count(), 0);
    assert_eq!(field.reachable_cells(), 2);
    assert_eq!(field.next_cell(at(0)), Ok(Some(at(1))));
}

#[test]
fn equal_cost_detour_only_touches_the_new_blocker() {
    let floor = grid([128, 128], vec![false; 128 * 128]);
    let mut nav = LevelNav2d::default();
    nav.add_level("A", &floor).unwrap();
    let mut field = nav
        .flow_to(LevelCell2d::new("A", [127, 127]), 16384)
        .unwrap();
    assert_eq!(field.next_cell(at(0)), Ok(Some(at(1))));
    let edit = field.update_obstacles(&[(at(1), true)], 1).unwrap();
    assert_eq!(edit.touched, 1);
    assert_eq!(field.next_cell(at(0)), Ok(Some(at(2))));
    assert_eq!(field.distance(at(0)), Ok(Some(254)));
    assert_eq!(field.reachable_cells(), 16383);
    assert_eq!(
        field
            .update_obstacles(&[(at(1), false)], 1)
            .unwrap()
            .touched,
        1
    );
    assert_eq!(field.next_cell(at(0)), Ok(Some(at(1))));
}

#[test]
fn broad_changes_match_local_repair_with_a_blocked_goal_and_a_directed_transfer() {
    let line = grid([100, 1], vec![false; 100]);
    let mut nav = LevelNav2d::default();
    let a = |x| LevelCell2d::new("one", [x, 0]);
    let b = |x| LevelCell2d::new("two", [x, 0]);
    nav.add_level("one", &line).unwrap();
    nav.add_level("two", &line).unwrap();
    nav.connect(a(97), b(0)).unwrap();
    let mut dense = nav.flow_to(b(96), 200).unwrap();
    let mut local = nav.flow_to(b(96), 200).unwrap();
    for edit in [
        vec![(b(0), true), (a(16), true)],
        vec![(b(0), false), (b(96), true), (a(35), true)],
        vec![(b(96), false)],
        vec![(a(16), false), (a(35), false), (b(95), true)],
        vec![(b(95), false)],
    ] {
        let updated = dense.update_obstacles(&edit, 200).unwrap();
        let other = local.update_obstacles(&edit, 199).unwrap();
        assert!(updated.rebuilt);
        assert_eq!(updated.touched, 200);
        assert!(!other.rebuilt);
        assert_eq!(updated.obstacles_changed, other.obstacles_changed);
        assert_eq!(updated.distances_changed, other.distances_changed);
        assert_eq!(dense.reachable_cells(), local.reachable_cells());
        for pos in (0..100).flat_map(|x| [a(x), b(x)]) {
            assert_eq!(dense.is_blocked(pos), local.is_blocked(pos));
            assert_eq!(dense.distance(pos), local.distance(pos));
            assert_eq!(dense.next_cell(pos), local.next_cell(pos));
        }
    }
    assert_eq!(dense.obstacle_count(), 0);
    assert_eq!(
        dense.path_from(a(0)).unwrap(),
        nav.find_path(a(0), b(96), 200).unwrap()
    );
}

#[test]
fn direct_rebuild_does_not_leave_unreachable_obstacles_in_the_distance_table() {
    let floor = grid([128, 1], vec![false; 128]);
    let mut nav = LevelNav2d::default();
    nav.add_level("A", &floor).unwrap();
    let pos = |x| LevelCell2d::new("A", [x, 0]);
    let mut field = nav.flow_to(pos(127), 128).unwrap();
    for value in [true, false] {
        let edits = (0..96).map(|x| (pos(x), value)).collect::<Vec<_>>();
        let update = field.update_obstacles(&edits, 128).unwrap();
        assert!(update.rebuilt);
        assert_eq!(update.distances_changed, 96);
        assert_eq!(field.distance(pos(0)), Ok((!value).then_some(127)));
        assert_eq!(field.obstacle_count(), if value { 96 } else { 0 });
    }
}
