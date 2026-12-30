use mapkit::{Document, Layer, Map, TILE, read_map};
use std::{fs, path::Path};
use yuyib_assets::ImportSource;
use yuyib_tiled::{TiledMapImporter, TiledObjectShape2d};

fn verify(path: &Path, expected: &Map) {
    let bytes = fs::read(path).unwrap();
    let map = TiledMapImporter::default()
        .import_map(ImportSource::new("map.tmx", &bytes))
        .unwrap()
        .asset;
    assert_eq!(map.grid(), [expected.width(), expected.height()]);
    assert_eq!(map.tile_pixel_size(), [TILE, TILE]);
    assert_eq!(map.tilesets().len(), 1);
    assert_eq!(map.image_uri(), expected.atlas().name());
    assert_eq!(map.image_pixel_size(), [64, 32]);
    assert_eq!(map.visual_layers().len(), 2);
    for ((name, layer), imported) in [("floor", Layer::Floor), ("walls", Layer::Walls)]
        .into_iter()
        .zip(map.visual_layers())
    {
        assert_eq!(imported.name(), name);
        assert_eq!(imported.cells().len(), expected.cells().count());
        for (c, actual) in expected.cells().zip(imported.cells()) {
            let gid = expected.tile(layer, c).unwrap();
            assert_eq!(*actual, u32::from(gid).checked_sub(1), "{name} {c:?}");
        }
    }
    // A visual layer called "walls" does not request collision data.
    assert!(map.solid().iter().all(|cell| !cell));
    assert_eq!(map.object_layers().len(), 1);
    let points = &map.object_layers()[0];
    assert_eq!(points.name(), "logic");
    assert_eq!(points.objects().len(), expected.markers().len());
    for (m, actual) in expected.markers().iter().zip(points.objects()) {
        assert_eq!(actual.name(), m.name);
        assert_eq!(actual.class(), m.class);
        assert!(matches!(actual.shape(), TiledObjectShape2d::Point));
        let (x, y) = m.cell.center();
        assert_eq!(actual.position_px(), [x as f32, y as f32]);
        assert_eq!(actual.properties().len(), m.fields.len());
        for (field, value) in &m.fields {
            assert_eq!(
                actual.property(field).and_then(|v| v.as_str()),
                Some(value.as_str()),
                "#{} {field}",
                m.id
            );
        }
    }
}

#[test]
fn yuyib_reads_example_and_an_edited_copy() {
    let path = Path::new("examples/survey.tmx");
    let mut map = read_map(path).unwrap();
    verify(path, &map);
    let mut point = map.marker(1).unwrap().clone();
    point.fields.insert("code".into(), "007".into());
    point.fields.insert("label".into(), "Сектор <A> & Б".into());
    map.update_marker(point).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let copy = dir.path().join("edited.tmx");
    Document::new(map.clone()).save_as(&copy).unwrap();
    verify(&copy, &map);
}

#[test]
fn yuyib_reads_empty_logic_at_max_extent() {
    let map = Map::new(128, 128).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blank.tmx");
    Document::new(map.clone()).save_as(&path).unwrap();
    verify(&path, &map);
}
