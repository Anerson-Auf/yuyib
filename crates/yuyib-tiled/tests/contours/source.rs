use super::{ContourError, ContourProblem, LAYER, PACK, TILE, VIEW, cooked};
use std::io::Cursor;
use yuyib_assets::ImportSource;
use yuyib_tiled::{
    ImportedTiledMap, TiledImportLimits, TiledMapImporter, TiledRegion,
    cook::{
        MapSelection,
        chunks::{ChunkMap, cook_chunk_pack},
        cook_map, decode_artifact,
    },
};

const TMX: &[u8] = include_bytes!("../fixtures/contours/walls.tmx");
const JSON: &[u8] = include_bytes!("../fixtures/contours/walls.tmj");

fn import(bytes: &[u8]) -> ImportedTiledMap {
    TiledMapImporter::default()
        .import_region(ImportSource::new("walls.tmj", bytes), VIEW)
        .unwrap()
        .asset
}

#[test]
fn tmx_and_json_agree_with_reproducible_ypack_and_individual_cooked_windows() {
    let inputs = [ImportSource::new("atlas.png", &[0; 16 * 8 * 4])];
    let expected = cooked().physics_contours(LAYER, TILE).unwrap();
    let limits = TiledImportLimits::default();
    for (name, bytes) in [("walls.tmx", TMX), ("walls.tmj", JSON)] {
        let source = ImportSource::new(name, bytes);
        let packed = cook_chunk_pack(source, &inputs, limits).unwrap();
        if name == "walls.tmj" {
            assert_eq!(packed, PACK);
        }
        let mut reader = ChunkMap::open(Cursor::new(&packed)).unwrap();
        reader.verify_all().unwrap();
        for view in [VIEW, TiledRegion::new([-9, -5], [16, 10])] {
            let direct = TiledMapImporter::default()
                .import_region(source, view)
                .unwrap()
                .asset;
            assert_eq!(direct.tile_origin(), view.origin);
            let from_pack = reader.load(view).unwrap().map;
            assert_eq!(direct.object_layers(), from_pack.object_layers());
            let artifact = cook_map(source, MapSelection::Region(view), &inputs, limits)
                .unwrap()
                .artifact;
            let single = decode_artifact(&artifact).unwrap();
            for map in [direct, from_pack, single] {
                assert_eq!(map.physics_contours(LAYER, TILE).unwrap(), expected);
            }
        }
    }
}

#[test]
fn inherited_visibility_is_independent_of_physics_but_parallax_is_not() {
    let mut doc: serde_json::Value = serde_json::from_slice(JSON).unwrap();
    doc["layers"][2]["visible"] = false.into();
    let hidden = import(&serde_json::to_vec(&doc).unwrap());
    assert!(!hidden.object_layers()[1].visible());
    assert_eq!(
        hidden.physics_contours(LAYER, TILE).unwrap(),
        cooked().physics_contours(LAYER, TILE).unwrap()
    );
    doc["layers"][2]["parallaxx"] = 0.5.into();
    let moving = import(&serde_json::to_vec(&doc).unwrap());
    assert_eq!(
        moving.physics_contours(LAYER, TILE).unwrap_err(),
        ContourError::Parallax(1)
    );
}

#[test]
fn invalid_object_in_named_layer_is_reported_in_both_source_formats_and_after_cooking() {
    let mut json: serde_json::Value = serde_json::from_slice(JSON).unwrap();
    json["layers"][2]["layers"][0]["layers"][0]["objects"][1]["polyline"][2]["x"] = 0.into();
    let json = serde_json::to_vec(&json).unwrap();
    let tmx = std::str::from_utf8(TMX)
        .unwrap()
        .replace("0,0 0,8 16,8", "0,0 0,8 0,8");
    for (name, bytes) in [
        ("walls.tmx", tmx.as_bytes()),
        ("walls.tmj", json.as_slice()),
    ] {
        let source = ImportSource::new(name, bytes);
        let direct = TiledMapImporter::default()
            .import_region(source, VIEW)
            .unwrap()
            .asset;
        let pack = cook_chunk_pack(
            source,
            &[ImportSource::new("atlas.png", b"test")],
            TiledImportLimits::default(),
        )
        .unwrap();
        let stored = ChunkMap::open(Cursor::new(&pack))
            .unwrap()
            .load(VIEW)
            .unwrap()
            .map;
        for map in [direct, stored] {
            assert_eq!(
                map.physics_contours(LAYER, TILE).unwrap_err(),
                ContourError::Object {
                    layer: 1,
                    object: 1,
                    problem: ContourProblem::ZeroEdge(1),
                }
            );
        }
    }
}

#[test]
fn finite_maps_apply_fractional_offsets_once_and_return_the_same_world_geometry() {
    let equivalent = cooked().physics_contours(LAYER, TILE).unwrap();
    let tmx = std::str::from_utf8(TMX)
        .unwrap()
        .replace("infinite=\"1\"", "infinite=\"0\"")
        .replace("width=\"0\" height=\"0\"", "width=\"2\" height=\"1\"")
        .replace(
            "<chunk x=\"-3\" y=\"-1\" width=\"2\" height=\"1\">1,1</chunk>",
            "1,1",
        );
    let mut json: serde_json::Value = serde_json::from_slice(JSON).unwrap();
    json["infinite"] = false.into();
    json["width"] = 2.into();
    json["height"] = 1.into();
    json["layers"][0] = serde_json::json!({
        "name": "ground", "type": "tilelayer", "width": 2, "height": 1, "data": [1, 1]
    });
    let json = serde_json::to_vec(&json).unwrap();
    for (name, bytes) in [
        ("walls.tmx", tmx.as_bytes()),
        ("walls.tmj", json.as_slice()),
    ] {
        let source = ImportSource::new(name, bytes);
        let direct = TiledMapImporter::default()
            .import_map(source)
            .unwrap()
            .asset;
        assert_eq!(direct.tile_origin(), [0; 2]);
        assert_eq!(direct.physics_contours(LAYER, TILE).unwrap(), equivalent);
    }
}

#[test]
fn do_not_convert_a_tile_objects_draw_bounds_into_a_rectangle() {
    let mut doc: serde_json::Value = serde_json::from_slice(JSON).unwrap();
    doc["layers"][1]["objects"][0] = serde_json::json!({"x": 0, "y": 0, "gid": 1});
    let map = import(&serde_json::to_vec(&doc).unwrap());
    assert_eq!(
        map.physics_contours("notes", TILE).unwrap_err(),
        ContourError::Object {
            layer: 0,
            object: 0,
            problem: ContourProblem::Unsupported("tile")
        }
    );
    assert_eq!(
        map.physics_contours(LAYER, TILE).unwrap(),
        cooked().physics_contours(LAYER, TILE).unwrap()
    );
}
