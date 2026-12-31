//! The runtime tests read only self-contained `YPack` fixtures.

mod malformed;
#[cfg(feature = "source-import")]
mod source;

use yuyib_2d::{PixelPoint, Texture, TextureSize};
use yuyib_assets::{Assets, YPackEntry, decode_ypack, encode_ypack};
use yuyib_game_2d::TileNavGrid2d;
use yuyib_tiled::{
    TiledBindError,
    cook::{
        MapCookError,
        atlas::{
            AtlasLimits, AtlasPackLimits, MAX_ATLASES_INDEX_BYTES, MAX_ATLASES_PACK_BYTES,
            MultiAtlasMap, decode_atlas_pack, decode_atlases_pack, decode_atlases_pack_with_limits,
        },
    },
};

const PACK: &[u8] = include_bytes!("../fixtures/cooked-v1/finite.ypack");
const PLAN: &[u8] = include_bytes!("../fixtures/cooked-v1/plan.ypack");

fn entries() -> Vec<YPackEntry> {
    decode_ypack(PACK).unwrap()
}

fn expect_limit(result: Result<MultiAtlasMap, MapCookError>, field: &str, value: usize) {
    let error = result.unwrap_err();
    assert!(
        matches!(error, MapCookError::Limit { field: name, actual, limit }
        if field == name && actual == value && limit == value - 1),
        "expected the {field} limit, got {error:?}"
    );
}

#[test]
fn memory_reader_keeps_gid_order_margin_flips_and_navigation() {
    let MultiAtlasMap { map, atlases } = decode_atlases_pack(PACK).unwrap();
    assert_eq!(map.grid(), [4, 2]);
    assert_eq!(map.cells(), [0, 2, 1, 3, 2, 0, 3, 1].map(Some));
    assert_eq!(
        map.solid(),
        [false, true, false, true, false, false, true, false]
    );
    assert_eq!(atlases.images().len(), 2);
    assert_eq!(atlases.image_index(0), Some(1));
    assert_eq!(atlases.image_index(1), Some(0));
    assert_eq!(atlases.image_index(2), None);
    assert_eq!(atlases.image_index(usize::MAX), None);
    let [tall, wide] = atlases.images() else {
        panic!("two embedded PNG records")
    };
    assert_eq!(tall.image_pixel_size, [10, 19]);
    assert_eq!(wide.image_pixel_size, [16, 8]);
    assert_eq!(atlases.get("wide.png"), Some(wide));
    assert_eq!(atlases.get("tall.png"), Some(tall));
    assert!(atlases.get("horizontal.tsx").is_none());
    assert_eq!(tall.png, entries()[1].artifact.bytes);
    assert_eq!(wide.png, entries()[2].artifact.bytes);
    let mut textures = Assets::new();
    let tall = textures.insert(Texture::new(TextureSize::new(10, 19).unwrap()));
    let wide = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    assert!(matches!(
        atlases.texture_bindings(&[tall]),
        Err(TiledBindError::TextureCount {
            expected: 2,
            actual: 1
        })
    ));
    let bindings = atlases.texture_bindings(&[tall, wide]).unwrap();
    assert_eq!(bindings, [("wide.png", wide), ("tall.png", tall)]);
    let bound = map
        .bind_textures_with_world_tile_size(&bindings, [8.; 2])
        .unwrap();
    let layer = bound.tile_map();
    for (i, (handle, x, y)) in [(wide, 0, 0), (wide, 8, 0), (tall, 1, 1), (tall, 1, 10)]
        .into_iter()
        .enumerate()
    {
        let region = &layer.regions()[i];
        assert_eq!(region.texture(), handle);
        assert_eq!(region.origin(), PixelPoint { x, y });
        assert_eq!(region.size(), TextureSize::new(8, 8).unwrap());
    }
    let flips: Vec<_> = layer
        .flips()
        .iter()
        .map(|f| u8::from(f.horizontal) * 4 + u8::from(f.vertical) * 2 + u8::from(f.diagonal))
        .collect();
    assert_eq!(flips, [0, 0, 4, 3, 2, 7, 0, 0]);
    let nav = TileNavGrid2d::from_collision(layer.grid(), bound.collision()).unwrap();
    assert!(nav.find_path([0, 0], [1, 1]).is_some());
    assert!(nav.find_path([0, 0], [3, 1]).is_none());
}

#[test]
fn older_single_atlas_and_permuted_record_orders_are_supported() {
    let single = decode_atlas_pack(PLAN).unwrap();
    let mut pair = decode_ypack(PLAN).unwrap();
    pair.reverse();
    for bytes in [PLAN, &encode_ypack(&pair).unwrap()] {
        let decoded = decode_atlases_pack(bytes).unwrap();
        assert_eq!(decoded.map, single.map);
        assert_eq!(decoded.atlases.images().len(), 1);
        assert_eq!(decoded.atlases.image_index(0), Some(0));
        assert_eq!(decoded.atlases.images()[0].png, single.png);
    }
    assert!(decode_atlas_pack(PACK).is_err());
    let expected = decode_atlases_pack(PACK).unwrap();
    let mut reordered = entries();
    for _ in 0..3 {
        reordered.rotate_left(1);
        let decoded = decode_atlases_pack(&encode_ypack(&reordered).unwrap()).unwrap();
        assert_eq!(decoded.map, expected.map);
        assert_eq!(decoded.atlases, expected.atlases);
    }
}

#[test]
fn independent_file_map_cell_image_and_pixel_limits_are_inclusive() {
    let index = u32::from_le_bytes(PACK[8..12].try_into().unwrap()) as usize;
    let ymap = entries()[0].artifact.bytes.len();
    let exact = AtlasPackLimits {
        max_pack_bytes: PACK.len(),
        max_index_bytes: index,
        max_map_bytes: ymap,
        max_visual_cells: 8,
        atlases: AtlasLimits {
            max_images: 2,
            max_png_bytes: 251,
            max_pixels: 318,
        },
    };
    decode_atlases_pack_with_limits(PACK, exact).unwrap();
    for (name, value, limits) in [
        (
            "atlas pack bytes",
            PACK.len(),
            AtlasPackLimits {
                max_pack_bytes: PACK.len() - 1,
                ..exact
            },
        ),
        (
            "pack index bytes",
            index,
            AtlasPackLimits {
                max_index_bytes: index - 1,
                ..exact
            },
        ),
        (
            "YMAP bytes",
            ymap,
            AtlasPackLimits {
                max_map_bytes: ymap - 1,
                ..exact
            },
        ),
        (
            "visual cells",
            8,
            AtlasPackLimits {
                max_visual_cells: 7,
                ..exact
            },
        ),
    ] {
        expect_limit(decode_atlases_pack_with_limits(PACK, limits), name, value);
    }
    for (name, value, atlases) in [
        (
            "PNG count",
            2,
            AtlasLimits {
                max_images: 1,
                ..exact.atlases
            },
        ),
        (
            "total PNG bytes",
            251,
            AtlasLimits {
                max_png_bytes: 250,
                ..exact.atlases
            },
        ),
        (
            "atlas pixels",
            318,
            AtlasLimits {
                max_pixels: 317,
                ..exact.atlases
            },
        ),
    ] {
        expect_limit(
            decode_atlases_pack_with_limits(PACK, AtlasPackLimits { atlases, ..exact }),
            name,
            value,
        );
    }
    assert!(PACK.len() <= MAX_ATLASES_PACK_BYTES);
}
