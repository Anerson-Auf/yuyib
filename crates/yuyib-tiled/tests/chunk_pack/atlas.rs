//! The standard `YPack` decoder sees each artifact. The window reader only loads
//! the three metadata records until a camera requests a page.

mod invalid;
#[cfg(feature = "source-import")]
mod source;

use super::{ATLAS_PACK, BOTH, LEFT, MapCookError, Meter, PACK, PAGE, RIGHT};
use std::{cell::Cell, io::Cursor};
use yuyib_assets::{YPackDecodeLimits, YPackEntry, decode_ypack_with_limits};
use yuyib_tiled::cook::{
    atlas::decode_atlas_pack,
    chunks::{ATLAS_DIRECTORY_SCHEMA, CHUNK_SCHEMA, ChunkError, ChunkLimits, ChunkMap},
};

fn records() -> Vec<YPackEntry> {
    decode_ypack_with_limits(
        ATLAS_PACK,
        YPackDecodeLimits {
            max_index_bytes: 4096,
            max_entries: 5,
            max_artifact_bytes: 4096,
        },
    )
    .unwrap()
}

#[test]
fn explicit_atlas_directory_and_ordinary_chunks_are_both_seekable() {
    let entries = records();
    let schema = |i: usize| entries[i].artifact.manifest.key.schema_version;
    assert_eq!(
        [schema(1), schema(3), schema(4)],
        [ATLAS_DIRECTORY_SCHEMA, CHUNK_SCHEMA, CHUNK_SCHEMA]
    );
    assert_eq!(
        entries[2].artifact.manifest.key.cooker_id,
        "yuyib.tiled.atlas"
    );
    assert!(decode_atlas_pack(ATLAS_PACK).is_err());

    let mut plain =
        ChunkMap::open_with_png_limit(Cursor::new(PACK), ChunkLimits::default(), 0).unwrap();
    assert!(plain.atlas().is_none());
    let mut reader = ChunkMap::open(Cursor::new(ATLAS_PACK)).unwrap();
    assert_eq!(reader.manifest().dependencies, ["atlas.png"]);
    assert_eq!(reader.chunk_count(), 2);
    assert_eq!(reader.cache_bytes(), 0);
    let allocation = reader.atlas().unwrap().png.as_ptr();
    let image = reader.take_atlas().unwrap();
    assert_eq!(image.png.as_ptr(), allocation);
    assert_eq!(image.png, entries[2].artifact.bytes);
    assert_eq!(image.image_uri, "atlas.png");
    assert_eq!(image.image_pixel_size, [16, 8]);
    assert!(reader.take_atlas().is_none());
    for window in [LEFT, BOTH, RIGHT, BOTH] {
        let expected = plain.load(window).unwrap();
        let actual = reader.load(window).unwrap();
        assert_eq!(actual.map, expected.map);
        assert_eq!(actual.stats, expected.stats);
    }
    reader.verify_all().unwrap();
    assert!(reader.into_stream().atlas().is_none());
}

#[test]
fn png_budget_is_independent_of_pages_cache_index_and_whole_file() {
    let header = 12 + u32::from_le_bytes(ATLAS_PACK[8..12].try_into().unwrap()) as usize;
    let png = records()[2].artifact.bytes.len();
    let exact = ChunkLimits {
        max_pack_bytes: ATLAS_PACK.len(),
        max_index_bytes: header - 12,
        max_chunks: 2,
        max_window_cells: 3,
        cache_bytes: 0,
    };
    let count = Cell::new(0);
    let stop = Cell::new(u64::MAX);
    let open = |limits, max| {
        ChunkMap::open_with_png_limit(
            Meter {
                source: Cursor::new(ATLAS_PACK),
                read: &count,
                fail_at: &stop,
            },
            limits,
            max,
        )
    };
    let mut reader = open(exact, png).unwrap();
    assert_eq!(count.replace(0), ATLAS_PACK.len() - 2 * PAGE);
    for _ in 0..3 {
        let frame = reader.load(BOTH).unwrap();
        assert_eq!(count.replace(0), 2 * PAGE);
        assert_eq!(frame.stats.cache_bytes, 0);
        assert_eq!(reader.atlas().unwrap().png.len(), png);
    }

    // Reading even the first byte of a payload would produce an I/O error.
    stop.set(header as u64);
    for (limits, budget, field, actual) in [
        (exact, png - 1, "PNG bytes", png),
        (
            ChunkLimits {
                max_chunks: 1,
                ..exact
            },
            png,
            "chunk count",
            2,
        ),
        (
            ChunkLimits {
                max_pack_bytes: ATLAS_PACK.len() - 1,
                ..exact
            },
            png,
            "chunk pack bytes",
            ATLAS_PACK.len(),
        ),
        (
            ChunkLimits {
                max_index_bytes: header - 13,
                ..exact
            },
            png,
            "chunk index bytes",
            header - 12,
        ),
    ] {
        assert!(matches!(
            open(limits, budget),
            Err(ChunkError::Map(MapCookError::Limit { field: label, actual: n, limit }))
                if label == field && n == actual && limit + 1 == actual
        ));
        assert!(count.replace(0) <= header);
    }
    stop.set((ATLAS_PACK.len() - 2 * PAGE - png) as u64);
    assert!(matches!(open(exact, png), Err(ChunkError::Io(_))));
    stop.set((ATLAS_PACK.len() - 2 * PAGE) as u64);
    let mut reader = open(exact, png).unwrap();
    assert!(reader.take_atlas().is_some());
    assert!(reader.load(LEFT).is_err());
    assert_eq!(reader.cache_bytes(), 0);
}

#[test]
fn corrupt_unvisited_page_is_lazy_but_an_atlas_failure_stops_open() {
    let mut bad = ATLAS_PACK.to_vec();
    *bad.last_mut().unwrap() ^= 1;
    let mut reader = ChunkMap::open(Cursor::new(bad)).unwrap();
    reader.load(LEFT).unwrap();
    for failure in [
        reader.load(RIGHT).unwrap_err(),
        reader.verify_all().unwrap_err(),
    ] {
        assert!(matches!(
            failure,
            ChunkError::Chunk {
                origin: [0, -32],
                reason: "checksum mismatch"
            }
        ));
    }
    assert_eq!(reader.load(LEFT).unwrap().stats.cache_hits, 1);
    let mut bad = ATLAS_PACK.to_vec();
    bad[ATLAS_PACK.len() - 2 * PAGE - 1] ^= 1;
    assert!(matches!(
        ChunkMap::open(Cursor::new(bad)),
        Err(ChunkError::Invalid("PNG checksum mismatch"))
    ));
}
