use mapkit::{Document, Map, PropertySchema};
use std::{fs, process::Command};

const SCHEMA: &[u8] = include_bytes!("../examples/survey.schema.json");

#[test]
fn optional_rules_keep_builtin_checks_and_text_values_intact() {
    let schema = PropertySchema::parse(SCHEMA).unwrap();
    let mut m = Map::demo();
    assert!(schema.validate(&m).is_empty());
    let mut a = m.marker(1).unwrap().clone();
    a.fields.insert("code".into(), "007".into());
    m.update_marker(a.clone()).unwrap();
    assert!(schema.validate(&m).is_empty());
    a.fields.insert("code".into(), "7".into());
    a.fields.remove("label");
    a.fields.insert("other".into(), "test".into());
    m.update_marker(a).unwrap();
    let mut b = m.marker(2).unwrap().clone();
    b.class = "Other".into();
    m.update_marker(b).unwrap();
    let mut origin = m.marker(6).unwrap().clone();
    origin.fields.insert("ref_target".into(), "axis_w".into());
    m.update_marker(origin).unwrap();
    assert!(m.validate().is_empty());
    let issues = schema.validate(&m);
    assert_eq!(issues.len(), 5);
    for (code, id, field) in [
        ("SCHEMA_VALUE", 1, "code"),
        ("SCHEMA_REQUIRED", 1, "label"),
        ("SCHEMA_FIELD", 1, "other"),
        ("SCHEMA_CLASS", 2, "class"),
        ("SCHEMA_TARGET_CLASS", 6, "ref_target"),
    ] {
        let issue = issues.iter().find(|i| i.code == code).unwrap();
        let mark = m.marker(id).unwrap();
        assert_eq!(issue.cell, Some(mark.cell));
        assert_eq!(issue.marker, Some(id));
        assert!(issue.message.contains(&format!(
            "#{} ({}, {}) / {field}",
            id, mark.cell.x, mark.cell.y
        )));
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.tmx");
    Document::new(m).save_as(&path).unwrap();
    let original = fs::read(&path).unwrap();
    fs::write(dir.path().join("schema.json"), SCHEMA).unwrap();
    let check = |args: &[&str], status| {
        let out = Command::new(env!("CARGO_BIN_EXE_mapcheck"))
            .current_dir(dir.path())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(status), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let plain = check(&["check", "test.tmx", "--json"], 0);
    assert!(!plain.contains("SCHEMA_"));
    let rules = check(
        &["check", "--schema", "schema.json", "test.tmx", "--json"],
        1,
    );
    let obj: serde_json::Value = serde_json::from_str(&rules).unwrap();
    assert_eq!(obj["files"][0]["issues"].as_array().unwrap().len(), 5);
    assert!(
        check(&["scan", ".", "--schema", "schema.json"], 1).contains("#6 (3, 14) / ref_target")
    );
    check(&["check", "test.tmx", "--schema"], 2);
    check(
        &[
            "check",
            "--schema",
            "schema.json",
            "--schema",
            "schema.json",
            "test.tmx",
        ],
        2,
    );
    assert_eq!(plain, check(&["check", "test.tmx", "--json"], 0));
    assert_eq!(original, fs::read(path).unwrap());
}

#[test]
fn malformed_rules_are_configuration_errors() {
    for s in [
        r#"{"version":2,"classes":{"X":{}}}"#,
        r#"{"version":1,"classes":{"X":{},"X":{}}}"#,
        r#"{"version":1,"classes":{"X":{"fields":{"a":{},"a":{}}}}}"#,
        r#"{"version":1,"classes":{"A":{"fields":{"a":{"target_class":"A"}}}}}"#,
        r#"{"version":1,"classes":{"A":{"fields":{"ref_a":{"target_class":"B"}}}}}"#,
        r#"{"version":1,"classes":{"X":{"fields":{"a":{"values":[7]}}}}}"#,
        r#"{"version":1,"classes":{"X":{"fields":{"a":{"values":[]}}}}}"#,
        r#"{"version":1,"classes":{"X":{"fields":{"a":{"values":["a","a"]}}}}}"#,
        r#"{"version":1,"classes":{"X":{"fields":{"a":{"reqired":true}}}}}"#,
    ] {
        assert!(PropertySchema::parse(s.as_bytes()).is_err(), "{s}");
    }
}
