use mapkit::{Map, Output, encode_rgba, inspect};
use std::{
    fs,
    io::{Cursor, Read, Write},
    path::Path,
    process::Command,
};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

fn packet(change: impl FnOnce(&mut Vec<(String, Vec<u8>)>)) -> Vec<u8> {
    let source = Map::demo().to_bytes(Output::Zip).unwrap();
    let mut zip = ZipArchive::new(Cursor::new(source)).unwrap();
    let mut entries = Vec::new();
    for i in 0..zip.len() {
        let mut f = zip.by_index(i).unwrap();
        let mut data = Vec::new();
        f.read_to_end(&mut data).unwrap();
        entries.push((f.name().unwrap().into_owned(), data));
    }
    change(&mut entries);
    let mut out = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in entries {
        out.start_file(
            name,
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
        out.write_all(&bytes).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn run(folder: &Path, bytes: &[u8], status: i32, reason: &str) {
    let path = folder.join("план.zip");
    fs::write(&path, bytes).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_mapcheck"))
        .current_dir(folder)
        .args(["inspect", "план.zip", "--json"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(status), "{out:?}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ready"], status == 0);
    assert_eq!(json["code"], reason, "{json}");
    assert_eq!(fs::read(path).unwrap(), bytes);
    assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
}

#[test]
fn verify_consistency_without_writing_files() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path();
    run(p, &Map::demo().to_bytes(Output::Zip).unwrap(), 0, "OK");
    run(
        p,
        &packet(|files| {
            let v: serde_json::Value = serde_json::from_slice(&files[2].1).unwrap();
            files[2].1 = serde_json::to_vec_pretty(&v).unwrap();
            files.reverse();
        }),
        0,
        "OK",
    );
    run(
        p,
        &packet(|files| {
            let mut v: serde_json::Value = serde_json::from_slice(&files[2].1).unwrap();
            v["logic"][0]["class"] = "Other".into();
            files[2].1 = serde_json::to_vec(&v).unwrap();
        }),
        1,
        "JSON",
    );
    run(
        p,
        &packet(|files| {
            files[2].1.splice(1..1, br#""width":26,"#.iter().copied());
        }),
        1,
        "JSON",
    );
    run(
        p,
        &packet(|files| {
            files[3].1 = encode_rgba(26 * 32, 18 * 32, &vec![0; 26 * 32 * 18 * 32 * 4]).unwrap();
        }),
        1,
        "PREVIEW",
    );
    run(
        p,
        &packet(|files| {
            files.remove(1);
        }),
        1,
        "MISSING",
    );
    run(
        p,
        &packet(|files| files[1].0 = "other.png".into()),
        1,
        "MAP",
    );
    run(
        p,
        &packet(|files| files[1].0 = "../other.png".into()),
        1,
        "NAME",
    );
    run(
        p,
        &packet(|files| files[1].1 = vec![0; 1024 * 1024 + 1]),
        1,
        "SIZE",
    );
    run(
        p,
        &packet(|files| files.push(("extra".into(), vec![]))),
        1,
        "COUNT",
    );
}

#[test]
fn reject_duplicate_names_crc_damage_and_non_zip() {
    let dir = tempfile::tempdir().unwrap();
    let mut duplicate = packet(|files| files[1].0 = "tmp.tmx".into());
    while let Some(i) = duplicate.windows(7).position(|w| w == b"tmp.tmx") {
        duplicate[i..i + 7].copy_from_slice(b"map.tmx");
    }
    run(dir.path(), &duplicate, 1, "DUPLICATE");
    let mut damaged = packet(|_| {});
    let i = damaged.windows(4).position(|w| w == b"<map").unwrap();
    damaged[i] = b'_';
    run(dir.path(), &damaged, 2, "READ");
    run(dir.path(), b"no zip", 2, "READ");
    let path = dir.path().join("huge.zip");
    fs::File::create(&path)
        .unwrap()
        .set_len(105 * 1024 * 1024 + 1)
        .unwrap();
    assert_eq!(inspect(&path).unwrap().code, "SIZE");
}
