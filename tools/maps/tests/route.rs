use mapkit::{Cell, LIMIT, Layer, Map, RouteStatus as Status};

#[test]
fn shortest_path_rejects_diagonal_gaps_and_blocked_ends() {
    let c = Cell::new;
    let mut m = Map::new(5, 5).unwrap();
    let (a, b) = (c(1, 1), c(3, 1));
    for y in 0..4 {
        m.paint(Layer::Walls, c(2, y), true);
    }
    let before = m.clone();
    let route = m.route(a, b).unwrap();
    assert_eq!(route.status, Status::Found);
    assert_eq!(route.steps, Some(8));
    assert_eq!(route.path.first(), Some(&a));
    assert_eq!(route.path.last(), Some(&b));
    assert!(route.path.contains(&c(2, 4)));
    for w in route.path.windows(2) {
        assert_eq!(w[0].x.abs_diff(w[1].x) + w[0].y.abs_diff(w[1].y), 1);
        assert!(m.walkable(w[1]));
    }
    assert_eq!(m, before);
    m.paint(Layer::Floor, c(1, 4), false);
    let sealed = m.route(a, b).unwrap();
    assert_eq!(sealed.status, Status::Unreachable);
    assert_eq!(sealed.steps, None);
    assert!(sealed.path.is_empty());
    assert_eq!(m.route(c(2, 1), b).unwrap().status, Status::BlockedStart);
    assert_eq!(m.route(a, c(1, 4)).unwrap().status, Status::BlockedGoal);
    assert_eq!(m.route(a, a).unwrap().path, vec![a]);
    assert!(m.route(a, c(u32::MAX, 0)).is_err());
    assert!(m.route(c(0, 5), b).is_err());
}

#[test]
fn largest_serpentine_course_includes_all_turns() {
    let mut m = Map::new(LIMIT, LIMIT).unwrap();
    for y in (1..LIMIT).step_by(2) {
        let open = if y % 4 == 1 { LIMIT - 1 } else { 0 };
        for x in 0..LIMIT {
            if x != open {
                m.paint(Layer::Walls, Cell::new(x, y), true);
            }
        }
    }
    let route = m.route(Cell::new(0, 0), Cell::new(0, LIMIT - 1)).unwrap();
    assert_eq!(route.path.len(), ((LIMIT + 1) * (LIMIT / 2)) as usize);
    assert!(route.path.iter().all(|cell| m.walkable(*cell)));
}
