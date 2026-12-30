use super::*;
use serde_json::{Value, json};
use yuyib::profile_2d::world_file::MAX_LEVELS;

const EXAMPLE: &[u8] = include_bytes!("../../../../tools/maps/examples/levels.yworld");

fn parse(value: &Value) -> Result<Manifest> {
    Ok(Manifest::parse(&serde_json::to_vec(value)?)?)
}

fn plan(value: &Value) -> Result<(Vec<Overlay>, Option<usize>)> {
    let manifest = parse(value)?;
    let mut grids = Vec::new();
    for level in &manifest.levels {
        let path = Path::new("../../tools/maps/examples").join(&level.map);
        let (map, _) = map::read_parts(&path)?;
        grids.push(Terrain::new(&map, true)?.nav(map.grid())?);
    }
    overlays(
        &manifest,
        &manifest
            .levels
            .iter()
            .zip(&grids)
            .map(|(level, grid)| (level.id.as_str(), grid))
            .collect::<Vec<_>>(),
    )
}

#[test]
fn accepts_only_local_bounded_maps_and_unambiguous_ids() -> Result<()> {
    let source: Value = serde_json::from_slice(EXAMPLE)?;
    assert!(parse(&source).is_ok());
    for name in [
        "",
        "../map.tmx",
        r"..\map.tmx",
        r"X:\map.tmx",
        "X:map.tmx",
        "/map.tmx",
        "//example/map.tmx",
        "NUL.tmx",
        "lpt².backup.ypack",
        "con .tmx",
        "name:extra.tmx",
        "map.bin",
        "map.tmx ",
        ".ypack",
    ] {
        let mut bad = source.clone();
        bad["levels"][0]["map"] = json!(name);
        assert!(parse(&bad).is_err(), "{name:?}");
    }
    for id in ["", "Верх", "has space", "x/y", "x\ny", &"я".repeat(25)] {
        let mut bad = source.clone();
        bad["levels"][0]["id"] = json!(id);
        assert!(parse(&bad).is_err(), "{id:?}");
    }
    let valid = json!({"version":1,"levels":[{"id":"а_1-А","map":"Блок 1.v2.YPACK"}]});
    let ok = parse(&valid)?;
    let empty = route::navigation([1, 1], &[false], None)?;
    let (levels, steps) = overlays(&ok, &[("а_1-А", &empty)])?;
    assert_eq!(steps, None);
    assert!(levels[0].pins.is_empty() && levels[0].path.is_empty());

    assert!(Manifest::parse(&vec![b' '; MAX_FILE + 1]).is_err());
    assert!(Manifest::parse(br#"{"version":1,"version":1,"levels":[]}"#).is_err());
    let mut bad = source.clone();
    bad["levels"] = json!([]);
    assert!(parse(&bad).is_err());
    bad["levels"] = Value::Array(
        (0..=MAX_LEVELS)
            .map(|n| json!({"id":n.to_string(),"map":"a.tmx"}))
            .collect(),
    );
    assert!(parse(&bad).is_err());
    let mut many = source.clone();
    many["portals"] = Value::Array(vec![source["portals"][0].clone(); 257]);
    assert!(parse(&many).is_err());
    for (key, value) in [("version", json!(2)), ("typo", json!(1))] {
        let mut bad = source.clone();
        bad[key] = value;
        assert!(parse(&bad).is_err());
    }
    Ok(())
}

#[test]
fn changing_floors_splits_the_upper_route_at_the_wall() -> Result<()> {
    let mut source: Value = serde_json::from_slice(EXAMPLE)?;
    let (views, steps) = plan(&source)?;
    assert_eq!(steps, Some(35));
    assert_eq!(views[0].pins, BTreeSet::from([[4, 14], [21, 14]]));
    assert_eq!(views[1].pins, BTreeSet::from([[6, 5], [10, 5]]));
    assert_eq!(views[1].exits.len(), 1);
    assert_eq!(views[1].exits[&[6, 5]], (0, [4, 14]));
    assert_eq!(views[0].exits[&[4, 14]], (1, [6, 5]));
    assert_eq!(views[0].exits[&[21, 14]], (1, [10, 5]));
    let covers = |x: f32| {
        views[1].path.iter().any(|s| {
            (s.center[0] - x).abs() <= s.size[0] * 0.5
                && (s.center[1] - 5.5).abs() <= s.size[1] * 0.5
        })
    };
    assert!(covers(3.5) && covers(6.5) && covers(10.5) && covers(13.5));
    assert!(!covers(7.5) && !covers(8.5) && !covers(9.5));
    source["route"]["start"]["cell"] = json!([13, 5]);
    source["route"]["goal"]["cell"] = json!([3, 5]);
    assert!(plan(&source).is_err());
    source["portals"][1]["two_way"] = json!(true);
    assert_eq!(plan(&source)?.1, Some(35));
    Ok(())
}

#[test]
fn incomplete_routes_and_invalid_transfers_fail_before_drawing() -> Result<()> {
    let source: Value = serde_json::from_slice(EXAMPLE)?;
    for (path, value) in [
        ("/portals/0/from/level", json!("Absent")),
        ("/portals/1/to/cell", json!([8, 5])),
        ("/portals/0/to/cell", json!([26, 0])),
        ("/portals/0/from/cell", json!([1, -1])),
        ("/portals/0/from/cell", json!([1, 0, 0])),
        ("/portals/0/to", json!({"level":"Верх","cell":[13,5]})),
        ("/portals/1/from/cell", json!([4, 14])),
        ("/route/start/level", json!("Other")),
        ("/route/goal/cell", json!([0, 0])),
        ("/route/goal/cell", json!([4294967295u32, 1])),
        ("/portals", json!([])),
    ] {
        let mut bad = source.clone();
        *bad.pointer_mut(path).unwrap() = value;
        assert!(plan(&bad).is_err(), "accepted {path}");
    }
    let mut pins = source.clone();
    pins.as_object_mut().unwrap().remove("route");
    let (views, steps) = plan(&pins)?;
    assert!(steps.is_none());
    assert!(views.iter().all(|v| v.path.is_empty() && v.pins.len() == 2));
    Ok(())
}

#[test]
fn limits_count_all_loaded_levels_including_repeated_maps() -> Result<()> {
    let (sample, png) = map::read_parts(Path::new("../../tools/maps/examples/survey.tmx"))?;
    let cells = 26 * 18;
    let mut budget = Budget {
        cells: MAX_CELLS - cells,
        layer_cells: 512 * 1024 - cells * sample.visual_layers().len(),
        pixels: 32 * 1024 * 1024 - 64 * 32,
        encoded: 32 * 1024 * 1024 - png.len(),
    };
    budget.include(&sample, png.len())?;
    for mut full in [
        Budget {
            cells: budget.cells,
            ..Budget::default()
        },
        Budget {
            layer_cells: budget.layer_cells,
            ..Budget::default()
        },
        Budget {
            pixels: budget.pixels,
            ..Budget::default()
        },
        Budget {
            encoded: budget.encoded,
            ..Budget::default()
        },
    ] {
        assert!(full.include(&sample, png.len()).is_err());
    }
    Ok(())
}
