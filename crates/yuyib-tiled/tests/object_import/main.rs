//! End-to-end object import into the bound 2D representation.

mod malformed;
mod windows;

use yuyib_2d::{PixelPoint, Texture, TextureSize};
use yuyib_assets::{Assets, ImportSource};
use yuyib_game_2d::TileFlip2d;
use yuyib_tiled::{
    ExternalTilesetBytes, ImportedTiledMap, TiledImportError, TiledMapImporter,
    TiledObjectAlignment2d as Alignment, TiledObjectShape2d as Shape, TiledPropertyValue,
};

fn maps(objects: &str, elements: &str) -> [String; 2] {
    [
        format!(
            r#"{{
          "type":"map","orientation":"orthogonal","infinite":false,
          "width":1,"height":1,"tilewidth":8,"tileheight":16,
          "tilesets":[{{"firstgid":1,"columns":2,"tilecount":2,"tilewidth":8,
                        "tileheight":16,"image":"atlas.png","imagewidth":16,"imageheight":16}}],
          "layers":[{{"type":"tilelayer","name":"base","data":[1]}},
                    {{"type":"objectgroup","name":"markers","objects":[{objects}]}}]
        }}"#
        ),
        format!(
            r#"<map orientation="orthogonal" infinite="0" width="1" height="1" tilewidth="8" tileheight="16">
          <tileset firstgid="1" columns="2" tilecount="2" tilewidth="8" tileheight="16">
            <image source="atlas.png" width="16" height="16"/>
          </tileset>
          <layer name="base"><data encoding="csv">1</data></layer>
          <objectgroup name="markers">{elements}</objectgroup>
        </map>"#
        ),
    ]
}

fn with_tileset([json, xml]: [String; 2], fields: &str, attrs: &str) -> [String; 2] {
    [
        json.replace(r#""columns":2"#, &format!(r#"{fields},"columns":2"#)),
        xml.replace(r#"columns="2""#, &format!(r#"{attrs} columns="2""#)),
    ]
}

fn load(doc: &str) -> Result<ImportedTiledMap, TiledImportError> {
    TiledMapImporter::default()
        .import_map(ImportSource::new("world", doc.as_bytes()))
        .map(|out| out.asset)
}

fn both([json, xml]: [String; 2]) -> ImportedTiledMap {
    let map = load(&json).unwrap();
    assert_eq!(map, load(&xml).unwrap());
    map
}

#[test]
fn nested_files_bind_to_the_expected_world_path_and_texture_region() {
    let importer = TiledMapImporter::default();
    let mut imported = Vec::new();
    for (name, source, uri, atlas) in [
        (
            "trail.tmj",
            include_bytes!("../fixtures/objects/trail.tmj").as_slice(),
            "signs.tsj",
            include_bytes!("../fixtures/objects/signs.tsj").as_slice(),
        ),
        (
            "trail.tmx",
            include_bytes!("../fixtures/objects/trail.tmx").as_slice(),
            "signs.tsx",
            include_bytes!("../fixtures/objects/signs.tsx").as_slice(),
        ),
    ] {
        let out = importer
            .import_map_with_external_tilesets(
                ImportSource::new(name, source),
                &[ExternalTilesetBytes::new(uri, atlas)],
            )
            .unwrap();
        assert_eq!(
            out.dependencies
                .iter()
                .map(|d| d.uri.as_str())
                .collect::<Vec<_>>(),
            ["ground.png", uri, "signs.png"]
        );
        imported.push(out.asset);
    }
    assert_eq!(imported[0], imported[1]);
    let map = imported.pop().unwrap();
    assert_eq!(map.solid(), [false; 4]);
    assert_eq!(map.visual_layers().len(), 2);
    let layer = &map.object_layers()[0];
    assert_eq!(layer.visual_layers_before(), 1);
    assert_eq!(layer.parallax(), [0.5, 0.75]);
    let [path, sign, marker] = layer.objects() else {
        panic!("wrong object count")
    };
    assert_eq!(path.class(), "patrol");
    assert_eq!(
        path.property("speed"),
        Some(&TiledPropertyValue::Number(2.5))
    );
    assert_eq!(path.position_px(), [2.5, 7.25]);
    assert_eq!(path.size_px(), [8.0, 8.0]);
    assert_eq!(path.bounds_px(), ([-1.0, 7.25], [8.0, 8.0]));
    assert_eq!(
        path.shape(),
        &Shape::Polyline {
            points_px: vec![[-3.5, 0.0], [4.5, 0.0], [4.5, 8.0]]
        }
    );
    for p in [[-1.0, 7.25], [5.0, 7.25], [7.0, 15.25]] {
        assert!(path.contains_point_px(p));
    }
    // A closing segment would pass through this point.
    assert!(!path.contains_point_px([3.0, 11.25]));
    assert!(!path.contains_point_px([8.0, 7.25]));

    assert_eq!(sign.class(), "waypoint");
    assert_eq!(sign.property("label").unwrap().as_str(), Some("East"));
    assert_eq!(sign.position_px(), [20.0, 30.0]);
    assert_eq!(sign.size_px(), [24.0, 12.0]);
    assert_eq!(sign.bounds_px(), ([12.0, 10.5], [12.0, 24.0]));
    assert!(sign.contains_point_px([13.0, 11.0]));
    assert!(!sign.contains_point_px([25.0, 11.0]));
    assert!(matches!(
        sign.shape(),
        Shape::Tile {
            gid: 18,
            region_index: 3,
            alignment: Alignment::Center,
            flip: TileFlip2d {
                horizontal: true,
                vertical: true,
                diagonal: true
            },
            ..
        }
    ));
    assert_eq!(marker.position_px(), [0.0, 16.0]);
    assert_eq!(marker.bounds_px(), ([0.0; 2], [8.0, 16.0]));

    let mut textures = Assets::<Texture>::new();
    let ground = textures.insert(Texture::new(TextureSize::new(16, 16).unwrap()));
    let signs = textures.insert(Texture::new(TextureSize::new(28, 10).unwrap()));
    let bound = map
        .bind_textures_with_world_tile_size(
            &[("signs.png", signs), ("ground.png", ground)],
            [16.0, 8.0],
        )
        .unwrap();
    let [path, sign, marker] = bound.object_layers()[0].objects() else {
        panic!()
    };
    assert_eq!(bound.object_world_rect(path), ([6.0, 5.625], [16.0, 4.0]));
    assert_eq!(
        bound
            .object_world_polyline(path)
            .unwrap()
            .collect::<Vec<_>>(),
        [[-2.0, 3.625], [14.0, 3.625], [14.0, 7.625]]
    );
    assert!(bound.tile_object_sprite(path, 3).is_none());
    assert!(bound.object_world_polyline(sign).is_none());
    let sprite = bound.tile_object_sprite(sign, 3).unwrap();
    assert_eq!(sprite.region.texture(), signs);
    assert_eq!(sprite.region.origin(), PixelPoint { x: 15, y: 1 });
    assert_eq!(sprite.layer, 3);
    assert_eq!(bound.object_world_rect(sign), ([36.0, 11.25], [24.0, 12.0]));
    assert_eq!(sprite.position, [36.0, 11.25]);
    assert_eq!(sprite.size, [-12.0, 24.0]);
    assert_eq!(sprite.rotation_radians, std::f32::consts::FRAC_PI_2);
    let pin = bound.tile_object_sprite(marker, 0).unwrap();
    assert_eq!(pin.region.texture(), ground);
    assert_eq!(pin.position, [8.0, 4.0]);
    assert_eq!(pin.size, [16.0, 8.0]);
}

#[test]
fn nine_alignments_and_unspecified_preserve_the_anchor_under_resize() {
    for (name, x, y) in [
        ("topleft", 0.0, 0.0),
        ("top", 5.0, 0.0),
        ("topright", 10.0, 0.0),
        ("left", 0.0, 10.0),
        ("center", 5.0, 10.0),
        ("right", 10.0, 10.0),
        ("bottomleft", 0.0, 20.0),
        ("bottom", 5.0, 20.0),
        ("bottomright", 10.0, 20.0),
        ("unspecified", 0.0, 20.0),
    ] {
        let map = both(with_tileset(
            maps(
                r#"{"gid":2,"x":1.5,"y":-2.25,"width":10,"height":20}"#,
                r#"<object gid="2" x="1.5" y="-2.25" width="10" height="20"/>"#,
            ),
            &format!(r#""objectalignment":"{name}""#),
            &format!(r#"objectalignment="{name}""#),
        ));
        let object = &map.object_layers()[0].objects()[0];
        assert_eq!(object.position_px(), [1.5, -2.25]);
        assert_eq!(
            object.bounds_px(),
            ([1.5 - x, -2.25 - y], [10.0, 20.0]),
            "{name}"
        );
    }
}

#[test]
fn natural_dimensions_are_resolved_per_axis_and_aspect_fit_is_centered() {
    let map = both(with_tileset(
        maps(
            r#"{"gid":1,"width":0,"height":24},{"gid":1,"width":16,"height":0}"#,
            r#"<object gid="1" width="0" height="24"/><object gid="1" width="16" height="0"/>"#,
        ),
        r#""fillmode":"preserve-aspect-fit""#,
        r#"fillmode="preserve-aspect-fit""#,
    ));
    let [first, second] = map.object_layers()[0].objects() else {
        panic!()
    };
    assert_eq!(first.size_px(), [8.0, 24.0]);
    assert_eq!(first.bounds_px(), ([0.0, -20.0], [8.0, 16.0]));
    assert_eq!(second.size_px(), [16.0, 16.0]);
    assert_eq!(second.bounds_px(), ([4.0, -16.0], [8.0, 16.0]));
}

#[test]
fn all_flag_patterns_resolve_the_same_tile_and_clear_the_retained_hex_bit() {
    let mut textures = Assets::<Texture>::new();
    let texture = textures.insert(Texture::new(TextureSize::new(16, 16).unwrap()));
    for flags in 0..16_u32 {
        let raw = (flags << 28) | 2;
        let map = both(maps(
            &format!(r#"{{"gid":{raw}}}"#),
            &format!(r#"<object gid="{raw}"/>"#),
        ));
        let obj = &map.object_layers()[0].objects()[0];
        let Shape::Tile {
            gid,
            region_index,
            flip,
            ..
        } = obj.shape()
        else {
            panic!()
        };
        assert_eq!((*gid, *region_index), (2, 1));
        assert_eq!(flip.horizontal, flags & 8 != 0);
        assert_eq!(flip.vertical, flags & 4 != 0);
        assert_eq!(flip.diagonal, flags & 2 != 0);
        let dims = if flip.diagonal {
            [16.0, 8.0]
        } else {
            [8.0, 16.0]
        };
        assert_eq!(obj.bounds_px(), ([0.0, -dims[1]], dims));
        let bound = map
            .bind_texture_with_world_tile_size(texture, [16.0, 8.0])
            .unwrap();
        let tile = &bound.object_layers()[0].objects()[0];
        let draw = bound.tile_object_sprite(tile, 0).unwrap().to_draw();
        let h = if flags & 8 == 0 { 1.0 } else { -1.0 };
        let v = if flags & 4 == 0 { 1.0 } else { -1.0 };
        if flags & 2 == 0 {
            assert_eq!(draw.rotation_radians, 0.0);
            assert_eq!(draw.position, [8.0, -4.0]);
            assert_eq!(draw.size, [16.0 * h, 8.0 * v]);
        } else {
            assert_eq!(draw.rotation_radians, std::f32::consts::FRAC_PI_2);
            assert_eq!(draw.position, [16.0, -2.0]);
            assert_eq!(draw.size, [4.0 * v, -32.0 * h]);
        }
    }
}

#[test]
fn registry_preserves_typed_geometry_and_accounts_for_path_storage() {
    use yuyib_assets::ImporterRegistry;
    let mut registry = ImporterRegistry::default();
    yuyib_tiled::register_tiled_map_importer(&mut registry).unwrap();
    let mut costs = Vec::new();
    for count in [2, 12] {
        let json = (0..count)
            .map(|x| format!(r#"{{"x":{x},"y":2}}"#))
            .collect::<Vec<_>>()
            .join(",");
        let xml = (0..count)
            .map(|x| format!("{x},2"))
            .collect::<Vec<_>>()
            .join(" ");
        let docs = maps(
            &format!(r#"{{"gid":2147483650}},{{"polyline":[{json}]}}"#),
            &format!(r#"<object gid="2147483650"/><object><polyline points="{xml}"/></object>"#),
        );
        let mut prepared = Vec::new();
        for (uri, doc) in ["objects.tmj", "objects.tmx"].into_iter().zip(docs) {
            let result = registry
                .import(ImportSource::new(uri, doc.as_bytes()))
                .unwrap();
            let asset = result.into_prepared_asset(uri);
            assert_eq!(asset.metadata.dependencies, ["atlas.png"]);
            assert!(
                asset
                    .metadata
                    .importer_version
                    .as_deref()
                    .is_some_and(|v| v.starts_with("tiled.map@") && v.ends_with("+objects.1"))
            );
            prepared.push(asset);
        }
        assert_eq!(prepared[0].value, prepared[1].value);
        assert_eq!(
            prepared[0].metadata.cpu_bytes,
            prepared[1].metadata.cpu_bytes
        );
        let [tile, route] = prepared[0].value.object_layers()[0].objects() else {
            panic!()
        };
        assert!(
            matches!(tile.shape(), Shape::Tile { gid: 2, region_index:1, flip, .. } if flip.horizontal)
        );
        assert!(matches!(route.shape(), Shape::Polyline { points_px } if points_px.len()==count));
        costs.push(prepared[0].metadata.cpu_bytes.unwrap());
    }
    assert_eq!(
        costs[1] - costs[0],
        (10 * std::mem::size_of::<[f32; 2]>()) as u64
    );
}
