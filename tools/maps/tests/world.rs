use mapkit::{
    Cell, Document, Layer,
    world::{Address, Manifest, Tile, WorldDocument, WorldError},
};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::{TempDir, tempdir};

fn fixture() -> (TempDir, PathBuf) {
    let dir = tempdir().unwrap();
    for file in ["survey.tmx", "upper.tmx", "post07.png", "levels.yworld"] {
        fs::copy(Path::new("examples").join(file), dir.path().join(file)).unwrap();
    }
    let project = dir.path().join("levels.yworld");
    (dir, project)
}

fn cli(input: &Path, code: i32) -> Value {
    let result = Command::new(env!("CARGO_BIN_EXE_mapcheck"))
        .args(["world", "--json"])
        .arg(input)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(code), "{result:?}");
    serde_json::from_slice(&result.stdout).unwrap()
}

#[test]
fn build_rename_reorder_reopen_and_remove_only_the_reference() {
    let (dir, sample) = fixture();
    let mut doc = WorldDocument::from_map(&dir.path().join("survey.tmx")).unwrap();
    assert!(doc.changed());
    assert!(doc.save().is_err());
    let archive = doc.manifest().clone();
    assert!(doc.add_map(&dir.path().join("absent.tmx"), "Верх").is_err());
    assert!(doc.add_map(&dir.path().join("upper.tmx"), "Этаж1").is_err());
    assert!(
        doc.add_map(Path::new("examples/upper.tmx"), "Верх")
            .is_err()
    );
    assert_eq!(doc.manifest(), &archive);
    doc.rename_level(0, "Тоннель").unwrap();
    doc.add_map(&dir.path().join("upper.tmx"), "Верх").unwrap();
    let upper = doc.sheet(1).unwrap();
    assert_eq!(upper.grid(), [17, 11]);
    assert_eq!(upper.tile([8, 5]), Some(Tile::Wall));
    assert!(!upper.walkable([8, 5]));
    assert_eq!(upper.tile([u32::MAX, 0]), None);
    let links = Manifest::parse(&fs::read(&sample).unwrap()).unwrap();
    doc.replace(links).unwrap();
    doc.rename_level(1, "Мост").unwrap();
    assert!(doc.rename_level(0, "Мост").is_err());
    let mut current = doc.manifest().clone();
    assert_eq!(current.portals[0].from.level, "Мост");
    assert_eq!(current.portals[1].to.level, "Мост");
    let trip = current.route.as_ref().unwrap();
    assert_eq!(
        (trip.goal.level.as_str(), trip.start.level.as_str()),
        ("Мост", "Мост")
    );
    current.levels.reverse();
    doc.replace(current).unwrap();
    assert_eq!(doc.plan().unwrap().floors[0].exits[&[6, 5]], (1, [4, 14]));
    assert!(doc.save_as(&sample).is_err());
    let path = dir.path().join("Север 1.yworld");
    doc.save_as(&path).unwrap();
    assert!(!doc.changed());
    let mut doc = WorldDocument::open(&path).unwrap();
    assert_eq!(doc.plan().unwrap().steps(), Some(35));
    doc.remove_level(0).unwrap();
    assert!(doc.changed());
    assert!(doc.manifest().route.is_none());
    assert!(doc.manifest().portals.is_empty());
    assert!(doc.remove_level(0).is_err());
    doc.save().unwrap();
    assert!(!doc.changed());
    assert_eq!(cli(&path, 0)["status"], "ready");
    assert_eq!(
        fs::read(dir.path().join("upper.tmx")).unwrap(),
        include_bytes!("../examples/upper.tmx").as_slice()
    );
}

#[test]
fn cli_distinguishes_a_blocked_link_an_impossible_trip_and_an_invalid_file() {
    let (_dir, path) = fixture();
    let report = cli(&path, 0);
    assert_eq!(report["status"], "found");
    assert_eq!(report["steps"], 35);
    let visits = report["visits"].as_array().unwrap();
    assert_eq!(visits.len(), 3);
    assert_eq!(visits[0]["level"], "Верх");
    assert_eq!(visits[1]["level"], "Тоннель");
    assert_eq!(visits[2]["level"], "Верх");
    assert_eq!(
        visits
            .iter()
            .map(|v| v["cells"].as_array().unwrap().len())
            .sum::<usize>(),
        36
    );
    let mut invalid = Manifest::parse(&fs::read(&path).unwrap()).unwrap();
    let route = invalid.route.as_mut().unwrap();
    std::mem::swap(&mut route.start, &mut route.goal);
    fs::write(&path, invalid.encode().unwrap()).unwrap();
    assert_eq!(cli(&path, 1)["status"], "unreachable");
    invalid.portals[0].from.cell = [8, 5];
    fs::write(&path, invalid.encode().unwrap()).unwrap();
    assert_eq!(cli(&path, 1)["status"], "blocked_portal");
    let mut doc = WorldDocument::open(&path).unwrap();
    assert!(matches!(doc.plan(), Err(WorldError::BlockedPortal(0))));
    let bytes = fs::read(&path).unwrap();
    assert!(doc.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), bytes);
    let mut fixed = doc.manifest().clone();
    fixed.portals[0].from.cell = [6, 5];
    fixed.portals[1].two_way = true;
    doc.replace(fixed).unwrap();
    doc.save().unwrap();
    assert_eq!(cli(&path, 0)["steps"], 35);
    fs::write(&path, b"{}").unwrap();
    assert_eq!(cli(&path, 2)["status"], "invalid");
}

#[test]
fn rejects_stale_map_atlas_or_project_without_throwing_away_edits() {
    let (dir, path) = fixture();
    let mut doc = WorldDocument::open(&path).unwrap();
    doc.rename_level(0, "Подвал").unwrap();
    let mut map = Document::open(&dir.path().join("upper.tmx")).unwrap();
    assert!(map.map.paint(Layer::Walls, Cell::new(8, 5), false));
    map.save().unwrap();
    assert!(doc.save().is_err());
    assert!(doc.changed());
    let zip = dir.path().join("stale.zip");
    assert!(doc.export_zip(&zip).is_err());
    assert!(!zip.exists());
    doc.reload_maps().unwrap();
    assert_eq!(doc.plan().unwrap().steps(), Some(10));
    assert_eq!(doc.manifest().levels[0].id, "Подвал");
    doc.save().unwrap();
    let atlas = dir.path().join("post07.png");
    let original = fs::read(&atlas).unwrap();
    fs::write(&atlas, b"broken image").unwrap();
    assert!(doc.save().is_err());
    assert!(doc.reload_maps().is_err());
    assert_eq!(doc.plan().unwrap().steps(), Some(10));
    fs::write(&atlas, original).unwrap();
    fs::write(&path, b"external edits").unwrap();
    assert!(doc.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), b"external edits");
    let copy = dir.path().join("copy.yworld");
    doc.save_as(&copy).unwrap();
    assert_eq!(cli(&copy, 0)["steps"], 10);
}

#[test]
fn bundles_shared_sources_once_and_runs_without_sidecars() {
    let (dir, path) = fixture();
    let mut doc = WorldDocument::open(&path).unwrap();
    doc.add_map(&dir.path().join("upper.tmx"), "Балкон")
        .unwrap();
    let archive = dir.path().join("world.zip");
    doc.export_zip(&archive).unwrap();
    let bytes = fs::read(&archive).unwrap();
    assert!(doc.export_zip(&archive).is_err());
    assert_eq!(fs::read(&archive).unwrap(), bytes);
    assert!(doc.export_zip(&dir.path().join("bad.tmx")).is_err());
    let direct = WorldDocument::open(&archive).unwrap();
    assert_eq!(direct.plan().unwrap(), doc.plan().unwrap());
    assert_eq!(cli(&archive, 0)["steps"], 35);
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    assert_eq!(zip.len(), 3);
    let extracted = tempdir().unwrap();
    for file in ["world.yworld", "level-1.ypack", "level-2.ypack"] {
        let mut reader = zip.by_name(file).unwrap();
        let mut output = fs::File::create_new(extracted.path().join(file)).unwrap();
        std::io::copy(&mut reader, &mut output).unwrap();
    }
    let packaged = extracted.path().join("world.yworld");
    let loaded = WorldDocument::open(&packaged).unwrap();
    assert_eq!(loaded.plan().unwrap(), doc.plan().unwrap());
    assert_eq!(
        loaded.manifest().levels[1].map,
        loaded.manifest().levels[2].map
    );
    assert_eq!(cli(&packaged, 0)["steps"], 35);
    let target = tempdir().unwrap();
    let shot = loaded.snapshot(target.path()).unwrap();
    assert_eq!(fs::read(&packaged).unwrap(), fs::read(&shot).unwrap());
    assert!(loaded.snapshot(target.path()).is_err());
    let broken = extracted.path().join("level-1.ypack");
    fs::write(&broken, b"bad").unwrap();
    assert!(WorldDocument::open(&packaged).is_err());
    assert!(
        loaded
            .export_zip(&extracted.path().join("bad.zip"))
            .is_err()
    );
    assert_eq!(cli(&shot, 0)["steps"], 35);
}

#[test]
fn edit_zip_in_memory_and_undo_after_saving_a_subset_elsewhere() {
    let (dir, path) = fixture();
    let archive = dir.path().join("Проект.ZIP");
    WorldDocument::open(&path)
        .unwrap()
        .export_zip(&archive)
        .unwrap();
    let original = fs::read(&archive).unwrap();
    fs::write(dir.path().join("level-1.ypack"), b"unrelated").unwrap();
    let mut doc = WorldDocument::open(&archive).unwrap();
    assert!(doc.is_bundle());
    assert!(!doc.changed());
    assert_eq!(cli(&archive, 0)["steps"], 35);
    let baseline = doc.manifest().clone();
    assert!(doc.add_map(&dir.path().join("upper.tmx"), "Чужая").is_err());
    let mut external = baseline.clone();
    external.levels[1].map = "upper.tmx".into();
    assert!(doc.replace(external).is_err());
    assert!(doc.reload_maps().is_err());
    assert_eq!(doc.manifest(), &baseline);

    doc.remove_level(0).unwrap();
    doc.rename_level(0, "Башня").unwrap();
    assert!(matches!(doc.plan(), Err(WorldError::NoPath)));
    let invalid = dir.path().join("Нет пути.zip");
    assert!(doc.save_as(&invalid).is_err());
    assert!(!invalid.exists());
    let mut upper = doc.manifest().clone();
    upper.route = None;
    doc.replace(upper).unwrap();
    assert!(doc.changed());
    assert!(doc.save().is_err());
    assert!(doc.save_as(&archive).is_err());
    assert!(doc.save_as(&dir.path().join("lost.yworld")).is_err());
    assert_eq!(doc.path(), Some(archive.as_path()));
    assert!(doc.changed());
    let other = tempdir().unwrap();
    let copy = other.path().join("Копия.zip");
    doc.save_as(&copy).unwrap();
    assert!(!doc.changed());
    assert_eq!(doc.path(), Some(copy.as_path()));
    let subset = WorldDocument::open(&copy).unwrap();
    assert_eq!(subset.manifest(), doc.manifest());
    assert_eq!(subset.sheet(0).unwrap().grid(), [17, 11]);
    assert!(subset.sheet(1).is_none());
    doc.replace(baseline.clone()).unwrap();
    assert!(doc.changed());
    let snap = tempdir().unwrap();
    let preview = doc.snapshot(snap.path()).unwrap();
    assert_eq!(cli(&preview, 0)["steps"], 35);
    assert_eq!(doc.manifest(), &baseline);
    let full = other.path().join("Полный.zip");
    doc.save_as(&full).unwrap();
    assert_eq!(cli(&full, 0)["steps"], 35);
    assert_eq!(fs::read(&archive).unwrap(), original);
    assert_eq!(
        fs::read(dir.path().join("level-1.ypack")).unwrap(),
        b"unrelated"
    );
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 2);
}

#[test]
fn malformed_zip_fails_instead_of_reading_the_adjacent_world() {
    let (dir, path) = fixture();
    let bundle = dir.path().join("broken.zip");
    fs::write(&bundle, b"bad zip").unwrap();
    fs::copy(path, dir.path().join("world.yworld")).unwrap();
    assert!(WorldDocument::open(&bundle).is_err());
    assert_eq!(cli(&bundle, 2)["status"], "invalid");
    assert_eq!(fs::read(&bundle).unwrap(), b"bad zip");
}

fn reach(input: &Path, id: &str, cell: &str, code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_mapcheck"))
        .args(["reach", "--json"])
        .arg(input)
        .args([id, cell])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn reverse_links_identify_cells_that_cannot_reach_the_goal_on_either_input() {
    let (dir, path) = fixture();
    let mut doc = WorldDocument::open(&path).unwrap();
    let file = dir.path().join("Этажи.zip");
    doc.export_zip(&file).unwrap();
    let goal = doc.manifest().route.as_ref().unwrap().goal.clone();
    let coverage = doc.reach(&goal).unwrap();
    assert_eq!(coverage.levels[1].distance([3, 5]), Some(35));
    assert_eq!(coverage.levels[1].distance(goal.cell), Some(0));
    assert_eq!(coverage.levels[1].distance([8, 5]), None);
    assert_eq!(coverage.levels[0].distance([u32::MAX, 0]), None);
    assert_eq!(coverage.levels[0].distance([21, 14]), Some(4));
    let inside = WorldDocument::open(&file).unwrap().reach(&goal).unwrap();
    assert_eq!(coverage, inside);
    let mut stale = inside.levels[0].clone();
    stale.grid = [u32::MAX; 2];
    assert_eq!(stale.distance([0, u32::MAX - 1]), None);
    let forward = reach(&path, "Верх", "13,5", 0);
    assert_eq!(forward, reach(&file, "Верх", "13,5", 0));
    assert_eq!(forward["status"], "complete");
    assert_eq!(forward["walkable"], forward["reachable"]);
    assert_eq!(forward["goal"]["level"], "Верх");
    assert!(forward["levels"][1].get("distances").is_none());
    let reverse = reach(&file, "Верх", "3,5", 1);
    assert_eq!(reverse["status"], "partial");
    assert_eq!(
        reverse["levels"][1]["first_unreachable"],
        serde_json::json!([9, 1])
    );
    assert_eq!(reverse["levels"][0]["first_unreachable"], Value::Null);
    let mut changed = doc.manifest().clone();
    changed.portals[1].two_way = true;
    doc.replace(changed).unwrap();
    let other = dir.path().join("Обратно.yworld");
    doc.save_as(&other).unwrap();
    assert_eq!(reach(&other, "Верх", "3,5", 0)["status"], "complete");
}

#[test]
fn reach_distinguishes_invalid_input_walls_and_missing_portals() {
    let (_dir, path) = fixture();
    let wall = reach(&path, "Верх", "8,5", 1);
    assert_eq!(wall["status"], "blocked_goal");
    assert_eq!(wall["reachable"], 0);
    for (name, point) in [
        ("Верх", "-1,0"),
        ("Верх", "0,,0"),
        ("Верх", "0,0,1"),
        ("Верх", "4294967296,1"),
        ("Верх", "17,0"),
        ("другой", "0,1"),
    ] {
        assert_eq!(reach(&path, name, point, 2)["status"], "invalid");
    }
    let mut m = Manifest::parse(&fs::read(&path).unwrap()).unwrap();
    m.portals.pop();
    fs::write(&path, m.encode().unwrap()).unwrap();
    assert_eq!(cli(&path, 1)["status"], "unreachable");
    let report = reach(&path, "Верх", "13,5", 1);
    assert_eq!(report["status"], "partial");
    assert_eq!(report["levels"][0]["reachable"], 0);
    assert!(report["levels"][0]["max_steps"].is_null());
    m.portals[0].from.cell = [8, 5];
    fs::write(&path, m.encode().unwrap()).unwrap();
    assert_eq!(reach(&path, "Верх", "13,5", 1)["status"], "blocked_portal");
}

#[test]
fn a_new_invalid_exit_does_not_replace_the_active_project() {
    let (dir, path) = fixture();
    let mut doc = WorldDocument::open(&path).unwrap();
    let before = doc.manifest().clone();
    let mut ambiguous = before.clone();
    ambiguous.portals[1].from = Address {
        level: "Тоннель".into(),
        cell: [4, 14],
    };
    assert!(doc.replace(ambiguous).is_err());
    let mut outside = before.clone();
    outside.levels[0].map = "../other.tmx".into();
    assert!(doc.replace(outside).is_err());
    assert_eq!(doc.manifest(), &before);
    assert!(!doc.changed());
    let folder = tempdir().unwrap();
    assert!(doc.save_as(&folder.path().join("move.yworld")).is_err());
    assert!(doc.save_as(&dir.path().join("overwrite.tmx")).is_err());
    assert!(doc.save_as(&dir.path().join("NUL.yworld")).is_err());
    assert!(!doc.changed());
}

#[test]
fn closing_the_tunnel_only_affects_this_request() {
    let (dir, path) = fixture();
    let doc = WorldDocument::open(&path).unwrap();
    let zip = dir.path().join("Закрытый проход.zip");
    doc.export_zip(&zip).unwrap();
    let goal = doc.manifest().route.as_ref().unwrap().goal.clone();
    let closed = [Address::parse("Тоннель", "21,14").unwrap()];
    let report = doc.reach_with_obstacles(&goal, &closed).unwrap();
    assert_eq!(report.blocked, closed);
    assert_eq!(report.levels[1].distance([3, 5]), None);
    assert_eq!(report.levels[1].distance(goal.cell), Some(0));
    assert_eq!(
        report.levels[0].walkable + 1,
        doc.reach(&goal).unwrap().levels[0].walkable
    );
    assert_eq!(doc.plan().unwrap().steps(), Some(35));
    assert!(!doc.changed());
    for input in [&path, &zip] {
        let before = fs::read(input).unwrap();
        let probe = |args: &[&str], code| {
            let output = Command::new(env!("CARGO_BIN_EXE_mapcheck"))
                .args(["reach", "--json"])
                .arg(input)
                .args(["Верх", "13,5"])
                .args(args)
                .output()
                .unwrap();
            assert_eq!(output.status.code(), Some(code), "{output:?}");
            serde_json::from_slice::<Value>(&output.stdout).unwrap()
        };
        let single = probe(&["--block", "Тоннель", "21,14"], 1);
        assert_eq!(single["status"], "partial");
        assert_eq!(single["walkable"], 429);
        assert_eq!(single["reachable"], 53);
        assert_eq!(single["blocked"], serde_json::json!(closed));
        let pair = probe(
            &["--block", "Верх", "10,5", "--block", "Тоннель", "21,14"],
            1,
        );
        assert_eq!(pair["walkable"], 428);
        assert_eq!(pair["reachable"], 52);
        let goal = probe(&["--block", "Верх", "13,5"], 1);
        assert_eq!(goal["status"], "blocked_goal");
        assert_eq!(goal["reachable"], 0);
        let clean = probe(&[], 0);
        assert_eq!(clean["reachable"], 430);
        assert!(clean.get("blocked").is_none());
        assert_eq!(fs::read(input).unwrap(), before);
    }
}

#[test]
fn invalid_preview_arguments_are_reported_as_input_errors() {
    let (_dir, path) = fixture();
    for args in [
        &["--block"][..],
        &["--block", "Верх"],
        &["--other", "Верх", "1,5"],
        &["--block", "Верх", "8,5"],
        &["--block", "Верх", "1,5", "--block", "Верх", "1,5"],
        &["--block", "Верх", "17,5"],
        &["--block", "Другой", "3,5"],
        &["--block", "Верх", "-1,1"],
        &["--block", "Верх", "1,1", "extra"],
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_mapcheck"))
            .args(["reach", "--json"])
            .arg(&path)
            .args(["Верх", "13,5"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{args:?} {output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(report["status"], "invalid");
        assert!(report.get("reachable").is_none());
    }
}
