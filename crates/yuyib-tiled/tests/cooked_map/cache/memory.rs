use yuyib_assets::{YPackDecodeLimits, YPackEntry, decode_ypack_with_limits};
use yuyib_tiled::{TiledImportLimitsError, cook::cook_map};

use super::*;

#[test]
fn memory_cold_and_warm_cooks_match_for_all_selections() {
    let dir = Scratch::new();
    let limits = TiledImportLimits::default();
    let mut entries = Vec::new();
    for (name, data, selection, mut inputs) in [
        (
            "trail.tmx",
            TMX,
            MapSelection::Tiled,
            trail("signs.tsx", TSX).to_vec(),
        ),
        (
            "trail.tmj",
            TMJ,
            MapSelection::Tiled,
            trail("signs.tsj", TSJ).to_vec(),
        ),
        (
            "atlas.ldtk",
            PROJECT,
            MapSelection::Ldtk(None),
            lab(LEVEL).to_vec(),
        ),
        (
            "atlas.ldtk",
            PROJECT,
            MapSelection::Ldtk(Some("Lab")),
            lab(LEVEL).to_vec(),
        ),
        (
            "window.tmj",
            WINDOW,
            MapSelection::Region(REGION),
            vec![ImportSource::new("atlas.png", b"pixels")],
        ),
    ] {
        let source = ImportSource::new(name, data);
        let memory = cook_map(source, selection, &inputs, limits).unwrap();
        assert!(!memory.cache_hit);
        let key = &memory.artifact.manifest.key;
        assert!(dir.0.get(key).unwrap().is_none());
        inputs.reverse();
        for hit in [false, true] {
            let disk = cook_map_cached(&dir.0, source, selection, &inputs, limits).unwrap();
            assert_eq!(disk.cache_hit, hit);
            assert_eq!(disk.artifact, memory.artifact);
            assert_eq!(disk.map, memory.map);
        }
        let again = cook_map(source, selection, &inputs, limits).unwrap();
        assert!(!again.cache_hit);
        assert_eq!(again.artifact, memory.artifact);
        assert_eq!(decode_artifact(&again.artifact).unwrap(), memory.map);
        entries.push(YPackEntry {
            relative_path: key.relative_path(),
            artifact: memory.artifact,
        });
    }
    drop(dir);
    let bytes = encode_ypack(&entries).unwrap();
    let limits = YPackDecodeLimits {
        max_index_bytes: 16 * 1024,
        max_entries: entries.len(),
        max_artifact_bytes: entries.iter().map(|e| e.artifact.bytes.len()).sum(),
    };
    let packed = decode_ypack_with_limits(&bytes, limits).unwrap();
    assert_eq!(packed, entries);
    assert_eq!(decode_artifact(&packed[4].artifact).unwrap(), window());
}

fn same_error(
    cache: &CookCache,
    source: ImportSource<'_>,
    selection: MapSelection<'_>,
    inputs: &[ImportSource<'_>],
    limits: TiledImportLimits,
) -> MapCookError {
    let direct = cook_map(source, selection, inputs, limits).unwrap_err();
    let cached = cook_map_cached(cache, source, selection, inputs, limits).unwrap_err();
    assert_eq!(
        std::mem::discriminant(&direct),
        std::mem::discriminant(&cached)
    );
    assert_eq!(direct.to_string(), cached.to_string());
    direct
}

#[test]
fn both_paths_reject_missing_inputs_even_with_an_existing_artifact() {
    let dir = Scratch::new();
    let limits = TiledImportLimits::default();
    for (name, bytes, uri, doc) in [
        ("trail.tmx", TMX, "signs.tsx", TSX),
        ("trail.tmj", TMJ, "signs.tsj", TSJ),
    ] {
        let source = ImportSource::new(name, bytes);
        let inputs = trail(uri, doc);
        let original = cook(&dir.0, source, MapSelection::Tiled, &inputs).unwrap();
        let reject = |deps: &[ImportSource<'_>]| {
            same_error(&dir.0, source, MapSelection::Tiled, deps, limits)
        };
        assert!(matches!(
            reject(&inputs[1..]),
            MapCookError::Import(TiledImportError::ExternalTilesetUnresolved { .. })
        ));
        assert!(
            matches!(reject(&inputs[..2]), MapCookError::MissingDependency(image) if image == "ground.png")
        );
        assert!(
            matches!(reject(&[inputs[0], inputs[0]]), MapCookError::DuplicateDependency(duplicate) if duplicate == uri)
        );
        let cached = cook(&dir.0, source, MapSelection::Tiled, &inputs).unwrap();
        assert!(cached.cache_hit);
        assert_eq!(cached.artifact, original.artifact);
    }
    let project = ImportSource::new("atlas.ldtk", PROJECT);
    let selected = MapSelection::Ldtk(Some("Lab"));
    let inputs = lab(LEVEL);
    cook(&dir.0, project, selected, &inputs).unwrap();
    assert!(matches!(
        same_error(&dir.0, project, selected, &inputs[1..], limits),
        MapCookError::Import(TiledImportError::ExternalLdtkLevelUnresolved { .. })
    ));
}

#[test]
fn memory_and_cache_enforce_identical_input_and_grid_limits() {
    let dir = Scratch::new();
    let limits = TiledImportLimits::default();
    let source = ImportSource::new("window.tmj", WINDOW);
    let inputs = [ImportSource::new("atlas.png", b"pixels")];
    let reject = |limits, files: &[ImportSource<'_>]| {
        same_error(&dir.0, source, MapSelection::Region(REGION), files, limits)
    };
    let source_limit = TiledImportLimits {
        max_manifest_bytes: WINDOW.len() - 1,
        ..limits
    };
    assert!(matches!(
        reject(source_limit, &inputs),
        MapCookError::Limit { field: "source bytes", actual, limit }
            if actual == WINDOW.len() && limit + 1 == actual
    ));
    assert!(matches!(
        reject(
            TiledImportLimits {
                max_tilesets: 0,
                ..limits
            },
            &inputs
        ),
        MapCookError::Limits(TiledImportLimitsError::ZeroLimit("max_tilesets"))
    ));
    assert!(matches!(
        reject(
            TiledImportLimits {
                max_width: 2,
                ..limits
            },
            &inputs
        ),
        MapCookError::Import(TiledImportError::GridOutOfLimits { .. })
    ));
    assert!(matches!(
        reject(limits, &vec![inputs[0]; 257]),
        MapCookError::Limit {
            field: "dependency inputs",
            actual: 257,
            limit: 256
        }
    ));
    let bytes = vec![0; 2 * 1024 * 1024 + 1];
    let names: Vec<_> = (0..256).map(|i| format!("atlas-{i}")).collect();
    let files: Vec<_> = names
        .iter()
        .map(|name| ImportSource::new(name, &bytes))
        .collect();
    assert!(matches!(
        reject(limits, &files),
        MapCookError::Limit { field: "dependency bytes", actual, limit }
            if limit == 512 * 1024 * 1024 && actual == limit + 256
    ));
    assert_eq!(fs::read_dir(dir.0.root()).unwrap().count(), 0);
}

#[test]
fn memory_cooks_track_the_atlas_without_reading_or_overwriting_cached_bytes() {
    let dir = Scratch::new();
    let source = ImportSource::new("window.tmj", WINDOW);
    let selection = MapSelection::Region(REGION);
    let mut pixels = [255; 16 * 8 * 4];
    let direct = |rgba: &[u8]| {
        cook_map(
            source,
            selection,
            &[ImportSource::new("atlas.png", rgba)],
            TiledImportLimits::default(),
        )
        .unwrap()
    };
    let cold = cook(
        &dir.0,
        source,
        selection,
        &[ImportSource::new("atlas.png", &pixels)],
    )
    .unwrap();
    let first = direct(&pixels);
    assert_eq!(cold.artifact, first.artifact);
    let key = &cold.artifact.manifest.key;

    pixels[0] = 0;
    let changed = direct(&pixels);
    assert_eq!(changed.map, first.map);
    assert_eq!(changed.artifact.manifest.dependencies, ["atlas.png"]);
    assert_eq!(
        changed.artifact.manifest.dependency_fingerprints,
        [content_hash_blake3(&pixels)]
    );
    assert_ne!(changed.artifact.bytes, first.artifact.bytes);
    assert_eq!(dir.0.get(key).unwrap().as_ref(), Some(&cold.artifact));

    let replaced = cook(
        &dir.0,
        source,
        selection,
        &[ImportSource::new("atlas.png", &pixels)],
    )
    .unwrap();
    assert!(!replaced.cache_hit);
    assert_eq!(replaced.artifact, changed.artifact);
    let path = dir.0.root().join(key.relative_path());
    fs::write(&path, b"incomplete").unwrap();
    assert_eq!(direct(&pixels).artifact, replaced.artifact);
    assert_eq!(fs::read(path).unwrap(), b"incomplete");
}
