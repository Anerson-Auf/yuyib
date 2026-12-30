use mapkit::{Cell, Document, Layer, Map, Output};

#[test]
fn memory_pair_keeps_invalid_values_and_issued_ids_without_relaxing_exports() {
    let mut m = Map::demo();
    let mut marker = m.marker(6).unwrap().clone();
    marker.fields.insert("ref_target".into(), "missing".into());
    marker
        .fields
        .insert("note".into(), "a\n<&\t\"one\"\r\n".into());
    marker.name.clear();
    m.update_marker(marker).unwrap();
    m.paint(Layer::Floor, Cell::new(1, 1), false);
    m.remove_marker(8);
    let bytes = m.draft_tmx().unwrap();
    let mut copy = Map::from_draft(&bytes, m.atlas().bytes()).unwrap();
    assert_eq!(copy, m);
    assert!(copy.validate().len() >= 4);
    assert!(copy.to_bytes(Output::Zip).is_err());
    let dir = tempfile::tempdir().unwrap();
    assert!(
        Document::new(m)
            .save_as(&dir.path().join("bad.tmx"))
            .is_err()
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    assert_eq!(copy.add_marker(Cell::new(1, 1)).unwrap(), 9);
}

#[test]
fn draft_never_resolves_an_external_atlas() {
    let map = Map::demo();
    let xml = String::from_utf8(map.draft_tmx().unwrap()).unwrap();
    for invalid in [
        "../post07.png",
        "NUL.png",
        "C:/data.png",
        "//server/data.png",
    ] {
        assert!(
            Map::from_draft(
                xml.replace("post07.png", invalid).as_bytes(),
                map.atlas().bytes()
            )
            .is_err()
        );
    }
    assert!(Map::from_draft(xml.as_bytes(), b"malformed").is_err());
    assert!(Map::from_draft(b"<map/>", map.atlas().bytes()).is_err());
}
