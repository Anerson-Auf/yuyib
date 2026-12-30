use super::*;
use serde_json::{Value, json};
use yuyib_assets::{ImportSource, content_hash_blake3};
use yuyib_tiled::{
    TiledImportLimits,
    cook::{
        atlas::{MAX_ATLAS_PIXELS, MAX_ATLAS_SIDE, MAX_PNG_BYTES},
        world::{cook_ldtk_world, cook_ldtk_world_with_atlases},
    },
};

mod scale;

const PROJECT: &[u8] = include_bytes!("../fixtures/world/atlas-floors.ldtk");
const WIDE: &[u8] = include_bytes!("../fixtures/chunk-atlases/wide.png");
const TALL: &[u8] = include_bytes!("../fixtures/chunk-atlases/tall.png");
const WIDE_NAME: &str = "../chunk-atlases/wide.png";
const TALL_NAME: &str = "../chunk-atlases/tall.png";

fn files() -> [ImportSource<'static>; 4] {
    [
        ImportSource::new(
            "Lower.ldtkl",
            include_bytes!("../fixtures/world/Lower.ldtkl"),
        ),
        ImportSource::new(
            "UpperAtlas.ldtkl",
            include_bytes!("../fixtures/world/UpperAtlas.ldtkl"),
        ),
        ImportSource::new(WIDE_NAME, WIDE),
        ImportSource::new(TALL_NAME, TALL),
    ]
}

fn project(data: &[u8]) -> ImportSource<'_> {
    ImportSource::new("atlas-floors.ldtk", data)
}

fn cook(data: &[u8], files: &[ImportSource<'_>]) -> Result<Vec<u8>, WorldError> {
    cook_ldtk_world_with_atlases(project(data), files, TiledImportLimits::default())
}

#[test]
fn packaging_only_appends_standard_png_artifacts_and_preserves_every_floor() {
    let mut inputs = files();
    let raw = cook_ldtk_world(project(PROJECT), &inputs, TiledImportLimits::default()).unwrap();
    let old = LdtkWorldPack::open(&raw).unwrap();
    let bytes = cook(PROJECT, &inputs).unwrap();
    assert_eq!(bytes, PACK);
    let records = entries();
    assert_eq!(&records[..3], decode_ypack(&raw).unwrap());
    assert_eq!(encode_ypack(&records[..3]).unwrap(), raw);
    for (record, png) in records[3..].iter().zip([TALL, WIDE]) {
        assert_eq!(record.artifact.bytes, png);
        assert_eq!(record.artifact.manifest.dependencies.len(), 0);
    }
    assert!(records.iter().all(|e| !e.relative_path.contains("..")));
    assert_eq!(
        records[0].artifact.manifest.dependencies,
        [WIDE_NAME, "Lower.ldtkl"]
    );
    assert_eq!(
        records[1].artifact.manifest.dependencies,
        [TALL_NAME, WIDE_NAME, "UpperAtlas.ldtkl"]
    );
    inputs.reverse();
    assert_eq!(cook(PROJECT, &inputs).unwrap(), bytes);
    let loaded = LdtkAtlasWorldPack::open(&bytes).unwrap();
    for iid in [UPPER, LOWER] {
        assert_eq!(loaded.world.map(iid).unwrap(), old.map(iid).unwrap());
    }
}

#[test]
fn distinct_uris_for_one_image_share_the_budget_and_texture() {
    let mut doc: Value = serde_json::from_slice(PROJECT).unwrap();
    let mut alias = doc["defs"]["tilesets"][0].clone();
    alias["uid"] = json!(3);
    alias["relPath"] = json!("shared.png");
    doc["defs"]["tilesets"].as_array_mut().unwrap().push(alias);
    let mut inputs = files().to_vec();
    let mut upper: Value = serde_json::from_slice(inputs[1].bytes()).unwrap();
    upper["layerInstances"][2]["__tilesetDefUid"] = json!(3);
    let level = serde_json::to_vec(&upper).unwrap();
    inputs[1] = ImportSource::new("UpperAtlas.ldtkl", &level);
    inputs.push(ImportSource::new("shared.png", WIDE));
    let bytes = cook(&serde_json::to_vec(&doc).unwrap(), &inputs).unwrap();
    let pack = LdtkAtlasWorldPack::open_with_limits(
        &bytes,
        YPackDecodeLimits {
            max_index_bytes: 8192,
            max_entries: 5,
            max_artifact_bytes: 2048,
        },
        AtlasLimits {
            max_images: 2,
            max_png_bytes: 251,
            max_pixels: 318,
        },
    )
    .unwrap();
    assert_eq!(pack.atlases.images().len(), 2);
    assert!(std::ptr::eq(
        pack.atlases.get(WIDE_NAME).unwrap(),
        pack.atlases.get("shared.png").unwrap()
    ));
    let (_, handles) = textures(&pack);
    assert_eq!(
        pack.atlases.texture_bindings(&handles).unwrap(),
        [
            (TALL_NAME, handles[0]),
            (WIDE_NAME, handles[1]),
            ("shared.png", handles[1])
        ]
    );
    assert_eq!(demo::transitions(&pack).unwrap(), [2, 3, 2]);
}

#[test]
fn missing_unused_ambiguous_malformed_and_oversized_inputs_do_not_publish() {
    let [lower, upper, wide, tall] = files();
    for i in 0..4 {
        let mut inputs = files().to_vec();
        inputs.remove(i);
        assert!(matches!(
            cook(PROJECT, &inputs),
            Err(WorldError::Level(_, _))
        ));
    }
    for duplicate in [upper, wide, project(PROJECT)] {
        assert!(matches!(
            cook(PROJECT, &[lower, upper, wide, tall, duplicate]),
            Err(WorldError::Map(MapCookError::DuplicateDependency(_)))
        ));
    }
    assert!(matches!(
        cook(
            PROJECT,
            &[
                lower,
                upper,
                wide,
                tall,
                ImportSource::new("unused.png", TALL)
            ]
        ),
        Err(WorldError::Invalid("unexpected world atlas input"))
    ));
    let mut corrupt = WIDE.to_vec();
    corrupt[50] ^= 1;
    let broken = ImportSource::new(WIDE_NAME, &corrupt);
    assert!(matches!(
        cook(PROJECT, &[lower, upper, broken, tall]),
        Err(WorldError::Map(MapCookError::Invalid(
            "PNG source CRC mismatch"
        )))
    ));
    let wrong = ImportSource::new(TALL_NAME, WIDE);
    assert!(matches!(
        cook(PROJECT, &[lower, upper, wide, wrong]),
        Err(WorldError::Map(MapCookError::Invalid(
            "conflicting sizes for shared world PNG"
        )))
    ));
    expect_limit(cook(PROJECT, &[wide; 129]), "atlas inputs", 128);
    let large = vec![0; MAX_PNG_BYTES + 1];
    let over = ImportSource::new("x", &large);
    expect_limit(cook(PROJECT, &[over]), "atlas input bytes", MAX_PNG_BYTES);
    let full = ImportSource::new("x", &large[..MAX_PNG_BYTES]);
    expect_limit(
        cook(PROJECT, &[full; 5]),
        "total atlas input bytes",
        64 * 1024 * 1024,
    );
    let tiny = TiledImportLimits {
        max_manifest_bytes: PROJECT.len() - 1,
        ..TiledImportLimits::default()
    };
    expect_limit(
        cook_ldtk_world_with_atlases(project(PROJECT), &files(), tiny),
        "world source bytes",
        PROJECT.len() - 1,
    );
}

#[test]
fn unique_pixel_budget_and_side_caps_hold_even_with_permissive_host_limits() {
    let [lower, upper, wide, tall] = files();
    let mut level: Value = serde_json::from_slice(upper.bytes()).unwrap();
    level["layerInstances"][3]["gridTiles"][1]["src"] = json!([1, 73]);
    let bytes = serde_json::to_vec(&level).unwrap();
    let inputs = [lower, ImportSource::new(upper.uri(), &bytes), wide, tall];
    for (w, h, field, cap) in [
        (4096, 4096, "atlas pixels", MAX_ATLAS_PIXELS),
        (8193, 128, "PNG side", MAX_ATLAS_SIDE),
    ] {
        let mut doc: Value = serde_json::from_slice(PROJECT).unwrap();
        let tile = &mut doc["defs"]["tilesets"][1];
        tile["pxWid"] = json!(w);
        tile["pxHei"] = json!(h);
        tile["spacing"] = json!(64);
        let source = serde_json::to_vec(&doc).unwrap();
        expect_limit(cook(&source, &inputs), field, cap);
        let raw = cook_ldtk_world(project(&source), &inputs, TiledImportLimits::default()).unwrap();
        let mut world = decode_ypack(&raw).unwrap();
        world.extend(entries().into_iter().skip(3));
        let unlimited = AtlasLimits {
            max_images: usize::MAX,
            max_pixels: usize::MAX,
            max_png_bytes: usize::MAX,
        };
        let limits = YPackDecodeLimits {
            max_index_bytes: usize::MAX,
            max_entries: usize::MAX,
            max_artifact_bytes: usize::MAX,
        };
        expect_limit(
            LdtkAtlasWorldPack::open_with_limits(&encode_ypack(&world).unwrap(), limits, unlimited),
            field,
            cap,
        );
    }
}

#[test]
fn external_document_cannot_double_as_another_levels_image() {
    let [lower, upper, _, tall] = files();
    let mut doc: Value = serde_json::from_slice(PROJECT).unwrap();
    doc["defs"]["tilesets"][0]["relPath"] = json!(upper.uri());
    let mut floor: Value = serde_json::from_slice(upper.bytes()).unwrap();
    floor["layerInstances"].as_array_mut().unwrap().remove(2);
    let data = serde_json::to_vec(&floor).unwrap();
    let inputs = [lower, ImportSource::new(upper.uri(), &data), tall];
    for (iid, expected) in [
        (UPPER, "ambiguous external world level URI"),
        (LOWER, "world URI used as both level and image"),
    ] {
        let project_bytes = serde_json::to_vec(&doc).unwrap();
        let raw = cook_ldtk_world(
            project(&project_bytes),
            &inputs,
            TiledImportLimits::default(),
        )
        .unwrap();
        let mut world = decode_ypack(&raw).unwrap();
        world.extend(entries().into_iter().skip(3));
        let packed = encode_ypack(&world).unwrap();
        for error in [
            cook(&project_bytes, &inputs).unwrap_err(),
            LdtkAtlasWorldPack::open(&packed).unwrap_err(),
        ] {
            assert!(
                matches!(error,
                    WorldError::Level(ref id, MapCookError::Invalid(reason)) if id == iid && reason == expected
                ),
                "{error:?}"
            );
        }
        doc["levels"].as_array_mut().unwrap().reverse();
    }
}

#[test]
fn a_rebuilt_directory_still_requires_the_same_fingerprint_for_shared_uris() {
    let [lower, upper, _, tall] = files();
    let mut alt = WIDE.to_vec();
    alt[50] ^= 1;
    let inputs = [lower, upper, ImportSource::new(WIDE_NAME, &alt), tall];
    let raw = cook_ldtk_world(project(PROJECT), &inputs, TiledImportLimits::default()).unwrap();
    let alternate = decode_ypack(&raw).unwrap();
    let mut mixed = entries();
    mixed[1] = alternate[1].clone();
    mixed[2].artifact.manifest.dependency_fingerprints[1] =
        content_hash_blake3(&mixed[1].artifact.bytes);
    assert!(matches!(
        LdtkAtlasWorldPack::open(&encode_ypack(&mixed).unwrap()),
        Err(WorldError::Texture(uri, "inconsistent world PNG size or fingerprint")) if uri == WIDE_NAME
    ));
}

#[test]
fn matching_hashes_do_not_bypass_the_png_structure_check() {
    let [lower, upper, wide, _] = files();
    let short = &TALL[..TALL.len() - 12];
    let inputs = [lower, upper, wide, ImportSource::new(TALL_NAME, short)];
    let raw = cook_ldtk_world(project(PROJECT), &inputs, TiledImportLimits::default()).unwrap();
    let mut world = decode_ypack(&raw).unwrap();
    world.extend(entries().into_iter().skip(3));
    let image = &mut world[3];
    image.artifact.bytes = short.to_vec();
    image.artifact.manifest.key.content_hash = content_hash_blake3(short);
    image.relative_path = image.artifact.manifest.key.relative_path();
    assert!(matches!(
        LdtkAtlasWorldPack::open(&encode_ypack(&world).unwrap()),
        Err(WorldError::Map(MapCookError::Invalid("missing PNG end")))
    ));
}
