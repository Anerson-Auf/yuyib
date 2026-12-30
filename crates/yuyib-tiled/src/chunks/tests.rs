use super::*;
use crate::{ImportedTiledMap, TiledMapImporter, TiledObjectShape2d};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, ImportSource};
use yuyib_game_2d::TileCollision2d;

const WINDOW: TiledRegion = TiledRegion::new([-2, -1], [4, 3]);

pub(crate) fn json(layers: &str) -> String {
    format!(
        r#"{{"type":"map","orientation":"orthogonal","infinite":true,"width":0,"height":0,
    "tilewidth":8,"tileheight":16,"tilesets":[{{"firstgid":1,"columns":3,"tilecount":3,
    "tilewidth":8,"tileheight":16,"image":"tiles.png","imagewidth":24,"imageheight":16,
    "tiles":[{{"id":1,"properties":[{{"name":"solid","type":"bool","value":true}}]}}]}}],
    "layers":[{layers}]}}"#
    )
}

pub(crate) fn xml(layers: &str) -> String {
    format!(
        r#"<map orientation="orthogonal" infinite="1" width="0" height="0" tilewidth="8" tileheight="16">
    <tileset firstgid="1" columns="3" tilecount="3" tilewidth="8" tileheight="16">
      <image source="tiles.png" width="24" height="16"/>
      <tile id="1"><properties><property name="solid" type="bool" value="true"/></properties></tile>
    </tileset>{layers}</map>"#
    )
}

fn import(doc: &str, window: TiledRegion) -> Result<ImportedTiledMap, TiledImportError> {
    let path = if doc.starts_with('<') {
        "world.tmx"
    } else {
        "world.tmj"
    };
    Ok(TiledMapImporter::default()
        .import_region(ImportSource::new(path, doc.as_bytes()), window)?
        .asset)
}

pub(crate) fn world_json() -> String {
    json(
        r#"{"type":"tilelayer","name":"below","chunks":[]},
      {"type":"group","offsetx":8,"layers":[{"type":"group","offsety":-16,"layers":[
        {"type":"tilelayer","name":"ground","startx":-4,"starty":-1,"width":1000000005,"height":1000000004,
          "chunks":[
          {"x":1000000000,"y":-1000000000,"width":1,"height":1,"data":[2]},
          {"x":-1,"y":0,"width":3,"height":4,"data":[3,1,2,0,1,1,2,268435457,1,1,1,2]},
          {"x":-4,"y":-1,"width":3,"height":3,"data":[1,1,1,2,2147483649,2,1,0,3]},
          {"x":-3,"y":2,"width":2,"height":1,"data":[1,3]}]},
        {"type":"objectgroup","name":"zones","offsetx":1,"objects":[
          {"name":"spawn","x":-25,"y":0,"point":true,"properties":[{"name":"tag","value":"gate"}]},
          {"name":"right","x":7,"y":0,"point":true},
          {"name":"bottom","x":-25,"y":48,"point":true},
          {"name":"crosses","x":-26,"y":8,"width":3,"height":5},
          {"name":"touches","x":-27,"y":8,"width":2,"height":3},
          {"name":"poly","x":9,"y":32,"polygon":[{"x":-6,"y":0},{"x":0,"y":0},{"x":-6,"y":4}]}]},
        {"type":"group","visible":false,"layers":[
          {"type":"tilelayer","name":"collision","chunks":[{"x":-3,"y":1,"width":1,"height":1,"data":[1]}]},
          {"type":"tilelayer","name":"hidden","chunks":[{"x":-3,"y":0,"width":1,"height":1,"data":[2]}]},
          {"type":"objectgroup","name":"markers","objects":[{"point":true,"x":-24,"y":0}]}]}]}]},
      {"type":"tilelayer","name":"above","offsetx":-1,"offsety":2,"parallaxx":0.5,
        "chunks":[{"x":2,"y":1,"width":1,"height":1,"data":[3]}]}"#,
    )
}

pub(crate) fn world_xml() -> String {
    xml(r#"<layer name="below"><data encoding="csv"/></layer>
      <group offsetx="8"><group offsety="-16">
        <layer name="ground" width="1000000005" height="1000000004"><data encoding="csv">
          <chunk x="-4" y="-1" width="3" height="3">1,1,1,
          2,2147483649,2,
          1,0,3</chunk>
          <chunk x="-3" y="2" width="2" height="1">1,3</chunk>
          <chunk x="-1" y="0" width="3" height="4">3,1,2,0,1,1,2,268435457,1,1,1,2</chunk>
          <chunk x="1000000000" y="-1000000000" width="1" height="1">2</chunk>
        </data></layer>
        <objectgroup name="zones" offsetx="1">
          <object name="spawn" x="-25" y="0"><point/><properties><property name="tag" value="gate"/></properties></object>
          <object name="right" x="7" y="0"><point/></object>
          <object name="bottom" x="-25" y="48"><point/></object>
          <object name="crosses" x="-26" y="8" width="3" height="5"/>
          <object name="touches" x="-27" y="8" width="2" height="3"/>
          <object name="poly" x="9" y="32"><polygon points="-6,0 0,0 -6,4"/></object>
        </objectgroup>
        <group visible="0">
          <layer name="collision"><data><chunk x="-3" y="1" width="1" height="1"><tile gid="1"/></chunk></data></layer>
          <layer name="hidden"><data encoding="csv"><chunk x="-3" y="0" width="1" height="1">2</chunk></data></layer>
          <objectgroup name="markers"><object x="-24" y="0"><point/></object></objectgroup>
        </group>
      </group></group>
      <layer name="above" offsetx="-1" offsety="2" parallaxx="0.5">
        <data encoding="csv"><chunk x="2" y="1" width="1" height="1">3</chunk></data>
      </layer>"#)
}

#[test]
fn negative_window_matches_tmx_through_binding() {
    let map = import(&world_json(), WINDOW).unwrap();
    let tmx = import(&world_xml(), WINDOW).unwrap();
    assert_eq!(map, tmx);
    assert_eq!(map.tile_origin(), [-2, -1]);
    assert_eq!(map.grid(), [4, 3]);
    let layers = map.visual_layers();
    assert_eq!(
        layers.iter().map(|l| l.name()).collect::<Vec<_>>(),
        ["below", "ground", "above"]
    );
    assert_eq!(layers[0].cells(), [None; 12]);
    assert_eq!(
        layers[1].cells(),
        [
            Some(0),
            Some(1),
            Some(2),
            Some(0),
            None,
            Some(2),
            None,
            Some(0),
            Some(0),
            Some(2),
            Some(1),
            Some(0)
        ]
    );
    assert!(layers[1].flips()[0].horizontal);
    assert_eq!(layers[1].offset_px(), [0.0, 0.0]);
    assert_eq!(layers[2].cells()[11], Some(2));
    assert_eq!(layers[2].offset_px(), [7.0, 2.0]);
    let solid = [
        false, true, false, false, true, false, false, false, false, false, true, false,
    ];
    assert_eq!(map.solid(), solid);
    let zones = &map.object_layers()[0];
    assert_eq!(zones.visual_layers_before(), 2);
    let objects = zones.objects();
    assert_eq!(
        objects.iter().map(|o| o.name()).collect::<Vec<_>>(),
        ["spawn", "crosses", "poly"]
    );
    assert_eq!(objects[0].position_px(), [0.0, 0.0]);
    assert_eq!(objects[0].property("tag").unwrap().as_str(), Some("gate"));
    assert_eq!(objects[1].position_px(), [-1.0, 8.0]);
    assert_eq!(objects[1].size_px(), [3.0, 5.0]);
    assert_eq!(objects[2].position_px(), [34.0, 32.0]);
    assert!(
        matches!(objects[2].shape(),TiledObjectShape2d::Polygon {points_px} if points_px[0]==[-6.0,0.0])
    );
    assert!(!map.object_layers()[1].objects()[0].visible());
    let mut textures = Assets::new();
    let texture = textures.insert(Texture::new(TextureSize::new(24, 16).unwrap()));
    let bound = map
        .bind_texture_with_world_tile_size(texture, [16.0, 64.0])
        .unwrap();
    assert_eq!(bound.tile_origin(), WINDOW.origin);
    assert_eq!(bound.tile_maps()[2].position, [14.0, 8.0]);
    assert_eq!(bound.tile_maps()[2].parallax_factor, [0.5, 1.0]);
    assert_eq!(bound.object_layers(), tmx.object_layers());
    assert_eq!(
        bound.collision(),
        &TileCollision2d::new([4, 3], solid.to_vec()).unwrap()
    );
}

#[test]
fn adjacent_windows_share_edges_without_duplicate_points() {
    let doc = world_json();
    let right = import(&doc, TiledRegion::new([2, -1], [1, 3])).unwrap();
    let down = import(&doc, TiledRegion::new([-2, 2], [4, 1])).unwrap();
    assert_eq!(right.object_layers()[0].objects()[0].name(), "right");
    assert_eq!(
        right.object_layers()[0].objects()[0].position_px(),
        [0.0; 2]
    );
    assert_eq!(down.object_layers()[0].objects()[0].name(), "bottom");
    assert_eq!(down.object_layers()[0].objects()[0].position_px(), [0.0; 2]);
    assert_eq!(
        right.visual_layers()[1].cells(),
        [Some(1), Some(0), Some(0)]
    );
    assert_eq!(
        down.visual_layers()[1].cells(),
        [None, None, Some(0), Some(0)]
    );
    let far = import(
        &doc,
        TiledRegion::new([1_000_000_001, -1_000_000_001], [1, 1]),
    )
    .unwrap();
    assert_eq!(far.visual_layers()[1].cells(), [Some(1)]);
    assert_eq!(far.solid(), [true]);
    assert!(far.object_layers().iter().all(|l| l.objects().is_empty()));
    let empty = import(&doc, TiledRegion::new([100, 100], [2, 1])).unwrap();
    assert_eq!(empty.visual_layers().len(), 3);
    assert!(
        empty
            .visual_layers()
            .iter()
            .all(|l| l.cells() == [None, None])
    );
    assert_eq!(empty.solid(), [false, false]);
}

#[test]
fn signed_extremes_keep_single_pixel_precision() {
    let doc = json(
        r#"{"type":"tilelayer","name":"ground","chunks":[
        {"x":-2147483648,"y":2147483647,"width":1,"height":1,"data":[1]},
        {"x":2147483647,"y":-2147483648,"width":1,"height":1,"data":[2]}]},
        {"type":"objectgroup","name":"items","objects":[{"x":-17179869183.5,"y":34359738353,"point":true}]}"#,
    );
    let start = import(&doc, TiledRegion::new([i32::MIN, i32::MAX], [1, 1])).unwrap();
    assert_eq!(start.cells(), [Some(0)]);
    assert_eq!(
        start.object_layers()[0].objects()[0].position_px(),
        [0.5, 1.0]
    );
    let end = import(&doc, TiledRegion::new([i32::MAX, i32::MIN], [1, 1])).unwrap();
    assert_eq!(end.cells(), [Some(1)]);
    assert!(end.object_layers()[0].objects().is_empty());
}

#[test]
fn clipped_rows_match_per_cell_reference() {
    let window = TiledRegion::new([-2, 1], [5, 4]);
    for x in -7..6 {
        for y in -4..8 {
            for w in 1..=6 {
                for h in 1..=5 {
                    let src: Vec<u32> = (1..=w * h).collect();
                    let mut dst = [0; 20];
                    copy_intersection(window, &mut dst, [x, y], [w, h], &src);
                    let mut expected = [0; 20];
                    for j in 0..4 {
                        for i in 0..5 {
                            let dx = i - 2 - x;
                            let dy = j + 1 - y;
                            if (0..w as i32).contains(&dx) && (0..h as i32).contains(&dy) {
                                expected[(j * 5 + i) as usize] =
                                    src[dy as usize * w as usize + dx as usize];
                            }
                        }
                    }
                    assert_eq!(dst, expected, "chunk {x},{y} {w}x{h}");
                }
            }
        }
    }
}

pub(crate) fn encoded_maps(compression: &str, bytes: &[u8]) -> [String; 2] {
    use base64::Engine;
    let payload = base64::engine::general_purpose::STANDARD.encode(bytes);
    [
        json(&format!(
            r#"{{"type":"tilelayer","name":"floor","encoding":"base64","compression":"{compression}",
          "chunks":[{{"x":-3,"y":-1,"width":4,"height":1,"data":"{payload}"}}]}}"#
        )),
        xml(&format!(
            r#"<layer name="floor"><data encoding="base64" compression="{compression}">
          <chunk x="-3" y="-1" width="4" height="1">
            {payload}
          </chunk></data></layer>"#
        )),
    ]
}

pub(crate) fn compress(codec: &str, raw: &[u8]) -> Vec<u8> {
    use flate2::{
        Compression,
        write::{GzEncoder, ZlibEncoder},
    };
    use std::io::Write;
    match codec {
        "" => raw.to_vec(),
        "zlib" => {
            let mut writer = ZlibEncoder::new(Vec::new(), Compression::default());
            writer.write_all(raw).unwrap();
            writer.finish().unwrap()
        }
        "gzip" => {
            let mut writer = GzEncoder::new(Vec::new(), Compression::default());
            writer.write_all(raw).unwrap();
            writer.finish().unwrap()
        }
        "zstd" => {
            let mut writer = zstd::Encoder::new(Vec::new(), 1).unwrap();
            writer.include_checksum(true).unwrap();
            writer.write_all(raw).unwrap();
            writer.finish().unwrap()
        }
        _ => unreachable!(),
    }
}

#[test]
fn base64_codecs_match_little_endian_xml_tiles() {
    let gids = [1u32, 0xf000_0002, 0, 3];
    let raw: Vec<u8> = gids.into_iter().flat_map(u32::to_le_bytes).collect();
    let reference = import(
        &xml(
            r#"<layer name="floor"><data><chunk x="-3" y="-1" width="4" height="1">
        <tile gid="1"/><tile gid="4026531842"/><tile/><tile gid="3"/></chunk></data></layer>"#,
        ),
        WINDOW,
    )
    .unwrap();
    assert_eq!(reference.cells()[..4], [Some(1), None, Some(2), None]);
    assert!(reference.solid()[0]);
    let flags = reference.flips()[0];
    assert!(flags.horizontal && flags.vertical && flags.diagonal);
    for codec in ["", "gzip", "zlib", "zstd"] {
        let bytes = compress(codec, &raw);
        for doc in encoded_maps(codec, &bytes) {
            assert_eq!(import(&doc, WINDOW).unwrap(), reference, "{codec}");
        }
    }
}

#[test]
fn corrupt_or_oversized_streams_never_produce_a_partial_window() {
    for codec in ["", "gzip", "zlib", "zstd"] {
        let bytes = compress(codec, &[0; 16]);
        let mut trailing = bytes.clone();
        trailing.push(0);
        let mut damaged = bytes.clone();
        *damaged.last_mut().unwrap() ^= 1;
        for data in [
            trailing,
            damaged,
            bytes[..bytes.len() - 1].to_vec(),
            compress(codec, &[0; 12]),
            compress(codec, &[0; 131_072]),
        ] {
            for doc in encoded_maps(codec, &data) {
                assert!(import(&doc, WINDOW).is_err(), "accepted malformed {codec}");
            }
        }
    }
}

#[test]
fn malformed_and_overlapping_chunks_outside_view_are_rejected() {
    for (js, tmx) in [
        (
            r#"{"x":50,"y":0,"width":1,"height":1,"data":[99]}"#,
            r#"<chunk x="50" y="0" width="1" height="1">99</chunk>"#,
        ),
        (
            r#"{"x":50,"y":0,"width":2,"height":1,"data":[1]}"#,
            r#"<chunk x="50" y="0" width="2" height="1">1</chunk>"#,
        ),
        (
            r#"{"x":50,"y":0,"width":0,"height":1,"data":[]}"#,
            r#"<chunk x="50" y="0" width="0" height="1"></chunk>"#,
        ),
        (
            r#"{"x":50,"y":0,"width":2,"height":1,"data":[1,1]},{"x":51,"y":0,"width":1,"height":1,"data":[0]}"#,
            r#"<chunk x="50" y="0" width="2" height="1">1,1</chunk><chunk x="51" y="0" width="1" height="1">0</chunk>"#,
        ),
        (
            r#"{"x":2147483647,"y":0,"width":2,"height":1,"data":[1,1]}"#,
            r#"<chunk x="2147483647" y="0" width="2" height="1">1,1</chunk>"#,
        ),
        (
            r#"{"x":50,"width":1,"height":1,"data":[1]}"#,
            r#"<chunk x="50" width="1" height="1">1</chunk>"#,
        ),
        (
            r#"{"x":50,"y":0,"width":1,"height":1,"data":[-1]}"#,
            r#"<chunk x="50" y="0" width="1" height="1">-1</chunk>"#,
        ),
    ] {
        for doc in [
            json(&format!(
                r#"{{"type":"tilelayer","name":"base","chunks":[]}},{{"type":"group","visible":false,"layers":[{{"type":"tilelayer","name":"bad","chunks":[{js}]}}]}}"#
            )),
            xml(&format!(
                r#"<layer name="base"><data/></layer><group visible="0"><layer name="bad"><data encoding="csv">{tmx}</data></layer></group>"#
            )),
        ] {
            assert!(
                import(&doc, WINDOW).is_err(),
                "accepted malformed layer in {doc}"
            );
        }
    }
}

#[test]
fn rejects_mixed_layouts_unknown_encodings_and_subtile_collision() {
    for doc in [
        json(r#"{"type":"tilelayer","name":"a","chunks":[],"data":[1]}"#),
        json(r#"{"type":"tilelayer","name":"a","data":[1]}"#),
        json(r#"{"type":"tilelayer","name":"a","encoding":"other","chunks":[]}"#),
        json(r#"{"type":"tilelayer","name":"a","compression":"zlib","chunks":[]}"#),
        json(
            r#"{"type":"tilelayer","name":"a","encoding":"base64","chunks":[{"x":0,"y":0,"width":1,"height":1,"data":[1]}]}"#,
        ),
        xml(
            r#"<layer name="a"><data encoding="csv">1<chunk x="1" y="0" width="1" height="1">1</chunk></data></layer>"#,
        ),
        xml(
            r#"<layer name="a"><data encoding="csv"><chunk x="1" y="0" width="2" height="1">1,,2</chunk></data></layer>"#,
        ),
        xml(r#"<layer name="a"><data encoding="base64" compression="foo"/></layer>"#),
        xml(
            r#"<layer name="a"><data encoding="base64"><chunk x="0" y="0" width="1" height="1">???</chunk></data></layer>"#,
        ),
        xml(
            r#"<layer name="a"><data encoding="csv"><chunk x="1" y="0" width="1" height="1"><tile gid="1"/></chunk></data></layer>"#,
        ),
        xml(r#"<layer name="a"><data/><data/></layer>"#),
        world_xml().replace(r#"name="collision""#, r#"name="collision" offsety="0.5""#),
        world_json().replace(r#""name":"ground""#, r#""name":"ground","offsetx":1"#),
        world_json().replace(r#""x":1000000000"#, r#""x":2147483647"#),
    ] {
        assert!(
            import(&doc, WINDOW).is_err(),
            "unexpected success for {doc}"
        );
    }
}

#[test]
fn finite_and_infinite_entry_points_are_distinct() {
    for doc in [world_json(), world_xml()] {
        let err = TiledMapImporter::default()
            .import_map(ImportSource::new("world", doc.as_bytes()))
            .unwrap_err();
        assert!(err.to_string().contains("import_region"));
    }
    for finite in [
        json(r#"{"type":"tilelayer","name":"a","width":1,"height":1,"data":[1]}"#).replace(
            "true,\"width\":0,\"height\":0",
            "false,\"width\":1,\"height\":1",
        ),
        xml(r#"<layer name="a"><data encoding="csv">1</data></layer>"#).replace(
            r#"infinite="1" width="0" height="0""#,
            r#"infinite="0" width="1" height="1""#,
        ),
    ] {
        let map = TiledMapImporter::default()
            .import_map(ImportSource::new("finite", finite.as_bytes()))
            .unwrap()
            .asset;
        assert_eq!(map.tile_origin(), [0, 0]);
        assert_eq!(map.cells(), [Some(0)]);
        assert!(
            import(&finite, WINDOW)
                .unwrap_err()
                .to_string()
                .contains("requires an infinite map")
        );
    }
}

#[test]
fn checks_manifest_grid_and_aggregate_budgets_before_dense_allocation() {
    let doc = world_json();
    let source = ImportSource::new("world.tmj", doc.as_bytes());
    for window in [
        TiledRegion::new([0, 0], [0, 2]),
        TiledRegion::new([0, 0], [1, 513]),
        TiledRegion::new([i32::MAX, 0], [2, 1]),
        TiledRegion::new([0, i32::MAX], [1, 2]),
    ] {
        assert!(import(&doc, window).is_err());
    }
    for limits in [
        TiledImportLimits {
            max_manifest_bytes: doc.len() - 1,
            ..Default::default()
        },
        TiledImportLimits {
            max_width: 3,
            ..Default::default()
        },
        TiledImportLimits {
            max_visual_tile_layers: 2,
            ..Default::default()
        },
        TiledImportLimits {
            max_objects_per_layer: 5,
            ..Default::default()
        },
    ] {
        assert!(
            TiledMapImporter::new(limits)
                .unwrap()
                .import_region(source, WINDOW)
                .is_err()
        );
    }
    let large = TiledMapImporter::new(TiledImportLimits {
        max_width: u32::MAX,
        max_height: u32::MAX,
        ..Default::default()
    })
    .unwrap();
    assert!(
        large
            .import_region(source, TiledRegion::new([0, 0], [4096, 4096]))
            .unwrap_err()
            .to_string()
            .contains("output cell budget")
    );
    assert!(
        large
            .import_region(source, TiledRegion::new([i32::MIN; 2], [u32::MAX; 2]))
            .is_err()
    );
    let chunks = (0..17)
        .map(|i| {
            format!(
                r#"{{"x":{},"y":0,"width":1024,"height":1024,"data":[]}}"#,
                i * 1024
            )
        })
        .collect::<Vec<_>>()
        .join(",");
    let doc = json(&format!(
        r#"{{"type":"tilelayer","name":"a","chunks":[{chunks}]}}"#
    ));
    assert!(
        import(&doc, WINDOW)
            .unwrap_err()
            .to_string()
            .contains("input cell budget")
    );
    let doc = json(
        r#"{"type":"tilelayer","name":"a","chunks":[{"x":0,"y":0,"width":1025,"height":1024,"data":[]}]}"#,
    );
    assert!(
        import(&doc, WINDOW)
            .unwrap_err()
            .to_string()
            .contains("1048576")
    );
}

#[test]
fn chunk_count_is_global_across_layers_including_hidden_ones() {
    let chunks = (0..MAX_CHUNKS / 2 + 1)
        .map(|x| format!(r#"<chunk x="{x}" y="0" width="1" height="1">0</chunk>"#))
        .collect::<String>();
    let doc = xml(&format!(
        r#"<layer name="a"><data encoding="csv">{chunks}</data></layer>
        <layer name="b" visible="0"><data encoding="csv">{chunks}</data></layer>"#
    ));
    assert!(
        import(&doc, WINDOW)
            .unwrap_err()
            .to_string()
            .contains("16384 chunks")
    );
}

#[test]
fn distant_layer_offsets_preserve_pixel_remainders() {
    // At 2^27 pixels a single-precision offset loses both the tile and the remainder.
    let window = TiledRegion::new([16_777_217, 0], [1, 1]);
    let js = json(
        r#"{"type":"group","offsetx":134217737,"layers":[
        {"type":"tilelayer","name":"floor","chunks":[{"x":0,"y":0,"width":1,"height":1,"data":[1]}]},
        {"type":"objectgroup","name":"objects","objects":[{"point":true,"x":0,"y":0}]}]}"#,
    );
    let tmx = xml(r#"<group offsetx="134217737">
        <layer name="floor"><data encoding="csv"><chunk x="0" y="0" width="1" height="1">1</chunk></data></layer>
        <objectgroup name="objects"><object x="0" y="0"><point/></object></objectgroup></group>"#);
    for doc in [js, tmx] {
        let map = import(&doc, window).unwrap();
        assert_eq!(map.cells(), [Some(0)]);
        assert_eq!(map.visual_layers()[0].offset_px(), [1.0, 0.0]);
        assert_eq!(
            map.object_layers()[0].objects()[0].position_px(),
            [1.0, 0.0]
        );
    }
}

#[test]
fn tileset_bounds_cannot_wrap_during_region_import() {
    for doc in [
        world_json().replace(r#""columns":3"#, r#""columns":3,"spacing":4294967295"#),
        world_xml().replace(r#"columns="3""#, r#"columns="3" margin="4294967295""#),
    ] {
        assert!(import(&doc, WINDOW).is_err());
    }
}

#[test]
fn sparse_map_at_chunk_limit_keeps_only_the_requested_grid() {
    // All intervals share X, but are separated by 100000 tiles on Y.
    let chunk = |i: usize| {
        format!(
            r#"{{"x":0,"y":{},"width":1,"height":1,"data":[2]}}"#,
            i * 100_000
        )
    };
    let mut list = (0..MAX_CHUNKS)
        .rev()
        .map(chunk)
        .collect::<Vec<_>>()
        .join(",");
    let document = |chunks: &str| {
        json(&format!(
            r#"{{"type":"tilelayer","name":"floor","chunks":[{chunks}]}}"#
        ))
    };
    let window = TiledRegion::new([-1, -1], [3, 3]);
    let read = |doc: String| {
        TiledMapImporter::default()
            .import_region(ImportSource::new("world.tmj", doc.as_bytes()), window)
    };
    let sparse = read(document(&list)).unwrap();
    let single = read(document(&chunk(0))).unwrap();
    assert_eq!(sparse.asset, single.asset);
    assert_eq!(sparse.cpu_bytes, single.cpu_bytes);
    assert_eq!(sparse.asset.cells().len(), 9);
    assert_eq!(sparse.asset.cells()[4], Some(1));
    list.push(',');
    list.push_str(&chunk(MAX_CHUNKS));
    assert!(
        read(document(&list))
            .unwrap_err()
            .to_string()
            .contains("16384 chunks")
    );
}

#[test]
fn one_tile_from_final_row_of_large_compressed_chunk() {
    use base64::Engine;
    let mut raw = vec![0u8; MAX_CHUNK_CELLS * 4];
    raw[(MAX_CHUNK_CELLS - 1) * 4] = 2;
    let window = TiledRegion::new([-1, -1], [1, 1]);
    for codec in ["zlib", "gzip", "zstd"] {
        let payload = base64::engine::general_purpose::STANDARD.encode(compress(codec, &raw));
        let doc = json(&format!(
            r#"{{"type":"tilelayer","name":"floor","encoding":"base64","compression":"{codec}",
            "chunks":[{{"x":-1024,"y":-1024,"width":1024,"height":1024,"data":"{payload}"}}]}}"#
        ));
        let map = import(&doc, window).unwrap();
        assert_eq!(map.cells(), [Some(1)]);
        assert_eq!(map.solid(), [true]);
    }
}
