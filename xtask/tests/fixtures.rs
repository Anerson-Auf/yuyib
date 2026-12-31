//! Exercise the real CLI and importer without local third-party assets.

use std::{
    env, fs,
    path::Path,
    process::{self, Command, Output},
};

fn audit(path: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xtask"))
        .arg("gltf-fixtures")
        .arg(path)
        .output()
        .unwrap()
}

#[test]
fn distinguishes_empty_failed_and_successful_audits() {
    let root = env::temp_dir().join(format!("yuyib-fixtures-{}", process::id()));
    fs::create_dir(&root).unwrap();
    let empty = audit(&root);
    let valid = root.join("triangle.gltf");
    let triangle = r#"{
        "asset":{"version":"2.0"},
        "buffers":[{"uri":"data:application/octet-stream;base64,AAABAAIAAAAAAAAAAAAAAAAAAAAAAIA/AAAAAAAAAAAAAAAAAACAPwAAAAA=","byteLength":44}],
        "bufferViews":[{"buffer":0,"byteLength":6},{"buffer":0,"byteOffset":8,"byteLength":36}],
        "accessors":[{"bufferView":0,"componentType":5123,"count":3,"type":"SCALAR"},
                     {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":1},"indices":0}]}],
        "nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0
    }"#;
    fs::write(&valid, triangle).unwrap();
    let ok = audit(&valid);
    // A helper line is rejected in strict mode but skipped by skeletal preview.
    let with_line = triangle.replace(
        r#""primitives":["#,
        r#""primitives":[{"attributes":{"POSITION":1},"indices":0,"mode":1},"#,
    );
    fs::write(&valid, with_line).unwrap();
    let preview = audit(&valid);
    let bad = root.join("broken.GLB");
    fs::write(&bad, b"broken").unwrap();
    let failed = audit(&bad);
    fs::write(root.join("second.glb"), b"broken").unwrap();
    let batch = audit(&root);
    fs::remove_dir_all(&root).unwrap();

    assert_eq!(empty.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&empty.stderr).contains("No .glb fixtures"));
    assert!(ok.status.success(), "{ok:?}");
    assert!(String::from_utf8_lossy(&ok.stdout).contains("strict=1 preview=0 failed=0"));
    assert!(preview.status.success(), "{preview:?}");
    let report = String::from_utf8_lossy(&preview.stdout);
    assert!(report.contains("skipped_primitives=1") && report.contains("preview=1 failed=0"));
    assert_eq!(failed.status.code(), Some(1));
    let reason = String::from_utf8_lossy(&failed.stderr);
    assert!(reason.contains("broken.GLB") && reason.contains("skeletal_preview="));
    assert_eq!(batch.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&batch.stdout).contains("total=2 strict=0 preview=0 failed=2"));
}
