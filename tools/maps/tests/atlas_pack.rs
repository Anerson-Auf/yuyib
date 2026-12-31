use mapkit::{Cell, Layer, Map, Output, read_map};
use std::{fs, path::Path, process::Command};
use yuyib_tiled::cook::atlas::decode_atlas_pack;

fn compare(source: &Map, bytes: &[u8]) {
    let loaded = decode_atlas_pack(bytes).unwrap();
    assert_eq!(loaded.png, source.atlas().bytes());
    assert_eq!(loaded.map.grid(), [source.width(), source.height()]);
    assert_eq!(loaded.map.image_uri(), source.atlas().name());
    assert_eq!(loaded.map.visual_layers().len(), 2);
    for (layer, imported) in [Layer::Floor, Layer::Walls]
        .into_iter()
        .zip(loaded.map.visual_layers())
    {
        for (cell, actual) in source.cells().zip(imported.cells()) {
            assert_eq!(
                u32::from(source.tile(layer, cell).unwrap()).checked_sub(1),
                *actual
            );
        }
    }
    let points = loaded.map.object_layers()[0].objects();
    assert_eq!(points.len(), source.markers().len());
    for (before, after) in source.markers().iter().zip(points) {
        assert_eq!(after.name(), before.name);
        for (key, value) in &before.fields {
            assert_eq!(
                after.property(key).and_then(|v| v.as_str()),
                Some(value.as_str())
            );
        }
    }
}

#[test]
fn edits_are_cooked_in_memory_and_survive_without_the_document() {
    let mut m = Map::demo();
    let before = m.to_bytes(Output::YPack).unwrap();
    let cell = m
        .cells()
        .find(|&cell| m.walkable(cell) && !m.markers().iter().any(|marker| marker.cell == cell))
        .unwrap();
    m.paint(Layer::Walls, cell, true);
    let bytes = m.to_bytes(Output::YPack).unwrap();
    assert_ne!(before, bytes);
    assert_eq!(bytes, m.to_bytes(Output::YPack).unwrap());
    compare(&m, &bytes);
    m.paint(Layer::Floor, cell, false);
    assert!(m.to_bytes(Output::YPack).is_err());
}

#[test]
fn extreme_checkerboard_preserves_all_cells() {
    let mut m = Map::new(128, 128).unwrap();
    for y in 0..128 {
        for x in 0..128 {
            if (x + y) % 2 == 0 {
                m.paint(Layer::Walls, Cell::new(x, y), true);
            }
        }
    }
    compare(&m, &m.to_bytes(Output::YPack).unwrap());
}

#[test]
fn cli_writes_only_one_new_file_with_identical_bytes() {
    let source = Path::new("examples/survey.tmx");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Мой план.YPACK");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_mapcheck"))
            .arg("export")
            .arg(source)
            .arg(&path)
            .output()
            .unwrap()
    };
    let result = run();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let bytes = fs::read(&path).unwrap();
    let document = read_map(source).unwrap();
    assert_eq!(bytes, document.to_bytes(Output::YPack).unwrap());
    compare(&document, &bytes);
    assert_eq!(run().status.code(), Some(2));
    assert_eq!(fs::read(&path).unwrap(), bytes);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}
