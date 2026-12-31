//! Public world cook, selective loading, placement and navigation.

mod budget;
mod malformed;

use serde_json::{Value, json};
use yuyib_2d::{Texture, TextureHandle, TextureSize};
use yuyib_assets::{Assets, ImportSource, decode_ypack, encode_ypack};
use yuyib_game_2d::TileStamp2d;
use yuyib_tiled::{
    ExternalLdtkLevelBytes, LdtkProjectImporter, TiledImportError, TiledImportLimits,
    cook::{
        MAP_COOKER_ID, MapCookError, decode_artifact,
        world::{LdtkWorldPack, WorldError, cook_ldtk_world},
    },
};

const ROOT: &[u8] = include_bytes!("../fixtures/world/floors.ldtk");
const FIRST: &[u8] = include_bytes!("../fixtures/world/Lower.ldtkl");
const LAST: &[u8] = include_bytes!("../fixtures/world/Upper.ldtkl");
const LOWER: &str = "00000000-0000-4000-8000-000000000001";
const UPPER: &str = "00000000-0000-4000-8000-000000000002";

fn inputs() -> [ImportSource<'static>; 4] {
    [
        ImportSource::new("Lower.ldtkl", FIRST),
        ImportSource::new("Upper.ldtkl", LAST),
        ImportSource::new("lower.png", b"lower image"),
        ImportSource::new("upper.png", b"upper image"),
    ]
}

fn cook(project: &[u8], files: &[ImportSource<'_>]) -> Result<Vec<u8>, WorldError> {
    cook_ldtk_world(
        ImportSource::new("floors.ldtk", project),
        files,
        TiledImportLimits::default(),
    )
}

fn bytes() -> Vec<u8> {
    cook(ROOT, &inputs()).unwrap()
}

fn doc(data: &[u8]) -> Value {
    serde_json::from_slice(data).unwrap()
}

fn embedded() -> Value {
    let mut project = doc(ROOT);
    project["externalLevels"] = json!(false);
    project["levels"] = json!([doc(FIRST), doc(LAST)]);
    project
}

fn build(project: &Value) -> Result<Vec<u8>, WorldError> {
    cook(&serde_json::to_vec(project).unwrap(), &inputs()[2..])
}

fn open(project: &Value) -> LdtkWorldPack {
    LdtkWorldPack::open(&build(project).unwrap()).unwrap()
}

fn level_failure<T: std::fmt::Debug>(
    result: Result<T, WorldError>,
    expected: &str,
) -> MapCookError {
    match result.unwrap_err() {
        WorldError::Level(iid, error) => {
            assert_eq!(iid, expected);
            error
        }
        other => panic!("expected failure for {expected}, got {other}"),
    }
}

fn textures() -> (Assets<Texture>, [(&'static str, TextureHandle); 2]) {
    let mut textures = Assets::new();
    let lower = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    let upper = textures.insert(Texture::new(TextureSize::new(8, 16).unwrap()));
    (textures, [("lower.png", lower), ("upper.png", upper)])
}

#[test]
fn external_project_matches_single_map_imports_and_standard_pack_entries() {
    let importer = LdtkProjectImporter::default();
    let source = ImportSource::new("floors.ldtk", ROOT);
    let documents = [
        ExternalLdtkLevelBytes::new("Lower.ldtkl", FIRST),
        ExternalLdtkLevelBytes::new("Upper.ldtkl", LAST),
    ];
    let mut entries = decode_ypack(&bytes()).unwrap();
    assert_eq!(entries.len(), 3);
    entries.reverse();
    let pack = LdtkWorldPack::open(&encode_ypack(&entries).unwrap()).unwrap();
    assert_eq!(
        pack.layout(),
        &importer.import_world_layout(source).unwrap()
    );
    let shipped =
        LdtkWorldPack::open(include_bytes!("../fixtures/cooked-v1/floors.ypack")).unwrap();
    assert_eq!(shipped.layout(), pack.layout());
    for iid in [LOWER, UPPER] {
        assert_eq!(shipped.depth(iid), pack.depth(iid));
        assert_eq!(shipped.map(iid).unwrap(), pack.map(iid).unwrap());
    }
    assert_eq!(pack.layout().levels[0].neighbours[0].level_iid, UPPER);
    assert_eq!(pack.layout().levels[1].neighbours[0].dir, "<");
    assert_eq!(pack.depth(LOWER), Some(-1));
    assert_eq!(pack.depth(UPPER), Some(0));
    assert_eq!(pack.origin_px(LOWER), Some([-32, -8]));
    assert_eq!(pack.origin_px(UPPER), Some([-24, -8]));
    for (name, iid) in [("Lower", LOWER), ("Upper", UPPER)] {
        let expected = importer
            .import_project_with_external_levels(source, Some(name), &documents)
            .unwrap()
            .asset;
        let map = pack.map(iid).unwrap();
        assert_eq!(map.grid(), expected.grid());
        assert_eq!(map.tile_pixel_size(), expected.tile_pixel_size());
        assert_eq!(map.tilesets(), expected.tilesets());
        assert_eq!(map.visual_layers(), expected.visual_layers());
        assert_eq!(map.solid(), expected.solid());
        if iid == UPPER {
            let labels = &map.object_layers()[0];
            assert_eq!(labels.objects(), expected.object_layers()[0].objects());
            assert_eq!(labels.visual_layers_before(), 2);
        } else {
            assert_eq!(map, expected);
        }
        let file = format!("{name}.ldtkl");
        let entry = entries
            .iter()
            .find(|e| e.artifact.manifest.dependencies.contains(&file))
            .unwrap();
        assert_eq!(entry.artifact.manifest.key.cooker_id, MAP_COOKER_ID);
        assert_eq!(decode_artifact(&entry.artifact).unwrap(), map);
    }
    assert!(matches!(pack.map("Lower"), Err(WorldError::UnknownIid(_))));
    assert_eq!(pack.depth("Lower"), None);
    assert_eq!(pack.origin_px("Lower"), None);
}

#[test]
fn scaled_floor_transitions_preserve_local_point_overlaps_and_edits() {
    let pack = LdtkWorldPack::open(&bytes()).unwrap();
    let (textures, handles) = textures();
    let mut selected = pack
        .bind_levels(&[UPPER, LOWER], &textures, &handles, [2., 0.5])
        .unwrap();
    assert_eq!(selected.visual_cells(), 36);
    assert!(selected.levels.active().is_none());
    let start = selected.levels.activate_at(LOWER, [24., 2.]).unwrap();
    assert_eq!(start, [-40., -2.]);
    let hits: Vec<_> = selected
        .levels
        .visible_at(start)
        .map(|hit| (hit.level.id.as_str(), hit.cell, hit.stamp.solid))
        .collect();
    assert_eq!(hits, [(UPPER, [0, 0], false), (LOWER, [1, 0], true)]);
    let active = selected.levels.active().unwrap();
    let back = (active.id.clone(), active.world_to_local(start).unwrap());
    let overlay = selected.layers(UPPER).unwrap();
    assert_eq!(overlay.names, ["Grid", "Offset"]);
    assert_eq!(overlay.additional.len(), 1);
    assert_eq!(overlay.additional[0].position, [-44., -4.5]);
    assert_eq!(overlay.additional[0].layer, 1);
    assert_eq!(overlay.objects[0].objects()[0].position_px(), [4., 4.]);
    let entry = selected.levels.activate_at(UPPER, [8., 2.]).unwrap();
    assert_eq!(entry, start);
    assert_eq!(
        selected
            .levels
            .active()
            .unwrap()
            .sample(entry)
            .unwrap()
            .cell,
        [0, 0]
    );
    assert!(selected.levels.activate_at(LOWER, [64., 0.]).is_err());
    assert_eq!(selected.levels.active().unwrap().id, UPPER);
    assert_eq!(selected.levels.activate_at(&back.0, back.1).unwrap(), start);

    let route = |iid| {
        selected
            .navigation(iid)
            .unwrap()
            .find_path([0, 0], [3, 0])
            .unwrap()
    };
    assert_eq!(route(LOWER).len(), 8);
    assert_eq!(route(UPPER).len(), 4);
    let mut edit = selected.levels.edit().unwrap();
    edit.paint([1, 0], TileStamp2d::filled(1, false)).unwrap();
    edit.paint([2, 0], TileStamp2d::filled(0, false)).unwrap();
    edit.commit().unwrap();
    assert_eq!(
        selected
            .navigation(LOWER)
            .unwrap()
            .find_path([0, 0], [3, 0])
            .unwrap()
            .len(),
        4
    );
    assert!(pack.map(LOWER).unwrap().solid()[1]);
}

#[test]
fn stable_iids_survive_renames_reordering_and_equal_names() {
    let original = LdtkWorldPack::open(&bytes()).unwrap();
    let mut project = embedded();
    let floors = project["levels"].as_array_mut().unwrap();
    floors.reverse();
    for level in floors {
        level["identifier"] = json!("Renamed");
    }
    let pack = open(&project);
    assert_eq!(pack.layout().levels[0].iid, UPPER);
    for iid in [UPPER, LOWER] {
        assert_eq!(pack.map(iid).unwrap(), original.map(iid).unwrap());
        assert_eq!(pack.origin_px(iid), original.origin_px(iid));
    }
    let (textures, handles) = textures();
    let selected = pack
        .bind_levels(&[LOWER], &textures, &handles[..1], [1.; 2])
        .unwrap();
    assert_eq!(selected.visual_cells(), 12);
    assert!(selected.layers(UPPER).is_none());
    assert!(selected.levels.get(UPPER).is_none());
    assert!(matches!(
        selected.navigation(UPPER),
        Err(WorldError::UnknownIid(_))
    ));
}

#[test]
fn linear_layout_uses_previous_extents_and_retains_source_coordinates() {
    let mut project = embedded();
    project["worldLayout"] = json!("GridVania");
    assert_eq!(open(&project).origin_px(UPPER), Some([-24, -8]));
    for level in project["levels"].as_array_mut().unwrap() {
        level["worldX"] = json!(-1);
        level["worldY"] = json!(-1);
    }
    for (kind, origin) in [("LinearHorizontal", [32, 0]), ("LinearVertical", [0, 24])] {
        project["worldLayout"] = json!(kind);
        let pack = open(&project);
        assert_eq!(pack.layout().levels[1].world_px, [-1, -1]);
        assert_eq!(pack.origin_px(LOWER), Some([0, 0]));
        assert_eq!(pack.origin_px(UPPER), Some(origin));
        let (textures, handles) = textures();
        let mut loaded = pack
            .bind_levels(&[UPPER], &textures, &handles, [1.; 2])
            .unwrap();
        assert_eq!(
            loaded.levels.activate_at(UPPER, [0.; 2]).unwrap(),
            origin.map(|x| x as f32)
        );
    }
}

#[test]
fn only_used_dependencies_affect_their_maps_and_the_world() {
    let original = bytes();
    let mut files = inputs().to_vec();
    files.reverse();
    files.push(ImportSource::new("extra.png", b"unused"));
    assert_eq!(cook(ROOT, &files).unwrap(), original);
    let old = decode_ypack(&original).unwrap();
    let mut files = inputs();
    files[3] = ImportSource::new("upper.png", b"changed image");
    let changed = cook(ROOT, &files).unwrap();
    let new = decode_ypack(&changed).unwrap();
    assert_eq!(old[0].artifact.bytes, new[0].artifact.bytes);
    assert_ne!(old[1].artifact.bytes, new[1].artifact.bytes);
    assert_ne!(old[2].artifact.manifest, new[2].artifact.manifest);
    let mut other = doc(LAST);
    other["layerInstances"][1]["intGridCsv"][0] = json!(1);
    let external = serde_json::to_vec(&other).unwrap();
    let mut files = inputs();
    files[1] = ImportSource::new("Upper.ldtkl", &external);
    let updated = LdtkWorldPack::open(&cook(ROOT, &files).unwrap()).unwrap();
    assert!(updated.map(UPPER).unwrap().solid()[0]);
}

#[test]
fn return_point_survives_rebinding_at_another_scale_and_a_moved_floor() {
    let (textures, handles) = textures();
    let saved = {
        let pack = LdtkWorldPack::open(&bytes()).unwrap();
        let mut old = pack
            .bind_levels(&[LOWER], &textures, &handles[..1], [2., 0.5])
            .unwrap();
        let pos = old.activate_at_px(LOWER, [28., 20.]).unwrap();
        assert_eq!(pos, [-8., 6.]);
        assert!(old.active_point([0., 6.]).is_none());
        old.active_point(pos).unwrap()
    };
    assert_eq!(saved.iid, LOWER);
    assert_eq!(saved.local_px, [28., 20.]);
    let mut moved = embedded();
    moved["levels"][0]["worldX"] = json!(40);
    moved["levels"][0]["identifier"] = json!("Renamed");
    moved["levels"].as_array_mut().unwrap().reverse();
    let mut next = open(&moved)
        .bind_levels(&[UPPER, LOWER], &textures, &handles, [0.25, 4.])
        .unwrap();
    let marker = next.layers(UPPER).unwrap().objects[0].objects()[0].position_px();
    assert_eq!(next.activate_at_px(UPPER, marker).unwrap(), [-5., -16.]);
    for invalid in [
        [32., 0.],
        [0., 24.],
        [-0.1, 0.],
        [0., f32::NAN],
        [f32::INFINITY, 0.],
    ] {
        assert!(next.activate_at_px(LOWER, invalid).is_err());
    }
    assert!(next.activate_at_px("missing", [0., 0.]).is_err());
    assert_eq!(next.levels.active().unwrap().id, UPPER);
    let restored = next.activate_at_px(&saved.iid, saved.local_px).unwrap();
    assert_eq!(restored, [17., 48.]);
    assert_eq!(next.active_point(restored).unwrap(), saved);
    assert_eq!(
        next.levels.active().unwrap().sample(restored).unwrap().cell,
        [3, 2]
    );
}

#[test]
fn fractional_pixel_scale_keeps_the_same_tile_at_every_edge() {
    let (textures, handles) = textures();
    let pack = LdtkWorldPack::open(&bytes()).unwrap();
    let mut set = pack
        .bind_levels(&[LOWER], &textures, &handles, [0.07, 1.3])
        .unwrap();
    for x in 0..4 {
        for y in 0..3 {
            for px in [
                [x as f32 * 8., y as f32 * 8.],
                [
                    ((x + 1) as f32 * 8.).next_down(),
                    ((y + 1) as f32 * 8.).next_down(),
                ],
            ] {
                let pos = set.activate_at_px(LOWER, px).unwrap();
                assert_eq!(
                    set.levels.active().unwrap().sample(pos).unwrap().cell,
                    [x, y]
                );
                let saved = set.active_point(pos).unwrap();
                assert_eq!(saved.local_px.map(|v| (v / 8.) as u32), [x, y]);
                let restored = set.activate_at_px(&saved.iid, saved.local_px).unwrap();
                assert_eq!(
                    set.levels.active().unwrap().sample(restored).unwrap().cell,
                    [x, y]
                );
            }
        }
    }
}

#[test]
fn generated_intgrid_tiles_share_the_mask_and_count_toward_visual_limits() {
    let mut project = embedded();
    let walls = &mut project["levels"][0]["layerInstances"][0];
    walls["__tilesetDefUid"] = json!(1);
    walls["autoLayerTiles"] = json!([{"px": [8, 0], "src": [8, 0], "f": 3}]);
    let pack = open(&project);
    let lower = pack.map(LOWER).unwrap();
    let auto = &lower.visual_layers()[1];
    assert_eq!(auto.name(), "Walls");
    assert_eq!(auto.cells()[1], Some(1));
    assert!(auto.flips()[1].horizontal && auto.flips()[1].vertical);
    assert!(lower.solid()[1]);
    let (textures, handles) = textures();
    let loaded = pack
        .bind_levels(&[LOWER], &textures, &handles[..1], [1.; 2])
        .unwrap();
    assert_eq!(loaded.visual_cells(), 24);
    assert_eq!(loaded.layers(LOWER).unwrap().additional[0].layer, 1);
    assert!(!loaded.navigation(LOWER).unwrap().is_walkable([1, 0]));
    let data = serde_json::to_vec(&project).unwrap();
    let limits = TiledImportLimits {
        max_visual_tile_layers: 1,
        ..Default::default()
    };
    let result = cook_ldtk_world(ImportSource::new("world.ldtk", &data), &inputs(), limits);
    assert!(matches!(
        level_failure(result, LOWER),
        MapCookError::Import(TiledImportError::VisualLayerLimit {
            limit: 1,
            actual: 2
        })
    ));
}

#[test]
fn offset_layers_can_precede_the_base_but_each_edge_must_still_be_representable() {
    let mut project = embedded();
    project["levels"][1]["layerInstances"]
        .as_array_mut()
        .unwrap()
        .swap(2, 3);
    let (textures, handles) = textures();
    let loaded = open(&project)
        .bind_levels(&[UPPER], &textures, &handles, [1.; 2])
        .unwrap();
    assert_eq!(loaded.levels.get(UPPER).unwrap().map.layer, 1);
    let layers = loaded.layers(UPPER).unwrap();
    assert_eq!(layers.names, ["Offset", "Grid"]);
    assert_eq!(layers.additional[0].layer, 0);
    assert_eq!(layers.additional[0].position, [-22., -9.]);
    project["levels"][1]["layerInstances"][3]["__pxTotalOffsetX"] = json!(268_435_456);
    let result = open(&project).bind_levels(&[UPPER], &textures, &handles, [1.; 2]);
    assert!(matches!(
        result, Err(WorldError::Grid(id, yuyib_game_2d::TileLevelError2d::InvalidBounds)) if id == UPPER
    ));
}

#[test]
fn import_limits_and_logical_project_uri_are_part_of_the_world_identity() {
    let source = ImportSource::new("floors.ldtk", ROOT);
    let original = bytes();
    for variant in [
        cook_ldtk_world(
            ImportSource::new("moved.ldtk", ROOT),
            &inputs(),
            TiledImportLimits::default(),
        ),
        cook_ldtk_world(
            source,
            &inputs(),
            TiledImportLimits {
                max_width: 4,
                ..Default::default()
            },
        ),
    ] {
        let changed = variant.unwrap();
        assert_ne!(original, changed);
        let pack = LdtkWorldPack::open(&changed).unwrap();
        assert_eq!(
            pack.map(LOWER).unwrap(),
            LdtkWorldPack::open(&original).unwrap().map(LOWER).unwrap()
        );
    }
    let too_small = TiledImportLimits {
        max_width: 3,
        ..Default::default()
    };
    assert!(matches!(
        level_failure(cook_ldtk_world(source, &inputs(), too_small), LOWER),
        MapCookError::Import(TiledImportError::GridOutOfLimits { grid: [4, 3], .. })
    ));
    for excluded in [
        ROOT,
        FIRST,
        LAST,
        b"upper image",
        b"lower image",
        b"layerInstances",
    ] {
        assert!(
            !original
                .windows(excluded.len())
                .any(|part| part == excluded)
        );
    }
}
