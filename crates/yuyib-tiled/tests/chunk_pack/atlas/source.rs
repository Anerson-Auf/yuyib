use super::{ATLAS_PACK, BOTH, ChunkError, ChunkLimits, ChunkMap, MapCookError, PAGE};
use std::io::Cursor;
use yuyib_assets::{ImportSource, decode_ypack};
use yuyib_tiled::{
    TiledImportLimits, TiledMapImporter, TiledRegion,
    cook::{
        atlas::MAX_PNG_BYTES,
        chunks::{cook_chunk_atlas_pack, cook_chunk_pack},
    },
};

const MAP: &[u8] = include_bytes!("../../fixtures/cook/window.tmj");
const PNG: &[u8] = include_bytes!("../../fixtures/cook/atlas.png");

fn cook(map: &[u8], png: &[u8]) -> Result<Vec<u8>, ChunkError> {
    cook_chunk_atlas_pack(
        ImportSource::new("window.tmj", map),
        &[ImportSource::new("atlas.png", png)],
        TiledImportLimits::default(),
    )
}

#[test]
fn pack_example_is_reproducible_reuses_artifacts_and_binds_import_parameters() {
    let source = ImportSource::new("window.tmj", MAP);
    let limits = TiledImportLimits {
        max_manifest_bytes: 16 * 1024 * 1024,
        ..TiledImportLimits::default()
    };
    let direct = TiledMapImporter::default()
        .import_region(source, BOTH)
        .unwrap()
        .asset;
    let inputs = [ImportSource::new("atlas.png", PNG)];
    let embedded = cook_chunk_atlas_pack(source, &inputs, limits).unwrap();
    assert!(embedded == ATLAS_PACK);
    let plain = cook_chunk_pack(source, &inputs, limits).unwrap();
    let different = cook(MAP, PNG).unwrap();
    let other = ChunkMap::open(Cursor::new(different)).unwrap();
    let records = decode_ypack(&embedded).unwrap();
    let old = decode_ypack(&plain).unwrap();
    assert_eq!(records[0], old[0]);
    assert_eq!(records[3..], old[2..]);
    assert_ne!(records[1].relative_path, old[1].relative_path);
    assert_eq!(records[2].artifact.bytes, PNG);

    let mut reader = ChunkMap::open(Cursor::new(embedded)).unwrap();
    assert_ne!(
        other.manifest().key.options_hash,
        reader.manifest().key.options_hash
    );
    assert_eq!(reader.take_atlas().unwrap().png, PNG);
    assert_eq!(reader.load(BOTH).unwrap().map, direct);
    assert_eq!(reader.cache_bytes(), 2 * PAGE);
}

const TMX: &[u8] = br#"<map orientation="orthogonal" width="0" height="0" tilewidth="8" tileheight="8" infinite="1">
 <tileset firstgid="1" source="z.tsx"/>
 <group offsetx="-8">
  <layer name="base"><data encoding="csv"><chunk x="-1" y="-1" width="3" height="1">2147483649,0,2</chunk></data></layer>
  <layer name="collision"><data encoding="csv"><chunk x="0" y="-1" width="1" height="1">1</chunk></data></layer>
 </group>
</map>"#;
const TSX: &[u8] =
    br#"<tileset name="tiles" tilewidth="8" tileheight="8" columns="2" tilecount="2">
 <image source="atlas.png" width="16" height="8"/>
</tileset>"#;
const TMJ: &[u8] = br#"{
 "type":"map","orientation":"orthogonal","infinite":true,"width":0,"height":0,"tilewidth":8,"tileheight":8,
 "tilesets":[{"firstgid":1,"source":"a.tsj"}],
 "layers":[{"type":"group","offsetx":-8,"layers":[
  {"type":"tilelayer","name":"base","chunks":[{"x":-1,"y":-1,"width":3,"height":1,"data":[2147483649,0,2]}]},
  {"type":"tilelayer","name":"collision","chunks":[{"x":0,"y":-1,"width":1,"height":1,"data":[1]}]}
 ]}]
}"#;
const TSJ: &[u8] = br#"{"type":"tileset","name":"tiles","columns":2,"tilecount":2,"tilewidth":8,
    "tileheight":8,"image":"atlas.png","imagewidth":16,"imageheight":8}"#;

#[test]
fn tmx_and_json_resolve_both_sorted_dependency_positions_without_shipping_the_tileset() {
    let mut results = Vec::new();
    for (name, doc, uri, tileset, slot) in [
        ("map.tmx", TMX, "z.tsx", TSX, 0),
        ("map.tmj", TMJ, "a.tsj", TSJ, 1),
    ] {
        let map = ImportSource::new(name, doc);
        let mut files = [
            ImportSource::new(uri, tileset),
            ImportSource::new("atlas.png", PNG),
        ];
        let limits = TiledImportLimits::default();
        let bytes = cook_chunk_atlas_pack(map, &files, limits).unwrap();
        files.reverse();
        assert_eq!(bytes, cook_chunk_atlas_pack(map, &files, limits).unwrap());
        let entries = decode_ypack(&bytes).unwrap();
        assert_eq!(entries.len(), 5);
        assert!(
            entries
                .iter()
                .all(|e| e.artifact.bytes != tileset && e.artifact.bytes != doc)
        );
        let mut reader = ChunkMap::open(Cursor::new(bytes)).unwrap();
        assert_eq!(reader.manifest().dependencies[slot], "atlas.png");
        assert_eq!(reader.atlas().unwrap().png, PNG);
        let window = reader.load(BOTH).unwrap().map;
        assert_eq!(window.tile_origin(), [-2, -1]);
        assert_eq!(window.cells(), [Some(0), None, Some(1)]);
        assert!(window.flips()[0].horizontal);
        assert_eq!(window.solid(), [false, true, false]);
        results.push(window);
    }
    assert_eq!(results[0], results[1]);
}

#[test]
fn relative_image_uri_is_only_a_logical_key_for_the_supplied_bytes() {
    let uri = "../art/тайлы.png";
    let mut doc: serde_json::Value = serde_json::from_slice(MAP).unwrap();
    doc["tilesets"][0]["image"] = uri.into();
    let bytes = serde_json::to_vec(&doc).unwrap();
    let pack = cook_chunk_atlas_pack(
        ImportSource::new("map.tmj", &bytes),
        &[ImportSource::new(uri, PNG)],
        TiledImportLimits::default(),
    )
    .unwrap();
    let entries = decode_ypack(&pack).unwrap();
    assert!(entries.iter().all(|e| !e.relative_path.contains("..")));
    let mut reader = ChunkMap::open(Cursor::new(pack)).unwrap();
    assert_eq!(reader.manifest().dependencies, [uri]);
    let atlas = reader.take_atlas().unwrap();
    assert_eq!(atlas.png, PNG);
    assert_eq!(atlas.image_uri, uri);
    assert_eq!(reader.load(BOTH).unwrap().map.image_uri(), uri);
}

#[test]
fn missing_duplicate_unreferenced_or_multiple_images_never_make_a_pack() {
    let map = ImportSource::new("window.tmj", MAP);
    let image = ImportSource::new("atlas.png", PNG);
    let wrong = ImportSource::new("other.png", PNG);
    let build = |inputs: &[ImportSource<'_>]| {
        cook_chunk_atlas_pack(map, inputs, TiledImportLimits::default())
    };
    for inputs in [&[][..], &[wrong][..]] {
        assert!(matches!(
            build(inputs),
            Err(ChunkError::Map(MapCookError::MissingDependency(uri))) if uri == "atlas.png"
        ));
    }
    assert!(matches!(
        build(&[image, image]),
        Err(ChunkError::Map(MapCookError::DuplicateDependency(_)))
    ));
    assert!(matches!(
        build(&[wrong, image]),
        Err(ChunkError::Invalid("unexpected chunk atlas input"))
    ));
    let mut doc: serde_json::Value = serde_json::from_slice(MAP).unwrap();
    let mut tileset = doc["tilesets"][0].clone();
    tileset["firstgid"] = 3.into();
    tileset["image"] = "other.png".into();
    doc["tilesets"].as_array_mut().unwrap().push(tileset);
    let bytes = serde_json::to_vec(&doc).unwrap();
    assert!(matches!(
        cook_chunk_atlas_pack(
            ImportSource::new("two.tmj", &bytes),
            &[image, wrong],
            TiledImportLimits::default()
        ),
        Err(ChunkError::Invalid(
            "chunk atlas requires exactly one tileset"
        ))
    ));
}

#[test]
fn rejects_partial_images_mismatched_headers_and_surplus_png_data() {
    for n in [0, 8, 24, 32, 33, 40, PNG.len() - 12, PNG.len() - 1] {
        assert!(cook(MAP, &PNG[..n]).is_err(), "accepted {n} bytes");
    }
    for i in [0, 16, 23, 33, 37, PNG.len() - 8] {
        let mut bytes = PNG.to_vec();
        bytes[i] ^= 1;
        assert!(cook(MAP, &bytes).is_err(), "modified byte {i}");
    }
    let no_data = [&PNG[..33], &PNG[PNG.len() - 12..]].concat();
    assert!(matches!(
        cook(MAP, &no_data),
        Err(ChunkError::Invalid("missing PNG image data"))
    ));
    assert!(matches!(
        cook(MAP, &[PNG, &[0]].concat()),
        Err(ChunkError::Invalid("invalid PNG end"))
    ));
    assert!(matches!(
        cook(MAP, &vec![0; MAX_PNG_BYTES + 1]),
        Err(ChunkError::Map(MapCookError::Limit {
            field: "PNG bytes",
            ..
        }))
    ));
}

#[test]
fn empty_world_keeps_the_png_and_has_no_page_records() {
    let mut doc: serde_json::Value = serde_json::from_slice(MAP).unwrap();
    doc["layers"][0]["chunks"][0]["data"] = serde_json::json!([0, 0, 0]);
    doc["layers"].as_array_mut().unwrap().truncate(1);
    let bytes = cook(&serde_json::to_vec(&doc).unwrap(), PNG).unwrap();
    assert_eq!(decode_ypack(&bytes).unwrap().len(), 3);
    let mut reader = ChunkMap::open_with_limits(
        Cursor::new(bytes),
        ChunkLimits {
            max_chunks: 0,
            ..ChunkLimits::default()
        },
    )
    .unwrap();
    assert_eq!(reader.chunk_count(), 0);
    assert_eq!(reader.atlas().unwrap().png, PNG);
    let frame = reader
        .load(TiledRegion::new([i32::MIN, i32::MAX], [1; 2]))
        .unwrap();
    assert_eq!(frame.map.cells(), [None]);
    assert_eq!(frame.stats.read_bytes, 0);
}

#[test]
fn rejects_impossible_ihdr_parameters_even_when_the_crc_is_correct() {
    // Invalid depth for RGBA, reserved colour type, compression, filter and interlace.
    for (offset, value) in [(24, 4), (25, 5), (26, 1), (27, 1), (28, 2)] {
        let mut bad = PNG.to_vec();
        bad[offset] = value;
        let mut crc = flate2::Crc::new();
        crc.update(&bad[12..29]);
        bad[29..33].copy_from_slice(&crc.sum().to_be_bytes());
        assert!(matches!(
            cook(MAP, &bad),
            Err(ChunkError::Invalid("invalid PNG header parameters"))
        ));
    }
}

#[test]
fn corrupted_source_never_becomes_a_freshly_stamped_atlas() {
    // IHDR CRC, image bytes, IDAT CRC, IEND CRC.
    for offset in [29, 47, PNG.len() - 13, PNG.len() - 1] {
        let mut bad = PNG.to_vec();
        bad[offset] ^= 1;
        assert!(
            matches!(
                cook(MAP, &bad),
                Err(ChunkError::Invalid("PNG source CRC mismatch"))
            ),
            "corrupted byte {offset}"
        );
    }
}

#[test]
fn empty_idat_may_extend_a_run_but_cannot_bridge_an_intervening_chunk() {
    fn block(tag: [u8; 4]) -> Vec<u8> {
        let mut crc = flate2::Crc::new();
        crc.update(&tag);
        [&[0; 4][..], &tag, &crc.sum().to_be_bytes()].concat()
    }
    let empty = block(*b"IDAT");
    let gap = block(*b"teSt");
    let split = [&PNG[..33], &empty, &PNG[33..]].concat();
    assert!(cook(MAP, &split).is_ok());
    let invalid = [&PNG[..33], &empty, &gap, &PNG[33..]].concat();
    assert!(matches!(
        cook(MAP, &invalid),
        Err(ChunkError::Invalid("non-contiguous PNG image data"))
    ));
    let duplicate = [&PNG[..33], &PNG[8..]].concat();
    assert!(matches!(
        cook(MAP, &duplicate),
        Err(ChunkError::Invalid("duplicate PNG header"))
    ));
}
