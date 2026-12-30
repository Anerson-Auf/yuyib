use std::time::{Duration, Instant};

use super::{both, maps};
use serde_json::json;
use yuyib_assets::ImportSource;
use yuyib_tiled::{
    ImportedTiledMap, TiledMapImporter, TiledMapStream, TiledRegion, TiledStreamConfig,
};

fn infinite([json, xml]: [String; 2]) -> [String; 2] {
    let mut doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    doc["infinite"] = json!(true);
    doc["layers"][0] = json!({"type":"tilelayer","name":"base","chunks":[]});
    let objects = doc["layers"][1].take();
    doc["layers"][1] = json!({"type":"group","offsetx":1.5,"offsety":-1,"layers":[objects]});
    [
        doc.to_string(),
        xml.replace(r#"infinite="0""#, r#"infinite="1""#)
            .replace(
                r#"<data encoding="csv">1</data>"#,
                r#"<data encoding="csv"/>"#,
            )
            .replace(
                "<objectgroup",
                r#"<group offsetx="1.5" offsety="-1"><objectgroup"#,
            )
            .replace("</objectgroup>", "</objectgroup></group>"),
    ]
}

fn frame(stream: &mut TiledMapStream, region: TiledRegion) -> ImportedTiledMap {
    assert!(stream.request(region).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(frame) = stream.try_next().unwrap() {
            return frame.output.asset;
        }
        assert!(Instant::now() < deadline, "missing camera snapshot");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn streamed_and_direct_windows_select_the_same_open_segments_and_rendered_tiles() {
    let docs = infinite(maps(
        r#"{"name":"span","x":-1.5,"y":1,"polyline":[{"x":-3,"y":8},{"x":20,"y":8}]},
           {"name":"gap","x":-1.5,"y":1,"polyline":[{"x":6,"y":20},{"x":12,"y":14}]},
           {"name":"edge","x":6.5,"y":1,"polyline":[{"x":0,"y":0},{"x":0,"y":15}]},
           {"name":"gate","x":6.5,"y":17,"gid":1},
           {"name":"wide","x":2.5,"y":17,"gid":2},
           {"name":"endpoint","x":-1.5,"y":1,"polyline":[{"x":-2,"y":-2},{"x":0,"y":0}]},
           {"name":"corner","x":-1.5,"y":1,"polyline":[{"x":0,"y":0},{"x":0,"y":-1},{"x":-1,"y":-1}]}"#,
        r#"<object name="span" x="-1.5" y="1"><polyline points="-3,8 20,8"/></object>
           <object name="gap" x="-1.5" y="1"><polyline points="6,20 12,14"/></object>
           <object name="edge" x="6.5" y="1"><polyline points="0,0 0,15"/></object>
           <object name="gate" x="6.5" y="17" gid="1"/>
           <object name="wide" x="2.5" y="17" gid="2"/>
           <object name="endpoint" x="-1.5" y="1"><polyline points="-2,-2 0,0"/></object>
           <object name="corner" x="-1.5" y="1"><polyline points="0,0 0,-1 -1,-1"/></object>"#,
    ));
    for doc in docs {
        let importer = TiledMapImporter::default();
        let source = ImportSource::new("window", doc.as_bytes());
        let mut stream = importer
            .stream(
                source,
                TiledStreamConfig {
                    margin_tiles: [0; 2],
                    ..Default::default()
                },
            )
            .unwrap();
        for (origin, expected) in [
            ([0, 0], &["span", "wide", "endpoint", "corner"][..]),
            ([1, 0], &["span", "gap", "edge", "gate", "wide"][..]),
            ([0, 1], &["gap"][..]),
            ([-1, 0], &["span"][..]),
            ([0, 0], &["span", "wide", "endpoint", "corner"][..]),
        ] {
            let region = TiledRegion::new(origin, [1; 2]);
            let direct = importer.import_region(source, region).unwrap().asset;
            let streamed = frame(&mut stream, region);
            assert_eq!(streamed, direct);
            let selected = streamed.object_layers()[0].objects();
            assert_eq!(
                selected.iter().map(|o| o.name()).collect::<Vec<_>>(),
                expected,
                "{origin:?}"
            );
            if origin == [1, 0] {
                assert_eq!(selected[0].position_px(), [-8.0, 0.0]);
                assert_eq!(selected[3].position_px(), [0.0, 16.0]);
                assert_eq!(selected[3].bounds_px(), ([0.0; 2], [8.0, 16.0]));
                assert_eq!(selected[4].bounds_px(), ([-4.0, 0.0], [8.0, 16.0]));
            }
        }
        stream.shutdown().unwrap();
    }
}

#[test]
fn distant_objects_rebase_before_float_narrowing() {
    let docs = infinite(maps(
        r#"{"gid":1,"x":-17179869185.25,"y":34359738368.5},
           {"x":-17179869185.25,"y":34359738353.5,"polyline":[{"x":0,"y":0},{"x":1,"y":1}]}"#,
        r#"<object gid="1" x="-17179869185.25" y="34359738368.5"/>
           <object x="-17179869185.25" y="34359738353.5"><polyline points="0,0 1,1"/></object>"#,
    ));
    for doc in docs {
        let window = TiledRegion::new([i32::MIN, i32::MAX], [1; 2]);
        let map = TiledMapImporter::default()
            .import_region(ImportSource::new("edge", doc.as_bytes()), window)
            .unwrap()
            .asset;
        let [tile, line] = map.object_layers()[0].objects() else {
            panic!()
        };
        assert_eq!(tile.position_px(), [0.25, 15.5]);
        assert_eq!(tile.bounds_px(), ([0.25, -0.5], [8.0, 16.0]));
        assert_eq!(line.position_px(), [0.25, 0.5]);
    }
}

#[test]
fn hidden_group_keeps_geometry_for_logic_without_emitting_a_sprite() {
    let [json, xml] = maps(
        r#"{"gid":1},{"polyline":[{"x":1,"y":2},{"x":1,"y":2}]}"#,
        r#"<object gid="1"/><object><polyline points="1,2 1,2"/></object>"#,
    );
    let mut doc: serde_json::Value = serde_json::from_str(&json).unwrap();
    let markers = doc["layers"][1].take();
    doc["layers"][1] = json!({"type":"group","visible":false,"layers":[markers]});
    let map = both([
        doc.to_string(),
        xml.replace("<objectgroup", r#"<group visible="0"><objectgroup"#)
            .replace("</objectgroup>", "</objectgroup></group>"),
    ]);
    let mut textures = yuyib_assets::Assets::new();
    let handle = textures.insert(yuyib_2d::Texture::new(
        yuyib_2d::TextureSize::new(16, 16).unwrap(),
    ));
    let bound = map.bind_texture(handle).unwrap();
    let [tile, path] = bound.object_layers()[0].objects() else {
        panic!()
    };
    assert!(!tile.visible() && !path.visible());
    assert!(bound.tile_object_sprite(tile, 0).is_none());
    assert!(path.contains_point_px([1.0, 2.0]));
    assert!(!path.contains_point_px([2.0, 2.0]));
    assert_eq!(bound.object_world_polyline(path).unwrap().len(), 2);
}

#[test]
fn a_diagonal_tile_is_kept_by_visible_pixels_even_when_the_anchor_is_outside() {
    use yuyib_tiled::ExternalTilesetBytes;

    let mut json: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/objects/trail.tmj")).unwrap();
    json["infinite"] = json!(true);
    for index in [0, 2] {
        let layer = json["layers"][index].as_object_mut().unwrap();
        layer.remove("data");
        layer.insert("chunks".to_owned(), json!([]));
    }
    let xml = include_str!("../fixtures/objects/trail.tmx")
        .replace(r#"infinite="0""#, r#"infinite="1""#)
        .replace("1,0,0,1", "")
        .replace("0,0,0,2", "");
    for (doc, uri, tileset) in [
        (
            json.to_string(),
            "signs.tsj",
            include_bytes!("../fixtures/objects/signs.tsj").as_slice(),
        ),
        (
            xml,
            "signs.tsx",
            include_bytes!("../fixtures/objects/signs.tsx").as_slice(),
        ),
    ] {
        let external = [ExternalTilesetBytes::new(uri, tileset)];
        let importer = TiledMapImporter::default();
        let source = ImportSource::new("world", doc.as_bytes());
        let mut stream = importer
            .stream_with_external_tilesets(
                source,
                TiledStreamConfig {
                    margin_tiles: [0; 2],
                    ..Default::default()
                },
                &external,
            )
            .unwrap();
        for origin in [[1, 0], [1, 2], [3, 0]] {
            let region = TiledRegion::new(origin, [1; 2]);
            let window = importer
                .import_region_with_external_tilesets(source, region, &external)
                .unwrap()
                .asset;
            assert_eq!(frame(&mut stream, region), window);
            let objects = window.object_layers()[0].objects();
            if origin[0] == 3 {
                assert!(objects.is_empty());
            } else {
                let [sign] = objects else {
                    panic!("unexpected objects at {origin:?}")
                };
                let dy = (origin[1] * 16) as f32;
                assert_eq!(sign.name(), "sign");
                assert_eq!(sign.position_px(), [12.0, 30.0 - dy]);
                assert_eq!(sign.bounds_px(), ([4.0, 10.5 - dy], [12.0, 24.0]));
            }
        }
        stream.shutdown().unwrap();
    }
}

#[test]
fn invalid_remote_object_fails_the_index_before_camera_publication() {
    let docs = infinite(maps(
        r#"{"x":90000000,"gid":3}"#,
        r#"<object x="90000000" gid="3"/>"#,
    ));
    for doc in docs {
        let importer = TiledMapImporter::default();
        let source = ImportSource::new("remote", doc.as_bytes());
        assert!(matches!(
            importer.import_region(source, TiledRegion::new([0; 2], [1; 2])),
            Err(yuyib_tiled::TiledImportError::GidOutOfRange { gid: 3, .. })
        ));
        let mut stream = importer
            .stream(source, TiledStreamConfig::default())
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        let error = loop {
            match stream.try_next() {
                Ok(None) => {
                    assert!(Instant::now() < deadline);
                    std::thread::sleep(Duration::from_millis(1));
                }
                Ok(Some(_)) => panic!("a bad world must not publish a frame"),
                Err(error) => break error,
            }
        };
        assert!(matches!(
            error,
            yuyib_tiled::TiledStreamError::Import(yuyib_tiled::TiledImportError::GidOutOfRange {
                gid: 3,
                ..
            })
        ));
        stream.shutdown().unwrap();
    }
}
