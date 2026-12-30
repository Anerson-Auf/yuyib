//! These v1 packs were produced by the source-enabled examples at 616ac411.
//! This target must also run with --no-default-features and no source documents.

use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, YPackDecodeLimits, YPackError, decode_ypack_with_limits};
use yuyib_game_2d::{TileFlip2d, TileNavGrid2d};
use yuyib_tiled::{
    ImportedTiledMap, ImportedTiledVisualLayer2d, TiledPropertyValue,
    cook::{
        MapCookError,
        atlas::decode_atlas_pack,
        decode_artifact, decode_map, encode_map,
        world::{LdtkWorldPack, WorldError},
    },
};

const PLAN: &[u8] = include_bytes!("fixtures/cooked-v1/plan.ypack");
const FLOORS: &[u8] = include_bytes!("fixtures/cooked-v1/floors.ypack");
const MAPS: &[u8] = include_bytes!("fixtures/cooked-v1/maps.ypack");
const LOWER: &str = "00000000-0000-4000-8000-000000000001";
const UPPER: &str = "00000000-0000-4000-8000-000000000002";
const LIMITS: YPackDecodeLimits = YPackDecodeLimits {
    max_index_bytes: 4096,
    max_entries: 4,
    max_artifact_bytes: 4096,
};

#[test]
fn atlas_binds_and_the_host_can_add_collision() {
    let mut scene = decode_atlas_pack(PLAN).unwrap();
    assert_eq!(scene.map.grid(), [2, 1]);
    assert_eq!(scene.map.image_uri(), "tiles.png");
    assert_eq!(scene.map.image_pixel_size(), [1, 1]);
    assert_eq!(scene.png.len(), 70);
    assert_eq!(scene.map.solid(), [false, false]);
    let stats = scene
        .map
        .apply_collision_layers("walls", Some("floor"))
        .unwrap();
    assert_eq!(stats.added_solid_cells, 1);
    let mut textures = Assets::new();
    let handle = textures.insert(Texture::new(TextureSize::new(1, 1).unwrap()));
    let bound = scene.map.bind_texture(handle).unwrap();
    assert_eq!(bound.collision().solid(), [false, true]);
    let nav = TileNavGrid2d::from_collision([2, 1], bound.collision()).unwrap();
    assert!(nav.find_path([0, 0], [1, 0]).is_none());
}

#[test]
fn external_tilesets_objects_animation_and_window_are_self_contained() {
    let entries = decode_ypack_with_limits(MAPS, LIMITS).unwrap();
    let maps: Vec<_> = entries
        .iter()
        .map(|e| decode_artifact(&e.artifact).unwrap())
        .collect();
    let [tmx, json, lab, window] = maps.as_slice() else {
        panic!("expected four maps")
    };
    assert_eq!(tmx, json);
    assert_eq!(tmx.tilesets().len(), 2);
    let objects = tmx.object_layers()[0].objects();
    assert_eq!(
        objects[0].property("speed"),
        Some(&TiledPropertyValue::Number(2.5))
    );
    assert_eq!(
        objects[1]
            .property("label")
            .and_then(TiledPropertyValue::as_str),
        Some("East")
    );
    assert_eq!(lab.solid(), [false, true, true, false]);
    assert_eq!(lab.visual_layers()[1].offset_px(), [-3., 5.]);
    assert_eq!(window.tile_origin(), [-2, -1]);
    assert_eq!(window.tile_animations().len(), 1);
    for map in maps {
        assert_eq!(decode_map(&encode_map(&map).unwrap()).unwrap(), map);
    }
}

#[test]
fn dense_map_keeps_flip_flags_and_collision_bits_across_byte_boundaries() {
    const CELLS: usize = 512 * 512;
    let atlas = decode_atlas_pack(PLAN).unwrap();
    let flips = (0_u32..8)
        .map(|i| TileFlip2d::from_tiled_gid_flags(i << 29))
        .cycle()
        .take(CELLS)
        .collect();
    let floor = ImportedTiledVisualLayer2d::new("floor", vec![Some(0); CELLS], flips).unwrap();
    let walls = ImportedTiledVisualLayer2d::new(
        "walls",
        (0..CELLS).map(|i| (i % 31 == 0).then_some(0)).collect(),
        vec![TileFlip2d::NONE; CELLS],
    )
    .unwrap();
    let map = ImportedTiledMap::assemble(
        [512, 512],
        [1, 1],
        atlas.map.tilesets().to_vec(),
        vec![floor, walls],
        (0..CELLS).map(|i| i % 23 == 0).collect(),
        vec![],
    )
    .unwrap();
    let bytes = encode_map(&map).unwrap();
    let start = std::time::Instant::now();
    let mut loaded = decode_map(&bytes).unwrap();
    let elapsed = start.elapsed();
    assert_eq!(loaded, map);
    loaded
        .apply_collision_layers("walls", Some("floor"))
        .unwrap();
    for (i, &solid) in loaded.solid().iter().enumerate() {
        assert_eq!(solid, i % 23 == 0 || i % 31 == 0);
    }
    eprintln!(
        "visual_cells={} ymap_bytes={} decode={elapsed:?}",
        CELLS * 2,
        bytes.len()
    );
}

#[test]
fn world_selects_floors_by_iid_and_preserves_return_point() {
    let world = LdtkWorldPack::open_with_limits(FLOORS, LIMITS).unwrap();
    assert_eq!(world.origin_px(LOWER), Some([-32, -8]));
    assert_eq!(world.depth(LOWER), Some(-1));
    assert!(matches!(
        world.map("unknown"),
        Err(WorldError::UnknownIid(_))
    ));
    assert_eq!(
        world.map(LOWER).unwrap().solid(),
        [
            false, true, true, false, false, false, true, false, false, false, false, false
        ]
    );
    let mut textures = Assets::new();
    let lower = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    let upper = textures.insert(Texture::new(TextureSize::new(8, 16).unwrap()));
    let mut floors = world
        .bind_levels(
            &[UPPER, LOWER],
            &textures,
            &[("lower.png", lower), ("upper.png", upper)],
            [1., 1.],
        )
        .unwrap();
    for (iid, len) in [(LOWER, 8), (UPPER, 4)] {
        assert_eq!(
            floors
                .navigation(iid)
                .unwrap()
                .find_path([0, 0], [3, 0])
                .unwrap()
                .len(),
            len
        );
    }
    let start = floors.activate_at_px(LOWER, [4., 4.]).unwrap();
    let saved = floors.active_point(start).unwrap();
    floors.activate_at_px(UPPER, [12., 4.]).unwrap();
    assert_eq!(
        floors.activate_at_px(&saved.iid, saved.local_px).unwrap(),
        [-28., -4.]
    );
}

#[test]
fn raw_sources_corruption_and_incompatible_versions_are_rejected() {
    for invalid in [
        b"<map/>".as_slice(),
        br#"{"type":"map"}"#,
        br#"{"levels":[]}"#,
        &PLAN[..11],
    ] {
        assert!(decode_map(invalid).is_err());
        assert!(decode_atlas_pack(invalid).is_err());
        assert!(LdtkWorldPack::open(invalid).is_err());
    }
    let mut corrupt = PLAN.to_vec();
    *corrupt.last_mut().unwrap() ^= 1;
    assert!(matches!(
        decode_atlas_pack(&corrupt),
        Err(MapCookError::Pack(YPackError::ArtifactHashMismatch { .. }))
    ));
    let mut broken_world = FLOORS.to_vec();
    *broken_world.last_mut().unwrap() ^= 1;
    assert!(matches!(
        LdtkWorldPack::open(&broken_world),
        Err(WorldError::Pack(YPackError::ArtifactHashMismatch { .. }))
    ));
    assert!(matches!(
        LdtkWorldPack::open(&FLOORS[..FLOORS.len() - 1]),
        Err(WorldError::Invalid(
            "overlapping, empty or missing ypack range"
        ))
    ));
    let mut changed = decode_ypack_with_limits(MAPS, LIMITS)
        .unwrap()
        .remove(0)
        .artifact;
    changed.manifest.key.importer_version.push('x');
    assert!(matches!(
        decode_artifact(&changed),
        Err(MapCookError::Invalid("incompatible importer or cooker"))
    ));
    changed.bytes[4..8].copy_from_slice(&2_u32.to_le_bytes());
    assert!(matches!(
        decode_map(&changed.bytes),
        Err(MapCookError::Schema(2))
    ));
}

#[test]
fn malformed_headers_cannot_request_unbounded_payloads_or_trigger_source_fallback() {
    let mut header = PLAN[..12].to_vec();
    header[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        decode_atlas_pack(&header),
        Err(MapCookError::Invalid("incompatible ypack header"))
    ));
    assert!(matches!(
        LdtkWorldPack::open(&header),
        Err(WorldError::Invalid("incompatible ypack header"))
    ));
    header.copy_from_slice(&PLAN[..12]);
    header[8..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        decode_atlas_pack(&header),
        Err(MapCookError::Limit {
            field: "pack index bytes",
            limit: 65_536,
            ..
        })
    ));
    let mut map = encode_map(&decode_atlas_pack(PLAN).unwrap().map).unwrap();
    *map.last_mut().unwrap() ^= 1;
    assert!(matches!(decode_map(&map), Err(MapCookError::Checksum)));
    map[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        decode_map(&map),
        Err(MapCookError::Limit {
            field: "payload bytes",
            ..
        })
    ));
}

#[test]
fn host_can_tighten_pack_budgets_without_relaxing_format_limits() {
    for limits in [
        YPackDecodeLimits {
            max_entries: 2,
            ..LIMITS
        },
        YPackDecodeLimits {
            max_index_bytes: 64,
            ..LIMITS
        },
        YPackDecodeLimits {
            max_artifact_bytes: 1,
            ..LIMITS
        },
    ] {
        assert!(LdtkWorldPack::open_with_limits(FLOORS, limits).is_err());
        assert!(decode_ypack_with_limits(MAPS, limits).is_err());
    }
    let mut header = FLOORS[..12].to_vec();
    header[8..].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(matches!(
        LdtkWorldPack::open_with_limits(
            &header,
            YPackDecodeLimits {
                max_index_bytes: usize::MAX,
                max_entries: usize::MAX,
                max_artifact_bytes: usize::MAX,
            }
        ),
        Err(WorldError::Map(MapCookError::Limit {
            field: "world index bytes",
            ..
        }))
    ));
}
