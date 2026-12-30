use super::*;
use crate::world_maps::limits;
use std::io::Write;
use yuyib_assets::ImportSource;
use yuyib_tiled::cook::atlas::cook_atlas_pack;
use zip::{ZipWriter, write::SimpleFileOptions};

const EXAMPLE: &[u8] = include_bytes!("../../../../tools/maps/examples/levels.yworld");
const UPPER: &[u8] = include_bytes!("../../../../tools/maps/examples/upper.tmx");
const TUNNEL: &[u8] = include_bytes!("../../../../tools/maps/examples/survey.tmx");
const PNG: &[u8] = include_bytes!("../../../../tools/maps/examples/post07.png");
const LOWER_PACK: &str = "level-1.ypack";
const UPPER_PACK: &str = "level-2.ypack";

fn pack(tmx: &[u8]) -> Vec<u8> {
    cook_atlas_pack(
        ImportSource::new("preview.tmx", tmx),
        ImportSource::new("post07.png", PNG),
        limits(),
    )
    .unwrap()
}

fn archive(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for &(path, data) in entries {
        writer.start_file(path, options).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn manifest() -> Manifest {
    let mut m = Manifest::parse(EXAMPLE).unwrap();
    m.levels[0].map = LOWER_PACK.into();
    m.levels[1].map = UPPER_PACK.into();
    m
}

fn pair(m: &Manifest) -> Vec<u8> {
    archive(&[
        (UPPER_PACK, &pack(UPPER)),
        (MANIFEST, &m.encode().unwrap()),
        (LOWER_PACK, &pack(TUNNEL)),
    ])
}

#[test]
fn builds_a_routed_world_in_manifest_order_without_a_filesystem() {
    let world = load(&pair(&manifest())).unwrap();
    assert_eq!(world.levels.len(), 2);
    assert_eq!(world.levels[0].map.grid(), [26, 18]);
    assert_eq!(world.levels[1].map.grid(), [17, 11]);
    assert_eq!(world.plan.steps(), Some(35));
    let nav = world.navigation().unwrap();
    let trip = world.manifest.route.as_ref().unwrap();
    let flow = nav.flow_to(trip.goal.point(), 655).unwrap();
    assert_eq!(flow.distance(trip.start.point()).unwrap(), Some(35));
    assert_eq!(
        flow.next_cell(world.manifest.portals[1].from.point())
            .unwrap(),
        Some(world.manifest.portals[1].to.point())
    );
    let step = flow.path_from(trip.start.point()).unwrap().unwrap();
    let cells = step
        .iter()
        .map(|at| (world.manifest.index(at.level).unwrap(), at.cell))
        .collect::<Vec<_>>();
    assert_eq!(world.plan.route.as_ref(), Some(&cells));
    assert_eq!(
        world.plan.segments().map(|s| s[0].0).collect::<Vec<_>>(),
        [1, 0, 1]
    );
    assert_eq!(world.plan.floors[1].exits[&[6, 5]], (0, [4, 14]));
    assert!(!world.plan.floors[1].exits.contains_key(&[10, 5]));
}

#[test]
fn one_member_can_supply_distinct_floors() {
    let mut m = manifest();
    m.portals.clear();
    m.route = None;
    m.levels[1].map = LOWER_PACK.into();
    let data = pack(TUNNEL);
    let bytes = archive(&[(LOWER_PACK, &data), (MANIFEST, &m.encode().unwrap())]);
    let bundle = WorldBundle::open(&bytes).unwrap();
    assert_eq!(bundle.map_bytes(LOWER_PACK), Some(data.as_slice()));
    assert!(bundle.map_bytes("LEVEL-1.YPACK").is_none());
    let world = bundle.load().unwrap();
    assert_eq!(world.levels.len(), 2);
    assert_ne!(world.manifest.levels[0].id, world.manifest.levels[1].id);
    assert_eq!(world.levels[0].map.grid(), world.levels[1].map.grid());
    assert_eq!(world.plan.steps(), None);
}

#[test]
fn repair_tools_can_inspect_a_bundle_but_the_game_cannot_publish_a_broken_world() {
    let mut m = manifest();
    m.portals[0].from.cell = [0, 0];
    let bundle = WorldBundle::open(&pair(&m)).unwrap();
    assert_eq!(bundle.manifest().portals[0].from.cell, [0, 0]);
    assert!(matches!(bundle.load(), Err(WorldError::BlockedPortal(0))));
    let bytes = archive(&[
        (LOWER_PACK, &pack(TUNNEL)),
        (UPPER_PACK, b"bad"),
        (MANIFEST, &manifest().encode().unwrap()),
    ]);
    assert!(WorldBundle::open(&bytes).unwrap().load().is_err());
}

#[test]
fn archive_members_must_match_the_manifest_exactly() {
    let meta = manifest().encode().unwrap();
    for other in [
        "level-3.ypack",
        "../level-2.ypack",
        "LEVEL-2.YPACK",
        "level-02.ypack",
        "upper.tmx",
        "level-2.ypack/",
    ] {
        let bytes = archive(&[(MANIFEST, &meta), (LOWER_PACK, b""), (other, b"")]);
        assert!(WorldBundle::open(&bytes).is_err(), "{other}");
    }
    for bytes in [
        archive(&[(MANIFEST, &meta)]),
        archive(&[(MANIFEST, &meta), (UPPER_PACK, b"")]),
        archive(&[(LOWER_PACK, b""), (UPPER_PACK, b"")]),
        archive(&[(MANIFEST, EXAMPLE), (LOWER_PACK, b""), (UPPER_PACK, b"")]),
        archive(&[
            (MANIFEST, &meta),
            (LOWER_PACK, b""),
            (UPPER_PACK, b""),
            ("level-3.ypack", b""),
        ]),
        archive(&[(MANIFEST, &vec![b' '; MAX_FILE + 1]), (LOWER_PACK, b"")]),
    ] {
        assert!(WorldBundle::open(&bytes).is_err());
    }
}

fn position(bytes: &[u8], needle: &[u8]) -> usize {
    bytes
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap()
}

#[test]
fn rejects_ambiguous_names_truncation_and_bad_crc_even_for_unused_map_bytes() {
    let bytes = archive(&[
        (LOWER_PACK, b"raw!"),
        (UPPER_PACK, b"second"),
        (MANIFEST, &manifest().encode().unwrap()),
    ]);
    assert!(WorldBundle::open(&bytes).is_ok());
    let mut corrupt = bytes.clone();
    corrupt[position(&bytes, b"raw!")] += 1;
    assert!(WorldBundle::open(&corrupt).is_err());
    let mut renamed = bytes.clone();
    let local = position(&bytes, UPPER_PACK.as_bytes());
    renamed[local + 6] = b'1';
    assert!(WorldBundle::open(&renamed).is_err());
    let directory = bytes
        .windows(UPPER_PACK.len())
        .rposition(|w| w == UPPER_PACK.as_bytes())
        .unwrap();
    renamed[directory + 6] = b'1';
    assert!(WorldBundle::open(&renamed).is_err());
    assert!(WorldBundle::open(&bytes[..bytes.len() - 1]).is_err());
    assert!(WorldBundle::open(&[&b"extra"[..], &bytes].concat()).is_err());
}

#[test]
fn rejects_symlink_members() {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    writer.start_file(MANIFEST, options).unwrap();
    writer.write_all(&manifest().encode().unwrap()).unwrap();
    writer.start_file(LOWER_PACK, options).unwrap();
    writer.add_symlink(UPPER_PACK, LOWER_PACK, options).unwrap();
    assert!(WorldBundle::open(&writer.finish().unwrap().into_inner()).is_err());
}

#[test]
fn one_profile_keeps_both_floors_live_and_follows_only_authored_exits() {
    use crate::WorldScene2d;
    use yuyib_ecs::ViewMask;
    use yuyib_game_2d::{Game2dSceneConfig, TileMap2d};
    let bytes = distinct_atlases();
    let mut scene =
        WorldScene2d::from_bundle(&bytes, [2., 3.], Game2dSceneConfig::default()).unwrap();
    assert_eq!(scene.active_id(), "Верх");
    assert_eq!(scene.profile().scene().pending_texture_count(), 2);
    assert_eq!(scene.active().nav.grid(), [17, 11]);
    assert!(!scene.active().nav.is_walkable([8, 5]));
    assert_eq!(scene.plan().steps(), Some(35));
    for f in scene.floors() {
        assert_eq!(f.layers.len(), 2);
        assert_eq!(f.mask.bits().count_ones(), 1);
        assert_ne!(f.mask, ViewMask::BASE);
        for &id in &f.layers {
            let world = scene.profile().world();
            assert!(world.get::<TileMap2d>(id).is_some());
            assert_eq!(world.get::<ViewMask>(id), Some(&f.mask));
        }
    }
    let top = scene.active().texture;
    let entity = scene.active().layers[0];
    assert!(scene.activate("unknown").is_err());
    assert_eq!(scene.active_id(), "Верх");
    assert_eq!(scene.follow_exit([6, 5]), Some([4, 14]));
    assert_eq!(scene.active_id(), "Тоннель");
    assert_eq!(scene.active().nav.grid(), [26, 18]);
    assert_ne!(scene.active().texture, top);
    assert_eq!(scene.follow_exit([4, 14]), Some([6, 5]));
    assert_eq!(scene.follow_exit([6, 5]), Some([4, 14]));
    assert_eq!(scene.follow_exit([21, 14]), Some([10, 5]));
    assert_eq!(scene.follow_exit([10, 5]), None);
    assert_eq!(scene.follow_exit([u32::MAX, u32::MAX]), None);
    assert_eq!(scene.active_id(), "Верх");
    assert_eq!(scene.active().layers[0], entity);
    assert_eq!(scene.active().texture, top);
    let nav = scene.navigation().unwrap();
    let trip = scene.manifest().route.as_ref().unwrap();
    assert_eq!(
        nav.flow_to(trip.goal.point(), 655)
            .unwrap()
            .distance(trip.start.point())
            .unwrap(),
        Some(35)
    );
}

#[test]
fn rejected_arrival_keeps_the_floor_and_an_absent_exit_never_moves_the_actor() {
    use crate::WorldScene2d;
    use yuyib_game_2d::Game2dSceneConfig;
    let mut scene =
        WorldScene2d::from_bundle(&distinct_atlases(), [1., 1.], Game2dSceneConfig::default())
            .unwrap();
    let before = scene.active().mask;
    let texture = scene.active().texture;
    let actor = scene.profile_mut().world_mut().spawn_empty().id();
    let rejected = scene.try_follow_exit([6, 5], |profile, floor, (index, cell)| {
        assert_eq!((index, cell), (0, [4, 14]));
        assert_ne!(floor.mask, before);
        assert!(floor.nav.is_walkable(cell));
        assert!(profile.world().entities().contains(actor));
        Err::<(), _>("occupied")
    });
    assert_eq!(rejected, Err("occupied"));
    assert_eq!(scene.active_id(), "Верх");
    assert_eq!(scene.active().texture, texture);
    assert_eq!(scene.active().mask, before);
    let ok = scene.try_follow_exit([6, 5], |profile, floor, target| {
        profile.world_mut().entity_mut(actor).insert(floor.mask);
        Ok::<_, ()>(target)
    });
    assert_eq!(ok, Ok(Some((0, [4, 14]))));
    assert_eq!(scene.active_id(), "Тоннель");
    assert_eq!(
        scene.profile().world().get::<yuyib_ecs::ViewMask>(actor),
        Some(&scene.active().mask)
    );
    assert_eq!(scene.follow_exit([21, 14]), Some([10, 5]));
    for cell in [[10, 5], [u32::MAX, 0]] {
        assert_eq!(
            scene.try_follow_exit::<(), ()>(cell, |_, _, _| panic!("unreachable transfer")),
            Ok(None)
        );
        assert_eq!(scene.active_id(), "Верх");
    }
}

fn distinct_atlases() -> Vec<u8> {
    let second = yuyib_image::encode_png_rgba8(64, 32, &[255; 64 * 32 * 4]).unwrap();
    let pack2 = cook_atlas_pack(
        ImportSource::new("preview.tmx", UPPER),
        ImportSource::new("post07.png", &second),
        limits(),
    )
    .unwrap();
    archive(&[
        (UPPER_PACK, &pack2),
        (MANIFEST, &manifest().encode().unwrap()),
        (LOWER_PACK, &pack(TUNNEL)),
    ])
}

#[test]
fn different_maps_using_the_same_pixels_fit_one_cache_slot() {
    use crate::WorldScene2d;
    use yuyib_game_2d::{Game2dSceneConfig, TextureCacheConfig2d};
    let config = Game2dSceneConfig {
        texture_cache: TextureCacheConfig2d::new(1, 64 * 32 * 4, 1024).unwrap(),
        ..Default::default()
    };
    let scene = WorldScene2d::from_bundle(&pair(&manifest()), [1., 1.], config).unwrap();
    let floors = scene.floors();
    assert_eq!(floors[0].texture, floors[1].texture);
    assert_ne!(floors[0].nav.grid(), floors[1].nav.grid());
    assert_eq!(scene.profile().scene().pending_texture_count(), 1);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn first_frame_uploads_the_route_start_even_if_it_is_not_the_first_floor() {
    use crate::WorldScene2d;
    use yuyib_game_2d::{Game2dSceneConfig, TextureCacheConfig2d};
    use yuyib_render::{ClearColor, OffscreenRenderer};
    let config = Game2dSceneConfig {
        texture_cache: TextureCacheConfig2d::new(2, 64 * 32 * 8, 64 * 32 * 4).unwrap(),
        ..Default::default()
    };
    let mut scene = WorldScene2d::from_bundle(&distinct_atlases(), [1., 1.], config).unwrap();
    assert_eq!(scene.active_id(), "Верх");
    let mut target = OffscreenRenderer::new(272, 176).unwrap();
    target.with_raw_gpu(|device, _| println!("{:?}", device.adapter_info().backend));
    let camera = scene.profile_mut().scene_mut().camera_mut();
    camera.position = [8.5, 5.5];
    camera.pixels_per_unit = 16.;
    for (floor, uploads, pending) in [("Верх", 1, 1), ("Тоннель", 1, 0), ("Верх", 0, 0)]
    {
        scene.activate(floor).unwrap();
        let mut stats = None;
        let output = target
            .render_and_capture_rgba8(ClearColor::linear(0., 0., 0., 1.), |frame| {
                stats = Some(scene.profile_mut().render(frame).unwrap());
            })
            .unwrap();
        let stats = stats.unwrap();
        assert_eq!(stats.uploaded_textures, uploads);
        assert_eq!(stats.pending_textures, pending);
        assert_eq!(stats.missing_texture_draws, 0, "{floor}");
        assert!(stats.visible_tiles > 0);
        let white = output
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|px| px[0..3] == [255; 3])
            .count();
        if floor == "Верх" {
            assert_eq!(white, 272 * 176);
        } else {
            assert!(white < 272 * 176);
        }
    }
}

#[test]
fn repeated_pack_reuses_one_slot_and_keeps_distinct_layer_entities() {
    use crate::WorldScene2d;
    use yuyib_game_2d::{Game2dSceneConfig, TextureCacheConfig2d};
    let mut m = manifest();
    m.route = None;
    m.portals.clear();
    m.levels[1].map = LOWER_PACK.into();
    let bytes = archive(&[
        (LOWER_PACK, &pack(TUNNEL)),
        (MANIFEST, &m.encode().unwrap()),
    ]);
    let config = Game2dSceneConfig {
        texture_cache: TextureCacheConfig2d::new(1, 8 * 1024 * 1024, 1024).unwrap(),
        ..Default::default()
    };
    let mut scene = WorldScene2d::from_bundle(&bytes, [1., 1.], config).unwrap();
    assert_eq!(scene.active_id(), "Тоннель");
    assert_eq!(scene.profile().scene().pending_texture_count(), 1);
    let lower = scene.active().layers[0];
    let texture = scene.active().texture;
    let mask = scene.active().mask;
    scene.activate("Верх").unwrap();
    assert_ne!(lower, scene.active().layers[0]);
    assert_eq!(texture, scene.active().texture);
    assert_ne!(mask, scene.active().mask);
}

#[test]
fn scene_rejects_bad_dimensions_and_texture_budgets_before_publication() {
    use crate::WorldScene2d;
    use yuyib_game_2d::{Game2dSceneConfig, TextureCacheConfig2d};
    let bytes = distinct_atlases();
    for cell in [
        [1., 0.],
        [-1., 1.],
        [f32::INFINITY, 1.],
        [1., f32::NAN],
        [1., f32::MAX],
    ] {
        assert!(WorldScene2d::from_bundle(&bytes, cell, Game2dSceneConfig::default()).is_err());
    }
    for (count, bytes_limit) in [(1, 8 * 1024 * 1024), (2, 1)] {
        let config = Game2dSceneConfig {
            texture_cache: TextureCacheConfig2d::new(count, bytes_limit, 1024).unwrap(),
            ..Default::default()
        };
        assert!(WorldScene2d::from_bundle(&bytes, [1., 1.], config).is_err());
    }
}
