//! Seekable cooked maps with and without source importers.

mod atlas;
mod atlases;
mod edits;
mod integrity;
#[cfg(feature = "source-import")]
mod scale;
#[cfg(feature = "source-import")]
mod source;
mod stream;

use std::{
    cell::Cell,
    io::{self, Cursor, Read, Seek, SeekFrom},
};

use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::{Assets, YPackDecodeLimits, YPackEntry, decode_ypack_with_limits};
use yuyib_game_2d::TileNavGrid2d;
use yuyib_tiled::{
    TiledRegion,
    cook::{
        MapCookError,
        chunks::{ChunkError, ChunkLimits, ChunkMap, MAX_CACHE_BYTES, MAX_WINDOW_SIDE},
        decode_artifact,
    },
};

const PACK: &[u8] = include_bytes!("../fixtures/cooked-v1/chunks.ypack");
const ATLAS_PACK: &[u8] = include_bytes!("../fixtures/cooked-v1/chunks-atlas.ypack");
const PAGE: usize = 128 + 1 + 32 * 32;
const BOTH: TiledRegion = TiledRegion::new([-2, -1], [3, 1]);
const LEFT: TiledRegion = TiledRegion::new([-2, -1], [2, 1]);
const RIGHT: TiledRegion = TiledRegion::new([0, -1], [1, 1]);

fn entries() -> Vec<YPackEntry> {
    decode_ypack_with_limits(
        PACK,
        YPackDecodeLimits {
            max_index_bytes: 4096,
            max_entries: 4,
            max_artifact_bytes: 4096,
        },
    )
    .unwrap()
}

struct Meter<'a> {
    source: Cursor<&'a [u8]>,
    read: &'a Cell<usize>,
    fail_at: &'a Cell<u64>,
}

impl Read for Meter<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.source.position() >= self.fail_at.get() {
            return Err(io::Error::other("test read failure"));
        }
        let count = self.source.read(buf)?;
        self.read.set(self.read.get() + count);
        Ok(count)
    }
}

impl Seek for Meter<'_> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.source.seek(pos)
    }
}

#[test]
fn ypack_v1_template_bindings_collision_and_navigation_without_sources() {
    let records = entries();
    assert_eq!(records.len(), 4);
    let template = decode_artifact(&records[0].artifact).unwrap();
    assert_eq!(template.grid(), [1, 1]);
    assert_eq!(template.cells(), [None]);
    assert_eq!(template.tile_animations().len(), 1);
    let mut reader = ChunkMap::open(Cursor::new(PACK)).unwrap();
    assert_eq!(reader.manifest(), &records[0].artifact.manifest);
    assert_eq!(reader.manifest().dependencies, ["atlas.png"]);
    assert_eq!(reader.tile_pixel_size(), [8, 8]);
    assert_eq!(reader.chunk_count(), 2);
    let frame = reader.load_camera([-4., -4.], [24., 8.], [8.; 2]).unwrap();
    let map = frame.map;
    assert_eq!(map.tile_origin(), [-2, -1]);
    assert_eq!(map.cells(), [Some(0), None, Some(1)]);
    assert_eq!(map.solid(), [false, true, false]);
    let flip = map.flips()[0];
    assert!(flip.horizontal && flip.vertical && flip.diagonal);
    assert_eq!(map.tile_animations(), template.tile_animations());
    let objects = map.object_layers()[0].objects();
    assert_eq!(objects[0].name(), "pin");
    assert_eq!(objects[0].position_px(), [6.5, 4.0]);
    assert!(!objects[1].visible());
    let mut textures = Assets::new();
    let handle = textures.insert(Texture::new(TextureSize::new(16, 8).unwrap()));
    let bound = map.bind_texture(handle).unwrap();
    assert_eq!(bound.tile_origin(), BOTH.origin);
    let grid = TileNavGrid2d::from_collision(bound.tile_map().grid(), bound.collision()).unwrap();
    assert!(grid.find_path([0, 0], [2, 0]).is_none());
}

#[test]
fn reads_only_requested_data_and_reuses_it_across_an_empty_gap() {
    let read = Cell::new(0);
    let fail_at = Cell::new(u64::MAX);
    let mut reader = ChunkMap::open(Meter {
        source: Cursor::new(PACK),
        read: &read,
        fail_at: &fail_at,
    })
    .unwrap();
    assert_eq!(read.replace(0), PACK.len() - 2 * PAGE);
    let left = reader.load(LEFT).unwrap();
    assert_eq!(left.stats.read_bytes, PAGE);
    assert_eq!(read.replace(0), PAGE);
    let empty = reader
        .load(TiledRegion::new([-1_000_000, 1_000_000], [64; 2]))
        .unwrap();
    assert_eq!(empty.stats.active_chunks, 0);
    assert!(empty.map.cells().iter().all(Option::is_none));
    assert!(empty.map.solid().iter().all(|&b| !b));
    assert!(
        empty
            .map
            .object_layers()
            .iter()
            .all(|l| l.objects().is_empty())
    );
    fail_at.set(0);
    let hit = reader.load(LEFT).unwrap();
    assert_eq!(hit.map, left.map);
    assert_eq!((hit.stats.cache_hits, hit.stats.read_chunks), (1, 0));
    assert_eq!(read.get(), 0);
    assert!(matches!(reader.load(BOTH), Err(ChunkError::Io(_))));
    assert_eq!(reader.cache_bytes(), PAGE);
    fail_at.set(u64::MAX);
    let both = reader.load(BOTH).unwrap();
    assert_eq!((both.stats.cache_hits, both.stats.read_chunks), (1, 1));
    assert_eq!(read.replace(0), PAGE);
    reader.verify_all().unwrap();
    assert_eq!(read.get(), 2 * PAGE);
    assert_eq!(reader.cache_bytes(), 2 * PAGE);
}

#[test]
fn eviction_respects_exact_byte_limit_and_consumes_hits_before_misses() {
    for budget in [0, PAGE - 1, PAGE, 2 * PAGE] {
        let limits = ChunkLimits {
            cache_bytes: budget,
            ..Default::default()
        };
        let mut reader = ChunkMap::open_with_limits(Cursor::new(PACK), limits).unwrap();
        let right = reader.load(RIGHT).unwrap();
        assert_eq!(right.stats.read_bytes, PAGE);
        let both = reader.load(BOTH).unwrap();
        assert_eq!(both.stats.cache_hits, usize::from(budget >= PAGE));
        assert_eq!(both.stats.evictions, usize::from(budget == PAGE));
        assert_eq!(both.stats.cached_chunks, budget / PAGE);
        assert_eq!(both.stats.cache_bytes, budget / PAGE * PAGE);
        let left = reader.load(LEFT).unwrap();
        assert_eq!(left.stats.cache_hits, usize::from(budget >= PAGE));
        assert_eq!(left.map.cells(), [Some(0), None]);
        assert!(reader.cache_bytes() <= budget);
    }
}

#[test]
fn invalid_limits_and_windows_do_not_change_a_previous_result() {
    let index = u32::from_le_bytes(PACK[8..12].try_into().unwrap()) as usize;
    let limits = ChunkLimits {
        max_pack_bytes: PACK.len(),
        max_index_bytes: index,
        max_chunks: 2,
        max_window_cells: 3,
        cache_bytes: MAX_CACHE_BYTES,
    };
    for (limits, expected) in [
        (
            ChunkLimits {
                max_pack_bytes: PACK.len() - 1,
                ..limits
            },
            "chunk pack bytes",
        ),
        (
            ChunkLimits {
                max_index_bytes: index - 1,
                ..limits
            },
            "chunk index bytes",
        ),
        (
            ChunkLimits {
                max_chunks: 1,
                ..limits
            },
            "chunk count",
        ),
        (
            ChunkLimits {
                cache_bytes: MAX_CACHE_BYTES + 1,
                ..limits
            },
            "chunk cache bytes",
        ),
    ] {
        assert!(
            matches!(ChunkMap::open_with_limits(Cursor::new(PACK), limits),
            Err(ChunkError::Map(MapCookError::Limit {field, ..})) if field == expected)
        );
    }
    let mut reader = ChunkMap::open_with_limits(Cursor::new(PACK), limits).unwrap();
    let first = reader.load(BOTH).unwrap();
    for window in [
        TiledRegion::new([i32::MAX, 0], [2, 1]),
        TiledRegion::new([0, i32::MAX], [1, 2]),
        TiledRegion::new([0; 2], [0, 1]),
        TiledRegion::new([0; 2], [1, MAX_WINDOW_SIDE + 1]),
        TiledRegion::new([0; 2], [2; 2]),
    ] {
        assert!(reader.load(window).is_err());
    }
    for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
        assert!(reader.load_camera([0.; 2], [bad, 1.], [1.; 2]).is_err());
        assert!(reader.load_camera([0.; 2], [1.; 2], [1., bad]).is_err());
    }
    assert!(
        reader
            .load_camera([f64::MAX, 0.], [1.; 2], [1.; 2])
            .is_err()
    );
    let again = reader.load(BOTH).unwrap();
    assert_eq!(first.map, again.map);
    assert_eq!(again.stats.cache_hits, 2);
}
