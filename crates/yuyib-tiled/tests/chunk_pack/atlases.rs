//! Runtime checks depend only on the prepared `YPack`. Import fixtures live in source.

mod invalid;
#[cfg(feature = "source-import")]
mod source;

use super::{ATLAS_PACK, Meter, PACK, PAGE};
use std::{cell::Cell, io::Cursor};
use yuyib_2d::{PixelPoint, Texture, TextureSize};
use yuyib_assets::{Assets, YPackDecodeLimits, YPackEntry, decode_ypack_with_limits};
use yuyib_tiled::{
    TiledBindError, TiledRegion,
    cook::{
        MapCookError,
        chunks::{
            ChunkAtlasLimits, ChunkError, ChunkLimits, ChunkMap, MULTI_ATLAS_DIRECTORY_SCHEMA,
        },
    },
};

pub(super) const MULTI: &[u8] = include_bytes!("../fixtures/cooked-v1/chunks-atlases.ypack");
pub(super) const VIEW: TiledRegion = TiledRegion::new([-2, -1], [4, 2]);
const EXACT: ChunkAtlasLimits = ChunkAtlasLimits {
    max_images: 2,
    max_png_bytes: 132 + 119,
    max_pixels: 10 * 19 + 16 * 8,
};

fn entries() -> Vec<YPackEntry> {
    decode_ypack_with_limits(
        MULTI,
        YPackDecodeLimits {
            max_index_bytes: 8192,
            max_entries: 8,
            max_artifact_bytes: 8192,
        },
    )
    .unwrap()
}

#[test]
fn canonical_image_order_binds_two_different_grids_in_tileset_order() {
    let artifacts = entries();
    assert_eq!(
        artifacts[1].artifact.manifest.key.schema_version,
        MULTI_ATLAS_DIRECTORY_SCHEMA
    );
    assert_eq!(&artifacts[1].artifact.bytes[83..89], [2, 2, 1, 0, 3, 1]);
    let mut reader =
        ChunkMap::open_with_atlas_limits(Cursor::new(MULTI), ChunkLimits::default(), EXACT)
            .unwrap();
    assert!(reader.atlas().is_none());
    assert!(reader.take_atlas().is_none());
    let original = reader.atlases().unwrap().images()[1].png.as_ptr();
    let images = reader.take_atlases().unwrap();
    assert!(reader.take_atlases().is_none());
    assert_eq!(images.images().len(), 2);
    assert_eq!(images.get("wide.png").unwrap().png.as_ptr(), original);
    assert_eq!(
        images.get("wide.png").unwrap().png,
        artifacts[3].artifact.bytes
    );
    assert_eq!(
        images.get("tall.png").unwrap().png,
        artifacts[2].artifact.bytes
    );
    assert!(images.get("TALL.PNG").is_none());
    let mut textures = Assets::new();
    let tall = textures.insert(Texture::new(TextureSize::new(10, 19).unwrap()));
    let wide = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    assert!(matches!(
        images.texture_bindings(&[tall]),
        Err(TiledBindError::TextureCount {
            expected: 2,
            actual: 1
        })
    ));
    let bindings = images.texture_bindings(&[tall, wide]).unwrap();
    assert_eq!(bindings, [("wide.png", wide), ("tall.png", tall)]);
    let map = reader.load(VIEW).unwrap().map;
    assert_eq!(map.tile_origin(), VIEW.origin);
    assert_eq!(map.cells(), [0, 2, 1, 3, 2, 0, 3, 1].map(Some));
    assert_eq!(
        map.solid(),
        [false, true, false, true, false, false, true, false]
    );
    let bound = map
        .bind_textures_with_world_tile_size(&bindings, [8.; 2])
        .unwrap();
    let layer = bound.tile_map();
    let regions = layer.regions();
    assert_eq!(regions.len(), 4);
    for (i, (handle, x, y)) in [(wide, 0, 0), (wide, 8, 0), (tall, 1, 1), (tall, 1, 10)]
        .into_iter()
        .enumerate()
    {
        assert_eq!(regions[i].texture(), handle);
        assert_eq!(regions[i].origin(), PixelPoint { x, y });
        assert_eq!(regions[i].size(), TextureSize::new(8, 8).unwrap());
    }
    let flips = layer.flips();
    assert!(flips[2].horizontal && flips[3].vertical && flips[3].diagonal);
    assert!(flips[5].horizontal && flips[5].vertical && flips[5].diagonal);
}

#[test]
fn a_zero_cache_repeats_page_io_only_and_budgets_are_inclusive() {
    let read = Cell::new(0);
    let fail = Cell::new(u64::MAX);
    let input = || Meter {
        source: Cursor::new(MULTI),
        read: &read,
        fail_at: &fail,
    };
    let limits = ChunkLimits {
        max_chunks: 4,
        cache_bytes: 0,
        ..ChunkLimits::default()
    };
    let mut map = ChunkMap::open_with_atlas_limits(input(), limits, EXACT).unwrap();
    let opened = MULTI.len() - 4 * PAGE;
    assert_eq!(read.replace(0), opened);
    for _ in 0..3 {
        let frame = map.load(VIEW).unwrap();
        assert_eq!(frame.stats.read_bytes, 4 * PAGE);
        assert_eq!(read.replace(0), 4 * PAGE);
        assert_eq!(map.cache_bytes(), 0);
        assert_eq!(map.atlases().unwrap().images().len(), 2);
    }
    map.verify_all().unwrap();
    assert_eq!(read.replace(0), 4 * PAGE);
    // Any PNG read would fail. Each error must come from an earlier limit.
    fail.set((opened - EXACT.max_png_bytes) as u64);
    for (budget, field, actual) in [
        (
            ChunkAtlasLimits {
                max_pixels: 317,
                ..EXACT
            },
            "atlas pixels",
            318,
        ),
        (
            ChunkAtlasLimits {
                max_images: 1,
                ..EXACT
            },
            "PNG count",
            2,
        ),
        (
            ChunkAtlasLimits {
                max_png_bytes: 250,
                ..EXACT
            },
            "total PNG bytes",
            251,
        ),
    ] {
        let error = ChunkMap::open_with_atlas_limits(input(), limits, budget);
        assert!(matches!(
            error,
            Err(ChunkError::Map(MapCookError::Limit { field: name, actual: n, limit }))
                if name == field && n == actual && limit + 1 == n
        ));
        assert!(read.replace(0) <= opened - EXACT.max_png_bytes);
    }
    assert!(ChunkMap::open_with_png_limit(input(), limits, 250).is_err());
    assert!(matches!(
        ChunkMap::open_with_atlas_limits(input(), limits, EXACT),
        Err(ChunkError::Io(_))
    ));
}

#[test]
fn original_one_image_access_and_new_set_access_share_one_buffer() {
    let empty = ChunkMap::open(Cursor::new(PACK)).unwrap();
    assert!(empty.atlases().is_none());
    let mut single = ChunkMap::open(Cursor::new(ATLAS_PACK)).unwrap();
    let ptr = single.atlas().unwrap().png.as_ptr();
    let set = single.take_atlases().unwrap();
    assert_eq!(set.images().len(), 1);
    assert_eq!(set.get("atlas.png").unwrap().png.as_ptr(), ptr);
    assert!(single.take_atlas().is_none());
    let budget = ChunkAtlasLimits {
        max_pixels: 127,
        ..EXACT
    };
    assert!(matches!(
        ChunkMap::open_with_atlas_limits(Cursor::new(ATLAS_PACK), ChunkLimits::default(), budget),
        Err(ChunkError::Map(MapCookError::Limit {
            field: "atlas pixels",
            actual: 128,
            ..
        }))
    ));
}
