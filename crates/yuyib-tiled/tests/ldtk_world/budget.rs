use std::{hint::black_box, time::Instant};

use yuyib_assets::YPackDecodeLimits;
use yuyib_tiled::cook::world::{
    MAX_LOADED_CELLS, MAX_LOADED_LEVELS, MAX_LOADED_MAP_BYTES, MAX_WORLD_DOCUMENT_BYTES,
    MAX_WORLD_LEVELS, MAX_WORLD_PACK_BYTES,
};

use super::*;

fn sparse(count: usize, side: u32, layers: usize) -> Value {
    let edge = (side - 1) * 8;
    let layer = json!({
        "__identifier": "Grid", "__type": "Tiles", "__gridSize": 8,
        "__cWid": side, "__cHei": side, "__tilesetDefUid": 1,
        "gridTiles": [{"px": [edge, edge], "src": [8, 0], "f": 3}]
    });
    let mut project = embedded();
    project["levels"] = Value::Array(
        (0..count)
            .map(|i| {
                json!({
                    "identifier": "Stack", "iid": format!("level-{i}"),
                    "worldX": -4096, "worldY": -4096, "worldDepth": i,
                    "pxWid": side * 8, "pxHei": side * 8, "layerInstances": vec![layer.clone(); layers]
                })
            })
            .collect(),
    );
    project
}

fn limited<T: std::fmt::Debug>(result: Result<T, WorldError>, expected: &str, max: usize) {
    match result.unwrap_err() {
        WorldError::Map(MapCookError::Limit {
            field,
            actual,
            limit,
        }) => {
            assert_eq!(field, expected);
            assert_eq!(limit, max);
            assert!(actual > limit);
        }
        other => panic!("expected {expected}, got {other}"),
    }
}

#[test]
fn world_read_limits_include_the_layout_and_never_relax_format_caps() {
    let data = bytes();
    let index = u32::from_le_bytes(data[8..12].try_into().unwrap()) as usize;
    let payload = data.len() - 12 - index;
    let exact = YPackDecodeLimits {
        max_index_bytes: index,
        max_entries: 3,
        max_artifact_bytes: payload,
    };
    let loaded = LdtkWorldPack::open_with_limits(&data, exact).unwrap();
    let standard = LdtkWorldPack::open(&data).unwrap();
    for iid in [LOWER, UPPER] {
        assert_eq!(loaded.map(iid).unwrap(), standard.map(iid).unwrap());
    }
    for (limits, field, cap) in [
        (
            YPackDecodeLimits {
                max_index_bytes: index - 1,
                ..exact
            },
            "world index bytes",
            index - 1,
        ),
        (
            YPackDecodeLimits {
                max_entries: 2,
                ..exact
            },
            "world pack entries",
            2,
        ),
        (
            YPackDecodeLimits {
                max_artifact_bytes: payload - 1,
                ..exact
            },
            "world payload bytes",
            payload - 1,
        ),
    ] {
        limited(LdtkWorldPack::open_with_limits(&data, limits), field, cap);
    }
    let unbounded = YPackDecodeLimits {
        max_index_bytes: usize::MAX,
        max_entries: usize::MAX,
        max_artifact_bytes: usize::MAX,
    };
    let mut oversized = data[..12].to_vec();
    oversized[8..].copy_from_slice(&u32::MAX.to_le_bytes());
    limited(
        LdtkWorldPack::open_with_limits(&oversized, unbounded),
        "world index bytes",
        512 * 1024,
    );
}

#[test]
fn world_counts_and_compact_inputs_are_bounded_before_materializing_maps() {
    assert!(
        build(&sparse(MAX_WORLD_LEVELS + 1, 4, 1))
            .unwrap_err()
            .to_string()
            .contains("too many LDtk world levels")
    );
    let project = sparse(1, 512, 5);
    assert!(
        build(&project)
            .unwrap_err()
            .to_string()
            .contains("cell budget")
    );
    let mut project = sparse(1, 1, 1);
    project["levels"][0]["iid"] = json!("x".repeat(257));
    limited(build(&project), "level name or iid bytes", 256);
    let doc = vec![b' '; MAX_WORLD_DOCUMENT_BYTES + 1];
    let limits = TiledImportLimits {
        max_manifest_bytes: usize::MAX,
        ..Default::default()
    };
    limited(
        cook_ldtk_world(ImportSource::new("big.ldtk", &doc), &inputs(), limits),
        "world source bytes",
        MAX_WORLD_DOCUMENT_BYTES,
    );
    let mut files = inputs();
    files[1] = ImportSource::new("Upper.ldtkl", &doc);
    let result = cook_ldtk_world(ImportSource::new("floors.ldtk", ROOT), &files, limits);
    assert!(matches!(
        level_failure(result, UPPER),
        MapCookError::Import(TiledImportError::ManifestTooLarge {
            limit: MAX_WORLD_DOCUMENT_BYTES,
            ..
        })
    ));
    limited(cook(ROOT, &[inputs()[0]; 257]), "dependency inputs", 256);
    let names: Vec<_> = (0..128).map(|i| format!("level-{i}.ldtkl")).collect();
    let files: Vec<_> = names
        .iter()
        .map(|name| ImportSource::new(name, &doc))
        .collect();
    limited(cook(ROOT, &files), "dependency bytes", 512 * 1024 * 1024);
    let mut header = bytes()[..12].to_vec();
    header[8..].copy_from_slice(&u32::MAX.to_le_bytes());
    limited(
        LdtkWorldPack::open(&header),
        "world index bytes",
        512 * 1024,
    );
    limited(
        LdtkWorldPack::open(&vec![0; MAX_WORLD_PACK_BYTES + 1]),
        "world pack bytes",
        MAX_WORLD_PACK_BYTES,
    );
}

#[test]
fn selecting_levels_checks_count_bytes_and_cells_before_texture_lookup() {
    let (textures, handles) = textures();
    let ids: Vec<_> = (0..=MAX_LOADED_LEVELS)
        .map(|i| format!("level-{i}"))
        .collect();
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    let small = open(&sparse(ids.len(), 1, 1));
    limited(
        small.bind_levels(&ids, &textures, &[], [1.; 2]),
        "loaded levels",
        MAX_LOADED_LEVELS,
    );
    let selected = small
        .bind_levels(&ids[..MAX_LOADED_LEVELS], &textures, &handles, [1.; 2])
        .unwrap();
    assert_eq!(selected.visual_cells(), MAX_LOADED_LEVELS);
    limited(
        small.bind_levels(&ids[..1], &textures, &[handles[0]; 257], [1.; 2]),
        "texture handles",
        256,
    );
    let large = open(&sparse(5, 512, 4));
    limited(
        large.bind_levels(&ids[..5], &textures, &[], [1.; 2]),
        "loaded visual cells",
        MAX_LOADED_CELLS,
    );
    let selected = large
        .bind_levels(&ids[..4], &textures, &handles, [1.; 2])
        .unwrap();
    assert_eq!(selected.visual_cells(), MAX_LOADED_CELLS);
    assert_eq!(
        selected
            .levels
            .get("level-3")
            .unwrap()
            .cell([511, 511])
            .unwrap()
            .tile,
        Some(1)
    );
}

#[test]
fn wide_cells_and_repeated_atlases_have_independent_limits() {
    let mut project = sparse(3, 512, 4);
    project["defs"]["tilesets"][0]["pxWid"] = json!(8192 * 8);
    let limits = TiledImportLimits {
        max_tileset_tiles: 65_536,
        max_visual_tile_layers: 32,
        ..Default::default()
    };
    let pack = |project: &Value| {
        let doc = serde_json::to_vec(project).unwrap();
        let data = cook_ldtk_world(
            ImportSource::new("world.ldtk", &doc),
            &inputs()[2..],
            limits,
        )
        .unwrap();
        LdtkWorldPack::open(&data).unwrap()
    };
    limited(
        pack(&project).bind_levels(
            &["level-0", "level-1", "level-2"],
            &Assets::new(),
            &[],
            [1.; 2],
        ),
        "loaded map bytes",
        MAX_LOADED_MAP_BYTES,
    );
    let mut project = sparse(1, 1, 17);
    project["defs"]["tilesets"][0]["pxWid"] = json!(65_536 * 8);
    limited(
        pack(&project).bind_levels(&["level-0"], &Assets::new(), &[], [1.; 2]),
        "loaded regions, animations and frames",
        1_048_576,
    );
}

#[test]
fn repeated_floor_changes_keep_only_the_selected_grid() {
    let project = sparse(MAX_WORLD_LEVELS, 128, 1);
    let start = Instant::now();
    let data = build(&project).unwrap();
    let build_time = start.elapsed();
    let size = data.len();
    let start = Instant::now();
    let pack = LdtkWorldPack::open(&data).unwrap();
    let open_time = start.elapsed();
    drop(data);
    drop(project);
    let (textures, handles) = textures();
    let iterations = MAX_WORLD_LEVELS * if cfg!(debug_assertions) { 2 } else { 16 };
    let start = Instant::now();
    for i in 0..iterations {
        let id = &pack.layout().levels[i % MAX_WORLD_LEVELS].iid;
        let mut loaded = pack
            .bind_levels(&[id], &textures, &handles, [1.; 2])
            .unwrap();
        assert_eq!(loaded.visual_cells(), 128 * 128);
        assert!(
            loaded
                .levels
                .get(&pack.layout().levels[(i + 1) % MAX_WORLD_LEVELS].iid)
                .is_none()
        );
        let pos = loaded.levels.activate_at(id, [1023., 1023.]).unwrap();
        let sample = loaded.levels.active().unwrap().sample(pos).unwrap();
        assert_eq!(sample.cell, [127, 127]);
        assert_eq!(sample.stamp.tile, Some(1));
        black_box(loaded);
    }
    eprintln!(
        "levels={MAX_WORLD_LEVELS} pack_bytes={size} build={build_time:?} open={open_time:?} selections={iterations} cells_per_selection=16384 elapsed={:?}",
        start.elapsed()
    );
}

#[test]
fn declared_level_and_layout_lengths_fail_before_allocating_payloads() {
    let original = bytes();
    for (i, field, cap) in [
        (0, "encoded level bytes", 8 * 1024 * 1024),
        (2, "world layout bytes", 128 * 1024),
    ] {
        let data = super::malformed::rewrite_index(&original, |index| {
            index["entries"][i]["byte_length"] = json!(cap + 1)
        });
        limited(LdtkWorldPack::open(&data), field, cap);
    }
}
