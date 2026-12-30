use super::*;
use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};

fn grid(size: [u32; 2], walls: Vec<bool>) -> TileNavGrid2d {
    let cells = TileCollision2d::new(size, walls).unwrap();
    TileNavGrid2d::from_collision(size, &cells).unwrap()
}

fn at(level: &str, i: u32) -> LevelCell2d<'_> {
    LevelCell2d::new(level, [i % 2, i / 2])
}

#[test]
fn distances_and_every_tie_match_forward_routes_with_directed_links() {
    let all: Vec<_> = ["A", "B"]
        .into_iter()
        .flat_map(|id| (0..4).map(move |i| at(id, i)))
        .collect();
    for mask in 0u32..256 {
        let floors = [0, 4].map(|base| {
            grid(
                [2, 2],
                (0..4).map(|i| mask & (1 << (base + i)) != 0).collect(),
            )
        });
        let mut nav = LevelNav2d::default();
        nav.add_level("B", &floors[1]).unwrap();
        nav.add_level("A", &floors[0]).unwrap();
        nav.connect_both(at("A", 0), at("B", 3)).unwrap();
        nav.connect(at("B", 1), at("A", 2)).unwrap();
        nav.connect(at("A", 0), at("B", 0)).unwrap();
        for &goal in &all {
            let flow = nav.flow_to(goal, 8).unwrap();
            assert_eq!(flow.goal(), goal);
            let mut found = 0;
            for &start in &all {
                let route = nav.find_path(start, goal, 8).unwrap();
                found += usize::from(route.is_some());
                let distance = route.as_ref().map(|p| p.len() - 1);
                assert_eq!(flow.distance(start).unwrap(), distance);
                assert_eq!(
                    flow.next_cell(start).unwrap(),
                    route.as_ref().and_then(|p| p.get(1)).copied()
                );
                assert_eq!(
                    flow.path_from(start).unwrap(),
                    route,
                    "map {mask} {start:?} to {goal:?}"
                );
            }
            assert_eq!(flow.reachable_cells(), found);
        }
    }
}

#[test]
fn a_one_way_exit_never_serves_as_an_entrance() {
    let first = grid([3, 1], vec![false, true, false]);
    let second = grid([1, 2], vec![false, false]);
    let mut nav = LevelNav2d::default();
    nav.add_level("Верх", &first).unwrap();
    nav.add_level("Низ", &second).unwrap();
    let left = LevelCell2d::new("Верх", [0, 0]);
    let right = LevelCell2d::new("Верх", [2, 0]);
    let bottom = LevelCell2d::new("Низ", [0, 1]);
    let top = LevelCell2d::new("Низ", [0, 0]);
    nav.connect_both(left, bottom).unwrap();
    nav.connect(top, right).unwrap();
    let flow = nav.flow_to(right, 4).unwrap();
    assert!(matches!(flow.costs, Costs::Sparse(_)));
    assert_eq!(
        flow.path_from(left).unwrap().unwrap(),
        [left, bottom, top, right]
    );
    assert_eq!(flow.distance(left), Ok(Some(3)));
    assert_eq!(flow.next_cell(top), Ok(Some(right)));
    assert_eq!(flow.next_cell(right), Ok(None));
    let back = nav.flow_to(left, 5).unwrap();
    assert!(matches!(back.costs, Costs::Dense(_)));
    assert_eq!(back.distance(right), Ok(None));
    assert_eq!(back.reachable_cells(), 3);
    assert_eq!(back.next_cell(bottom), Ok(Some(left)));
    assert_eq!(back.next_cell(right), Ok(None));
    assert!(matches!(
        nav.flow_to(right, 3),
        Err(LevelNavError2d::SearchLimit)
    ));
}

#[test]
fn sparse_work_is_limited_by_reachable_cells_and_never_partly_published() {
    let mut cells = vec![true; 8192];
    cells[8189..].fill(false);
    let island = grid([8192, 1], cells);
    let mut nav = LevelNav2d::default();
    nav.add_level("I", &island).unwrap();
    let goal = LevelCell2d::new("I", [8191, 0]);
    let start = LevelCell2d::new("I", [8189, 0]);
    for invalid in [0, LevelNav2d::MAX_VISITS + 1] {
        assert!(matches!(
            nav.flow_to(goal, invalid),
            Err(LevelNavError2d::InvalidBudget)
        ));
    }
    assert!(matches!(
        nav.flow_to(goal, 2),
        Err(LevelNavError2d::SearchLimit)
    ));
    let field = nav.flow_to(goal, 3).unwrap();
    assert_eq!(field.reachable_cells(), 3);
    assert_eq!(field.distance(start), Ok(Some(2)));
    let outside = LevelCell2d::new("I", [8192, 0]);
    assert_eq!(field.next_cell(outside), Err(LevelNavError2d::OutsideMap));
    assert_eq!(
        field.distance(at("elsewhere", 0)),
        Err(LevelNavError2d::UnknownLevel)
    );
    assert!(matches!(
        nav.flow_to(outside, 1),
        Err(LevelNavError2d::OutsideMap)
    ));
    let blocked = nav.flow_to(at("I", 0), 1).unwrap();
    assert_eq!(blocked.reachable_cells(), 0);
    assert_eq!(blocked.path_from(start), Ok(None));
    assert_eq!(blocked.distance(blocked.goal()), Ok(None));
}

#[test]
fn equal_portals_prefer_destination_id_independent_of_registration_order() {
    let cell = grid([1, 1], vec![false]);
    for order in [["Z", "A"], ["A", "Z"]] {
        let mut nav = LevelNav2d::default();
        nav.add_level("start", &cell).unwrap();
        nav.add_level("goal", &cell).unwrap();
        for id in order {
            nav.add_level(id, &cell).unwrap();
            nav.connect(at("start", 0), at(id, 0)).unwrap();
            nav.connect(at(id, 0), at("goal", 0)).unwrap();
        }
        let field = nav.flow_to(at("goal", 0), 4).unwrap();
        assert_eq!(field.next_cell(at("start", 0)), Ok(Some(at("A", 0))));
    }
}
