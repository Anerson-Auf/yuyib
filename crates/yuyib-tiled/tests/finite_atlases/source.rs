use super::*;
#[path = "../support/finite.rs"]
mod finite;
#[path = "../support/atlas.rs"]
mod single;

use finite::{inputs, maps};
use serde_json::{Value, json};
use std::time::Instant;
use yuyib_assets::ImportSource;
use yuyib_tiled::{
    ExternalTilesetBytes, TiledImportError, TiledImportLimits, TiledMapImporter,
    cook::{
        MapSelection,
        atlas::{
            MAX_ATLAS_IMAGES, MAX_ATLAS_PIXELS, MAX_ATLAS_SIDE, MAX_PNG_BYTES, cook_atlas_pack,
            cook_atlases_pack,
        },
        cook_map,
    },
};

fn cook(source: ImportSource<'_>, files: &[ImportSource<'_>]) -> Result<Vec<u8>, MapCookError> {
    cook_atlases_pack(source, files, TiledImportLimits::default())
}

#[test]
fn tmx_and_json_match_the_original_import_and_cook_without_embedding_sources() {
    let mut files = inputs();
    let external = [
        ExternalTilesetBytes::new(files[0].uri(), files[0].bytes()),
        ExternalTilesetBytes::new(files[1].uri(), files[1].bytes()),
    ];
    let expected = decode_atlases_pack(PACK).unwrap();
    for source in maps() {
        let map = TiledMapImporter::default()
            .import_map_with_external_tilesets(source, &external)
            .unwrap()
            .asset;
        let cooked = cook_map(
            source,
            MapSelection::Tiled,
            &files,
            TiledImportLimits::default(),
        )
        .unwrap();
        let bytes = cook(source, &files).unwrap();
        let records = decode_ypack(&bytes).unwrap();
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].artifact, cooked.artifact);
        assert_eq!(
            records[0].artifact.manifest.dependencies,
            ["horizontal.tsx", "tall.png", "vertical.tsj", "wide.png"]
        );
        assert_eq!(records[1].artifact.bytes, files[3].bytes());
        assert_eq!(records[2].artifact.bytes, files[2].bytes());
        let loaded = decode_atlases_pack(&bytes).unwrap();
        assert_eq!(loaded.map, map);
        assert_eq!(loaded.map, expected.map);
        assert_eq!(loaded.atlases, expected.atlases);
        if source.uri() == "finite.tmx" {
            assert_eq!(bytes, PACK);
        }
        files.reverse();
        assert_eq!(cook(source, &files).unwrap(), bytes);
        files.reverse();
    }
}

#[test]
fn old_pair_keeps_its_exact_bytes_and_new_path_supports_one_external_tileset() {
    let source = ImportSource::new("plan.tmx", single::TMX);
    let png = ImportSource::new("tiles.png", single::TINY_PNG);
    assert_eq!(
        cook_atlas_pack(source, png, TiledImportLimits::default()).unwrap(),
        PLAN
    );
    assert_eq!(cook(source, &[png]).unwrap(), PLAN);

    let single =
        br#"<map orientation="orthogonal" width="1" height="1" tilewidth="8" tileheight="8">
        <tileset firstgid="1" source="vertical.tsj"/>
        <layer name="base" width="1" height="1"><data encoding="csv">2</data></layer></map>"#;
    let [_, tsj, _, tall] = inputs();
    let pack = cook(ImportSource::new("one.tmx", single), &[tsj, tall]).unwrap();
    let loaded = decode_atlases_pack(&pack).unwrap();
    assert_eq!(loaded.map.cells(), [Some(1)]);
    assert_eq!(loaded.map.solid(), [true]);
    assert_eq!(loaded.atlases.images()[0].png, tall.bytes());
    assert_eq!(loaded.atlases.image_index(0), Some(0));
}

fn json_map() -> Value {
    serde_json::from_slice(maps()[1].bytes()).unwrap()
}

#[test]
fn repeated_external_tileset_and_alias_charge_one_png_and_bind_all_regions() {
    let mut doc = json_map();
    doc["tilesets"][1]["source"] = "horizontal.tsx".into();
    doc["tilesets"].as_array_mut().unwrap().push(json!({
        "firstgid":33,"tilewidth":8,"tileheight":8,"tilecount":2,"columns":2,
        "image":"../alias.png","imagewidth":16,"imageheight":8
    }));
    doc["layers"][0]["data"] = json!([1, 17, 33, 2, 18, 34, 0, 1]);
    let bytes = serde_json::to_vec(&doc).unwrap();
    let [tsx, _, wide, _] = inputs();
    let alias = ImportSource::new("../alias.png", wide.bytes());
    let pack = cook(ImportSource::new("reused.tmj", &bytes), &[alias, wide, tsx]).unwrap();
    let records = decode_ypack(&pack).unwrap();
    assert_eq!(records.len(), 2);
    assert_eq!(records[1].artifact.bytes, wide.bytes());
    assert!(records.iter().all(|e| !e.relative_path.contains("..")));
    let limits = AtlasPackLimits {
        atlases: AtlasLimits {
            max_png_bytes: wide.bytes().len(),
            max_images: 1,
            max_pixels: 128,
        },
        ..AtlasPackLimits::default()
    };
    let MultiAtlasMap { map, atlases } = decode_atlases_pack_with_limits(&pack, limits).unwrap();
    assert!(std::ptr::eq(
        atlases.get("../alias.png").unwrap(),
        atlases.get("wide.png").unwrap()
    ));
    assert_eq!(
        map.cells(),
        [
            Some(0),
            Some(2),
            Some(4),
            Some(1),
            Some(3),
            Some(5),
            None,
            Some(0)
        ]
    );
    assert_eq!([0, 1, 2].map(|i| atlases.image_index(i)), [Some(0); 3]);
    let mut textures = Assets::new();
    let handle = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    let bindings = atlases.texture_bindings(&[handle]).unwrap();
    assert_eq!(
        bindings,
        [
            ("wide.png", handle),
            ("wide.png", handle),
            ("../alias.png", handle)
        ]
    );
    let bound = map
        .bind_textures_with_world_tile_size(&bindings, [8.; 2])
        .unwrap();
    let regions = bound.tile_map().regions();
    assert_eq!(&regions[..2], &regions[2..4]);
    assert_eq!(&regions[..2], &regions[4..]);
}

#[test]
fn reject_extra_missing_duplicate_corrupt_and_mismatched_host_inputs() {
    let [tsx, tsj, wide, tall] = inputs();
    let mut damaged = tall.bytes().to_vec();
    damaged[50] ^= 1;
    for map in maps() {
        assert!(
            matches!(cook(map,&[tsx,tsj,wide]),Err(MapCookError::MissingDependency(key)) if key=="tall.png")
        );
        assert!(matches!(
            cook(map, &[tsx, wide, tall]),
            Err(MapCookError::Import(_))
        ));
        assert!(
            matches!(cook(map,&[tsx,tsj,wide,tall,wide]),Err(MapCookError::DuplicateDependency(key)) if key=="wide.png")
        );
        assert!(
            matches!(cook(map,&[tsx,tsj,wide,tall,map]),Err(MapCookError::DuplicateDependency(key)) if key==map.uri())
        );
        assert!(matches!(
            cook(
                map,
                &[
                    tsx,
                    tsj,
                    wide,
                    tall,
                    ImportSource::new("extra.png", tall.bytes())
                ]
            ),
            Err(MapCookError::Invalid("unexpected finite atlas input"))
        ));
        assert!(matches!(
            cook(
                map,
                &[tsx, tsj, wide, ImportSource::new("tall.png", &damaged)]
            ),
            Err(MapCookError::Invalid("PNG source CRC mismatch"))
        ));
        assert!(matches!(
            cook(
                map,
                &[tsx, tsj, wide, ImportSource::new("tall.png", wide.bytes())]
            ),
            Err(MapCookError::Invalid("conflicting sizes for shared PNG"))
        ));
        assert!(matches!(
            cook(
                map,
                &[
                    tsx,
                    tsj,
                    wide,
                    ImportSource::new("tall.png", &tall.bytes()[..32])
                ]
            ),
            Err(MapCookError::Invalid(_))
        ));
    }
    let infinite = ImportSource::new(
        "window.tmx",
        include_bytes!("../fixtures/chunk-atlases/window.tmx"),
    );
    assert!(matches!(
        cook(infinite, &inputs()),
        Err(MapCookError::Import(TiledImportError::Unsupported(_)))
    ));
}

#[test]
fn host_input_budgets_are_checked_even_for_ignored_files() {
    let source = maps()[0];
    let limits = TiledImportLimits {
        max_manifest_bytes: source.bytes().len() - 1,
        ..TiledImportLimits::default()
    };
    assert!(matches!(
        cook_atlases_pack(source, &inputs(), limits),
        Err(MapCookError::Limit {
            field: "source bytes",
            ..
        })
    ));
    let limits = TiledImportLimits {
        max_tilesets: 1,
        ..TiledImportLimits::default()
    };
    assert!(matches!(
        cook_atlases_pack(source, &inputs(), limits),
        Err(MapCookError::Import(TiledImportError::TilesetLimit {
            actual: 2,
            limit: 1
        }))
    ));
    assert!(matches!(
        cook(source, &[inputs()[0]; 129]),
        Err(MapCookError::Limit {
            field: "atlas inputs",
            actual: 129,
            limit: 128
        })
    ));
    let oversized = vec![0; MAX_PNG_BYTES + 1];
    let extra = ImportSource::new("huge.png", &oversized);
    assert!(matches!(
        cook(source, &[extra]),
        Err(MapCookError::Limit {
            field: "atlas input bytes",
            limit: MAX_PNG_BYTES,
            ..
        })
    ));
    let item = ImportSource::new("unused", &oversized[..MAX_PNG_BYTES]);
    assert!(matches!(
        cook(source, &[item; 5]),
        Err(MapCookError::Limit {
            field: "total atlas input bytes",
            ..
        })
    ));
}

#[test]
fn declared_sizes_obey_hard_limits_before_png_copy() {
    let [tsx, tsj, wide, tall] = inputs();
    for (side, field, limit) in [
        (4096, "atlas pixels", MAX_ATLAS_PIXELS),
        (8193, "PNG side", MAX_ATLAS_SIDE),
    ] {
        let mut set: Value = serde_json::from_slice(tsj.bytes()).unwrap();
        set["imagewidth"] = side.into();
        set["imageheight"] = side.into();
        let data = serde_json::to_vec(&set).unwrap();
        let files = [tsx, ImportSource::new(tsj.uri(), &data), wide, tall];
        assert!(matches!(
            cook(maps()[0], &files),
            Err(MapCookError::Limit { field: name, actual, limit: max })
                if name == field && max == limit && actual > max
        ));
    }
}

#[test]
fn reader_checks_png_even_when_all_fingerprints_match() {
    // A generic YMAP cooker tracks dependencies without interpreting PNG data.
    let [tsx, tsj, wide, tall] = inputs();
    let mut wrong_size = tall.bytes().to_vec();
    wrong_size[19] = 9;
    let mut bad_parameters = tall.bytes().to_vec();
    bad_parameters[26] = 1;
    for (png, reason) in [
        (&tall.bytes()[..tall.bytes().len() - 12], "missing PNG end"),
        (
            &wrong_size[..],
            "expected PNG header with matching atlas size",
        ),
        (&bad_parameters[..], "invalid PNG header parameters"),
    ] {
        let files = [tsx, tsj, wide, ImportSource::new(tall.uri(), png)];
        let cooked = cook_map(
            maps()[0],
            MapSelection::Tiled,
            &files,
            TiledImportLimits::default(),
        )
        .unwrap();
        let mut records = entries();
        records[0].artifact = cooked.artifact;
        let image = &mut records[1];
        image.artifact.bytes = png.to_vec();
        image.artifact.manifest.key.content_hash = yuyib_assets::content_hash_blake3(png);
        image.relative_path = image.artifact.manifest.key.relative_path();
        let pack = encode_ypack(&records).unwrap();
        assert!(matches!(
            decode_atlases_pack(&pack),
            Err(MapCookError::Invalid(error)) if error == reason
        ));
    }
}

#[test]
fn all_unique_slots_bind_in_reverse_uri_order_and_the_next_one_is_rejected() {
    let wide = inputs()[2].bytes();
    let mut files = Vec::new();
    let mut sets = Vec::new();
    for i in 0..=MAX_ATLAS_IMAGES {
        let name = format!("sheet-{:02}.png", MAX_ATLAS_IMAGES - i);
        sets.push(json!({
            "firstgid":1+16*i,"tilewidth":8,"tileheight":8,"tilecount":2,"columns":2,
            "image":name,"imagewidth":16,"imageheight":8
        }));
        // Distinct valid images without changing the source pixels.
        let tag = format!("tEXtIndex\0{i}");
        let mut crc = flate2::Crc::new();
        crc.update(tag.as_bytes());
        let end = wide.len() - 12;
        let mut image = wide[..end].to_vec();
        image.extend(u32::try_from(tag.len() - 4).unwrap().to_be_bytes());
        image.extend(tag.as_bytes());
        image.extend(crc.sum().to_be_bytes());
        image.extend(&wide[end..]);
        files.push((name, image));
    }
    let files: Vec<_> = files
        .iter()
        .map(|(name, data)| ImportSource::new(name, data))
        .collect();
    let mut doc = json_map();
    let mut build = |count: usize| {
        doc["tilesets"] = json!(&sets[..count]);
        let bytes = serde_json::to_vec(&doc).unwrap();
        cook_atlases_pack(
            ImportSource::new("many.tmj", &bytes),
            &files[..count],
            TiledImportLimits {
                max_tilesets: count,
                ..TiledImportLimits::default()
            },
        )
    };
    let pack = build(MAX_ATLAS_IMAGES).unwrap();
    let MultiAtlasMap { map, atlases } = decode_atlases_pack(&pack).unwrap();
    assert_eq!(map.tilesets().len(), MAX_ATLAS_IMAGES);
    assert_eq!(atlases.images().len(), MAX_ATLAS_IMAGES);
    for (i, file) in files[..MAX_ATLAS_IMAGES].iter().enumerate() {
        assert_eq!(atlases.image_index(i), Some(MAX_ATLAS_IMAGES - 1 - i));
        assert_eq!(atlases.get(file.uri()).unwrap().png, file.bytes());
    }
    let limits = AtlasPackLimits {
        atlases: AtlasLimits {
            max_images: MAX_ATLAS_IMAGES - 1,
            ..AtlasLimits::default()
        },
        ..AtlasPackLimits::default()
    };
    expect_limit(
        decode_atlases_pack_with_limits(&pack, limits),
        "PNG count",
        MAX_ATLAS_IMAGES,
    );
    assert!(
        matches!(build(MAX_ATLAS_IMAGES+1),Err(MapCookError::Import(TiledImportError::TilesetLimit{
        actual,limit:MAX_ATLAS_IMAGES
    })) if actual==MAX_ATLAS_IMAGES+1)
    );
}

#[test]
fn measure_small_and_large_finite_maps_with_the_same_two_images() {
    for (w, h) in [(4, 2), (256, 256)] {
        let mut doc = json_map();
        doc["width"] = json!(w);
        doc["height"] = json!(h);
        let cells = w * h;
        for layer in doc["layers"].as_array_mut().unwrap() {
            layer["width"] = json!(w);
            layer["height"] = json!(h);
            let pattern = layer["data"].as_array().unwrap().clone();
            layer["data"] = Value::Array(pattern.into_iter().cycle().take(cells).collect());
        }
        let bytes = serde_json::to_vec(&doc).unwrap();
        let start = Instant::now();
        let pack = cook(ImportSource::new("scale.tmj", &bytes), &inputs()).unwrap();
        let build = start.elapsed();
        let start = Instant::now();
        let loaded = decode_atlases_pack(&pack).unwrap();
        let load = start.elapsed();
        assert_eq!(loaded.map.cells().len(), cells);
        assert_eq!(
            loaded.map.solid().iter().filter(|&&v| v).count(),
            cells / 8 * 3
        );
        assert_eq!(
            loaded
                .atlases
                .images()
                .iter()
                .map(|a| a.png.len())
                .sum::<usize>(),
            251
        );
        assert_eq!(loaded.map.cells()[cells - 1], Some(1));
        println!(
            "finite_cells={cells} bytes={} png=251 build={build:?} load={load:?}",
            pack.len()
        );
    }
}
