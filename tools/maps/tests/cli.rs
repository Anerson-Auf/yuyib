use std::{fs, path::Path, process::Command};

fn run(dir: &Path, args: &[&str], expected: i32) -> String {
    let out = Command::new(env!("CARGO_BIN_EXE_mapcheck"))
        .current_dir(dir)
        .args(args)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(expected),
        "{args:?} {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}
#[test]
fn route_accepts_marker_names_or_cells_and_preserves_input() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    run(d, &["demo", "план.tmx"], 0);
    let before = fs::read(d.join("план.tmx")).unwrap();
    let json = |a, b, code| -> serde_json::Value {
        serde_json::from_str(&run(d, &["route", "--json", "план.tmx", a, b], code)).unwrap()
    };
    let route = json("origin", "target", 0);
    assert_eq!(route["steps"], 29);
    assert_eq!(route["path"].as_array().unwrap().len(), 30);
    assert_eq!(route, json("3,14", "22,14", 0));
    assert_eq!(json("origin", "origin", 0)["steps"], 0);
    assert_eq!(json("0,0", "target", 1)["status"], "blocked_start");
    let wall = json("origin", "0,0", 1);
    assert_eq!(wall["status"], "blocked_goal");
    assert!(wall["steps"].is_null() && wall["path"].as_array().unwrap().is_empty());
    for bad in [
        "missing",
        "3,4,0",
        "99999999999,0",
        "26,17",
        "0,18",
        "-1,1",
        "1,",
        "1, 0",
    ] {
        run(d, &["route", "план.tmx", bad, "target"], 2);
    }
    let ambiguous = String::from_utf8(before.clone())
        .unwrap()
        .replace("name=\"target\"", "name=\"origin\"");
    fs::write(d.join("ambiguous.tmx"), ambiguous).unwrap();
    run(d, &["route", "ambiguous.tmx", "origin", "axis_s"], 2);
    assert_eq!(fs::read(d.join("план.tmx")).unwrap(), before);
}

#[test]
fn command_sequence_in_a_folder_with_spaces() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("Новый проект");
    fs::create_dir(&dir).unwrap();
    run(&dir, &["new", "plan.tmx", "8", "6"], 0);
    run(&dir, &["new", "plan.tmx", "8", "6"], 2);
    run(&dir, &["demo", "example.tmx"], 0);
    run(&dir, &["atlas", "post07.png"], 0);
    run(&dir, &["diff", "plan.tmx", "plan.tmx"], 0);
    let diff = run(&dir, &["diff", "--json", "plan.tmx", "example.tmx"], 1);
    let values: serde_json::Value = serde_json::from_str(&diff).unwrap();
    assert_eq!(values["markers"].as_array().unwrap().len(), 8);
    assert_eq!(values["dimensions"][0], serde_json::json!([8, 6]));
    run(&dir, &["diff", "missing.tmx", "plan.tmx"], 2);
    let a = mapkit::encode_rgba(32, 32, &[101; 32 * 32 * 4]).unwrap();
    let b = mapkit::encode_rgba(32, 32, &[201; 32 * 32 * 4]).unwrap();
    fs::write(dir.join("пол.png"), a).unwrap();
    fs::write(dir.join("стена.png"), b).unwrap();
    run(&dir, &["tiles", "пол.png", "стена.png", "custom.png"], 0);
    let result = mapkit::Atlas::open(&dir.join("custom.png")).unwrap();
    for row in result.pixels().as_chunks::<256>().0 {
        assert_eq!(&row[..128], &[101; 128]);
        assert_eq!(&row[128..], &[201; 128]);
    }
    run(&dir, &["tiles", "пол.png", "стена.png", "custom.png"], 2);
    run(&dir, &["tiles", "пол.png", "custom.png", "invalid.png"], 2);
    assert!(!dir.join("invalid.png").exists());
    let ok = run(&dir, &["check", "--json", "plan.tmx", "example.tmx"], 0);
    let json: serde_json::Value = serde_json::from_str(&ok).unwrap();
    assert_eq!(json["files"][0]["width"], 8);
    assert_eq!(json["files"][1]["markers"], 8);
    run(&dir, &["export", "example.tmx", "screen.png"], 0);
    run(&dir, &["export", "example.tmx", "data.json"], 0);
    run(&dir, &["pack", "example.tmx", "packet.zip"], 0);
    run(&dir, &["pack", "example.tmx", "packet.zip"], 2);
    run(&dir, &["new", "bad.tmx", "2", "6"], 2);
    assert!(!dir.join("bad.tmx").exists());
    let src = fs::read_to_string(dir.join("example.tmx")).unwrap();
    fs::write(
        dir.join("warn.tmx"),
        src.replace("value=\"target\"", "value=\"origin\""),
    )
    .unwrap();
    run(&dir, &["check", "warn.tmx"], 0);
    run(&dir, &["check", "--strict", "warn.tmx"], 1);
    fs::write(
        dir.join("fault.tmx"),
        src.replace("value=\"target\"", "value=\"no_point\""),
    )
    .unwrap();
    let bad = run(&dir, &["check", "--json", "fault.tmx"], 1);
    let json: serde_json::Value = serde_json::from_str(&bad).unwrap();
    assert_eq!(json["files"][0]["issues"][0]["code"], "REF_MISSING");
    let both = run(&dir, &["check", "--json", "fault.tmx", "missing.tmx"], 2);
    assert!(both.contains("REF_MISSING") && both.contains("missing.tmx"));
    run(&dir, &["export", "fault.tmx", "broken.png"], 2);
    assert!(!dir.join("broken.png").exists());
}

#[test]
fn scan_streams_independent_records_and_a_stable_summary() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let scan = |status| run(p, &["scan", ".", "--json"], status);
    let read = |s: String| serde_json::from_str::<serde_json::Value>(&s).unwrap();
    assert_eq!(read(scan(1))["summary"]["total"], 0);
    let inaccessible = read(run(p, &["scan", "--json", "нет"], 2));
    assert_eq!(inaccessible["summary"]["scan_errors"], 1);
    for name in [
        "Б",
        "А",
        "out",
        "Б/.git",
        "А/target",
        "Б/exports",
        "А/build",
    ] {
        let d = p.join(name);
        fs::create_dir(&d).unwrap();
        mapkit::Document::new(mapkit::Map::demo())
            .save_as(&d.join("план.tmx"))
            .unwrap();
    }
    let raw = scan(0);
    assert_eq!(raw, scan(0));
    let json = read(raw);
    assert_eq!(json["files"][0]["path"], "А/план.tmx");
    assert_eq!(json["files"][1]["path"], "Б/план.tmx");
    assert_eq!(json["summary"]["passed"], 2);
    assert_eq!(json["summary"]["other_files"], 2);
    assert_eq!(json["summary"]["skipped"], 5);
    assert!(json["skipped"][0]["reason"].is_string());
    let warn = p.join("А/план.tmx");
    let source = fs::read_to_string(&warn).unwrap();
    fs::write(
        &warn,
        source.replace("value=\"target\"", "value=\"origin\""),
    )
    .unwrap();
    assert_eq!(read(scan(0))["files"][0]["issues"][0]["code"], "REF_SELF");
    assert_eq!(
        read(run(p, &["scan", "--strict", ".", "--json"], 1))["summary"]["invalid"],
        1
    );
    fs::write(p.join("bad.TMX"), b"invalid").unwrap();
    let broken = read(scan(2));
    assert_eq!(broken["summary"]["unreadable"], 1);
    assert_eq!(broken["files"][0]["path"], "bad.TMX");
    assert_eq!(broken["summary"]["passed"], 2);
    let plain = run(p, &["scan", "."], 2);
    assert!(plain.contains("Б/план.tmx") && plain.contains("ПРОПУСК"));
    run(p, &["scan", ".", "."], 2);
}

#[cfg(any(windows, unix))]
#[test]
fn scan_does_not_follow_links() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("broken.tmx"), b"broken").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), p.join("link")).unwrap();
    #[cfg(windows)]
    if let Err(e) = std::os::windows::fs::symlink_dir(outside.path(), p.join("link")) {
        assert_eq!(e.raw_os_error(), Some(1314));
        return;
    }
    let value = run(p, &["scan", ".", "--json"], 1);
    assert!(value.contains("link") && !value.contains("broken"));
    run(p, &["scan", "link"], 2);
}

#[test]
fn catalog_keeps_internal_and_unknown_distinct_and_checks_each_field() {
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    fs::create_dir(p.join("Наборы")).unwrap();
    fs::write(
        p.join("Наборы/Плитка.png"),
        mapkit::Atlas::builtin().bytes(),
    )
    .unwrap();
    let path = p.join("каталог.json");
    let mut row = json!({"path":"Наборы/Плитка.png","author":"Участники примера","source":"https://example.invalid/original","distribution":"allowed","comment":"Образец"});
    let save = |assets: serde_json::Value| {
        fs::write(
            &path,
            serde_json::to_vec(&json!({"version":1,"assets":assets})).unwrap(),
        )
        .unwrap()
    };
    save(json!([row]));
    let plain = run(p, &["assets", "каталог.json"], 0);
    assert!(!plain.contains("example.invalid"));
    row["distribution"] = "internal".into();
    save(json!([row]));
    assert!(run(p, &["assets", "каталог.json"], 0).contains("INTERNAL"));
    save(
        json!([row,row,{"path":"Наборы/плитка.png","source":"Описание","author":" ","distribution":"unknown"},
        {"path":"../нет.png"},{"path":"Наборы/нет.png"},{"path":"C:/bad.png"},{"path":"Наборы"},{"path":"a\\b.png"},
        {"path":"plan.png:stream"},{"path":"./Плитка.png"},{"path":"Наборы/NUL.png"},{"path":"//example.invalid/share/asset.png"}]),
    );
    let output = run(p, &["assets", "каталог.json", "--json"], 1);
    let json: serde_json::Value = serde_json::from_str(&output).unwrap();
    let issues = json["issues"].as_array().unwrap();
    let has = |row, code: &str| {
        issues
            .iter()
            .any(|issue| issue["row"].as_u64() == Some(row) && issue["code"] == code)
    };
    for (row, code) in [
        (2, "DUPLICATE"),
        (3, "CASE"),
        (3, "DUPLICATE"),
        (3, "AUTHOR"),
        (3, "UNKNOWN"),
        (4, "PATH"),
        (5, "MISSING"),
        (5, "SOURCE"),
        (6, "PATH"),
        (7, "TYPE"),
        (8, "PATH"),
        (9, "PATH"),
        (10, "PATH"),
        (11, "PATH"),
        (12, "PATH"),
    ] {
        assert!(has(row, code), "{row} {code}");
    }
    assert_eq!(json["internal"].as_array().unwrap().len(), 2);
    assert!(!has(1, "UNKNOWN"));
    save(json!([]));
    run(p, &["assets", "каталог.json"], 2);
    fs::write(&path, b"not json").unwrap();
    run(p, &["assets", "каталог.json"], 2);
}
