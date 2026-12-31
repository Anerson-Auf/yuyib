use super::*;
use yuyib_game_2d::TileCollision2d;

fn address(level: &str, x: u32) -> Address {
    Address {
        level: level.into(),
        cell: [x, 0],
    }
}

fn grid(walls: &[bool]) -> TileNavGrid2d {
    let size = [u32::try_from(walls.len()).unwrap(), 1];
    let mask = TileCollision2d::new(size, walls.to_vec()).unwrap();
    TileNavGrid2d::from_collision(size, &mask).unwrap()
}

fn building() -> Manifest {
    Manifest {
        version: 1,
        levels: vec![
            Level {
                id: "Верх".into(),
                map: "Лифт 1.TMX".into(),
            },
            Level {
                id: "B".into(),
                map: "tunnel.ypack".into(),
            },
        ],
        portals: vec![
            Portal {
                from: address("Верх", 1),
                to: address("B", 0),
                two_way: true,
            },
            Portal {
                from: address("B", 2),
                to: address("Верх", 3),
                two_way: false,
            },
        ],
        route: Some(Trip {
            start: address("Верх", 0),
            goal: address("Верх", 4),
        }),
    }
}

#[test]
fn plans_named_grids_and_keeps_each_floor_visit_separate() {
    let world = building();
    let data = world.encode().unwrap();
    let mut decoded = Manifest::parse(&data).unwrap();
    assert_eq!(decoded, world);
    let floor = grid(&[false, false, true, false, false]);
    let tunnel = grid(&[false; 3]);
    let grids = [("B", &tunnel), ("Верх", &floor)];
    let plan = decoded.plan(&grids).unwrap();
    assert_eq!(plan.steps(), Some(6));
    let visits = plan.segments().collect::<Vec<_>>();
    assert_eq!(visits.len(), 3);
    assert_eq!(visits[0], [(0, [0, 0]), (0, [1, 0])]);
    assert_eq!(visits[1], [(1, [0, 0]), (1, [1, 0]), (1, [2, 0])]);
    assert_eq!(visits[2], [(0, [3, 0]), (0, [4, 0])]);
    assert_eq!(plan.floors[0].exits[&[1, 0]], (1, [0, 0]));
    assert_eq!(plan.floors[0].pins.len(), 2);
    assert_eq!(plan.floors[0].exits.len(), 1);
    decoded.levels.reverse();
    let reordered = decoded.plan(&grids).unwrap();
    assert_eq!(reordered.steps(), Some(6));
    assert_eq!(reordered.floors[1].exits[&[1, 0]], (0, [0, 0]));
    assert_eq!(reordered.floors[0].exits[&[2, 0]], (1, [3, 0]));
}

#[test]
fn errors_in_grid_binding_area_and_passability_are_distinct() {
    let mut world = building();
    let floor = grid(&[false, false, true, false, false]);
    let tunnel = grid(&[false; 3]);
    let a = ("Верх", &floor);
    let b = ("B", &tunnel);
    for grids in [vec![a], vec![a, a], vec![a, b, b], vec![a, ("No", &tunnel)]] {
        assert!(matches!(world.plan(&grids), Err(WorldError::Invalid(_))));
    }
    let full = grid(&vec![false; MAX_CELLS / 2]);
    assert_eq!(
        world
            .plan(&[("Верх", &full), ("B", &full)])
            .unwrap()
            .steps(),
        Some(4)
    );
    let over = grid(&vec![false; MAX_CELLS / 2 + 1]);
    assert!(matches!(
        world.plan(&[("Верх", &over), ("B", &full)]),
        Err(WorldError::Invalid(_))
    ));
    let closed = grid(&[false, true, false]);
    assert!(matches!(
        world.plan(&[a, ("B", &closed)]),
        Err(WorldError::NoPath)
    ));
    let blocked = grid(&[true, false, false]);
    assert!(matches!(
        world.plan(&[a, ("B", &blocked)]),
        Err(WorldError::BlockedPortal(0))
    ));
    let trip = world.route.as_mut().unwrap();
    std::mem::swap(&mut trip.start, &mut trip.goal);
    assert!(matches!(world.plan(&[a, b]), Err(WorldError::NoPath)));
    world.route = None;
    let plan = world.plan(&[a, b]).unwrap();
    assert_eq!(plan.steps(), None);
    assert_eq!(plan.segments().count(), 0);
    world.route = Some(Trip {
        start: address("Верх", 0),
        goal: address("Верх", 0),
    });
    assert_eq!(world.plan(&[a, b]).unwrap().steps(), Some(0));
}

#[test]
fn every_edit_must_preserve_unique_exits_and_local_files() {
    for name in [
        "NUL.tmx",
        "com¹.backup.TMX",
        "../a.tmx",
        r"..\a.tmx",
        "a:b.tmx",
        "a.tmx ",
        "a.сом",
        "/a.tmx",
        &("ф".repeat(252) + ".tmx"),
    ] {
        assert!(sibling_name(name, &["tmx"]).is_err(), "{name:?}");
    }
    assert!(sibling_name("foo.abc/path", &["abc/path"]).is_err());
    let mut world = building();
    world.portals[1].from = address("B", 0);
    assert!(world.encode().is_err());
    world.portals[0].two_way = false;
    assert!(world.encode().is_ok());
    world.portals[1].to = address("B", 1);
    assert!(matches!(
        world.encode(),
        Err(WorldError::Navigation(LevelNavError2d::SameLevel))
    ));
    world.portals[1].to = address("other", 0);
    assert!(matches!(world.encode(), Err(WorldError::UnknownLevel(_))));
    world = building();
    world.route.as_mut().unwrap().goal = address("Gone", 2);
    assert!(matches!(world.encode(), Err(WorldError::UnknownLevel(_))));
    world = building();
    world.levels[1].id = "Верх".into();
    assert!(world.encode().is_err());
}

#[test]
fn untrusted_json_and_oversized_output_are_rejected() {
    let mut data = building().encode().unwrap();
    data.resize(MAX_FILE, b' ');
    assert_eq!(Manifest::parse(&data).unwrap(), building());
    data.push(b' ');
    assert!(Manifest::parse(&data).is_err());
    for bytes in [
        &b"{\"version\":1,\"levels\":[],\"version\":1}"[..],
        br#"{"version":1,"levels":[{"id":"a","map":"a.tmx","alias":"b"}]}"#,
        br#"{"version":1,"levels":[{"id":"a","map":"a.tmx"}],"unknown":1}"#,
        &[0xff, 0x80],
    ] {
        assert!(matches!(Manifest::parse(bytes), Err(WorldError::Json(_))));
    }
    let mut world = building();
    world.route = None;
    let a = "a".repeat(48);
    let b = "b".repeat(48);
    world.levels[0].id.clone_from(&a);
    world.levels[1].id.clone_from(&b);
    world.portals = (0..256)
        .map(|i| Portal {
            from: address(&a, i),
            to: address(&b, i),
            two_way: true,
        })
        .collect();
    assert_eq!(Manifest::parse(&world.encode().unwrap()).unwrap(), world);
    world.portals.push(Portal {
        from: address(&a, 256),
        to: address(&b, 256),
        two_way: false,
    });
    assert!(world.encode().is_err());
}

#[test]
fn temporary_cells_reroute_or_hide_only_the_affected_crossings() {
    let mut world = building();
    let floor = grid(&[false; 5]);
    let tunnel = grid(&[false; 3]);
    let grids = [("B", &tunnel), ("Верх", &floor)];
    let close = address("Верх", 2);
    assert_eq!(world.plan(&grids).unwrap().steps(), Some(4));
    let preview = |blocks: &[Address]| world.preview_plan(&grids, blocks).unwrap();
    assert_eq!(preview(std::slice::from_ref(&close)).steps(), Some(6));
    let blocked = preview(&[close, address("B", 0)]);
    assert_eq!(blocked.route, None);
    assert!(!blocked.floors[0].exits.contains_key(&[1, 0]));
    assert!(!blocked.floors[1].exits.contains_key(&[0, 0]));
    assert!(!blocked.floors[0].pins.contains(&[1, 0]));
    assert_eq!(blocked.floors[1].exits[&[2, 0]], (0, [3, 0]));
    assert_eq!(preview(&[address("Верх", 0)]).steps(), None);
    assert_eq!(preview(&[address("Верх", 4)]).steps(), None);
    assert_eq!(world.plan(&grids).unwrap().steps(), Some(4));

    world.route = None;
    world.portals.push(Portal {
        from: address("B", 1),
        to: address("Верх", 3),
        two_way: false,
    });
    let shared = world.preview_plan(&grids, &[address("B", 2)]).unwrap();
    assert!(shared.floors[0].pins.contains(&[3, 0]));
    assert_eq!(shared.floors[1].exits[&[1, 0]], (0, [3, 0]));
    let shut = world.preview_plan(&grids, &[address("Верх", 3)]).unwrap();
    assert!(!shut.floors[0].pins.contains(&[3, 0]));
    assert_eq!(shut.floors[1].exits.len(), 1);
}

#[test]
fn preview_checks_each_cell_even_without_an_authored_trip() {
    let mut world = building();
    world.route = None;
    let floor = grid(&[false, false, true, false, false]);
    let tunnel = grid(&[false; 3]);
    let grids = [("Верх", &floor), ("B", &tunnel)];
    let first = address("Верх", 0);
    for last in [
        first.clone(),
        address("B", 3),
        address("A", 0),
        address("Верх", 2),
    ] {
        assert!(world.preview_plan(&grids, &[first.clone(), last]).is_err());
    }
    assert!(matches!(
        world.preview_plan(&grids, &vec![first; MAX_BLOCKS + 1]),
        Err(WorldError::Invalid(_))
    ));
    let mut world = building();
    world.portals[0].to.cell[0] = 4;
    assert!(matches!(
        world.preview_plan(&grids, &[address("Верх", 1)]),
        Err(WorldError::BlockedPortal(0))
    ));
}

#[test]
fn addresses_use_the_same_level_and_cell_syntax_in_both_tools() {
    assert_eq!(Address::parse("Верх", "3,0").unwrap(), address("Верх", 3));
    assert_eq!(
        Address::parse("B-1_0", "0,4294967295").unwrap().cell,
        [0, u32::MAX]
    );
    for name in ["", "A B", "B/", "b.c", &"в".repeat(25)] {
        assert!(Address::parse(name, "0,0").is_err());
    }
    for xy in [
        "1",
        "3,0,1",
        "-0,1",
        "+0,1",
        "1,",
        ",1",
        " 1,2",
        "4294967296,1",
    ] {
        assert!(Address::parse("B", xy).is_err());
    }
}
