//! Real single-worker task pool and explicit checkpoints inside the seekable reader.

use std::{
    convert::Infallible,
    io::{self, Cursor, Read, Seek, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
};

use super::super::{
    ATLAS_PACK,
    atlases::{MULTI, VIEW},
};
use super::{
    AssetLoadSubmitError, BOTH, ChunkError, ChunkJob, ChunkMap, ChunkStream, ChunkStreamError,
    LEFT, PACK, PAGE, RIGHT, TiledRegion, no_submit, ready,
};
use yuyib_assets::AssetLoader;
use yuyib_tiled::cook::chunks::edits::{ChunkEdit, ChunkEditError, ChunkEditLimits};

type Pool = AssetLoader<(), Infallible>;

fn pool() -> Pool {
    #[expect(
        clippy::default_trait_access,
        reason = "TaskPoolConfig belongs to the host crate"
    )]
    let host = Pool::new(Default::default()).unwrap();
    assert_eq!(host.task_pool_config().workers(), 1);
    host
}

fn submit(host: &mut Pool, job: ChunkJob) -> Result<(), AssetLoadSubmitError> {
    host.try_load("window", move |_| {
        job();
        Ok(())
    })
    .map(drop)
}

// A marker in the same FIFO also observes unwinding and discarded jobs.
fn flush(host: &mut Pool) {
    let (done, completed) = mpsc::sync_channel(1);
    submit(host, Box::new(move || done.send(()).unwrap())).unwrap();
    completed.recv().unwrap();
}

enum Action {
    Read,
    Fail,
    Panic,
}

struct Gate {
    entered: Receiver<()>,
    release: SyncSender<Action>,
    bytes: Arc<AtomicUsize>,
}

struct Slow {
    file: Cursor<&'static [u8]>,
    pause_at: usize,
    gate: Option<(SyncSender<()>, Receiver<Action>)>,
    bytes: Arc<AtomicUsize>,
}

impl Read for Slow {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.file.position() >= self.pause_at as u64
            && let Some((entered, release)) = self.gate.take()
        {
            entered.send(()).unwrap();
            match release.recv() {
                Ok(Action::Read) => {}
                Ok(Action::Panic) => panic!("controlled chunk reader panic"),
                Ok(Action::Fail) | Err(_) => return Err(io::Error::other("controlled failure")),
            }
        }
        let count = self.file.read(buf)?;
        self.bytes.fetch_add(count, Ordering::SeqCst);
        Ok(count)
    }
}

impl Seek for Slow {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

fn gated(page: usize) -> (ChunkMap<Slow>, Gate) {
    gated_pack(PACK, 2, page)
}

fn gated_pack(bytes_in: &'static [u8], pages: usize, page: usize) -> (ChunkMap<Slow>, Gate) {
    let (notify, entered) = mpsc::sync_channel(1);
    let (release, wait) = mpsc::sync_channel(1);
    let bytes = Arc::new(AtomicUsize::new(0));
    let map = ChunkMap::open(Slow {
        file: Cursor::new(bytes_in),
        pause_at: bytes_in.len() - pages * PAGE + page * PAGE,
        gate: Some((notify, wait)),
        bytes: Arc::clone(&bytes),
    })
    .unwrap();
    assert_eq!(
        bytes.swap(0, Ordering::SeqCst),
        bytes_in.len() - pages * PAGE
    );
    (
        map,
        Gate {
            entered,
            release,
            bytes,
        },
    )
}

fn dispatch<R: Read + Seek + Send + 'static>(stream: &mut ChunkStream<R>, host: &mut Pool) {
    let count = stream.stats().submitted;
    assert!(stream.poll(|job| submit(host, job)).unwrap().is_none());
    assert_eq!(stream.stats().submitted, count + 1);
}

#[test]
fn rapid_motion_during_read_coalesces_and_stops_before_the_second_page() {
    let mut host = pool();
    let (source, gate) = gated(0);
    let mut stream = source.into_stream();
    stream.request(BOTH).unwrap();
    dispatch(&mut stream, &mut host);
    gate.entered.recv().unwrap();
    for x in 1..=4096 {
        let region = TiledRegion::new([x, -1], [1; 2]);
        stream.request(region).unwrap();
        assert!(stream.poll(no_submit).unwrap().is_none());
    }
    let final_request = stream.request(LEFT).unwrap();
    assert_eq!(stream.stats().submitted, 1);
    assert_eq!(stream.stats().superseded, 4097);
    gate.release.send(Action::Read).unwrap();
    flush(&mut host);
    assert_eq!(gate.bytes.load(Ordering::SeqCst), PAGE);
    dispatch(&mut stream, &mut host);
    flush(&mut host);
    let left = ready(&mut stream);
    assert_eq!(left.request, final_request);
    assert_eq!(left.frame.stats.cache_hits, 1);
    assert_eq!(left.frame.stats.read_bytes, 0);
    assert_eq!(stream.stats().discarded, 1);
    assert_eq!(gate.bytes.load(Ordering::SeqCst), PAGE);
}

#[test]
fn full_pool_keeps_the_request_and_other_work_runs_before_the_continuation() {
    let mut host = pool();
    let (reader, gate) = gated(0);
    let mut busy = reader.into_stream();
    busy.request(LEFT).unwrap();
    dispatch(&mut busy, &mut host);
    gate.entered.recv().unwrap();

    let capacity = host.task_pool_config().queue_capacity();
    let (done, drained) = mpsc::sync_channel(1);
    for _ in 1..capacity {
        submit(&mut host, Box::new(|| {})).unwrap();
    }
    submit(&mut host, Box::new(move || done.send(()).unwrap())).unwrap();
    let mut stream = ChunkMap::open(Cursor::new(PACK)).unwrap().into_stream();
    stream.set_chunks_per_task(1).unwrap();
    let request = stream.request(BOTH).unwrap();
    assert!(matches!(stream.poll(|job| submit(&mut host, job)),
        Err(ChunkStreamError::Submit(AssetLoadSubmitError::Full { capacity: actual })) if actual == capacity));
    assert_eq!(stream.pending(), Some(request));
    assert_eq!(stream.stats().submitted, 0);
    gate.release.send(Action::Read).unwrap();
    drained.recv().unwrap();
    assert_eq!(ready(&mut busy).request.region, LEFT);

    dispatch(&mut stream, &mut host);
    flush(&mut host);
    assert_eq!(stream.stats().submitted, 1);
    dispatch(&mut stream, &mut host);
    flush(&mut host);
    assert_eq!(ready(&mut stream).frame.stats.read_bytes, 2 * PAGE);
    assert_eq!(stream.stats().submitted, 2);
}

#[test]
fn replacement_during_read_uses_one_slot_even_if_the_old_reader_panics() {
    let mut host = pool();
    let (reader, gate) = gated(0);
    let mut stream = reader.into_stream();
    stream.request(BOTH).unwrap();
    dispatch(&mut stream, &mut host);
    gate.entered.recv().unwrap();
    let (fresh, meter) = gated(2);
    let generation = stream.replace_map(fresh).unwrap();
    let request = stream.request(BOTH).unwrap();
    assert_eq!(request.generation, generation);
    assert!(stream.poll(no_submit).unwrap().is_none());
    gate.release.send(Action::Panic).unwrap();
    flush(&mut host);
    dispatch(&mut stream, &mut host);
    flush(&mut host);
    assert_eq!(ready(&mut stream).request, request);
    assert_eq!(stream.stats().discarded, 1);
    assert_eq!(meter.bytes.load(Ordering::SeqCst), 2 * PAGE);
}

#[test]
fn current_io_failure_can_retry_and_panicked_reader_requires_replacement() {
    let mut host = pool();
    for action in [Action::Fail, Action::Panic] {
        let panic = matches!(action, Action::Panic);
        let (source, gate) = gated(1);
        let mut stream = source.into_stream();
        let first = stream.request(LEFT).unwrap();
        dispatch(&mut stream, &mut host);
        flush(&mut host);
        let visible = ready(&mut stream);
        let next = stream.request(BOTH).unwrap();
        dispatch(&mut stream, &mut host);
        gate.entered.recv().unwrap();
        gate.release.send(action).unwrap();
        flush(&mut host);
        let error = stream.poll(no_submit).unwrap_err();
        assert_eq!(stream.last_delivered(), Some(first));
        assert_eq!(visible.frame.map.solid(), [false, true]);
        assert!(stream.is_idle());
        if panic {
            assert!(matches!(
                error,
                ChunkStreamError::WorkerPanicked { generation: 1 }
            ));
            stream.request(RIGHT).unwrap();
            assert!(matches!(
                stream.poll(no_submit),
                Err(ChunkStreamError::WorkerPanicked { generation: 1 })
            ));
            stream.replace_map(gated(2).0).unwrap();
        } else {
            assert!(
                matches!(error, ChunkStreamError::Read { request, source: ChunkError::Io(_) }
                if request == next)
            );
        }
        stream.request(BOTH).unwrap();
        dispatch(&mut stream, &mut host);
        flush(&mut host);
        let recovered = ready(&mut stream);
        assert_eq!(recovered.frame.stats.cache_hits, usize::from(!panic));
        assert_eq!(recovered.frame.map.solid(), [false, true, false]);
    }
}

#[test]
fn cancellation_close_and_drop_do_not_wait_for_a_blocked_reader_or_join_its_pool() {
    let mut host = pool();
    for mode in 0..3 {
        let (source, gate) = gated(0);
        let mut stream = source.into_stream();
        stream.request(BOTH).unwrap();
        dispatch(&mut stream, &mut host);
        gate.entered.recv().unwrap();
        match mode {
            0 => stream.cancel(),
            1 => stream.close(),
            _ => drop(stream),
        }
        gate.release.send(Action::Read).unwrap();
        flush(&mut host);
        assert_eq!(gate.bytes.load(Ordering::SeqCst), PAGE);
    }
}

#[test]
fn one_open_and_one_atlas_across_synchronous_loads_and_worker_handoffs() {
    let count = Arc::new(AtomicUsize::new(0));
    let mut map = ChunkMap::open(Slow {
        file: Cursor::new(ATLAS_PACK),
        pause_at: usize::MAX,
        gate: None,
        bytes: Arc::clone(&count),
    })
    .unwrap();
    let measured = || count.swap(0, Ordering::SeqCst);
    assert_eq!(measured(), ATLAS_PACK.len() - 2 * PAGE);
    let allocation = map.atlas().unwrap().png.as_ptr();
    let left = map.load(LEFT).unwrap();
    assert_eq!(measured(), PAGE);

    let mut host = pool();
    let mut stream = map.into_stream();
    let atlas = stream.take_atlas().unwrap();
    assert_eq!(atlas.png.as_ptr(), allocation);
    assert!(stream.atlas().is_none());
    let mut reference = ChunkMap::open(Cursor::new(PACK)).unwrap();
    assert_eq!(left.map, reference.load(LEFT).unwrap().map);
    let empty = TiledRegion::new([900_000_000; 2], [4; 2]);
    for (region, bytes, hits) in [(BOTH, PAGE, 1), (RIGHT, 0, 1), (empty, 0, 0), (BOTH, 0, 2)] {
        let expected = reference.load(region).unwrap();
        stream.request(region).unwrap();
        dispatch(&mut stream, &mut host);
        flush(&mut host);
        let frame = ready(&mut stream).frame;
        assert_eq!(frame.map, expected.map);
        assert_eq!(
            (measured(), frame.stats.read_bytes, frame.stats.cache_hits),
            (bytes, bytes, hits)
        );
        assert!(stream.take_atlas().is_none());
    }
    assert_eq!(atlas.image_uri, "atlas.png");
    assert_eq!(atlas.image_pixel_size, [16, 8]);
}

#[test]
fn atlas_set_is_available_during_io_and_never_reread_on_a_camera_move() {
    let mut host = pool();
    let (mut reader, gate) = gated_pack(MULTI, 4, 2);
    let buffers = reader
        .atlases()
        .unwrap()
        .images()
        .iter()
        .map(|image| image.png.as_ptr())
        .collect::<Vec<_>>();
    reader.load(TiledRegion::new([-2, -1], [2, 2])).unwrap();
    assert_eq!(gate.bytes.swap(0, Ordering::SeqCst), 2 * PAGE);
    let mut stream = reader.into_stream();
    let request = stream.request(VIEW).unwrap();
    dispatch(&mut stream, &mut host);
    gate.entered.recv().unwrap();
    assert!(stream.take_atlas().is_none());
    let set = stream.take_atlases().unwrap();
    assert!(stream.atlases().is_none());
    assert_eq!(
        set.images()
            .iter()
            .map(|i| i.png.as_ptr())
            .collect::<Vec<_>>(),
        buffers
    );
    gate.release.send(Action::Read).unwrap();
    flush(&mut host);
    let window = ready(&mut stream);
    assert_eq!(window.request, request);
    assert_eq!(window.frame.stats.cache_hits, 2);
    assert_eq!(gate.bytes.swap(0, Ordering::SeqCst), 2 * PAGE);
    let mut reference = ChunkMap::open(Cursor::new(MULTI)).unwrap();
    assert_eq!(window.frame.map, reference.load(VIEW).unwrap().map);
    for region in [
        TiledRegion::new([0, -1], [2; 2]),
        TiledRegion::new([9999; 2], [4; 2]),
        VIEW,
    ] {
        stream.request(region).unwrap();
        dispatch(&mut stream, &mut host);
        flush(&mut host);
        let frame = ready(&mut stream).frame;
        assert_eq!(frame.map, reference.load(region).unwrap().map);
        assert_eq!(frame.stats.read_bytes, 0);
        assert_eq!(gate.bytes.load(Ordering::SeqCst), 0);
    }
}

#[test]
fn stale_job_cannot_restore_the_previous_maps_images() {
    let mut host = pool();
    let (old, gate) = gated_pack(MULTI, 4, 0);
    let mut stream = old.into_stream();
    stream.request(VIEW).unwrap();
    dispatch(&mut stream, &mut host);
    gate.entered.recv().unwrap();
    assert_eq!(stream.atlases().unwrap().images().len(), 2);
    let (next, meter) = gated_pack(ATLAS_PACK, 2, 2);
    let new_generation = stream.replace_map(next).unwrap();
    assert_eq!(stream.atlas().unwrap().image_uri, "atlas.png");
    let requested = stream.request(BOTH).unwrap();
    gate.release.send(Action::Read).unwrap();
    flush(&mut host);
    dispatch(&mut stream, &mut host);
    flush(&mut host);
    let visible = ready(&mut stream);
    assert_eq!(visible.request, requested);
    assert_eq!(visible.request.generation, new_generation);
    assert_eq!(stream.stats().discarded, 1);
    assert_eq!(meter.bytes.load(Ordering::SeqCst), 2 * PAGE);
    assert_eq!(stream.take_atlases().unwrap().images().len(), 1);
    stream.replace_map(gated_pack(MULTI, 4, 4).0).unwrap();
    assert_eq!(stream.atlases().unwrap().images().len(), 2);
    stream.close();
    assert!(stream.atlases().is_none());
}

#[test]
fn edits_during_blocked_io_are_applied_after_delivery_and_do_not_change_hits() {
    let mut host = pool();
    let (reader, gate) = gated_pack(MULTI, 4, 0);
    let mut edits = reader.edits(ChunkEditLimits::default()).unwrap();
    let mut stream = reader.into_stream();
    let request = stream.request(VIEW).unwrap();
    assert!(
        stream
            .poll_editable(|job| submit(&mut host, job))
            .unwrap()
            .is_none()
    );
    gate.entered.recv().unwrap();
    let mut other = stream.edits(ChunkEditLimits::default()).unwrap();
    let cell = VIEW.origin;
    edits
        .apply_batch(&[ChunkEdit::Erase { layer: 0, cell }])
        .unwrap();
    gate.release.send(Action::Read).unwrap();
    flush(&mut host);
    edits
        .apply_batch(&[ChunkEdit::Solid { cell, solid: true }])
        .unwrap();
    let mut frame = stream.poll_editable(no_submit).unwrap().unwrap();
    assert_eq!(frame.request(), Some(request));
    assert_eq!(frame.frame().stats.read_bytes, 4 * PAGE);
    assert_eq!(frame.apply(&edits).unwrap(), 2);
    assert_eq!(frame.frame().map.cells()[0], None);
    assert!(frame.frame().map.solid()[0]);
    assert_eq!(gate.bytes.swap(0, Ordering::SeqCst), 4 * PAGE);

    other.restore(&edits.encode().unwrap()).unwrap();
    stream.request(VIEW).unwrap();
    dispatch(&mut stream, &mut host);
    flush(&mut host);
    let mut hit = stream.poll_editable(no_submit).unwrap().unwrap();
    assert_eq!(hit.frame().stats.cache_hits, 4);
    assert_eq!(hit.frame().map.cells()[0], Some(0));
    assert!(!hit.frame().map.solid()[0]);
    assert_eq!(hit.apply(&other).unwrap(), 2);
    assert_eq!(hit.frame().map, frame.frame().map);
    assert_eq!(gate.bytes.load(Ordering::SeqCst), 0);
}

#[test]
fn replacing_the_same_pack_discards_old_edits_until_explicit_restore() {
    let mut host = pool();
    let (old, gate) = gated(0);
    let mut stream = old.into_stream();
    let mut edits = stream.edits(ChunkEditLimits::default()).unwrap();
    edits
        .apply_batch(&[ChunkEdit::Erase {
            layer: 0,
            cell: BOTH.origin,
        }])
        .unwrap();
    stream.request(BOTH).unwrap();
    dispatch(&mut stream, &mut host);
    gate.entered.recv().unwrap();
    let (replacement, _) = gated(2);
    let next = stream.replace_map(replacement).unwrap();
    let request = stream.request(BOTH).unwrap();
    gate.release.send(Action::Read).unwrap();
    flush(&mut host);
    dispatch(&mut stream, &mut host);
    flush(&mut host);
    let mut visible = stream.poll_editable(no_submit).unwrap().unwrap();
    assert_eq!(request.generation, next);
    assert_eq!(visible.request(), Some(request));
    assert_eq!(stream.stats().discarded, 1);
    assert!(matches!(
        visible.apply(&edits),
        Err(ChunkEditError::WrongGeneration)
    ));
    assert_eq!(visible.frame().map.cells()[0], Some(0));
    let mut rebound = stream.edits(ChunkEditLimits::default()).unwrap();
    rebound.restore(&edits.encode().unwrap()).unwrap();
    assert_eq!(visible.apply(&rebound).unwrap(), 1);
    assert_eq!(visible.frame().map.cells()[0], None);
    stream.close();
    assert!(matches!(
        stream.edits(ChunkEditLimits::default()),
        Err(ChunkEditError::Closed)
    ));
    assert!(matches!(
        stream.poll_editable(no_submit),
        Err(ChunkStreamError::Closed)
    ));
}
