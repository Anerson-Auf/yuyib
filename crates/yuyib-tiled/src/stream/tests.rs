use crate::cook::chunks::{ChunkMap, cook_chunk_pack};
use std::{
    io::Cursor,
    time::{Duration, Instant},
};

use super::*;
use crate::chunks::tests::{compress, encoded_maps, json, world_json, world_xml, xml};

const TIMEOUT: Duration = Duration::from_secs(10);

fn next(stream: &mut TiledMapStream) -> Result<TiledStreamFrame, TiledStreamError> {
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(frame) = stream.try_next()? {
            return Ok(frame);
        }
        assert!(
            Instant::now() < deadline,
            "no completion from streaming worker"
        );
        thread::sleep(Duration::from_millis(1));
    }
}

fn open(doc: &str, bytes: usize) -> TiledMapStream {
    TiledMapImporter::default()
        .stream(
            ImportSource::new("world", doc.as_bytes()),
            TiledStreamConfig {
                cache_bytes: bytes,
                margin_tiles: [0; 2],
            },
        )
        .unwrap()
}

fn step(stream: &mut TiledMapStream, x: i32, w: u32) -> TiledStreamFrame {
    assert!(stream.request(TiledRegion::new([x, 0], [w, 1])).unwrap());
    next(stream).unwrap()
}

fn cooked(doc: &str) -> ChunkMap<Cursor<Vec<u8>>> {
    let bytes = cook_chunk_pack(
        ImportSource::new("world", doc.as_bytes()),
        &[ImportSource::new("tiles.png", b"tiles")],
        TiledImportLimits::default(),
    )
    .unwrap();
    ChunkMap::open(Cursor::new(bytes)).unwrap()
}

fn row() -> String {
    json(
        r#"{"type":"tilelayer","name":"floor","chunks":[
        {"x":-2,"y":0,"width":2,"height":1,"data":[1,1]},
        {"x":0,"y":0,"width":2,"height":1,"data":[2,0]},
        {"x":2,"y":0,"width":2,"height":1,"data":[3,1]},
        {"x":4,"y":0,"width":2,"height":1,"data":[1,3]}]}"#,
    )
}

#[test]
fn streamed_views_match_direct_import_with_groups_objects_and_collision() {
    for doc in [world_json(), world_xml()] {
        let mut stream = open(&doc, 1024);
        let mut reader = cooked(&doc);
        for window in [
            TiledRegion::new([-33, -34], [67, 68]),
            TiledRegion::new([-2, -1], [4, 3]),
            TiledRegion::new([2, -1], [1, 3]),
            TiledRegion::new([1_000_000_001, -1_000_000_001], [1, 1]),
            TiledRegion::new([4000, 2], [5, 4]),
            TiledRegion::new([-2, -1], [4, 3]),
        ] {
            let expected = TiledMapImporter::default()
                .import_region(ImportSource::new("map", doc.as_bytes()), window)
                .unwrap();
            assert!(stream.request(window).unwrap());
            let frame = next(&mut stream).unwrap();
            assert_eq!(frame.output.asset, expected.asset);
            let cooked = reader.load(window).unwrap();
            assert_eq!(cooked.map, frame.output.asset);
            assert_eq!(frame.output.dependencies, expected.dependencies);
            assert_eq!(frame.output.cpu_bytes, expected.cpu_bytes);
            assert!(frame.stats.cache_bytes <= 1024);
            assert!(!stream.request(window).unwrap());
            assert!(stream.try_next().unwrap().is_none());
        }
        stream.shutdown().unwrap();
    }
}

#[test]
fn camera_moves_in_world_units_and_reuses_padded_snapshot() {
    let source = row();
    let mut stream = TiledMapImporter::default()
        .stream(
            ImportSource::new("world.tmj", source.as_bytes()),
            TiledStreamConfig {
                cache_bytes: 64,
                margin_tiles: [1, 1],
            },
        )
        .unwrap();
    drop(source);
    assert!(
        stream
            .update_camera([-4.0, 8.0], [8.0, 16.0], [8.0, 16.0])
            .unwrap()
    );
    assert!(
        !stream
            .update_camera([4.0, 8.0], [8.0, 16.0], [8.0, 16.0])
            .unwrap()
    );
    let first = next(&mut stream).unwrap();
    assert_eq!(first.output.asset.tile_origin(), [-2, -1]);
    assert_eq!(first.output.asset.grid(), [3, 3]);
    assert_eq!(first.stats.active_chunks, 2);
    assert_eq!(first.stats.loaded_chunks, 2);
    assert_eq!(first.stats.unloaded_chunks, 0);
    assert_eq!(first.stats.decoded_chunks, 2);
    assert!(
        !stream
            .update_camera([-12.0, 8.0], [8.0, 16.0], [8.0, 16.0])
            .unwrap()
    );
    assert!(
        stream
            .update_camera([12.0, 8.0], [8.0, 16.0], [8.0, 16.0])
            .unwrap()
    );
    let second = next(&mut stream).unwrap();
    assert_eq!(second.output.asset.tile_origin(), [0, -1]);
    assert_eq!(second.stats.cache_hits, 1);
    assert_eq!(second.stats.decoded_chunks, 1);
    assert_eq!(second.stats.loaded_chunks, 1);
    assert_eq!(second.stats.unloaded_chunks, 1);
    assert_eq!(first.output.asset.cells()[3], Some(0));
    assert!(
        stream
            .update_camera([-0.5, -0.5], [1.5, 1.5], [8.0, 16.0])
            .unwrap()
    );
    let fractional = next(&mut stream).unwrap();
    assert_eq!(fractional.output.asset.tile_origin(), [-2, -2]);
    assert_eq!(fractional.output.asset.grid(), [4, 4]);
    stream.shutdown().unwrap();
}

#[test]
fn lru_reuses_recent_chunks_and_evicts_the_oldest_by_bytes() {
    let mut stream = open(&row(), 16);
    let first = step(&mut stream, -2, 4);
    assert_eq!(first.stats.indexed_chunks, 4);
    assert_eq!(first.stats.cache_bytes, 16);
    assert_eq!(first.stats.cached_chunks, 2);
    assert_eq!(step(&mut stream, -2, 1).stats.cache_hits, 1);
    let third = step(&mut stream, 2, 2);
    assert_eq!(third.stats.evictions, 1);
    assert_eq!(third.stats.cache_bytes, 16);
    assert_eq!(step(&mut stream, -2, 1).stats.cache_hits, 1);
    let evicted = step(&mut stream, 0, 1);
    assert_eq!(evicted.stats.decoded_chunks, 1);
    assert_eq!(evicted.stats.evictions, 1);
    assert_eq!(evicted.output.asset.cells(), [Some(1)]);
    let empty = step(&mut stream, i32::MAX, 1);
    assert_eq!(empty.stats.active_chunks, 0);
    assert_eq!(empty.stats.unloaded_chunks, 1);
    assert_eq!(empty.stats.decoded_chunks, 0);
    assert_eq!(empty.output.asset.cells(), [None]);
    stream.shutdown().unwrap();
}

#[test]
fn reverse_scroll_uses_the_shared_chunk_before_evicting() {
    let mut stream = open(&row(), 16);
    step(&mut stream, -2, 4);
    assert_eq!(step(&mut stream, 0, 4).stats.cache_hits, 1);
    let back = step(&mut stream, -2, 4);
    assert_eq!(back.stats.cache_hits, 1);
    assert_eq!(back.stats.decoded_chunks, 1);
    assert_eq!(back.stats.evictions, 1);
}

#[test]
fn oversized_and_disabled_cache_are_transient() {
    for budget in [0, 1, 7] {
        let mut stream = open(&row(), budget);
        for x in [-2, 0, -2] {
            let frame = step(&mut stream, x, 1);
            assert_eq!(frame.stats.cache_bytes, 0);
            assert_eq!(frame.stats.cached_chunks, 0);
            assert_eq!(frame.stats.decoded_chunks, 1);
            assert_eq!(frame.stats.cache_hits, 0);
            assert!(frame.output.asset.cells()[0].is_some());
        }
    }
}

#[test]
fn lazy_decode_failure_does_not_replace_a_good_frame_or_poison_the_worker() {
    for doc in [
        json(
            r#"{"type":"tilelayer","name":"base","encoding":"base64","chunks":[
            {"x":0,"y":0,"width":1,"height":1,"data":"AQAAAA=="},
            {"x":100,"y":0,"width":1,"height":1,"data":"!!!"}]}"#,
        ),
        xml(r#"<layer name="base"><data encoding="base64">
            <chunk x="0" y="0" width="1" height="1">AQAAAA==</chunk>
            <chunk x="100" y="0" width="1" height="1">!!!</chunk></data></layer>"#),
    ] {
        let mut stream = open(&doc, 4);
        let good = step(&mut stream, 0, 1);
        assert_eq!(good.stats.indexed_chunks, 2);
        assert_eq!(good.stats.decoded_chunks, 1);
        assert!(stream.request(TiledRegion::new([100, 0], [1, 1])).unwrap());
        let error = next(&mut stream).unwrap_err();
        assert!(
            matches!(&error, TiledStreamError::Chunk { layer, origin: [100, 0], .. } if layer == "base")
        );
        assert!(error.source().unwrap().to_string().contains("base64"));
        assert_eq!(good.output.asset.cells(), [Some(0)]);
        let back = step(&mut stream, 0, 1);
        assert_eq!(back.stats.cache_hits, 1);
        assert_eq!(back.stats.loaded_chunks, 0);
        assert_eq!(back.stats.unloaded_chunks, 0);
        assert_eq!(good.output.asset, back.output.asset);
    }
}

#[test]
fn all_base64_codecs_load_once_while_visible() {
    let raw: Vec<u8> = [1u32, 2, 0, 3]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    for codec in ["", "zlib", "gzip", "zstd"] {
        for doc in encoded_maps(codec, &compress(codec, &raw)) {
            let mut stream = open(&doc, 16);
            let mut reader = cooked(&doc);
            for (step, x) in [-3, -2, -1, 0].into_iter().enumerate() {
                let window = TiledRegion::new([x, -1], [1, 1]);
                stream.request(window).unwrap();
                let frame = next(&mut stream).unwrap();
                assert_eq!(reader.load(window).unwrap().map, frame.output.asset);
                assert_eq!(frame.stats.decoded_chunks, usize::from(step == 0));
                assert_eq!(frame.stats.cache_hits, usize::from(step != 0));
                assert_eq!(
                    frame.output.asset.cells(),
                    [[Some(0), Some(1), None, Some(2)][step]]
                );
            }
        }
    }
}

#[test]
fn a_new_request_replaces_even_an_unread_completion() {
    let mut stream = open(&row(), 32);
    let first = step(&mut stream, -2, 1);
    assert_eq!(first.stats.loaded_chunks, 1);
    stream.request(TiledRegion::new([0, 0], [1, 1])).unwrap();
    let deadline = Instant::now() + TIMEOUT;
    while stream.shared.lock().ready.is_none() {
        assert!(Instant::now() < deadline);
        thread::yield_now();
    }
    for x in 1..=1000 {
        stream.request(TiledRegion::new([x, 0], [1, 1])).unwrap();
    }
    stream.request(TiledRegion::new([-1, 0], [1, 1])).unwrap();
    let latest = next(&mut stream).unwrap();
    assert_eq!(latest.output.asset.tile_origin(), [-1, 0]);
    assert_eq!(latest.stats.loaded_chunks, 0);
    assert_eq!(latest.stats.unloaded_chunks, 0);
    assert_eq!(latest.stats.cache_hits, 1);
    assert!(stream.try_next().unwrap().is_none());
    stream.shutdown().unwrap();
}

#[test]
fn invalid_requests_leave_the_pending_window_untouched() {
    let mut stream = open(&row(), 32);
    stream.request(TiledRegion::new([-2, 0], [1, 1])).unwrap();
    for (center, view, tile) in [
        ([f64::NAN, 0.0], [1.0; 2], [1.0; 2]),
        ([0.0; 2], [f64::INFINITY, 1.0], [1.0; 2]),
        ([0.0; 2], [1.0; 2], [0.0, 1.0]),
        ([1e30, 0.0], [1.0; 2], [1.0; 2]),
        ([0.0; 2], [1024.0; 2], [1.0; 2]),
    ] {
        assert!(stream.update_camera(center, view, tile).is_err());
    }
    assert!(
        stream
            .request(TiledRegion::new([i32::MAX, 0], [2, 1]))
            .is_err()
    );
    assert_eq!(
        next(&mut stream).unwrap().output.asset.tile_origin(),
        [-2, 0]
    );
}

#[test]
fn malformed_index_and_document_limits_are_reported() {
    let tiny = TiledMapImporter::new(TiledImportLimits {
        max_manifest_bytes: 8,
        ..Default::default()
    })
    .unwrap();
    assert!(
        tiny.stream(
            ImportSource::new("too-big", row().as_bytes()),
            Default::default()
        )
        .is_err()
    );
    assert!(
        tiny.stream_with_external_tilesets(
            ImportSource::new("world", b"{}"),
            Default::default(),
            &[ExternalTilesetBytes::new("a.tsj", b"123456789")]
        )
        .is_err()
    );
    let mut bad = open(&row().replace(r#""x":2"#, r#""x":1"#), 64);
    assert!(
        next(&mut bad)
            .unwrap_err()
            .to_string()
            .contains("overlapping")
    );
    bad.shutdown().unwrap();
}

#[test]
fn idle_and_busy_workers_release_all_ownership() {
    for busy in [false, true] {
        let mut stream = open(&row(), 32);
        let weak = Arc::downgrade(&stream.shared);
        if busy {
            stream
                .request(TiledRegion::new([0, 0], [512, 512]))
                .unwrap();
        }
        drop(stream);
        let deadline = Instant::now() + TIMEOUT;
        while weak.strong_count() != 0 {
            assert!(Instant::now() < deadline, "stream worker did not exit");
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[test]
fn sparse_world_only_decodes_intersections_and_reloads_packed_numeric_chunks() {
    use std::fmt::Write;

    let mut layer = String::from(r#"{"type":"tilelayer","name":"soil","chunks":["#);
    for n in 1..crate::chunks::MAX_CHUNKS {
        let x = n * 100_000;
        write!(
            layer,
            r#"{{"x":{x},"y":0,"width":1,"height":1,"data":[1]}},"#
        )
        .unwrap();
    }
    let gids = ["2"; 256].join(",");
    write!(
        layer,
        r#"{{"x":-16,"y":0,"width":16,"height":16,"data":[{gids}]}}]}}"#
    )
    .unwrap();
    let mut stream = open(&json(&layer), 1024);
    let island = step(&mut stream, -1, 2);
    assert_eq!(island.stats.indexed_chunks, crate::chunks::MAX_CHUNKS);
    assert!(island.stats.source_bytes < (crate::chunks::MAX_CHUNKS - 1) * 4 + 1024);
    assert_eq!(island.stats.decoded_chunks, 1);
    assert_eq!(island.stats.cache_bytes, 1024);
    assert_eq!(island.output.asset.cells(), [Some(1), None]);
    assert_eq!(island.output.asset.solid(), [true, false]);

    let distant = step(&mut stream, 1_638_300_000, 1);
    assert_eq!(distant.stats.decoded_chunks, 1);
    assert_eq!(distant.stats.cache_bytes, 4);
    assert_eq!(distant.stats.evictions, 1);
    assert_eq!(distant.stats.unloaded_chunks, 1);
    assert_eq!(distant.output.asset.cells(), [Some(0)]);
    assert_eq!(step(&mut stream, 100_000, 1).stats.cache_bytes, 8);
    let back = step(&mut stream, -1, 2);
    assert_eq!(back.stats.evictions, 2);
    assert_eq!(back.stats.cache_bytes, 1024);
    assert_eq!(back.output.asset, island.output.asset);
    stream.shutdown().unwrap();
}

#[test]
fn margin_clips_at_signed_coordinates_but_still_obeys_the_output_limit() {
    let source = row();
    let mut stream = TiledMapImporter::default()
        .stream(
            ImportSource::new("world.tmj", source.as_bytes()),
            TiledStreamConfig::default(),
        )
        .unwrap();
    for x in [i32::MIN, i32::MAX] {
        assert!(stream.request(TiledRegion::new([x, x], [1; 2])).unwrap());
        let frame = next(&mut stream).unwrap();
        assert_eq!(frame.output.asset.tile_origin(), [x.saturating_sub(2); 2]);
        assert_eq!(frame.output.asset.grid(), [3; 2]);
        assert_eq!(frame.stats.active_chunks, 0);
    }
    assert!(stream.request(TiledRegion::new([0; 2], [509, 1])).is_err());
    assert_eq!(step(&mut stream, 0, 508).output.asset.grid(), [512, 5]);
}
