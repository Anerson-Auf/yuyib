use super::{load, maps, with_tileset};
use yuyib_assets::ImportSource;
use yuyib_tiled::{MAX_POLYLINE_POINTS, TiledImportError, TiledImportLimits, TiledMapImporter};

fn fails(docs: [String; 2], message: &str) {
    for doc in docs {
        let error = load(&doc).unwrap_err();
        assert!(
            error.to_string().contains(message),
            "{error}, wanted {message}"
        );
    }
}

#[test]
fn rejects_broken_files_instead_of_falling_back_to_points() {
    assert!(matches!(
        load(include_str!("../fixtures/objects/short-path.tmj")),
        Err(TiledImportError::Unsupported(message)) if message.contains("polyline requires")
    ));
    assert!(matches!(
        load(include_str!("../fixtures/objects/missing-tile.tmx")),
        Err(TiledImportError::GidOutOfRange {
            gid: 2,
            first_gid: 1,
            tile_count: 1
        })
    ));
}

#[test]
fn minimum_maximum_and_overlong_paths_are_checked_in_both_frontends() {
    for n in [0, 1, 2, MAX_POLYLINE_POINTS, MAX_POLYLINE_POINTS + 1] {
        let points = (0..n)
            .map(|x| format!(r#"{{"x":{x},"y":0}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let pairs = (0..n)
            .map(|x| format!("{x},0"))
            .collect::<Vec<_>>()
            .join(" ");
        let docs = maps(
            &format!(r#"{{"polyline":[{points}]}}"#),
            &format!(r#"<object><polyline points="{pairs}"/></object>"#),
        );
        match n {
            0 | 1 => fails(docs, "polyline requires"),
            2 | MAX_POLYLINE_POINTS => {
                let map = super::both(docs);
                assert_eq!(
                    map.object_layers()[0].objects()[0].size_px(),
                    [(n - 1) as f32, 0.0]
                );
            }
            _ => fails(docs, "vertex limit"),
        }
    }
}

#[test]
fn rejects_missing_malformed_duplicate_and_mixed_shapes() {
    for (json, xml) in [
        (r#"{"polyline":null}"#, r#"<object><polyline/></object>"#),
        (
            r#"{"polyline":[{"x":0},{"x":1,"y":1}]}"#,
            r#"<object><polyline points="0 1,1"/></object>"#,
        ),
        (
            r#"{"polyline":[{"x":0,"y":0},{"x":1,"y":1e300}]}"#,
            r#"<object><polyline points="0,0 1,NaN"/></object>"#,
        ),
        (r#"{"gid":null}"#, r#"<object gid="-1"/>"#),
        (r#"{"gid":4294967296}"#, r#"<object gid="4294967296"/>"#),
        (
            r#"{"polyline":[],"polyline":[]}"#,
            r#"<object><polyline points="0,0 1,1"/><polyline points="0,0 2,2"/></object>"#,
        ),
    ] {
        for doc in maps(json, xml) {
            assert!(load(&doc).is_err(), "{doc}");
        }
    }
    for (json, xml) in [
        (
            r#"{"gid":1,"point":true}"#,
            r#"<object gid="1"><point/></object>"#,
        ),
        (
            r#"{"gid":1,"ellipse":true}"#,
            r#"<object gid="1"><ellipse/></object>"#,
        ),
        (
            r#"{"gid":1,"polyline":[]}"#,
            r#"<object gid="1"><polyline points="0,0 1,1"/></object>"#,
        ),
        (
            r#"{"polygon":[],"polyline":[]}"#,
            r#"<object><polygon points="0,0 1,1 0,1"/><polyline points="0,0 1,1"/></object>"#,
        ),
    ] {
        fails(maps(json, xml), "combine multiple shapes");
    }
}

#[test]
fn invalid_gid_flags_and_tileset_ranges_are_never_silently_truncated() {
    for raw in [0u32, 0x1000_0000, 0x8000_0000, 0xf000_0000] {
        fails(
            maps(
                &format!(r#"{{"gid":{raw}}}"#),
                &format!(r#"<object gid="{raw}"/>"#),
            ),
            "nonzero GID",
        );
    }
    for doc in maps(r#"{"gid":3758096387}"#, r#"<object gid="3758096387"/>"#) {
        assert!(matches!(
            load(&doc),
            Err(TiledImportError::GidOutOfRange { gid: 3, .. })
        ));
    }
    let [json, xml] = maps(r#"{"gid":1}"#, r#"<object gid="1"/>"#);
    for first in [0x0fff_ffff_u32, 0x1000_0000, u32::MAX] {
        fails(
            [
                json.replace(r#""firstgid":1"#, &format!(r#""firstgid":{first}"#)),
                xml.replace(r#"firstgid="1""#, &format!(r#"firstgid="{first}""#)),
            ],
            "reserved flags",
        );
    }
}

#[test]
fn invalid_placement_overflow_and_rotation_are_diagnosed() {
    let docs = maps(r#"{"gid":1}"#, r#"<object gid="1"/>"#);
    fails(
        with_tileset(
            docs.clone(),
            r#""objectalignment":"southeast""#,
            r#"objectalignment="southeast""#,
        ),
        "objectalignment",
    );
    fails(
        with_tileset(docs, r#""fillmode":"crop""#, r#"fillmode="crop""#),
        "fillmode",
    );
    fails(
        maps(r#"{"width":-4,"gid":1}"#, r#"<object gid="1" width="-4"/>"#),
        "non-negative",
    );
    fails(
        maps(
            r#"{"rotation":45,"gid":1}"#,
            r#"<object gid="1" rotation="45"/>"#,
        ),
        "rotated",
    );
    fails(
        maps(
            r#"{"rotation":30,"polyline":[]}"#,
            r#"<object rotation="30"><polyline points="1,2 3,4"/></object>"#,
        ),
        "rotated",
    );
    fails(
        maps(
            r#"{"x":3e38,"width":3e38,"gid":1}"#,
            r#"<object x="3e38" width="3e38" gid="1"/>"#,
        ),
        "overflow",
    );
    fails(
        maps(
            r#"{"polyline":[{"x":-3e38,"y":0},{"x":3e38,"y":0}]}"#,
            r#"<object><polyline points="-3e38,0 3e38,0"/></object>"#,
        ),
        "overflow",
    );
}

#[test]
fn object_count_and_property_limits_apply_to_new_shapes() {
    let importer = TiledMapImporter::new(TiledImportLimits {
        max_objects_per_layer: 1,
        max_property_string_bytes: 3,
        ..Default::default()
    })
    .unwrap();
    for doc in maps(
        r#"{"gid":1},{"polyline":[{"x":1,"y":2},{"x":2,"y":3}]}"#,
        r#"<object gid="1"/><object><polyline points="1,2 2,3"/></object>"#,
    ) {
        assert!(matches!(
            importer.import_map(ImportSource::new("world", doc.as_bytes())),
            Err(TiledImportError::ObjectLimit {
                limit: 1,
                actual: 2
            })
        ));
    }
    for doc in maps(
        r#"{"gid":1,"properties":[{"name":"tag","value":"gate"}]}"#,
        r#"<object gid="1"><properties><property name="tag" value="gate"/></properties></object>"#,
    ) {
        assert!(matches!(
            importer.import_map(ImportSource::new("world", doc.as_bytes())),
            Err(TiledImportError::ObjectPropertyString)
        ));
    }
}

#[test]
fn rejects_world_scale_that_overflows_object_bounds() {
    let mut textures = yuyib_assets::Assets::new();
    let texture = textures.insert(yuyib_2d::Texture::new(
        yuyib_2d::TextureSize::new(16, 16).unwrap(),
    ));
    for doc in maps(r#"{"x":2e38,"gid":1}"#, r#"<object x="2e38" gid="1"/>"#) {
        let map = load(&doc).unwrap();
        assert!(matches!(
            map.bind_texture_with_world_tile_size(texture, [16.0, 16.0]),
            Err(yuyib_tiled::TiledBindError::ObjectBounds { layer: 0, index: 0 })
        ));
    }
}

#[test]
fn raw_layer_cannot_bypass_the_allocation_limit() {
    use yuyib_tiled::MAX_TILED_LAYER_OBJECTS;
    let importer = TiledMapImporter::new(TiledImportLimits {
        max_objects_per_layer: usize::MAX,
        ..Default::default()
    })
    .unwrap();
    let count = MAX_TILED_LAYER_OBJECTS + 1;
    let docs = maps(
        &vec![r#"{"gid":1}"#; count].join(","),
        &r#"<object gid="1"/>"#.repeat(count),
    );
    for doc in docs {
        let error = importer
            .import_map(ImportSource::new("world", doc.as_bytes()))
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains(&MAX_TILED_LAYER_OBJECTS.to_string()),
            "{error}"
        );
    }
}

#[test]
fn an_object_only_atlas_cannot_silently_displace_grid_cells() {
    let [json, xml] = maps(r#"{"gid":1}"#, r#"<object gid="1"/>"#);
    let offset = [
        json.replace(
            r#""columns":2"#,
            r#""columns":2,"tileoffset":{"x":1,"y":0}"#,
        ),
        xml.replace("<image", r#"<tileoffset x="1" y="0"/><image"#),
    ];
    fails(offset, "tile layer requires matching tile size");
}

#[test]
fn tiny_nonzero_size_is_not_replaced_with_native_dimensions() {
    fails(
        maps(
            r#"{"gid":1,"width":1e-50}"#,
            r#"<object gid="1" width="1e-50"/>"#,
        ),
        "dimensions",
    );
    fails(
        maps(
            r#"{"gid":1,"height":-1e-50}"#,
            r#"<object gid="1" height="-1e-50"/>"#,
        ),
        "non-negative",
    );
}

#[test]
fn rejects_misplaced_tmx_geometry() {
    for element in [
        r#"<group><objectgroup><object gid="1"/></objectgroup></group>"#,
        r#"<object><object gid="1"/></object>"#,
        r#"<polyline points="0,0 1,1"/>"#,
    ] {
        let [_, xml] = maps("", element);
        assert!(load(&xml).is_err(), "{element}");
    }
}
