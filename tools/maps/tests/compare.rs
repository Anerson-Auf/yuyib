use mapkit::{Cell, Document, Layer, Map};
#[test]
fn deleted_id_is_not_reused_after_reopen() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("survey.tmx");
    let before = Map::demo();
    let mut doc = Document::new(before.clone());
    doc.map.remove_marker(8);
    assert_eq!(doc.map.validate()[0].code, "REF_MISSING");
    let mut point = doc.map.marker(6).unwrap().clone();
    point.fields.remove("ref_target");
    doc.map.update_marker(point).unwrap();
    doc.save_as(&path).unwrap();
    assert!(doc.save_as(&path).is_err());
    let mut after = Document::open(&path).unwrap().map;
    assert_eq!(after.add_marker(Cell::new(19, 15)).unwrap(), 9);
    after.paint(Layer::Walls, Cell::new(3, 5), true);
    let delta = before.compare(&after);
    assert_eq!(delta.tiles.len(), 1);
    assert_eq!(delta.tiles[0].before, Some(0));
    assert_eq!(delta.tiles[0].after, Some(2));
    assert_eq!(delta.markers.len(), 3);
    assert_eq!(delta.markers[0].id, 6);
    assert!(delta.markers[1].after.is_none());
    assert!(delta.markers[2].before.is_none());
    assert!(!delta.order_changed);
}
#[test]
fn interprets_existing_nextobjectid_as_a_lower_bound() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("survey.tmx");
    Document::new(Map::demo()).save_as(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    for (number, next) in [(7, 9), (43, 43)] {
        std::fs::write(
            &path,
            text.replace("nextobjectid=\"9\"", &format!("nextobjectid=\"{number}\"")),
        )
        .unwrap();
        let mut map = Document::open(&path).unwrap().map;
        assert_eq!(map.add_marker(Cell::new(1, 1)).unwrap(), next);
    }
}
