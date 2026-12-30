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
