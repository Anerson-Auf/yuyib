//! Use explicit handoffs to control when a queued job becomes visible to the frame.

mod pool;

use std::io::{Cursor, Read, Seek};

use super::{
    ATLAS_PACK, BOTH, ChunkError, ChunkLimits, ChunkMap, LEFT, PACK, PAGE, RIGHT, TiledRegion,
};
use yuyib_tiled::cook::chunks::stream::{
    AssetLoadSubmitError, ChunkDelivery, ChunkJob, ChunkStream, ChunkStreamError,
    MAX_CHUNKS_PER_TASK,
};

fn map(bytes: &[u8]) -> ChunkMap<Cursor<Vec<u8>>> {
    ChunkMap::open(Cursor::new(bytes.to_vec())).unwrap()
}

fn no_submit(_: ChunkJob) -> Result<(), AssetLoadSubmitError> {
    panic!("unexpected submission");
}

fn queued<R: Read + Seek + Send + 'static>(stream: &mut ChunkStream<R>) -> ChunkJob {
    let mut slot = None;
    assert!(
        stream
            .poll(|job| {
                slot = Some(job);
                Ok(())
            })
            .unwrap()
            .is_none()
    );
    slot.expect("one task")
}

fn ready<R: Read + Seek + Send + 'static>(stream: &mut ChunkStream<R>) -> ChunkDelivery {
    let frame = stream.poll(no_submit).unwrap().expect("complete frame");
    assert_eq!(stream.last_delivered(), Some(frame.request));
    assert!(stream.is_idle());
    frame
}

#[test]
fn shared_cache_and_incremental_work_match_synchronous_windows_at_each_budget() {
    for cache_bytes in [0, PAGE - 1, PAGE, 2 * PAGE] {
        let open = || {
            ChunkMap::open_with_limits(
                Cursor::new(PACK),
                ChunkLimits {
                    cache_bytes,
                    ..Default::default()
                },
            )
            .unwrap()
        };
        let mut reference = open();
        let mut source = open();
        reference.load(RIGHT).unwrap();
        source.load(RIGHT).unwrap();
        let mut stream = source.into_stream();
        stream.set_chunks_per_task(1).unwrap();
        let gap = TiledRegion::new([i32::MIN, i32::MAX], [1; 2]);
        for region in [BOTH, BOTH, gap, LEFT, RIGHT, BOTH] {
            let expected = reference.load(region).unwrap();
            let request = stream.request(region).unwrap();
            let before = stream.stats();
            for _ in 0..expected.stats.active_chunks.max(1) {
                queued(&mut stream)();
                assert_eq!(stream.pending(), Some(request));
            }
            let delivery = ready(&mut stream);
            assert_eq!(delivery.request, request);
            assert_eq!(delivery.frame.map, expected.map);
            assert_eq!(delivery.frame.stats, expected.stats);
            assert!(delivery.frame.stats.cache_bytes <= cache_bytes);
            assert_eq!(
                stream.stats().submitted - before.submitted,
                expected.stats.active_chunks.max(1) as u64
            );
        }
        assert_eq!(stream.stats().delivered, 6);
    }
}

#[test]
fn camera_coalesces_but_a_b_a_cannot_publish_the_first_a() {
    let mut stream = map(PACK).into_stream();
    let first = stream.request(LEFT).unwrap();
    queued(&mut stream)();
    assert_eq!(stream.request(LEFT).unwrap(), first);
    stream.request(RIGHT).unwrap();
    let latest = stream
        .update_camera([-8., -4.], [16., 8.], [8.; 2])
        .unwrap();
    assert_eq!(latest.region, first.region);
    assert_ne!(latest.id, first.id);
    queued(&mut stream)();
    let left = ready(&mut stream);
    assert_eq!(left.request, latest);
    assert_eq!(left.frame.stats.cache_hits, 1);
    assert_eq!(stream.stats().discarded, 1);
    assert_eq!(stream.stats().superseded, 2);
    stream.request(BOTH).unwrap();
    let old = queued(&mut stream);
    assert_eq!(
        stream
            .update_camera([-8., -4.], [16., 8.], [8.; 2])
            .unwrap(),
        latest
    );
    old();
    assert!(stream.poll(no_submit).unwrap().is_none());
    assert!(stream.is_idle());
    assert_eq!(stream.last_delivered(), Some(latest));
    assert_eq!(stream.stats().delivered, 1);
}

#[test]
fn explicit_refresh_survives_camera_ticks_for_the_same_visible_region() {
    let mut stream = map(PACK).into_stream();
    let camera = |reader: &mut ChunkStream<Cursor<Vec<u8>>>| {
        reader
            .update_camera([-4., -4.], [24., 8.], [8.; 2])
            .unwrap()
    };
    let first = camera(&mut stream);
    queued(&mut stream)();
    assert_eq!(ready(&mut stream).request, first);
    assert_eq!(camera(&mut stream), first);
    assert!(stream.poll(no_submit).unwrap().is_none());
    let refresh = stream.request(BOTH).unwrap();
    assert_ne!(refresh, first);
    let task = queued(&mut stream);
    assert_eq!(camera(&mut stream), refresh);
    task();
    assert_eq!(camera(&mut stream), refresh);
    let delivery = ready(&mut stream);
    assert_eq!(delivery.request, refresh);
    assert_eq!(delivery.frame.stats.cache_hits, 2);
    assert_eq!(stream.stats().superseded, 0);
}

#[test]
fn invalid_budget_geometry_and_pool_refusal_preserve_pending_work() {
    let limits = ChunkLimits {
        max_window_cells: 3,
        ..Default::default()
    };
    let mut stream = ChunkMap::open_with_limits(Cursor::new(PACK), limits)
        .unwrap()
        .into_stream();
    stream.set_chunks_per_task(MAX_CHUNKS_PER_TASK).unwrap();
    stream.set_chunks_per_task(1).unwrap();
    let request = stream.request(BOTH).unwrap();
    for count in [0, MAX_CHUNKS_PER_TASK + 1, usize::MAX] {
        assert!(matches!(stream.set_chunks_per_task(count),
            Err(ChunkStreamError::InvalidBudget(actual)) if actual == count));
    }
    for region in [
        TiledRegion::new([0; 2], [4, 1]),
        TiledRegion::new([0; 2], [0, 1]),
        TiledRegion::new([i32::MAX, 0], [2, 1]),
        TiledRegion::new([0; 2], [u32::MAX; 2]),
    ] {
        assert!(matches!(
            stream.request(region),
            Err(ChunkStreamError::InvalidWindow(_))
        ));
    }
    assert!(matches!(
        stream.update_camera([f64::NAN; 2], [1.; 2], [1.; 2]),
        Err(ChunkStreamError::InvalidWindow(_))
    ));
    assert_eq!(stream.pending(), Some(request));
    queued(&mut stream)();
    let full = AssetLoadSubmitError::Full { capacity: 7 };
    for refusal in [
        full,
        AssetLoadSubmitError::Closed,
        AssetLoadSubmitError::TooManyRequests,
    ] {
        assert!(matches!(stream.poll(|_| Err(refusal)),
            Err(ChunkStreamError::Submit(cause)) if cause == refusal));
        assert_eq!(stream.pending(), Some(request));
        assert_eq!(stream.stats().submitted, 1);
    }
    queued(&mut stream)();
    let frame = ready(&mut stream).frame;
    assert_eq!(frame.stats.read_bytes, 2 * PAGE);
    assert_eq!(frame.stats.cache_hits, 0);
    assert_eq!(stream.stats().full, 1);
}

#[test]
fn obsolete_partial_and_dropped_continuation_cannot_replace_the_last_frame() {
    let mut stream = map(PACK).into_stream();
    stream.set_chunks_per_task(1).unwrap();
    let first = stream.request(LEFT).unwrap();
    queued(&mut stream)();
    let visible = ready(&mut stream);
    let next = stream.request(BOTH).unwrap();
    queued(&mut stream)();
    drop(queued(&mut stream));
    assert!(matches!(stream.poll(no_submit), Err(ChunkStreamError::TaskDropped(id)) if id == next));
    assert_eq!(stream.last_delivered(), Some(first));
    assert!(stream.is_idle());
    stream.request(BOTH).unwrap();
    queued(&mut stream)();
    let last = stream.request(RIGHT).unwrap();
    queued(&mut stream)();
    let delivered = ready(&mut stream);
    assert_eq!(delivered.request, last);
    assert_eq!(delivered.frame.map, map(PACK).load(RIGHT).unwrap().map);
    assert_eq!(visible.frame.map, map(PACK).load(LEFT).unwrap().map);
}

#[test]
fn generation_change_discards_ready_data_and_errors_even_at_identical_coordinates() {
    let mut damaged = PACK.to_vec();
    *damaged.last_mut().unwrap() ^= 1;
    let mut stream = map(PACK).into_stream();
    let initial = stream.request(BOTH).unwrap();
    queued(&mut stream)();
    assert_eq!(
        stream.replace_map(map(&damaged)).unwrap(),
        initial.generation + 1
    );
    let bad = stream.request(BOTH).unwrap();
    queued(&mut stream)();
    assert!(
        matches!(stream.poll(no_submit), Err(ChunkStreamError::Read {
        request, source: ChunkError::Chunk { origin: [0, -32], .. }
    }) if request == bad)
    );
    assert_eq!(stream.last_delivered(), None);
    let good = stream.request(LEFT).unwrap();
    queued(&mut stream)();
    let visible = ready(&mut stream);
    assert_eq!(visible.frame.stats.cache_hits, 1);
    stream.request(BOTH).unwrap();
    queued(&mut stream)();
    assert!(matches!(
        stream.poll(no_submit),
        Err(ChunkStreamError::Read { .. })
    ));
    assert_eq!(stream.last_delivered(), Some(good));
    stream.request(BOTH).unwrap();
    queued(&mut stream)();
    stream.replace_map(map(PACK)).unwrap();
    assert_eq!(stream.last_delivered(), None);
    let latest = stream.request(BOTH).unwrap();
    queued(&mut stream)();
    let frame = ready(&mut stream);
    assert_eq!(frame.request, latest);
    assert_eq!(frame.frame.stats.read_bytes, 2 * PAGE);
    assert_eq!(stream.stats().discarded, 2);
    assert_eq!(visible.frame.map.solid(), [false, true]);
}

#[test]
fn cancel_is_reusable_close_is_final() {
    let mut stream = map(PACK).into_stream();
    stream.request(LEFT).unwrap();
    stream.cancel();
    assert!(stream.poll(no_submit).unwrap().is_none());
    stream.request(BOTH).unwrap();
    queued(&mut stream)();
    stream.cancel();
    assert!(stream.poll(no_submit).unwrap().is_none());
    assert!(stream.is_idle());
    assert_eq!(stream.last_delivered(), None);
    stream.request(LEFT).unwrap();
    queued(&mut stream)();
    assert_eq!(ready(&mut stream).frame.stats.cache_hits, 1);
    stream.request(BOTH).unwrap();
    let queued_job = queued(&mut stream);
    stream.close();
    stream.close();
    queued_job();
    assert!(stream.is_idle());
    assert!(matches!(
        stream.request(RIGHT),
        Err(ChunkStreamError::Closed)
    ));
    assert!(matches!(
        stream.poll(no_submit),
        Err(ChunkStreamError::Closed)
    ));
    assert!(matches!(
        stream.replace_map(map(PACK)),
        Err(ChunkStreamError::Closed)
    ));
    assert!(matches!(
        stream.set_chunks_per_task(1),
        Err(ChunkStreamError::Closed)
    ));
}

#[test]
fn replacing_a_map_also_replaces_its_atlas_before_accepting_the_next_job() {
    let mut stream = map(ATLAS_PACK).into_stream();
    let old = stream.request(LEFT).unwrap();
    queued(&mut stream)();
    let expected = stream.atlas().unwrap().png.clone();
    let generation = stream.replace_map(map(PACK)).unwrap();
    assert_ne!(old.generation, generation);
    assert!(stream.atlas().is_none());
    let plain = stream.request(LEFT).unwrap();
    queued(&mut stream)();
    assert_eq!(ready(&mut stream).request, plain);
    let next = stream.replace_map(map(ATLAS_PACK)).unwrap();
    let current = stream.request(LEFT).unwrap();
    assert_eq!(current.generation, next);
    let job = queued(&mut stream);
    assert_eq!(stream.take_atlas().unwrap().png, expected);
    assert!(stream.take_atlas().is_none());
    job();
    assert_eq!(ready(&mut stream).request, current);
    stream.replace_map(map(ATLAS_PACK)).unwrap();
    assert!(stream.atlas().is_some());
    stream.close();
    assert!(stream.atlas().is_none());
}
