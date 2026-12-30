mod memory;

use std::{
    fs,
    path::Path,
    sync::atomic::{AtomicU64, Ordering},
};

use yuyib_assets::{
    CookCache, CookCacheError, ImportSource, collect_ypack_entries_from_cook_root,
    content_hash_blake3, decode_ypack, encode_ypack, hydrate_cook_cache_from_ypack, write_ypack,
};
use yuyib_tiled::{
    TiledImportError, TiledImportLimits, TiledRegion,
    cook::{CookedMap, MapCookError, MapSelection, cook_map_cached, decode_artifact, decode_map},
};

use super::{LEVEL, PROJECT, REGION, TMJ, TMX, TSJ, TSX, WINDOW, ldtk, tiled, window};

struct Scratch(CookCache);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
        fs::create_dir_all(&target).unwrap();
        let root = target.join(format!(
            "map-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        Self(CookCache::new(root))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        fs::remove_dir_all(self.0.root()).unwrap();
    }
}

fn cook(
    cache: &CookCache,
    source: ImportSource<'_>,
    selection: MapSelection<'_>,
    inputs: &[ImportSource<'_>],
) -> Result<CookedMap, MapCookError> {
    cook_map_cached(
        cache,
        source,
        selection,
        inputs,
        TiledImportLimits::default(),
    )
}

fn trail<'a>(uri: &'a str, document: &'a [u8]) -> [ImportSource<'a>; 3] {
    [
        ImportSource::new(uri, document),
        ImportSource::new("signs.png", b"sign pixels"),
        ImportSource::new("ground.png", b"ground pixels"),
    ]
}

fn lab(level: &[u8]) -> [ImportSource<'_>; 3] {
    [
        ImportSource::new("Lab.ldtkl", level),
        ImportSource::new("a.png", b"first"),
        ImportSource::new("b.png", b"second"),
    ]
}

#[test]
fn same_length_tsx_tsj_and_image_changes_invalidate_only_dependent_entries() {
    let dir = Scratch::new();
    for (name, bytes, uri, doc, old, new) in [
        ("trail.tmj", TMJ, "signs.tsj", TSJ, r#""x": 2"#, r#""x": 6"#),
        ("trail.tmx", TMX, "signs.tsx", TSX, r#"x="2""#, r#"x="6""#),
    ] {
        let source = ImportSource::new(name, bytes);
        let run = |inputs: &[ImportSource<'_>]| {
            cook(&dir.0, source, MapSelection::Tiled, inputs).unwrap()
        };
        let mut inputs = trail(uri, doc);
        let first = run(&inputs);
        assert!(!first.cache_hit);
        assert_eq!(first.map, tiled(bytes, uri, doc));
        let manifest = &first.artifact.manifest;
        assert_eq!(manifest.dependencies, ["ground.png", "signs.png", uri]);
        assert_eq!(
            manifest.dependency_fingerprints[2],
            content_hash_blake3(doc)
        );
        inputs.swap(0, 2);
        let second = run(&inputs);
        assert!(second.cache_hit);
        assert_eq!(second.artifact, first.artifact);
        let changed = std::str::from_utf8(doc).unwrap().replace(old, new);
        assert_eq!(changed.len(), doc.len());
        inputs[2] = ImportSource::new(uri, changed.as_bytes());
        let third = run(&inputs);
        assert!(!third.cache_hit);
        assert_ne!(third.map, first.map);
        assert_eq!(third.map, tiled(bytes, uri, changed.as_bytes()));
        assert!(run(&inputs).cache_hit);

        inputs[1] = ImportSource::new("signs.png", b"sign Pixels");
        let image = run(&inputs);
        assert!(!image.cache_hit);
        assert_eq!(image.map, third.map);
        assert_ne!(image.artifact.bytes, third.artifact.bytes);
        assert!(run(&inputs).cache_hit);
        let resized = changed.replace("28", "38");
        inputs[2] = ImportSource::new(uri, resized.as_bytes());
        let resized_map = run(&inputs);
        assert!(!resized_map.cache_hit);
        assert_eq!(resized_map.map.tilesets()[1].image_pixel_size(), [38, 10]);
        assert!(run(&inputs).cache_hit);
        assert!(matches!(
            cook(&dir.0, source, MapSelection::Tiled, &inputs[..2]),
            Err(MapCookError::Import(
                TiledImportError::ExternalTilesetUnresolved { .. }
            ))
        ));
        assert!(
            matches!(cook(&dir.0, source, MapSelection::Tiled, &inputs[1..]),
            Err(MapCookError::MissingDependency(uri)) if uri == "ground.png")
        );
        assert!(run(&inputs).cache_hit);
    }
}

#[test]
fn selected_level_controls_the_manifest_and_external_invalidation() {
    let dir = Scratch::new();
    let source = ImportSource::new("atlas.ldtk", PROJECT);
    let load =
        |name, level: &[u8]| cook(&dir.0, source, MapSelection::Ldtk(name), &lab(level)).unwrap();
    let embedded = load(None, LEVEL);
    let external = load(Some("Lab"), LEVEL);
    assert!(!embedded.cache_hit && !external.cache_hit);
    assert_eq!(embedded.artifact.manifest.dependencies, ["a.png"]);
    assert_eq!(
        external.artifact.manifest.dependencies,
        ["Lab.ldtkl", "a.png", "b.png"]
    );
    assert_eq!(external.map, ldtk());
    assert!(load(Some("Lab"), LEVEL).cache_hit);
    let changed = std::str::from_utf8(LEVEL)
        .unwrap()
        .replace("Север", "Запад");
    let new = load(Some("Lab"), changed.as_bytes());
    assert!(!new.cache_hit);
    assert_ne!(new.map, external.map);
    assert!(load(None, changed.as_bytes()).cache_hit);
    assert!(load(Some("Lab"), changed.as_bytes()).cache_hit);
    assert!(matches!(
        cook(
            &dir.0,
            source,
            MapSelection::Ldtk(Some("Lab")),
            &lab(LEVEL)[1..]
        ),
        Err(MapCookError::Import(
            TiledImportError::ExternalLdtkLevelUnresolved { .. }
        ))
    ));
}

#[test]
fn source_uri_content_region_dimensions_and_import_limits_separate_keys() {
    let dir = Scratch::new();
    let inputs = [ImportSource::new("atlas.png", b"pixels")];
    let load = |uri, bytes, window, limits| {
        cook_map_cached(
            &dir.0,
            ImportSource::new(uri, bytes),
            MapSelection::Region(window),
            &inputs,
            limits,
        )
    };
    let limits = TiledImportLimits::default();
    let base = load("window.tmj", WINDOW, REGION, limits).unwrap();
    assert_eq!(base.map, window());
    let mut keys = std::collections::BTreeSet::from([base.artifact.manifest.key.relative_path()]);
    let changed = std::str::from_utf8(WINDOW).unwrap().replace("75}", "77}");
    for other in [
        load("other.tmj", WINDOW, REGION, limits),
        load("window.tmj", changed.as_bytes(), REGION, limits),
        load(
            "window.tmj",
            WINDOW,
            TiledRegion::new([-1, -1], [3, 2]),
            limits,
        ),
        load(
            "window.tmj",
            WINDOW,
            TiledRegion::new([-2, -1], [2, 2]),
            limits,
        ),
        load(
            "window.tmj",
            WINDOW,
            REGION,
            TiledImportLimits {
                max_properties_per_object: 1,
                ..limits
            },
        ),
    ] {
        let cooked = other.unwrap();
        assert!(!cooked.cache_hit);
        assert!(keys.insert(cooked.artifact.manifest.key.relative_path()));
    }
    assert!(matches!(
        load(
            "window.tmj",
            WINDOW,
            REGION,
            TiledImportLimits {
                max_width: 2,
                ..limits
            }
        ),
        Err(MapCookError::Import(
            TiledImportError::GridOutOfLimits { .. }
        ))
    ));
    assert!(
        load("window.tmj", WINDOW, REGION, limits)
            .unwrap()
            .cache_hit
    );
}

#[test]
fn cold_ypack_and_hydrated_cache_need_no_map_documents() {
    let cold = Scratch::new();
    let pack_path = cold.0.root().join("maps.ypack");
    let (keys, maps) = {
        let hot = Scratch::new();
        let tiled = cook(
            &hot.0,
            ImportSource::new("trail.tmx", TMX),
            MapSelection::Tiled,
            &trail("signs.tsx", TSX),
        )
        .unwrap();
        let ldtk = cook(
            &hot.0,
            ImportSource::new("atlas.ldtk", PROJECT),
            MapSelection::Ldtk(Some("Lab")),
            &lab(LEVEL),
        )
        .unwrap();
        let entries = collect_ypack_entries_from_cook_root(hot.0.root()).unwrap();
        assert_eq!(entries.len(), 2);
        let bytes = encode_ypack(&entries).unwrap();
        assert_eq!(decode_ypack(&bytes).unwrap(), entries);
        write_ypack(&pack_path, &entries).unwrap();
        (
            [tiled.artifact.manifest.key, ldtk.artifact.manifest.key],
            [tiled.map, ldtk.map],
        )
    };
    let report = hydrate_cook_cache_from_ypack(&pack_path, &cold.0).unwrap();
    assert_eq!(report.written, 2);
    for (key, expected) in keys.iter().zip(maps) {
        let artifact = cold.0.get(key).unwrap().unwrap();
        assert_eq!(decode_artifact(&artifact).unwrap(), expected);
        assert_eq!(decode_map(&artifact.bytes).unwrap(), expected);
    }
}

#[test]
fn changed_or_truncated_sidecar_cannot_make_stale_dependencies_fresh() {
    let dir = Scratch::new();
    let inputs = trail("signs.tsj", TSJ);
    let run = || {
        cook(
            &dir.0,
            ImportSource::new("trail.tmj", TMJ),
            MapSelection::Tiled,
            &inputs,
        )
    };
    let mut artifact = run().unwrap().artifact;
    let original = artifact.clone();
    artifact.manifest.dependencies.pop();
    artifact.manifest.dependency_fingerprints.pop();
    dir.0.put(&artifact).unwrap();
    assert!(matches!(
        run(),
        Err(MapCookError::Invalid("cache manifest does not match map"))
    ));
    artifact = original.clone();
    artifact.manifest.key.schema_version += 1;
    assert!(matches!(
        decode_artifact(&artifact),
        Err(MapCookError::Schema(_))
    ));
    artifact = original.clone();
    artifact.manifest.key.importer_version.push('x');
    assert!(matches!(
        decode_artifact(&artifact),
        Err(MapCookError::Invalid(_))
    ));
    dir.0.put(&original).unwrap();
    let path = dir.0.root().join(original.manifest.key.relative_path());
    fs::write(&path, b"bad").unwrap();
    assert!(matches!(
        run(),
        Err(MapCookError::Cache(
            CookCacheError::ArtifactHashMismatch { .. }
        ))
    ));
    let file = fs::File::create(path.with_extension("ycook.json")).unwrap();
    file.set_len(4 * 1024 * 1024 + 1).unwrap();
    assert!(matches!(
        run(),
        Err(MapCookError::Limit {
            field: "sidecar bytes",
            ..
        })
    ));
}

#[test]
fn duplicate_inputs_and_malformed_replacements_are_errors_even_on_a_warm_cache() {
    let dir = Scratch::new();
    let source = ImportSource::new("trail.tmj", TMJ);
    let run = |docs: &[ImportSource<'_>]| cook(&dir.0, source, MapSelection::Tiled, docs);
    let valid = trail("signs.tsj", TSJ);
    run(&valid).unwrap();
    assert!(matches!(
        run(&[valid[0], valid[0], valid[1], valid[2]]),
        Err(MapCookError::DuplicateDependency(_))
    ));
    assert!(matches!(
        run(&trail("signs.tsj", b"{")),
        Err(MapCookError::Import(_))
    ));
    assert!(matches!(
        run(&[valid[0]; 257]),
        Err(MapCookError::Limit {
            field: "dependency inputs",
            ..
        })
    ));
    assert!(run(&valid).unwrap().cache_hit);
}

fn median_us<T>(mut f: impl FnMut() -> T) -> u128 {
    let mut samples = [0; 5];
    for sample in &mut samples {
        let start = std::time::Instant::now();
        let value = std::hint::black_box(f());
        *sample = start.elapsed().as_micros();
        drop(value);
    }
    samples.sort_unstable();
    samples[2]
}

// Structural assertions only. Print medians for local measurement without a wall-clock CI threshold.
#[test]
fn large_map_reuse() {
    let dir = Scratch::new();
    let data = "1,2,0,1,".repeat(512 * 512 / 4);
    let csv = data.trim_end_matches(',');
    let json = format!(
        r#"{{
        "type":"map","orientation":"orthogonal","width":512,"height":512,"tilewidth":8,"tileheight":8,
        "tilesets":[{{"firstgid":1,"columns":2,"tilecount":2,"tilewidth":8,"tileheight":8,
            "image":"a.png","imagewidth":16,"imageheight":8}}],
        "layers":[{{"type":"tilelayer","name":"base","data":[{csv}]}},
                  {{"type":"tilelayer","name":"top","data":[{csv}]}}]
    }}"#
    );
    let xml = format!(
        r#"<map orientation="orthogonal" width="512" height="512" tilewidth="8" tileheight="8">
        <tileset firstgid="1" columns="2" tilecount="2" tilewidth="8" tileheight="8">
            <image source="a.png" width="16" height="8"/>
        </tileset>
        <layer name="base"><data encoding="csv">{csv}</data></layer>
        <layer name="top"><data encoding="csv">{csv}</data></layer>
    </map>"#
    );
    let cells = (0..128 * 128)
        .map(|i| {
            format!(
                r#"{{"px":[{},{}],"src":[0,0],"f":{}}}"#,
                i % 128 * 8,
                i / 128 * 8,
                i % 4
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let project = format!(
        r#"{{
        "defs":{{"tilesets":[{{"uid":1,"relPath":"a.png","pxWid":16,"pxHei":8,"tileGridSize":8}}]}},
        "levels":[{{"identifier":"Large","layerInstances":[{{
            "__type":"Tiles","__identifier":"base","__cWid":128,"__cHei":128,"__gridSize":8,
            "__tilesetDefUid":1,"gridTiles":[{cells}]
        }}]}}]
    }}"#
    );
    let inputs = [ImportSource::new("a.png", &[0; 16 * 8 * 4])];
    for (name, doc, selection, total) in [
        ("dense.tmj", json, MapSelection::Tiled, 524_288),
        ("dense.tmx", xml, MapSelection::Tiled, 524_288),
        ("dense.ldtk", project, MapSelection::Ldtk(None), 16_384),
    ] {
        let source = ImportSource::new(name, doc.as_bytes());
        let parse = || match selection {
            MapSelection::Ldtk(level) => {
                yuyib_tiled::LdtkProjectImporter::default()
                    .import_project(source, level)
                    .unwrap()
                    .asset
            }
            _ => {
                yuyib_tiled::TiledMapImporter::default()
                    .import_map(source)
                    .unwrap()
                    .asset
            }
        };
        let first = cook(&dir.0, source, selection, &inputs).unwrap();
        assert!(!first.cache_hit);
        let hit = || {
            let loaded = cook(&dir.0, source, selection, &inputs).unwrap();
            assert!(loaded.cache_hit);
            loaded.map
        };
        assert_eq!(parse(), first.map);
        assert_eq!(
            first
                .map
                .visual_layers()
                .iter()
                .map(|l| l.cells().len())
                .sum::<usize>(),
            total
        );
        assert_eq!(hit(), first.map);
        let bytes = first.artifact.bytes;
        assert!(bytes.len() < doc.len(), "unexpected size for {name}");
        assert_eq!(decode_map(&bytes).unwrap(), first.map);
        let raw_us = median_us(parse);
        let decode_us = median_us(|| decode_map(&bytes).unwrap());
        let hit_us = median_us(hit);
        println!(
            "{name} cells={total} source={} cooked={} import_us={raw_us} decode_us={decode_us} cache_us={hit_us}",
            doc.len(),
            bytes.len()
        );
    }
}

#[test]
fn layer_policies_use_the_same_neutral_cache_entry_without_leaking_into_it() {
    let dir = Scratch::new();
    let inputs = [
        ImportSource::new("base.png", &[0; 16 * 16 * 4]),
        ImportSource::new("walls.png", &[255; 8 * 32 * 4]),
    ];
    for (name, data) in [
        (
            "layers.tmx",
            include_bytes!("../fixtures/collision/layers.tmx").as_slice(),
        ),
        (
            "layers.tmj",
            include_bytes!("../fixtures/collision/layers.tmj").as_slice(),
        ),
    ] {
        let source = ImportSource::new(name, data);
        let load = || cook(&dir.0, source, MapSelection::Tiled, &inputs).unwrap();
        let mut first = load();
        assert!(!first.cache_hit);
        let neutral = decode_artifact(&first.artifact).unwrap();
        assert_eq!(neutral, first.map);
        let walls = first.map.apply_collision_layers("walls", None).unwrap();
        assert_eq!(walls.solid_cells, 4);
        assert!(!first.map.solid()[7]);

        let mut hit = load();
        assert!(hit.cache_hit);
        assert_eq!(hit.artifact, first.artifact);
        assert_eq!(hit.map, neutral);
        let floor = hit
            .map
            .apply_collision_layers("walls", Some("floor"))
            .unwrap();
        assert_eq!(floor.solid_cells, 5);
        assert!(hit.map.solid()[7]);

        let entries = collect_ypack_entries_from_cook_root(dir.0.root()).unwrap();
        let package = encode_ypack(&entries).unwrap();
        let packed = decode_ypack(&package)
            .unwrap()
            .into_iter()
            .find(|e| e.artifact.manifest.key == hit.artifact.manifest.key)
            .unwrap();
        assert_eq!(packed.artifact, hit.artifact);
        let mut from_pack = decode_artifact(&packed.artifact).unwrap();
        assert!(from_pack.apply_collision_layers("absent", None).is_err());
        assert_eq!(from_pack, neutral);
        from_pack.apply_collision_layers("walls", None).unwrap();
        assert_eq!(from_pack, first.map);
        assert_eq!(load().map, neutral);
        assert_eq!(
            dir.0.get(&first.artifact.manifest.key).unwrap(),
            Some(first.artifact)
        );
    }
}
