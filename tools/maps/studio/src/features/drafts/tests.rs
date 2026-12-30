use super::*;
use mapkit::{Cell, Document, Layer};

#[test]
fn one_slot_per_window_replaces_atomically_and_becomes_readable_after_exit() {
    let dir = tempfile::tempdir().unwrap();
    let mut first = Drafts::new(dir.path().into());
    let mut other = Drafts::new(dir.path().into());
    let observer = Drafts::new(dir.path().into());
    let mut map = Map::demo();
    first.write("A/план.tmx", &map).unwrap();
    other.write("B/план.tmx", &map).unwrap();
    assert!(observer.list().unwrap().is_empty());
    let mut marker = map.marker(6).unwrap().clone();
    marker.fields.insert("ref_target".into(), "missing".into());
    marker.fields.insert("code".into(), "007".into());
    map.update_marker(marker).unwrap();
    first.write("A/план.tmx", &map).unwrap();
    assert_eq!(
        fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|f| f.path().extension().is_some_and(|s| s == "p07draft"))
            .count(),
        2
    );
    drop(first);
    let list = observer.list().unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].read().unwrap(), map);
    assert_eq!(list[0].label, "A/план.tmx");
    drop(other);
    let list = observer.list().unwrap();
    assert_eq!(list.len(), 2);
    let mut current = Drafts::new(dir.path().into());
    current
        .write("Без имени", &Map::new(8, 6).unwrap())
        .unwrap();
    current.finish().unwrap();
    assert_eq!(observer.list().unwrap().len(), 2);
}

#[test]
fn zero_truncated_version_and_checksum_errors_leave_siblings_available() {
    let dir = tempfile::tempdir().unwrap();
    let mut drafts = Drafts::new(dir.path().into());
    drafts.write("Без имени", &Map::demo()).unwrap();
    drop(drafts);
    let view = Drafts::new(dir.path().into());
    let path = view.list().unwrap().pop().unwrap().path;
    let bytes = fs::read(&path).unwrap();
    for (n, data) in [
        vec![],
        bytes[..HEADER].to_owned(),
        {
            let mut v = bytes.clone();
            v[7] += 1;
            v
        },
        {
            let mut v = bytes.clone();
            v[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
            v
        },
        {
            let mut v = bytes.clone();
            *v.last_mut().unwrap() ^= 1;
            v
        },
    ]
    .into_iter()
    .enumerate()
    {
        fs::write(dir.path().join(format!("draft-bad{n}.p07draft")), data).unwrap();
    }
    fs::write(dir.path().join("writing-interrupted"), b"pending").unwrap();
    let entries = view.list().unwrap();
    assert_eq!(entries.len(), 6);
    assert_eq!(entries.iter().filter(|e| e.read().is_err()).count(), 5);
    assert_eq!(fs::read(path).unwrap(), bytes);
}

#[test]
fn recovering_even_a_valid_source_path_never_writes_to_it() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source.tmx");
    let mut doc = Document::new(Map::demo());
    doc.save_as(&source).unwrap();
    let png = root.path().join("post07.png");
    let image = fs::read(&png).unwrap();
    let mut draft = Drafts::new(root.path().join("data"));
    doc.map.paint(Layer::Walls, Cell::new(1, 1), true);
    draft.write(source.to_str().unwrap(), &doc.map).unwrap();
    drop(draft);
    fs::write(&source, b"external edit").unwrap();
    let store = Drafts::new(root.path().join("data"));
    let entry = store.list().unwrap().pop().unwrap();
    let mut copy = Document::new(entry.read().unwrap());
    assert!(copy.path().is_none() && copy.save().is_err());
    copy.save_as(&root.path().join("copy.tmx")).unwrap();
    assert_eq!(copy.map, doc.map);
    assert_eq!(fs::read(source).unwrap(), b"external edit");
    assert_eq!(fs::read(png).unwrap(), image);
}
