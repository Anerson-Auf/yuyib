use super::*;
use yuyib_game_2d::TileCollision2d;

fn grid(size: [u32; 2], walls: Vec<bool>) -> TileNavGrid2d {
    TileNavGrid2d::from_collision(size, &TileCollision2d::new(size, walls).unwrap()).unwrap()
}

fn at(level: &str, x: u32) -> LevelCell2d<'_> {
    LevelCell2d::new(level, [x, 0])
}

#[test]
fn same_floor_goal_can_require_a_round_trip_and_a_one_way_link() {
    let a = grid([5, 1], vec![false, false, true, false, false]);
    let b = grid([1, 1], vec![false]);
    let mut nav = LevelNav2d::default();
    nav.add_level("A", &a).unwrap();
    nav.add_level("a", &b).unwrap();
    let points = [at("A", 0), at("A", 1), at("a", 0), at("A", 3), at("A", 4)];
    nav.connect_both(points[1], points[2]).unwrap();
    nav.connect(points[2], points[3]).unwrap();
    assert_eq!(
        nav.find_path(points[0], points[4], 5).unwrap().unwrap(),
        points
    );
    assert_eq!(nav.find_path(points[4], points[0], 5), Ok(None));
    assert_eq!(
        nav.find_path(points[0], points[4], 4),
        Err(LevelNavError2d::SearchLimit)
    );
    assert_eq!(
        nav.find_path(points[2], points[2], 1),
        Ok(Some(vec![points[2]]))
    );
    assert_eq!(nav.find_path(at("A", 2), at("A", 2), 1), Ok(None));
}

#[test]
fn invalid_connections_leave_existing_directions_intact() {
    use LevelNavError2d as E;
    let floor = grid([2, 1], vec![false, true]);
    let mut nav = LevelNav2d::default();
    let oversized = "é".repeat(65);
    for bad in ["", "  ", "\n", "a\0b", &oversized] {
        assert_eq!(nav.add_level(bad, &floor), Err(E::InvalidId));
    }
    nav.add_level("A", &floor).unwrap();
    nav.add_level("B", &floor).unwrap();
    assert_eq!(nav.add_level("A", &floor), Err(E::DuplicateId));
    let (a, b) = (at("A", 0), at("B", 0));
    assert_eq!(nav.connect(a, at("C", 0)), Err(E::UnknownLevel));
    assert_eq!(nav.connect(a, at("B", 2)), Err(E::OutsideMap));
    assert_eq!(nav.connect(a, at("A", 1)), Err(E::SameLevel));
    assert_eq!(nav.find_path(at("A", 2), b, 5), Err(E::OutsideMap));
    for n in [0, LevelNav2d::MAX_VISITS + 1] {
        assert_eq!(nav.find_path(a, b, n), Err(E::InvalidBudget));
    }
    nav.connect(b, a).unwrap();
    assert_eq!(nav.connect_both(a, b), Err(E::DuplicatePortal));
    assert_eq!(nav.find_path(a, b, 2), Ok(None));
    assert_eq!(nav.find_path(b, a, 2), Ok(Some(vec![b, a])));
    nav.connect(a, at("B", 1)).unwrap();
    assert_eq!(nav.find_path(a, b, 2), Ok(None));
}

#[test]
fn last_link_slot_never_creates_half_a_pair() {
    let ids = (0..=LevelNav2d::MAX_LEVELS)
        .map(|i| format!("level-{i}"))
        .collect::<Vec<_>>();
    let floor = grid([1024, 1], vec![false; 1024]);
    let mut nav = LevelNav2d::default();
    for id in &ids[..LevelNav2d::MAX_LEVELS] {
        nav.add_level(id, &floor).unwrap();
    }
    assert_eq!(
        nav.add_level(&ids[LevelNav2d::MAX_LEVELS], &floor),
        Err(LevelNavError2d::LevelLimit)
    );
    let last = u32::try_from(LevelNav2d::MAX_LINKS - 1).unwrap();
    for x in 0..last {
        nav.connect(at(&ids[0], x), at(&ids[1], x)).unwrap();
    }
    let a = at(&ids[0], last);
    let b = at(&ids[1], last);
    assert_eq!(nav.connect_both(a, b), Err(LevelNavError2d::PortalLimit));
    nav.connect(b, a).unwrap();
    assert_eq!(nav.links, LevelNav2d::MAX_LINKS);
    assert!(!nav.edges.contains_key(&nav.resolve(a).unwrap()));
}

#[test]
fn equal_portal_routes_are_stable_across_registration_orders() {
    let grid = grid([1, 1], vec![false]);
    for order in [["S", "Z", "A", "G"], ["G", "A", "Z", "S"]] {
        let mut nav = LevelNav2d::default();
        for level in order {
            nav.add_level(level, &grid).unwrap();
        }
        let (s, g) = (at("S", 0), at("G", 0));
        for id in &order[1..3] {
            nav.connect_both(s, at(id, 0)).unwrap();
            nav.connect_both(at(id, 0), g).unwrap();
        }
        assert_eq!(nav.find_path(s, g, 4), Ok(Some(vec![s, at("A", 0), g])));
    }
}

#[test]
fn all_two_by_two_pairs_match_independent_shortest_distances() {
    let addr = |i: usize| {
        let x = u32::try_from(i % 2).unwrap();
        let y = u32::try_from(i / 2 % 2).unwrap();
        LevelCell2d::new(if i < 4 { "A" } else { "B" }, [x, y])
    };
    let links = [(0, 7), (6, 1), (2, 4), (4, 2)];
    for bits in 0..256_u32 {
        let walls: [bool; 8] = std::array::from_fn(|i| bits & (1 << i) != 0);
        let a = grid([2; 2], walls[..4].to_vec());
        let b = grid([2; 2], walls[4..].to_vec());
        let mut nav = LevelNav2d::default();
        nav.add_level("A", &a).unwrap();
        nav.add_level("B", &b).unwrap();
        for (i, j) in links {
            nav.connect(addr(i), addr(j)).unwrap();
        }
        let mut costs = [[100_usize; 8]; 8];
        for i in 0..8 {
            for j in 0..8 {
                if walls[i] || walls[j] {
                    continue;
                }
                if i == j {
                    costs[i][j] = 0;
                } else if matches!(i ^ j, 1 | 2) || links.contains(&(i, j)) {
                    costs[i][j] = 1;
                }
            }
        }
        for k in 0..8 {
            for i in 0..8 {
                for j in 0..8 {
                    costs[i][j] = costs[i][j].min(costs[i][k] + costs[k][j]);
                }
            }
        }
        for (i, row) in costs.iter().enumerate() {
            for (j, &expected) in row.iter().enumerate() {
                let path = nav.find_path(addr(i), addr(j), 8).unwrap();
                assert_eq!(
                    path.map(|p| p.len() - 1),
                    (expected < 100).then_some(expected),
                    "mask {bits} from {i} to {j}"
                );
            }
        }
    }
}
