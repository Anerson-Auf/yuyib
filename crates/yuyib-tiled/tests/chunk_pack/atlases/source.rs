use super::{
    ChunkAtlasLimits, ChunkError, ChunkLimits, ChunkMap, EXACT, MULTI, MapCookError, VIEW,
};
use crate::{ATLAS_PACK, PACK};
use std::io::Cursor;
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, ImportSource, decode_ypack};
use yuyib_tiled::{
    ExternalTilesetBytes, TiledImportError, TiledImportLimits, TiledMapImporter, TiledRegion,
    cook::chunks::{
        MAX_ATLAS_IMAGES, MAX_ATLAS_PIXELS, MAX_ATLAS_SIDE, cook_chunk_atlas_pack,
        cook_chunk_atlases_pack, cook_chunk_pack,
    },
};

const TMX: &[u8] = include_bytes!("../../fixtures/chunk-atlases/window.tmx");
const TMJ: &[u8] = include_bytes!("../../fixtures/chunk-atlases/window.tmj");
const TSX: &[u8] = include_bytes!("../../fixtures/chunk-atlases/horizontal.tsx");
const TSJ: &[u8] = include_bytes!("../../fixtures/chunk-atlases/vertical.tsj");
const WIDE: &[u8] = include_bytes!("../../fixtures/chunk-atlases/wide.png");
const TALL: &[u8] = include_bytes!("../../fixtures/chunk-atlases/tall.png");

fn inputs() -> [ImportSource<'static>; 4] {
    [
        ImportSource::new("horizontal.tsx", TSX),
        ImportSource::new("vertical.tsj", TSJ),
        ImportSource::new("wide.png", WIDE),
        ImportSource::new("tall.png", TALL),
    ]
}

fn limits() -> TiledImportLimits {
    TiledImportLimits {
        max_manifest_bytes: 16 * 1024 * 1024,
        ..TiledImportLimits::default()
    }
}

#[test]
fn tmx_and_json_match_each_direct_window_and_preserve_ypack_page_identity() {
    let external = [
        ExternalTilesetBytes::new("vertical.tsj", TSJ),
        ExternalTilesetBytes::new("horizontal.tsx", TSX),
    ];
    let mut files = inputs();
    for (name, bytes) in [("window.tmx", TMX), ("window.tmj", TMJ)] {
        let map = ImportSource::new(name, bytes);
        let packed = cook_chunk_atlases_pack(map, &files, limits()).unwrap();
        files.reverse();
        assert!(packed == cook_chunk_atlases_pack(map, &files, limits()).unwrap());
        if name == "window.tmx" {
            assert!(packed == MULTI);
        }
        let plain = cook_chunk_pack(map, &files, limits()).unwrap();
        let old = decode_ypack(&plain).unwrap();
        let new = decode_ypack(&packed).unwrap();
        assert_eq!(new.len(), 8);
        assert_eq!(old[0], new[0]);
        assert_eq!(old[2..], new[4..]);
        assert_eq!(new[2].artifact.bytes, TALL);
        assert_eq!(new[3].artifact.bytes, WIDE);
        assert!(
            new.iter()
                .all(|e| ![TMX, TMJ, TSX, TSJ].contains(&e.artifact.bytes.as_slice()))
        );
        let mut reader = ChunkMap::open(Cursor::new(packed)).unwrap();
        let mut reference = ChunkMap::open(Cursor::new(MULTI)).unwrap();
        for view in [
            TiledRegion::new([-2, -1], [2, 2]),
            VIEW,
            TiledRegion::new([0, -1], [2, 2]),
            TiledRegion::new([-4096, 4096], [3, 5]),
            VIEW,
        ] {
            let from_source = TiledMapImporter::default()
                .import_region_with_external_tilesets(map, view, &external)
                .unwrap()
                .asset;
            let frame = reader.load(view).unwrap();
            assert_eq!(frame.map, from_source);
            assert_eq!(frame.map, reference.load(view).unwrap().map);
        }
        assert!(matches!(
            cook_chunk_atlas_pack(map, &files, limits()),
            Err(ChunkError::Invalid(
                "chunk atlas requires exactly one tileset"
            ))
        ));
    }
}

#[test]
fn older_builders_and_new_single_tileset_fallback_are_byte_identical() {
    let map = ImportSource::new(
        "window.tmj",
        include_bytes!("../../fixtures/cook/window.tmj"),
    );
    let image = [ImportSource::new(
        "atlas.png",
        include_bytes!("../../fixtures/cook/atlas.png"),
    )];
    assert!(cook_chunk_atlas_pack(map, &image, limits()).unwrap() == ATLAS_PACK);
    assert!(cook_chunk_atlases_pack(map, &image, limits()).unwrap() == ATLAS_PACK);
    let old = [ImportSource::new("atlas.png", &[0; 512])];
    assert!(cook_chunk_pack(map, &old, limits()).unwrap() == PACK);
}

#[test]
fn repeated_tsx_and_a_distinct_key_for_the_same_bytes_share_one_upload() {
    let mut doc: serde_json::Value = serde_json::from_slice(TMJ).unwrap();
    let sets = doc["tilesets"].as_array_mut().unwrap();
    sets.push(serde_json::json!({"firstgid":33,"source":"horizontal.tsx"}));
    sets.push(serde_json::json!({
        "firstgid":40, "tilewidth":8, "tileheight":8, "columns":2, "tilecount":2,
        "image":"../alias.png", "imagewidth":16, "imageheight":8
    }));
    doc["layers"][0]["layers"][0]["chunks"][0]["data"] =
        serde_json::json!([1, 17, 33, 40, 2, 18, 34, 41]);
    let bytes = serde_json::to_vec(&doc).unwrap();
    let map = ImportSource::new("reuse.tmj", &bytes);
    let mut files = inputs().to_vec();
    files.push(ImportSource::new("../alias.png", WIDE));
    let pack = cook_chunk_atlases_pack(map, &files, limits()).unwrap();
    let records = decode_ypack(&pack).unwrap();
    assert_eq!(
        records.iter().filter(|e| e.artifact.bytes == WIDE).count(),
        1
    );
    assert!(records.iter().all(|e| !e.relative_path.contains("..")));
    let mut reader =
        ChunkMap::open_with_atlas_limits(Cursor::new(pack), ChunkLimits::default(), EXACT).unwrap();
    let set = reader.take_atlases().unwrap();
    assert_eq!(set.images().len(), 2);
    assert!(std::ptr::eq(
        set.get("wide.png").unwrap(),
        set.get("../alias.png").unwrap()
    ));
    let mut textures = Assets::new();
    let wide = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    let tall = textures.insert(Texture::new(TextureSize::new(10, 19).unwrap()));
    let bindings = set.texture_bindings(&[wide, tall]).unwrap();
    assert_eq!(
        bindings,
        [
            ("wide.png", wide),
            ("tall.png", tall),
            ("wide.png", wide),
            ("../alias.png", wide)
        ]
    );
    let frame = reader.load(VIEW).unwrap();
    assert_eq!(frame.map.cells(), [0, 2, 4, 6, 1, 3, 5, 7].map(Some));
    let bound = frame
        .map
        .bind_textures_with_world_tile_size(&bindings, [8.; 2])
        .unwrap();
    let regions = bound.tile_map().regions();
    assert_eq!(regions[0], regions[4]);
    assert_eq!(regions[1], regions[7]);
    assert_eq!(regions[3].texture(), tall);
}

#[test]
fn two_tilesets_can_share_the_only_image_with_a_single_binding_budget() {
    let mut doc: serde_json::Value = serde_json::from_slice(TMJ).unwrap();
    doc["tilesets"][1]["source"] = "horizontal.tsx".into();
    let bytes = serde_json::to_vec(&doc).unwrap();
    let source = ImportSource::new("one.tmj", &bytes);
    let [tsx, _, wide, _] = inputs();
    let pack = cook_chunk_atlases_pack(source, &[wide, tsx], limits()).unwrap();
    let budget = ChunkAtlasLimits {
        max_images: 1,
        max_pixels: 128,
        max_png_bytes: WIDE.len(),
    };
    let mut reader =
        ChunkMap::open_with_atlas_limits(Cursor::new(pack), ChunkLimits::default(), budget)
            .unwrap();
    assert!(reader.take_atlas().is_none());
    let set = reader.take_atlases().unwrap();
    assert_eq!(set.images().len(), 1);
    let mut textures = Assets::new();
    let handle = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    assert_eq!(
        set.texture_bindings(&[handle]).unwrap(),
        [("wide.png", handle); 2]
    );
}

#[test]
fn all_image_slots_are_addressable_and_the_next_one_fails_at_import() {
    let mut doc: serde_json::Value = serde_json::from_slice(TMJ).unwrap();
    let mut sets = Vec::new();
    let mut files = Vec::new();
    for i in 0..=MAX_ATLAS_IMAGES {
        let name = format!("sheet-{i:02}.png");
        sets.push(serde_json::json!({
            "firstgid": 1 + 16 * i, "tilewidth": 8, "tileheight": 8, "tilecount": 2,
            "columns": 2, "image": name, "imagewidth": 16, "imageheight": 8
        }));
        // Distinct valid PNGs with the same pixels and different text chunks.
        let text = format!("tEXtSheet\0{i}");
        let mut crc = flate2::Crc::new();
        crc.update(text.as_bytes());
        let mut image = WIDE[..33].to_vec();
        image.extend(u32::try_from(text.len() - 4).unwrap().to_be_bytes());
        image.extend(text.as_bytes());
        image.extend(crc.sum().to_be_bytes());
        image.extend(&WIDE[33..]);
        files.push((name, image));
    }
    let files: Vec<_> = files
        .iter()
        .map(|(name, data)| ImportSource::new(name, data))
        .collect();
    let mut build = |count: usize| {
        doc["tilesets"] = serde_json::json!(&sets[..count]);
        let bytes = serde_json::to_vec(&doc).unwrap();
        cook_chunk_atlases_pack(
            ImportSource::new("many.tmj", &bytes),
            &files[..count],
            TiledImportLimits {
                max_tilesets: count,
                ..limits()
            },
        )
    };
    let pack = build(MAX_ATLAS_IMAGES).unwrap();
    let mut map = ChunkMap::open(Cursor::new(pack)).unwrap();
    let images = map.take_atlases().unwrap();
    assert_eq!(images.images().len(), MAX_ATLAS_IMAGES);
    for (name, image) in files[..MAX_ATLAS_IMAGES]
        .iter()
        .map(|file| (file.uri(), file.bytes()))
    {
        assert_eq!(images.get(name).unwrap().png, image);
    }
    assert_eq!(
        map.load(VIEW).unwrap().map.tilesets().len(),
        MAX_ATLAS_IMAGES
    );
    assert!(matches!(
        build(MAX_ATLAS_IMAGES + 1),
        Err(ChunkError::Map(MapCookError::Import(TiledImportError::TilesetLimit {
            actual, limit: MAX_ATLAS_IMAGES
        }))) if actual == MAX_ATLAS_IMAGES + 1
    ));
}

#[test]
fn explicit_inputs_must_match_the_complete_dependency_set() {
    let source = ImportSource::new("window.tmx", TMX);
    let cook = |files: &[ImportSource<'_>]| cook_chunk_atlases_pack(source, files, limits());
    let [tsx, tsj, wide, tall] = inputs();
    assert!(matches!(
        cook(&[tsx, tsj, wide]),
        Err(ChunkError::Map(MapCookError::MissingDependency(uri))) if uri == "tall.png"
    ));
    assert!(matches!(
        cook(&[tsx, tsj, wide, tall, wide]),
        Err(ChunkError::Map(MapCookError::DuplicateDependency(uri))) if uri == "wide.png"
    ));
    assert!(matches!(
        cook(&[tsx, tsj, wide, tall, ImportSource::new("extra.png", TALL)]),
        Err(ChunkError::Invalid("unexpected chunk atlas input"))
    ));
    assert!(matches!(
        cook(&[tsx, tsj, wide, ImportSource::new("tall.png", WIDE)]),
        Err(ChunkError::Invalid(
            "conflicting sizes for shared chunk PNG"
        ))
    ));
    assert!(matches!(
        cook(&[
            tsx,
            tsj,
            ImportSource::new("tall.png", WIDE),
            ImportSource::new("wide.png", TALL)
        ]),
        Err(ChunkError::Map(MapCookError::Invalid(
            "expected PNG header with matching atlas size"
        )))
    ));
    let mut broken = WIDE.to_vec();
    broken[50] ^= 1;
    assert!(matches!(
        cook(&[tsx, tsj, tall, ImportSource::new("wide.png", &broken)]),
        Err(ChunkError::Invalid("PNG source CRC mismatch"))
    ));
}

#[test]
fn ambiguous_source_or_broken_atlas_fails_before_decompressing_layer_data() {
    let [tsx, tsj, wide, tall] = inputs();
    assert!(matches!(
        cook_chunk_atlases_pack(ImportSource::new("wide.png", TMX), &inputs(), limits()),
        Err(ChunkError::Map(MapCookError::DuplicateDependency(uri))) if uri == "wide.png"
    ));

    let mut doc: serde_json::Value = serde_json::from_slice(TMJ).unwrap();
    let layer = &mut doc["layers"][0]["layers"][0];
    layer["encoding"] = "base64".into();
    layer["compression"] = "zlib".into();
    layer["chunks"][0]["data"] = "AAAA".into();
    let bytes = serde_json::to_vec(&doc).unwrap();
    let source = ImportSource::new("broken.tmj", &bytes);
    let mut broken = TALL.to_vec();
    broken[50] ^= 1;
    let bad = [tsx, tsj, wide, ImportSource::new("tall.png", &broken)];
    assert!(matches!(
        cook_chunk_atlases_pack(source, &bad, limits()),
        Err(ChunkError::Invalid("PNG source CRC mismatch"))
    ));
    assert!(matches!(
        cook_chunk_atlases_pack(source, &[tsx, tsj, wide, tall], limits()),
        Err(ChunkError::Map(MapCookError::Import(_)))
    ));
}

#[test]
fn declared_pixel_budget_is_enforced_before_copying_or_inflating_images() {
    let source = ImportSource::new("window.tmj", TMJ);
    for (side, field, limit) in [
        (4096, "atlas pixels", MAX_ATLAS_PIXELS),
        (8193, "PNG side", MAX_ATLAS_SIDE),
    ] {
        let mut tileset: serde_json::Value = serde_json::from_slice(TSJ).unwrap();
        tileset["imagewidth"] = side.into();
        tileset["imageheight"] = side.into();
        let data = serde_json::to_vec(&tileset).unwrap();
        let [tsx, _, wide, tall] = inputs();
        let files = [tsx, ImportSource::new("vertical.tsj", &data), wide, tall];
        assert!(matches!(
            cook_chunk_atlases_pack(source, &files, limits()),
            Err(ChunkError::Map(MapCookError::Limit { field: name, actual, limit: max }))
                if name == field && max == limit && actual > max
        ));
    }
}
