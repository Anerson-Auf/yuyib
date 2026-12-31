use std::io::Cursor;

use serde_json::{Value, json};
use yuyib_assets::ImportSource;
use yuyib_tiled::{
    ExternalTilesetBytes, TiledImportError, TiledImportLimits, TiledMapImporter, TiledRegion,
    cook::{
        MapCookError,
        chunks::{ChunkError, ChunkLimits, ChunkMap, cook_chunk_pack},
    },
};

use super::{BOTH, PACK, PAGE};

const WINDOW: &[u8] = include_bytes!("../fixtures/cook/window.tmj");
const ATLAS: &[u8] = &[0; 16 * 8 * 4];

fn document() -> Value {
    serde_json::from_slice(WINDOW).unwrap()
}

fn cook(doc: &Value) -> Result<Vec<u8>, ChunkError> {
    cook_chunk_pack(
        ImportSource::new("window.tmj", &serde_json::to_vec(doc).unwrap()),
        &[ImportSource::new("atlas.png", ATLAS)],
        TiledImportLimits::default(),
    )
}

#[test]
fn reproducible_fixture_binds_dependencies_and_import_options() {
    let source = ImportSource::new("window.tmj", WINDOW);
    let inputs = [ImportSource::new("atlas.png", ATLAS)];
    let limits = TiledImportLimits {
        max_manifest_bytes: 16 * 1024 * 1024,
        ..Default::default()
    };
    let bytes = cook_chunk_pack(source, &inputs, limits).unwrap();
    assert_eq!(bytes, PACK);
    assert!(!bytes.windows(12).any(|s| s == b"\"tilewidth\":"));
    let expected = TiledMapImporter::default()
        .import_region(source, BOTH)
        .unwrap()
        .asset;
    let mut reader = ChunkMap::open(Cursor::new(&bytes)).unwrap();
    assert_eq!(reader.load(BOTH).unwrap().map, expected);
    let changed =
        cook_chunk_pack(source, &[ImportSource::new("atlas.png", b"new")], limits).unwrap();
    let changed = ChunkMap::open(Cursor::new(changed)).unwrap();
    assert_ne!(
        reader.manifest().dependency_fingerprints,
        changed.manifest().dependency_fingerprints
    );
    let different = cook_chunk_pack(source, &inputs, TiledImportLimits::default()).unwrap();
    let different = ChunkMap::open(Cursor::new(different)).unwrap();
    assert_ne!(
        reader.manifest().key.options_hash,
        different.manifest().key.options_hash
    );
    assert!(
        matches!(cook_chunk_pack(source, &[], limits), Err(ChunkError::Map(MapCookError::MissingDependency(uri))) if uri == "atlas.png")
    );
    assert!(matches!(
        cook_chunk_pack(source, &[inputs[0]; 2], limits),
        Err(ChunkError::Map(MapCookError::DuplicateDependency(_)))
    ));
    let limits = TiledImportLimits {
        max_manifest_bytes: WINDOW.len() - 1,
        ..limits
    };
    assert!(matches!(
        cook_chunk_pack(source, &inputs, limits),
        Err(ChunkError::Map(MapCookError::Limit {
            field: "source bytes",
            ..
        }))
    ));
}

#[test]
fn external_tsx_and_tsj_objects_preserve_subpixel_positions_at_distant_origins() {
    let mut reference = None;
    for (name, data) in [
        (
            "signs.tsx",
            &include_bytes!("../fixtures/objects/signs.tsx")[..],
        ),
        (
            "signs.tsj",
            &include_bytes!("../fixtures/objects/signs.tsj")[..],
        ),
    ] {
        let mut doc = document();
        doc["tilesets"]
            .as_array_mut()
            .unwrap()
            .push(json!({"firstgid":17, "source":name}));
        doc["layers"][1] = json!({
            "type":"group", "name":"markers", "offsetx":-0.25, "offsety":1.5,
            "layers":[{"type":"objectgroup", "name":"objects", "objects":[
                {"point":true, "name":"pin", "x":16_000_000_000.5_f64, "y":-16_000_000_000_i64},
                {"name":"road","x":15_999_999_993_i64,"y":-15_999_999_998_i64,
                 "polyline":[{"x":0,"y":0},{"x":24,"y":2}]},
                {"gid":3_758_096_402_u32,"name":"sign","x":16_000_000_004_i64,"y":-15_999_999_995_i64,
                 "width":24,"height":12,"properties":[{"name":"tag","value":"east"}]}
            ]}]
        });
        let bytes = serde_json::to_vec(&doc).unwrap();
        let source = ImportSource::new("world.tmj", &bytes);
        let window = TiledRegion::new([2_000_000_000, -2_000_000_000], [1; 2]);
        let raw = TiledMapImporter::default()
            .import_region_with_external_tilesets(
                source,
                window,
                &[ExternalTilesetBytes::new(name, data)],
            )
            .unwrap()
            .asset;
        assert_eq!(raw.object_layers()[0].objects().len(), 3);
        assert_eq!(
            raw.object_layers()[0].objects()[0].position_px(),
            [0.25, 1.5]
        );
        let inputs = [
            ImportSource::new("atlas.png", ATLAS),
            ImportSource::new("signs.png", b"signs"),
            ImportSource::new(name, data),
        ];
        let bytes = cook_chunk_pack(source, &inputs, TiledImportLimits::default()).unwrap();
        let mut reader = ChunkMap::open(Cursor::new(&bytes)).unwrap();
        assert_eq!(reader.manifest().dependencies.len(), 3);
        let frame = reader.load(window).unwrap();
        assert_eq!(frame.stats.read_bytes, 0);
        assert_eq!(frame.map, raw);
        if let Some(other) = reference.replace(frame.map) {
            assert_eq!(other, raw);
        }
        assert!(cook_chunk_pack(source, &inputs[..2], TiledImportLimits::default()).is_err());
    }
}

#[test]
fn no_padding_between_signed_extremes_or_for_empty_source_chunks() {
    let mut doc = document();
    doc["layers"][0]["chunks"] = json!([
        {"x":i32::MIN,"y":i32::MAX,"width":1,"height":1,"data":[1]},
        {"x":i32::MAX,"y":i32::MIN,"width":1,"height":1,"data":[2]},
        {"x":0,"y":0,"width":1,"height":1,"data":[0]}
    ]);
    let bytes = cook(&doc).unwrap();
    let mut reader = ChunkMap::open(Cursor::new(bytes)).unwrap();
    assert_eq!(reader.chunk_count(), 3);
    let collision = reader.load(BOTH).unwrap();
    assert_eq!(collision.map.cells(), [None; 3]);
    assert_eq!(collision.map.solid(), [false, true, false]);
    assert_eq!(collision.stats.read_bytes, 128);
    for (origin, tile) in [([i32::MIN, i32::MAX], 0), ([i32::MAX, i32::MIN], 1)] {
        let frame = reader.load(TiledRegion::new(origin, [1; 2])).unwrap();
        assert_eq!(frame.map.cells(), [Some(tile)]);
        assert_eq!(frame.stats.read_bytes, PAGE);
        assert_eq!(
            reader
                .load_camera(origin.map(|v| f64::from(v) + 0.5), [1.; 2], [1.; 2])
                .unwrap()
                .map,
            frame.map
        );
    }
    doc["layers"][0]["chunks"] = json!([]);
    doc["layers"][2]["chunks"] = json!([]);
    let mut empty = ChunkMap::open(Cursor::new(cook(&doc).unwrap())).unwrap();
    assert_eq!(empty.chunk_count(), 0);
    let frame = empty.load(BOTH).unwrap();
    assert_eq!(frame.stats.read_bytes, 0);
    assert_eq!(frame.map.object_layers()[0].objects().len(), 3);
}

#[test]
fn variable_width_cells_and_layer_count_are_charged_independently() {
    for (count, width) in [(31_u32, 1), (32, 2), (8191, 2), (8192, 4)] {
        let mut doc = document();
        let ts = &mut doc["tilesets"][0];
        ts["tilecount"] = count.into();
        ts["columns"] = count.into();
        ts["imagewidth"] = (8 * count).into();
        doc["layers"][0]["chunks"][0]["data"][0] = (0xe000_0000 | count).into();
        let mut top = doc["layers"][0].clone();
        top["name"] = "top".into();
        doc["layers"].as_array_mut().unwrap().push(top);
        let bytes = serde_json::to_vec(&doc).unwrap();
        let source = ImportSource::new("layers.tmj", &bytes);
        let limits = TiledImportLimits {
            max_tileset_tiles: count,
            ..Default::default()
        };
        let raw = TiledMapImporter::new(limits)
            .unwrap()
            .import_region(source, BOTH)
            .unwrap()
            .asset;
        let pack =
            cook_chunk_pack(source, &[ImportSource::new("atlas.png", ATLAS)], limits).unwrap();
        let mut reader = ChunkMap::open_with_limits(
            Cursor::new(pack),
            ChunkLimits {
                max_window_cells: 6,
                ..Default::default()
            },
        )
        .unwrap();
        let frame = reader.load(BOTH).unwrap();
        assert_eq!(frame.map, raw);
        assert_eq!(frame.stats.read_bytes, 2 * (128 + 2 * (1 + width * 1024)));
        assert!(matches!(
            reader.load(TiledRegion::new([0; 2], [2; 2])),
            Err(ChunkError::Map(MapCookError::Limit {
                field: "window visual cells",
                actual: 8,
                limit: 6
            }))
        ));
    }
}

#[test]
fn bad_data_anywhere_including_hidden_or_distant_layers_aborts_build() {
    for edit in [
        json!({"x":i32::MAX,"y":0,"width":2,"height":1,"data":[1,1]}),
        json!({"x":0,"y":0,"width":0,"height":2,"data":[]}),
        json!({"x":-1,"y":-1,"width":1,"height":1,"data":[1]}),
        json!({"x":0,"y":5000,"width":1,"height":1,"data":[3]}),
        json!({"x":0,"y":5000,"width":1,"height":1,"data":[0,1]}),
        json!({"x":0,"y":0,"width":1_048_577,"height":1,"data":[]}),
    ] {
        let mut doc = document();
        doc["layers"][0]["chunks"]
            .as_array_mut()
            .unwrap()
            .push(edit);
        assert!(matches!(
            cook(&doc),
            Err(ChunkError::Map(MapCookError::Import(_)))
        ));
    }
    let mut doc = document();
    doc["layers"].as_array_mut().unwrap().push(json!({
        "type":"tilelayer","name":"hidden","visible":false,"encoding":"base64",
        "chunks":[{"x":1000,"y":1000,"width":1,"height":1,"data":"!"}]
    }));
    assert!(cook(&doc).is_err());
    doc["layers"][3]["compression"] = "unknown".into();
    assert!(cook(&doc).is_err());
    let mut doc = document();
    doc["layers"][0]["offsetx"] = 0.25.into();
    doc["tilesets"][0]["tiles"][0]["properties"] =
        json!([{"name":"solid","type":"bool","value":true}]);
    assert!(matches!(
        cook(&doc),
        Err(ChunkError::Map(MapCookError::Import(
            TiledImportError::Unsupported("offset solid tiles cannot share the map collision grid")
        )))
    ));
    let mut doc = document();
    doc["infinite"] = false.into();
    assert!(cook(&doc).is_err());
}

#[test]
fn camera_crossing_many_seams_keeps_layer_order_flips_and_collision_with_tiny_lru() {
    fn pattern(salt: u32) -> Vec<u32> {
        (0..67 * 68)
            .map(|i| {
                let code = (i * 43 + i / 67 * 11 + salt) % 29;
                let gid = [0, 1, 2, 17, 18][(code % 5) as usize];
                if gid == 0 {
                    0
                } else {
                    gid | ((code % 8) << 29)
                }
            })
            .collect()
    }
    let first = json!({"firstgid":1,"columns":2,"tilecount":2,"image":"atlas.png",
        "tilewidth":8,"tileheight":8,"imagewidth":16,"imageheight":8,
        "tiles":[{"id":1,"properties":[{"name":"solid","type":"bool","value":true}]}]});
    let mut second = first.clone();
    second["firstgid"] = 17.into();
    second["image"] = "other.png".into();
    second["tiles"] = json!([]);
    let mut doc = document();
    doc["tilesets"] = json!([first, second]);
    doc["layers"] = json!([
        {"type":"group","name":"shift","offsetx":-16,"offsety":8,"layers":[
            {"type":"tilelayer","name":"base","chunks":[
                {"x":-31,"y":-34,"width":67,"height":68,"data":pattern(0)}]},
            {"type":"tilelayer","visible":false,"name":"skip","chunks":[
                {"x":-31,"y":-34,"width":67,"height":68,"data":pattern(1)}]},
            {"type":"objectgroup","name":"lines","objects":[{"x":0,"y":0,
                "polyline":[{"x":-320,"y":-320},{"x":320,"y":320}]}]},
            {"type":"tilelayer","name":"top","chunks":[
                {"x":-30,"y":-35,"width":67,"height":68,"data":pattern(2)}]}
        ]},
        {"type":"tilelayer","name":"collision","visible":false,"chunks":[
            {"x":-34,"y":-31,"width":67,"height":68,
                "data":(0..67*68).map(|i| u32::from(i%17==0)).collect::<Vec<_>>()}]}
    ]);
    let bytes = serde_json::to_vec(&doc).unwrap();
    let source = ImportSource::new("world.tmj", &bytes);
    let inputs = [
        ImportSource::new("atlas.png", ATLAS),
        ImportSource::new("other.png", ATLAS),
    ];
    let pack = cook_chunk_pack(source, &inputs, TiledImportLimits::default()).unwrap();
    let limit = 3 * (128 + 2 * (1 + 1024));
    let mut reader = ChunkMap::open_with_limits(
        Cursor::new(pack),
        ChunkLimits {
            cache_bytes: limit,
            ..Default::default()
        },
    )
    .unwrap();
    let mut hits = 0;
    let mut evictions = 0;
    for x in [
        -42, -34, -33, -32, -31, -7, -1, 0, 1, 7, 30, 31, 32, 33, 45, 1, 0, -1, -32,
    ] {
        let center = [f64::from(x) + 0.25, f64::from(x) - 0.25];
        let viewport = [18.5, 12.5];
        let window = TiledRegion::new([x - 9, x - 7], [19, 13]);
        let raw = TiledMapImporter::default()
            .import_region(source, window)
            .unwrap()
            .asset;
        let frame = reader.load_camera(center, viewport, [1.; 2]).unwrap();
        assert_eq!(frame.map, raw, "x={x}");
        assert_eq!(frame.map.visual_layers()[1].name(), "top");
        assert_eq!(frame.map.object_layers()[0].visual_layers_before(), 1);
        assert!(frame.stats.cache_bytes <= limit);
        hits += frame.stats.cache_hits;
        evictions += frame.stats.evictions;
    }
    assert!(hits > 0 && evictions > 0);
}

#[test]
fn host_cannot_raise_the_visual_cell_budget() {
    let mut doc = document();
    let mut top = doc["layers"][0].clone();
    top["name"] = "top".into();
    doc["layers"].as_array_mut().unwrap().push(top);
    let limits = ChunkLimits {
        max_window_cells: usize::MAX,
        ..Default::default()
    };
    let mut reader = ChunkMap::open_with_limits(Cursor::new(cook(&doc).unwrap()), limits).unwrap();
    assert!(matches!(
        reader.load(TiledRegion::new([0; 2], [1024; 2])),
        Err(ChunkError::Map(MapCookError::Limit {
            field: "window visual cells",
            actual: 2_097_152,
            limit: 1_048_576
        }))
    ));
    assert_eq!(reader.cache_bytes(), 0);
}
