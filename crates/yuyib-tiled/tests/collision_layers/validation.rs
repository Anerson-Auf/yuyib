use serde_json::{Value, json};
use yuyib_2d::PixelPoint;
use yuyib_tiled::{ImportedTiledTileset2d, ImportedTiledVisualLayer2d, TiledImportError};

use super::*;

fn changed(edit: impl FnOnce(&mut Value)) -> ImportedTiledMap {
    let mut doc: Value = serde_json::from_slice(JSON).unwrap();
    edit(&mut doc["layers"]);
    import(&serde_json::to_vec(&doc).unwrap())
}

fn reject(mut map: ImportedTiledMap, wall: &str, floor: Option<&str>) -> Failure {
    let before = map.clone();
    let failure = map.apply_collision_layers(wall, floor).unwrap_err();
    assert_eq!(map, before);
    failure
}

fn reject_both(map: ImportedTiledMap, expected: &Failure) {
    let cooked = decode_map(&encode_map(&map).unwrap()).unwrap();
    for input in [map, cooked] {
        assert_eq!(&reject(input, "walls", Some("floor")), expected);
    }
}

#[test]
fn no_fallback_to_hidden_layers_collision_or_object_names() {
    for name in ["unknown", "collision", "logic", " Walls "] {
        assert_eq!(
            reject(import(TMX), name, None),
            Failure::MissingVisibleLayer(name.into())
        );
    }
    let missing = Failure::MissingVisibleLayer("walls".into());
    let xml = std::str::from_utf8(TMX)
        .unwrap()
        .replace("name=\"inner\"", "name=\"inner\" visible=\"0\"");
    let hidden = changed(|layers| layers[1]["visible"] = json!(false));
    assert_eq!(hidden, import(xml.as_bytes()));
    assert_eq!(blocked(&hidden), [8, 17]);
    reject_both(hidden, &missing);
    let mut hidden_floor = changed(|layers| layers[0]["visible"] = json!(false));
    reject_both(
        hidden_floor.clone(),
        &Failure::MissingVisibleLayer("floor".into()),
    );
    hidden_floor.apply_collision_layers("walls", None).unwrap();
    assert_eq!(blocked(&hidden_floor), [2, 8, 10, 17]);
    let mut with_object = changed(|layers| layers[4]["name"] = json!("walls"));
    with_object.apply_collision_layers("walls", None).unwrap();
    assert_eq!(blocked(&with_object), [2, 8, 10, 17]);
}

#[test]
fn repeated_visible_names_and_overlapping_roles_are_errors() {
    for (name, first) in [("floor", 0), ("walls", 1)] {
        let map = changed(|layers| layers[2]["name"] = json!(name));
        reject_both(
            map,
            &Failure::DuplicateLayer {
                name: name.into(),
                indices: [first, 2],
            },
        );
    }
    assert_eq!(
        reject(import(JSON), "Walls", Some("wAlls")),
        Failure::SameLayer("Walls".into())
    );
}

#[test]
fn names_have_an_exact_utf8_budget_and_ascii_case_policy() {
    for name in ["", "  ", "a\nb", "\0"] {
        assert_eq!(
            reject(import(JSON), name, None),
            Failure::InvalidName {
                role: "walls",
                bytes: name.len()
            }
        );
    }
    let exact = "я".repeat(128);
    let mut map = changed(|layers| layers[0]["name"] = json!(exact));
    let too_long = format!("{exact}a");
    assert_eq!(
        reject(map.clone(), "walls", Some(&too_long)),
        Failure::InvalidName {
            role: "floor",
            bytes: 257
        }
    );
    let upper = exact.to_uppercase();
    assert_eq!(
        reject(map.clone(), "walls", Some(&upper)),
        Failure::MissingVisibleLayer(upper)
    );
    map.apply_collision_layers("WaLLS", Some(&exact)).unwrap();
    assert_eq!(blocked(&map), [2, 7, 8, 10, 17]);
}

#[test]
fn effective_group_transforms_must_match_the_grid_only_on_selected_layers() {
    let offset = changed(|layers| layers[1]["offsety"] = json!(-2.75));
    reject_both(
        offset,
        &Failure::Offset {
            layer: "Walls".into(),
            offset_px: [0., 0.25],
        },
    );
    let moving = changed(|layers| layers[1]["parallaxx"] = json!(0.25));
    reject_both(
        moving,
        &Failure::Parallax {
            layer: "Walls".into(),
            factors: [0.5, 1.],
        },
    );
    let mut floor = changed(|layers| {
        // A tile carrying its own solid property would fail earlier, during import.
        layers[0]["data"][8] = json!(1);
        layers[0]["offsetx"] = json!(-8);
    });
    reject_both(
        floor.clone(),
        &Failure::Offset {
            layer: "floor".into(),
            offset_px: [-8., 0.],
        },
    );
    floor.apply_collision_layers("walls", None).unwrap();

    let mut floor = changed(|layers| layers[0]["parallaxy"] = json!(0));
    reject_both(
        floor.clone(),
        &Failure::Parallax {
            layer: "floor".into(),
            factors: [1., 0.],
        },
    );
    floor.apply_collision_layers("walls", None).unwrap();
}

fn atlas(base: u32, count: usize) -> ImportedTiledTileset2d {
    ImportedTiledTileset2d::new(
        "tiles.png",
        [8, 8],
        vec![PixelPoint::default(); count],
        TextureSize::new(8, 8).unwrap(),
        base,
    )
}

fn assembled(atlas: ImportedTiledTileset2d, floor: ImportedTiledVisualLayer2d) -> ImportedTiledMap {
    let walls =
        ImportedTiledVisualLayer2d::new("walls", vec![Some(0), None], vec![TileFlip2d::NONE; 2])
            .unwrap();
    ImportedTiledMap::assemble(
        [2, 1],
        [8, 8],
        vec![atlas],
        vec![walls, floor],
        vec![false; 2],
        vec![],
    )
    .unwrap()
}

fn floor(last: Option<u32>, flip: TileFlip2d) -> ImportedTiledVisualLayer2d {
    ImportedTiledVisualLayer2d::new("floor", vec![Some(0), last], vec![TileFlip2d::NONE, flip])
        .unwrap()
}

#[test]
fn invalid_final_floor_cell_never_applies_an_earlier_wall() {
    for (last, flip) in [
        (Some(1), TileFlip2d::NONE),
        (Some(u32::MAX), TileFlip2d::NONE),
        (None, TileFlip2d::from_tiled_gid_flags(0x8000_0000)),
    ] {
        let map = assembled(atlas(0, 1), floor(last, flip));
        assert!(encode_map(&map).is_err());
        assert_eq!(
            reject(map, "walls", Some("floor")),
            Failure::InvalidCell {
                layer: "floor".into(),
                tile: [1, 0],
                region: last,
                regions: 1
            }
        );
    }
    for bad in [atlas(0, 0), atlas(3, 1)] {
        let map = assembled(bad, floor(None, TileFlip2d::NONE));
        assert_eq!(reject(map, "walls", None), Failure::InvalidTileset(0));
    }
}

#[test]
fn non_finite_and_nearly_identity_manual_transforms_are_rejected() {
    for shift in [f32::NAN, f32::INFINITY, f32::MIN_POSITIVE] {
        let layer = floor(None, TileFlip2d::NONE).with_offset_px([shift, 0.]);
        let mut map = assembled(atlas(0, 1), layer);
        assert!(matches!(
            map.apply_collision_layers("walls", Some("floor")),
            Err(Failure::Offset { .. })
        ));
        assert_eq!(map.solid(), [false, false]);
    }
    for factor in [f32::NAN, f32::NEG_INFINITY, 1.0_f32.next_up()] {
        let layer = floor(None, TileFlip2d::NONE).with_parallax([1., factor]);
        let mut map = assembled(atlas(0, 1), layer);
        assert!(matches!(
            map.apply_collision_layers("walls", Some("floor")),
            Err(Failure::Parallax { .. })
        ));
        assert_eq!(map.solid(), [false, false]);
    }
}

#[test]
fn malformed_gids_and_short_layers_are_rejected_during_import() {
    for replacement in ["2147483648", "3", "999"] {
        for data in [TMX, JSON] {
            let raw = std::str::from_utf8(data)
                .unwrap()
                .replace("3758096385", replacement);
            let result =
                TiledMapImporter::default().import_map(ImportSource::new("map", raw.as_bytes()));
            assert!(matches!(
                result,
                Err(TiledImportError::GidOutOfRange { .. })
            ));
        }
    }
    let short = std::str::from_utf8(JSON)
        .unwrap()
        .replace("0,0,3758096385", "0,3758096385");
    let result = TiledMapImporter::default().import_map(ImportSource::new("map", short.as_bytes()));
    assert!(matches!(
        result,
        Err(TiledImportError::LayerDataCount {
            expected: 18,
            actual: 17
        })
    ));
}
