//! Public import, binary round trip, texture binding and the shared cook cache.

mod cache;
mod malformed;

use std::time::Duration;

use yuyib_2d::{PixelPoint, Texture, TextureSize};
use yuyib_assets::{AssetCooker, Assets, CookContext, ImportSource};
use yuyib_tiled::{
    BoundTiledMap2d, ExternalLdtkLevelBytes, ExternalTilesetBytes, ImportedTiledMap,
    LdtkProjectImporter, TiledMapImporter, TiledPropertyValue, TiledRegion,
    cook::{MAP_COOKER_ID, MapCooker, decode_map, encode_map},
};

const TMX: &[u8] = include_bytes!("../fixtures/objects/trail.tmx");
const TSX: &[u8] = include_bytes!("../fixtures/objects/signs.tsx");
const TMJ: &[u8] = include_bytes!("../fixtures/objects/trail.tmj");
const TSJ: &[u8] = include_bytes!("../fixtures/objects/signs.tsj");
const PROJECT: &[u8] = include_bytes!("../fixtures/cook/atlas.ldtk");
const LEVEL: &[u8] = include_bytes!("../fixtures/cook/Lab.ldtkl");
const WINDOW: &[u8] = include_bytes!("../fixtures/cook/window.tmj");
const REGION: TiledRegion = TiledRegion::new([-2, -1], [3, 2]);

fn tiled(source: &[u8], uri: &str, doc: &[u8]) -> ImportedTiledMap {
    TiledMapImporter::default()
        .import_map_with_external_tilesets(
            ImportSource::new("trail", source),
            &[ExternalTilesetBytes::new(uri, doc)],
        )
        .unwrap()
        .asset
}

fn window() -> ImportedTiledMap {
    TiledMapImporter::default()
        .import_region(ImportSource::new("window.tmj", WINDOW), REGION)
        .unwrap()
        .asset
}

fn ldtk() -> ImportedTiledMap {
    LdtkProjectImporter::default()
        .import_project_with_external_levels(
            ImportSource::new("atlas.ldtk", PROJECT),
            Some("Lab"),
            &[ExternalLdtkLevelBytes::new("Lab.ldtkl", LEVEL)],
        )
        .unwrap()
        .asset
}

#[test]
fn shipped_v1_maps_match_the_original_documents() {
    let source = [
        tiled(TMX, "signs.tsx", TSX),
        tiled(TMJ, "signs.tsj", TSJ),
        ldtk(),
        window(),
    ];
    let entries =
        yuyib_assets::decode_ypack(include_bytes!("../fixtures/cooked-v1/maps.ypack")).unwrap();
    assert_eq!(entries.len(), source.len());
    for (entry, expected) in entries.iter().zip(source) {
        let map = yuyib_tiled::cook::decode_artifact(&entry.artifact).unwrap();
        assert_eq!(map, expected);
    }
}

fn roundtrip(map: &ImportedTiledMap) -> BoundTiledMap2d {
    let bytes = encode_map(map).unwrap();
    let cooker = MapCooker::default();
    assert_eq!(cooker.identity().id, MAP_COOKER_ID);
    assert_eq!(bytes, cooker.cook(map, &CookContext::default()).unwrap());
    assert_eq!(&bytes[..4], b"YMAP");
    let restored = decode_map(&bytes).unwrap();
    assert_eq!(&restored, map);
    assert_eq!(encode_map(&restored).unwrap(), bytes);

    let mut textures = Assets::<Texture>::new();
    let handles: Vec<_> = map
        .tilesets()
        .iter()
        .map(|atlas| {
            let [w, h] = atlas.image_pixel_size();
            (
                atlas.image_uri(),
                textures.insert(Texture::new(TextureSize::new(w, h).unwrap())),
            )
        })
        .collect();
    let bind = |m: ImportedTiledMap| {
        m.bind_textures_with_world_tile_size(&handles, [16., 8.])
            .unwrap()
    };
    let bound = bind(restored);
    assert_eq!(bound, bind(map.clone()));
    bound
}

#[test]
fn tmx_and_json_produce_identical_bytes_and_bound_geometry() {
    let map = tiled(TMX, "signs.tsx", TSX);
    let json = tiled(TMJ, "signs.tsj", TSJ);
    assert_eq!(encode_map(&map).unwrap(), encode_map(&json).unwrap());
    let bound = roundtrip(&map);
    assert_eq!(bound.visual_layers(), ["floor", "canopy"]);
    let markers = &bound.object_layers()[0];
    assert_eq!(markers.visual_layers_before(), 1);
    assert_eq!(markers.parallax(), [0.5, 0.75]);
    let path: Vec<_> = bound
        .object_world_polyline(&markers.objects()[0])
        .unwrap()
        .collect();
    assert_eq!(path, [[-2., 3.625], [14., 3.625], [14., 7.625]]);
    let draw = bound
        .tile_object_sprite(&markers.objects()[1], 2)
        .unwrap()
        .to_draw();
    assert_eq!(draw.region.origin(), PixelPoint { x: 15, y: 1 });
    assert_eq!(draw.position, [36., 11.25]);
    assert_eq!(draw.size, [-12., 24.]);
    assert_eq!(draw.rotation_radians, std::f32::consts::FRAC_PI_2);
}

#[test]
fn signed_origin_flips_masks_visibility_and_animations_survive() {
    let map = window();
    let bound = roundtrip(&map);
    assert_eq!(bound.tile_origin(), [-2, -1]);
    assert_eq!(
        bound.collision().solid(),
        [false, true, false, false, false, false]
    );
    let flip = bound.tile_map().flips()[0];
    assert!(flip.horizontal && flip.vertical && flip.diagonal);
    let frames = bound.tile_map().region_animations()[0].frames();
    assert_eq!(frames[0].region_index, 1);
    assert_eq!(frames[0].duration, Duration::from_millis(75));
    assert_eq!(frames[1].region_index, 0);
    assert_eq!(frames[1].duration, Duration::from_millis(150));
    let groups = bound.object_layers();
    assert_eq!(groups[0].objects().len(), 3);
    assert_eq!(groups[0].objects()[0].position_px(), [6.5, 4.]);
    assert!(!groups[0].objects()[1].visible());
    assert!(!groups[1].visible());
    assert!(!groups[1].objects()[0].visible());
}

#[test]
fn ldtk_levels_preserve_atlas_spacing_order_offsets_int_grid_and_fields() {
    let first = LdtkProjectImporter::default()
        .import_project(ImportSource::new("atlas.ldtk", PROJECT), None)
        .unwrap()
        .asset;
    assert_eq!(roundtrip(&first).tile_map().grid(), [1, 1]);
    let lab = ldtk();
    assert_eq!(lab.visual_layers()[1].cells()[3], Some(3));
    let bound = roundtrip(&lab);
    assert_eq!(bound.visual_layers(), ["Base", "Top"]);
    assert_eq!(bound.tile_maps()[1].position, [-6., 5.]);
    assert_eq!(
        bound.tile_map().regions()[1].origin(),
        PixelPoint { x: 11, y: 1 }
    );
    assert_eq!(bound.collision().solid(), [false, true, true, false]);
    let label = &bound.object_layers()[0].objects()[0];
    assert_eq!(label.property("text").unwrap().as_str(), Some("Север\0 №2"));
    assert_eq!(
        label.property("enabled"),
        Some(&TiledPropertyValue::Bool(true))
    );
    assert_eq!(
        label.property("weight"),
        Some(&TiledPropertyValue::Number(-0.125))
    );
}

#[test]
fn schema_one_fingerprints() {
    // Pin standalone wire bytes across builds, including all six object shapes.
    let hashes = [tiled(TMJ, "signs.tsj", TSJ), ldtk(), window()]
        .map(|map| yuyib_assets::content_hash_blake3(&encode_map(&map).unwrap()));
    assert_eq!(
        hashes,
        [
            "blake3:7a0d6e33d609c13aab260a4141a01be5cfa782440a6b9f38fbd1cf0a651e8874",
            "blake3:0f5e176cc6473994fb87d3e772dee0e1dbb6c5485e3ed001c72a41413204c59d",
            "blake3:a1b8c2be92781fb846092cc36023316bbad9b875be7c531a29e5c4117571712b",
        ]
    );
}

// For one to eight cells the collision mask still occupies one byte.
#[test]
fn atlas_boundaries_use_the_smallest_lossless_cell_width() {
    use yuyib_game_2d::TileFlip2d;
    use yuyib_tiled::{ImportedTiledTileset2d, ImportedTiledVisualLayer2d};

    for (count, width) in [(31, 1), (32, 2), (8191, 2), (8192, 4), (262_144, 4)] {
        let atlas = ImportedTiledTileset2d::new(
            "x",
            [count, 1],
            (0..count).map(|x| PixelPoint { x, y: 0 }).collect(),
            TextureSize::new(1, 1).unwrap(),
            0,
        );
        let build = |area: usize| {
            let flips = (0..area)
                .map(|i| TileFlip2d::from_tiled_gid_flags((i as u32) << 29))
                .collect();
            let layer =
                ImportedTiledVisualLayer2d::new("max", vec![Some(count - 1); area], flips).unwrap();
            let map = ImportedTiledMap::assemble(
                [area as u32, 1],
                [1, 1],
                vec![atlas.clone()],
                vec![layer],
                vec![true; area],
                vec![],
            )
            .unwrap();
            let bytes = encode_map(&map).unwrap();
            assert_eq!(decode_map(&bytes).unwrap(), map);
            bytes.len()
        };
        assert_eq!(build(8) - build(1), 7 * width);
    }
}
