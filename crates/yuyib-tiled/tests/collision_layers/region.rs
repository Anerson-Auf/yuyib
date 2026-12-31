use std::time::{Duration, Instant};

use serde_json::{Value, json};
use yuyib_tiled::{TiledMapStream, TiledRegion, TiledStreamConfig};

use super::*;

const ORIGIN: [i32; 2] = [-9, -4];
const REGION: TiledRegion = TiledRegion::new(ORIGIN, [4, 2]);
const WINDOW_JSON: &[u8] = br#"{
    "type": "map", "orientation": "orthogonal", "infinite": true,
    "width": 0, "height": 0, "tilewidth": 8, "tileheight": 16,
    "tilesets": [{"firstgid": 1, "tilecount": 2, "columns": 2, "tilewidth": 8,
                  "tileheight": 16, "image": "atlas.png", "imagewidth": 16, "imageheight": 16}],
    "layers": [
        {"type": "tilelayer", "name": "floor", "chunks": [
            {"x": -9, "y": -4, "width": 4, "height": 2, "data": [1,1,1,1,1,0,1,1]}]},
        {"type": "group", "offsetx": -8, "offsety": 16, "layers": [
            {"type": "tilelayer", "name": "walls", "chunks": [
                {"x": -8, "y": -5, "width": 4, "height": 2, "data": [0,3758096385,0,0,0,0,0,2147483650]}]}]},
        {"type": "tilelayer", "name": "collision", "visible": false, "chunks": [
            {"x": -9, "y": -3, "width": 1, "height": 1, "data": [1]}]}
    ]
}"#;
const WINDOW_XML: &[u8] = br#"<map orientation="orthogonal" infinite="1" width="0" height="0" tilewidth="8" tileheight="16">
    <tileset firstgid="1" tilecount="2" columns="2" tilewidth="8" tileheight="16">
        <image source="atlas.png" width="16" height="16"/>
    </tileset>
    <layer name="floor"><data encoding="csv">
        <chunk x="-9" y="-4" width="4" height="2">1,1,1,1,1,0,1,1</chunk>
    </data></layer>
    <group offsetx="-8" offsety="16">
        <layer name="walls"><data encoding="csv">
            <chunk x="-8" y="-5" width="4" height="2">0,3758096385,0,0,0,0,0,2147483650</chunk>
        </data></layer>
    </group>
    <layer name="collision" visible="0"><data encoding="csv">
        <chunk x="-9" y="-3" width="1" height="1">1</chunk>
    </data></layer>
</map>"#;

fn window(bytes: &[u8], region: TiledRegion) -> ImportedTiledMap {
    TiledMapImporter::default()
        .import_region(ImportSource::new("map", bytes), region)
        .unwrap()
        .asset
}

#[test]
fn signed_window_bakes_whole_tile_offsets_once_and_preserves_flip_flags() {
    let original = window(WINDOW_JSON, REGION);
    let xml = window(WINDOW_XML, REGION);
    assert_eq!(xml, original);
    assert_eq!(blocked(&original), [4]);
    let restored = decode_map(&encode_map(&original).unwrap()).unwrap();
    let mut textures = Assets::new();
    let texture = textures.insert(Texture::new(TextureSize::new(16, 16).unwrap()));
    for mut map in [original, xml, restored] {
        assert_eq!(map.tile_origin(), ORIGIN);
        map.apply_collision_layers("walls", Some("floor")).unwrap();
        assert_eq!(blocked(&map), [1, 4, 5, 7]);
        let bound = map
            .bind_texture_with_world_tile_size(texture, [2., 3.])
            .unwrap();
        assert_eq!(bound.tile_origin(), ORIGIN);
        let walls = &bound.tile_maps()[1];
        assert_eq!(walls.position, [0., 0.]);
        assert!(walls.flips()[1].diagonal && walls.flips()[7].horizontal);
        let nav = TileNavGrid2d::from_collision([4, 2], bound.collision()).unwrap();
        assert!(nav.find_path([0, 0], [2, 0]).is_none());
        assert_eq!(nav.find_path([2, 0], [2, 1]).unwrap(), [[2, 0], [2, 1]]);
    }
}

#[test]
fn partial_pixel_shift_and_malformed_last_tile_report_the_correct_window() {
    let raw = std::str::from_utf8(WINDOW_JSON)
        .unwrap()
        .replace("\"offsetx\": -8", "\"offsetx\": -7.5");
    let mut map = window(raw.as_bytes(), REGION);
    let before = map.clone();
    assert_eq!(
        map.apply_collision_layers("walls", None),
        Err(Failure::Offset {
            layer: "walls".into(),
            offset_px: [0.5, 0.]
        })
    );
    assert_eq!(map, before);

    let mut map = window(WINDOW_XML, REGION);
    map.replace_local_tiles(&[(1, 12)]);
    let before = map.clone();
    assert_eq!(
        map.apply_collision_layers("walls", Some("floor")),
        Err(Failure::InvalidCell {
            layer: "walls".into(),
            tile: [-6, -3],
            region: Some(12),
            regions: 2
        })
    );
    assert_eq!(map, before);
}

#[test]
fn signed_extremes_preserve_the_last_tile_and_its_error_coordinates() {
    for origin in [[i32::MIN, i32::MAX - 1], [i32::MAX - 3, i32::MIN]] {
        let mut doc: Value = serde_json::from_slice(WINDOW_JSON).unwrap();
        let layers = &mut doc["layers"];
        layers[1]["offsetx"] = json!(0);
        layers[1]["offsety"] = json!(0);
        let move_chunk = |chunk: &mut Value| {
            chunk["x"] = json!(origin[0]);
            chunk["y"] = json!(origin[1]);
        };
        move_chunk(&mut layers[0]["chunks"][0]);
        move_chunk(&mut layers[1]["layers"][0]["chunks"][0]);
        let region = TiledRegion::new(origin, REGION.size);
        let source = window(&serde_json::to_vec(&doc).unwrap(), region);
        let cooked = decode_map(&encode_map(&source).unwrap()).unwrap();
        for mut map in [source, cooked] {
            let mut bad = map.clone();
            bad.replace_local_tiles(&[(1, 12)]);
            assert_eq!(
                bad.apply_collision_layers("walls", None),
                Err(Failure::InvalidCell {
                    layer: "walls".into(),
                    tile: [origin[0] + 3, origin[1] + 1],
                    region: Some(12),
                    regions: 2,
                })
            );
            assert!(!bad.solid().iter().any(|&cell| cell));
            map.apply_collision_layers("walls", Some("floor")).unwrap();
            assert_eq!(blocked(&map), [1, 5, 7]);
            assert_eq!(map.tile_origin(), origin);
        }
    }
}

#[test]
fn empty_window_requires_explicit_floor_policy() {
    let empty = TiledRegion::new([10_000, -10_000], [2, 1]);
    for data in [WINDOW_JSON, WINDOW_XML] {
        let mut map = window(data, empty);
        let stats = map.apply_collision_layers("walls", None).unwrap();
        assert_eq!(stats, TiledCollisionStats2d::default());
        let stats = map.apply_collision_layers("walls", Some("floor")).unwrap();
        assert_eq!(stats.missing_floor_cells, 2);
        assert_eq!(stats.added_solid_cells, 2);
        assert_eq!(blocked(&map), [0, 1]);
        assert_eq!(
            map.apply_collision_layers("walls", None)
                .unwrap()
                .solid_cells,
            2
        );
    }
}

fn request(stream: &mut TiledMapStream, window: TiledRegion) -> yuyib_tiled::TiledStreamFrame {
    assert!(stream.request(window).unwrap());
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(frame) = stream.try_next().unwrap() {
            return frame;
        }
        assert!(Instant::now() < deadline, "no window from stream");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn streamed_chunks_stay_neutral_while_policy_changes_between_camera_windows() {
    for (name, data) in [("world.tmj", WINDOW_JSON), ("world.tmx", WINDOW_XML)] {
        check_camera_windows(name, data);
    }
}

fn check_camera_windows(name: &str, data: &[u8]) {
    let mut stream = TiledMapImporter::default()
        .stream(
            ImportSource::new(name, data),
            TiledStreamConfig {
                cache_bytes: 128,
                margin_tiles: [0; 2],
            },
        )
        .unwrap();
    let mut first = request(&mut stream, REGION).output.asset;
    first
        .apply_collision_layers("walls", Some("floor"))
        .unwrap();
    assert_eq!(blocked(&first), [1, 4, 5, 7]);
    let next = TiledRegion::new([-7, -4], [4, 2]);
    let mut moved = request(&mut stream, next).output.asset;
    assert_eq!(moved, window(data, next));
    moved
        .apply_collision_layers("walls", Some("floor"))
        .unwrap();
    assert_eq!(blocked(&moved), [2, 3, 5, 6, 7]);
    let frame = request(&mut stream, REGION);
    assert!(frame.stats.cache_hits > 0 && frame.stats.cache_bytes <= 128);
    let mut back = frame.output.asset;
    assert_eq!(blocked(&back), [4]);
    back.apply_collision_layers("walls", None).unwrap();
    assert_eq!(blocked(&back), [1, 4, 7]);
    stream.shutdown().unwrap();
}
