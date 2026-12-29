use mapkit::{Atlas, Cell, Document, Layer, Map, Output, Severity, read_map};
use std::{
    fs,
    io::{Cursor, Read},
    path::Path,
};
use tempfile::tempdir;

fn fixture(dir: &Path) -> std::path::PathBuf {
    let path = dir.join("план.tmx");
    Document::new(Map::demo()).save_as(&path).unwrap();
    path
}
#[test]
fn whitespace_is_never_silently_removed_from_properties() {
    let folder = tempdir().unwrap();
    let path = fixture(folder.path());
    let input = fs::read_to_string(&path).unwrap();
    let prop = r#"<property name="label" value="Замер А"/>"#;
    assert!(input.contains(prop));
    fs::write(
        &path,
        input.replace(prop, r#"<property name="label">   </property>"#),
    )
    .unwrap();
    assert!(Document::open(&path).is_err());
    fs::write(
        &path,
        input.replace(prop, r#"<property name="label" value="   "/>"#),
    )
    .unwrap();
    let mut d = Document::open(&path).unwrap();
    d.save().unwrap();
    assert_eq!(
        read_map(&path).unwrap().marker(1).unwrap().fields["label"],
        "   "
    );
}
#[test]
fn export_is_readable_by_a_second_tmx_implementation() {
    let dir = tempdir().unwrap();
    let path = fixture(dir.path());
    let map = tiled::Loader::new().load_tmx_map(&path).unwrap();
    assert_eq!((map.width, map.height), (26, 18));
    let layers = map.layers().collect::<Vec<_>>();
    assert_eq!(
        layers.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(),
        ["floor", "walls", "logic"]
    );
    let floor = layers[0].as_tile_layer().unwrap();
    let walls = layers[1].as_tile_layer().unwrap();
    assert_eq!(floor.get_tile(0, 0).unwrap().id(), 0);
    assert_eq!(walls.get_tile(0, 0).unwrap().id(), 1);
    assert!(walls.get_tile(5, 5).is_none());
    let objects = layers[2].as_object_layer().unwrap();
    let m = objects.objects().find(|o| o.name == "origin").unwrap();
    assert_eq!(m.user_type, "Anchor");
    assert_eq!((m.x, m.y), (112.0, 464.0));
    assert!(matches!(m.shape, tiled::ObjectShape::Point(..)));
    assert_eq!(
        m.properties["ref_target"],
        tiled::PropertyValue::StringValue("target".into())
    );
}
#[test]
fn edit_roundtrip_preserves_strings_ids_and_coordinates() {
    let dir = tempdir().unwrap();
    let path = fixture(dir.path());
    let mut d = Document::open(&path).unwrap();
    assert_eq!(d.map, Map::demo());
    assert!(!d.changed());
    let mut mark = d.map.marker(8).unwrap().clone();
    mark.name = "anchor_02".into();
    mark.fields
        .insert("title".into(), "Узел <А> & \"Б\" '1'".into());
    mark.fields.insert("code".into(), "007".into());
    mark.cell = Cell::new(21, 15);
    d.map.update_marker(mark).unwrap();
    assert!(d.changed());
    assert_eq!(d.map.marker(6).unwrap().fields["ref_target"], "anchor_02");
    d.save().unwrap();
    assert!(!d.changed());
    assert_eq!(read_map(&path).unwrap(), d.map);
    let mut changed = d.map.marker(6).unwrap().clone();
    changed.fields.insert("ref_target".into(), "missing".into());
    d.map.update_marker(changed).unwrap();
    assert!(
        d.map
            .validate()
            .iter()
            .any(|i| i.code == "REF_MISSING" && i.marker == Some(6))
    );
    let last = fs::read(&path).unwrap();
    assert!(d.save().is_err());
    assert_eq!(fs::read(&path).unwrap(), last);
}
#[test]
fn detects_conflict_and_can_save_a_copy() {
    let dir = tempdir().unwrap();
    let path = fixture(dir.path());
    let mut d = Document::open(&path).unwrap();
    d.map.paint(Layer::Walls, Cell::new(1, 1), true);
    let mut other = Document::open(&path).unwrap();
    other.map.paint(Layer::Walls, Cell::new(5, 1), true);
    other.save().unwrap();
    assert!(d.save().is_err());
    assert!(d.changed());
    let copy = dir.path().join("copy.tmx");
    d.save_as(&copy).unwrap();
    assert_eq!(read_map(&copy).unwrap(), d.map);
    assert_eq!(read_map(&path).unwrap(), other.map);
    assert!(d.save_as(&path).is_err());
    assert_eq!(read_map(&path).unwrap(), other.map);
}
#[test]
fn do_not_overwrite_unrelated_png_or_export() {
    let dir = tempdir().unwrap();
    let p = dir.path().join("post07.png");
    let bytes = mapkit::encode_rgba(64, 32, &[132; 64 * 32 * 4]).unwrap();
    fs::write(&p, &bytes).unwrap();
    let mut d = Document::new(Map::demo());
    let doc = dir.path().join("draft.tmx");
    assert!(d.save_as(&doc).is_err());
    assert!(!doc.exists());
    assert!(d.map.export(Output::Png, &p).is_err());
    assert_eq!(fs::read(&p).unwrap(), bytes);
    d.map.set_atlas(Atlas::open(&p).unwrap());
    d.save_as(&doc).unwrap();
    assert_eq!(read_map(&doc).unwrap(), d.map);
    fs::write(&p, Atlas::builtin().bytes()).unwrap();
    assert!(d.save().is_err());
    assert_eq!(fs::read(&p).unwrap(), Atlas::builtin().bytes());
}
#[test]
fn diagnoses_specific_cells_and_references() {
    let mut m = Map::new(3, 3).unwrap();
    let a = Cell::new(1, 1);
    let b = Cell::new(2, 2);
    m.paint(Layer::Floor, b, false);
    m.paint(Layer::Walls, a, true);
    let id = m.add_marker(a).unwrap();
    let other = m.add_marker(a).unwrap();
    let mut point = m.marker(other).unwrap().clone();
    point.name = m.marker(id).unwrap().name.clone();
    point.fields.insert("ref_a".into(), point.name.clone());
    m.update_marker(point).unwrap();
    let issues = m.validate();
    for code in ["DUP_NAME", "DUP_CELL", "MARK_WALL", "REF_AMBIGUOUS"] {
        assert!(
            issues.iter().any(|i| i.code == code && i.cell == Some(a)),
            "{code}"
        );
    }
    assert!(
        issues
            .iter()
            .any(|i| i.code == "FLOOR_TILE" && i.cell == Some(b))
    );
    m.remove_marker(id);
    m.paint(Layer::Floor, b, true);
    m.paint(Layer::Walls, a, false);
    m.ensure_valid().unwrap();
    assert_eq!(m.validate()[0].severity, Severity::Warning);
    let mut rename = m.marker(other).unwrap().clone();
    rename.name = "origin".into();
    m.update_marker(rename).unwrap();
    assert_eq!(m.marker(other).unwrap().fields["ref_a"], "origin");
}

#[test]
fn reject_unsupported_or_malformed_data_without_changing_files() {
    let dir = tempdir().unwrap();
    let path = fixture(dir.path());
    let text = fs::read_to_string(&path).unwrap();
    for (before, after) in [
        ("width=\"26\"", "width=\"4294967295\""),
        ("post07.png", "../post07.png"),
        ("post07.png", "Post07.png"),
        ("post07.png", "NUL.png"),
        ("<tileset ", "<tileset source=\"remote.tsx\" "),
        ("encoding=\"csv\"", "encoding=\"base64\""),
        ("<point/>", "<ellipse/>"),
        ("<point/>", ""),
        ("x=\"112\"", "x=\"111\""),
        ("<object id=\"2\"", "<object id=\"1\""),
        ("<object id=\"1\"", "<object id=\"4294967295\""),
        (" x=\"112\"", " x=\"NaN\""),
        ("name=\"floor\"", "name=\"ground\""),
        ("<layer id=\"1\"", "<layer offsetx=\"20\" id=\"1\""),
        ("1,1,1,", "1,1,"),
        ("1,1,1,", "1,1,1,1,"),
        ("1,1,1,", "1,1,2147483649,"),
        ("<map ", "<!DOCTYPE map><map "),
        ("</map>", ""),
        ("</map>", "</map><map/>"),
        ("<objectgroup", "<objectgroup visible=\"0\""),
        (
            "<property name=\"label\"",
            "<property type=\"int\" name=\"label\"",
        ),
    ] {
        let bad = text.replacen(before, after, 1);
        assert_ne!(bad, text, "missing fixture pattern {before}");
        fs::write(&path, &bad).unwrap();
        assert!(read_map(&path).is_err(), "accepted {after}");
        assert_eq!(fs::read_to_string(&path).unwrap(), bad)
    }
}
#[test]
fn bound_map_size_and_point_limit() {
    assert!(Map::new(2, 3).is_err());
    assert!(Map::new(3, u32::MAX).is_err());
    let mut m = Map::new(128, 128).unwrap();
    for n in 0..256 {
        m.add_marker(Cell::new(n % 128, n / 128)).unwrap();
    }
    assert!(m.add_marker(Cell::new(1, 2)).is_err());
    assert!(m.add_marker(Cell::new(u32::MAX, 0)).is_err());
    assert!(!m.paint(Layer::Floor, Cell::new(128, 0), true));
    let dir = tempdir().unwrap();
    let path = dir.path().join("large.tmx");
    Document::new(m.clone()).save_as(&path).unwrap();
    assert_eq!(read_map(&path).unwrap(), m)
}
#[test]
fn zip_contains_only_portable_relative_outputs() {
    let m = Map::demo();
    let bytes = m.to_bytes(Output::Zip).unwrap();
    assert_eq!(bytes, m.to_bytes(Output::Zip).unwrap());
    let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
    assert_eq!(archive.len(), 4);
    let temp = tempdir().unwrap();
    for file in ["map.tmx", "post07.png", "map.json", "views/preview.png"] {
        let mut data = Vec::new();
        archive
            .by_name(file)
            .unwrap()
            .read_to_end(&mut data)
            .unwrap();
        if file == "views/preview.png" {
            let info = png::Decoder::new(Cursor::new(&data)).read_info().unwrap();
            assert_eq!(info.info().size(), (832, 576));
        } else {
            fs::write(temp.path().join(file), data).unwrap();
        }
    }
    assert_eq!(read_map(&temp.path().join("map.tmx")).unwrap(), m);
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(temp.path().join("map.json")).unwrap()).unwrap();
    assert_eq!(json["logic"][0]["cell"]["x"], 3);
    assert_eq!(json["walls"].as_array().unwrap().len(), 26 * 18);
}
