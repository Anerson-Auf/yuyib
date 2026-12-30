//! Single-step driver for deterministic checks. The pool tests use a real worker.
mod autosave;
mod edits;
mod faults;
mod pool;

use super::*;
use std::io::{Cursor, Read, Seek};
use yuyib_tiled::cook::world::{
    MAX_LOADED_LEVELS,
    stream::{
        AssetLoadSubmitError, LdtkWorldReader, LdtkWorldStream, WorldJob, WorldRequest,
        WorldStreamError as Error, WorldStreamLimits as Limits,
    },
};

fn open<R: Read + Seek + Send + 'static>(
    reader: R,
    limits: Limits,
) -> (LdtkWorldStream<R>, Assets<Texture>, Vec<TextureHandle>) {
    let reader = LdtkWorldReader::open(reader).unwrap();
    let mut textures = Assets::new();
    let handles: Vec<_> = reader
        .atlases()
        .iter()
        .map(|image| {
            let [w, h] = image.image_pixel_size;
            textures.insert(Texture::new(TextureSize::new(w, h).unwrap()))
        })
        .collect();
    let stream = reader
        .into_stream(&textures, &handles, [1.; 2], limits)
        .unwrap();
    (stream, textures, handles)
}

fn advance<R: Read + Seek + Send + 'static>(
    stream: &mut LdtkWorldStream<R>,
    textures: &Assets<Texture>,
) -> Result<Option<WorldRequest>, Error> {
    let mut task = None;
    let ready = stream.poll(textures, |job| {
        task = Some(job);
        Ok(())
    })?;
    if let Some(job) = task {
        job();
    } else {
        assert!(ready.is_some() || stream.is_idle());
    }
    Ok(ready)
}

fn drain<R: Read + Seek + Send + 'static>(
    stream: &mut LdtkWorldStream<R>,
    textures: &Assets<Texture>,
) -> Result<(), Error> {
    let mut expected = stream.pending();
    for _ in 0..80 {
        if stream.is_idle() {
            assert!(expected.is_none());
            return Ok(());
        }
        if let Some(ready) = advance(stream, textures)? {
            assert_eq!(expected.take(), Some(ready));
        }
    }
    panic!("more tasks than the pack's maximum number of records");
}

fn select<R: Read + Seek + Send + 'static>(
    stream: &mut LdtkWorldStream<R>,
    textures: &Assets<Texture>,
    levels: &[&str],
) {
    stream.request(levels).unwrap();
    drain(stream, textures).unwrap();
}

#[test]
fn streamed_frames_navigation_and_shared_handles_match_in_memory_world() {
    let reference = LdtkAtlasWorldPack::open(PACK).unwrap();
    let (mut stream, textures, handles) = open(Cursor::new(PACK), Limits::default());
    assert_eq!(stream.layout(), reference.world.layout());
    for iid in [LOWER, UPPER, "absent"] {
        assert_eq!(stream.origin_px(iid), reference.world.origin_px(iid));
        assert_eq!(stream.depth(iid), reference.world.depth(iid));
    }
    assert_eq!(stream.stats().read_bytes, 0);
    let mut loaded = reference
        .bind_levels(&[LOWER, UPPER], &textures, &handles, [1.; 2])
        .unwrap();
    let mut shared = None;
    for (iid, path_len, reads, hits, images) in [
        (LOWER, 8, 1, 0, 1),
        (UPPER, 4, 2, 1, 2),
        (LOWER, 8, 2, 2, 1),
        (UPPER, 4, 2, 4, 2),
    ] {
        select(&mut stream, &textures, &[iid]);
        let active = stream.active().unwrap();
        let at = loaded.activate_at_px(iid, [4., 4.]).unwrap();
        let saved = loaded.active_point(at).unwrap();
        let back = active.world_at_px(&saved.iid, saved.local_px).unwrap();
        assert_eq!(back.map(f32::to_bits), at.map(f32::to_bits));
        assert!(active.world_at_px(iid, [32., 0.]).is_err());
        assert!(active.world_at_px(iid, [f32::NAN, 0.]).is_err());
        assert_eq!(active.active_point(at), loaded.active_point(at));
        assert_eq!(demo::frame(active).unwrap(), demo::frame(&loaded).unwrap());
        assert_eq!(
            active
                .navigation(iid)
                .unwrap()
                .find_path([0, 0], [3, 0])
                .unwrap()
                .len(),
            path_len
        );
        assert!(
            stream
                .level(if iid == LOWER { UPPER } else { LOWER })
                .is_none()
        );
        assert_eq!(stream.images().len(), images);
        for image in stream.images() {
            assert_eq!(image.handle, handles[image.slot]);
            assert_eq!(image.png, reference.atlases.images()[image.slot].png);
            if image.slot == 1 {
                let ptr = image.png.as_ptr();
                assert_eq!(*shared.get_or_insert(ptr), ptr);
            }
        }
        let stats = stream.stats();
        assert_eq!((stats.atlas_reads, stats.atlas_hits), (reads, hits));
        assert_eq!(stats.resident_levels, 1);
        assert!(stats.is_cached(1));
        assert!(!stats.is_cached(usize::MAX));
    }
    assert_eq!(stream.stats().level_unloads, 3);
    select(&mut stream, &textures, &[]);
    let stats = stream.stats();
    assert_eq!(
        (
            stats.resident_bytes,
            stats.resident_levels,
            stats.cached_atlases()
        ),
        (0, 0, 0)
    );
    assert_eq!((stats.level_unloads, stats.atlas_evictions), (4, 2));
    assert!(stream.active().is_none());
}

#[test]
fn prefetch_and_reorder_bind_no_duplicate_data_in_any_record_order() {
    let mut records = entries();
    records.reverse();
    for _ in 0..records.len() {
        records.rotate_left(1);
        let pack = encode_ypack(&records).unwrap();
        let (mut stream, textures, handles) = open(Cursor::new(pack), Limits::default());
        select(&mut stream, &textures, &[LOWER, UPPER]);
        let both = stream.stats();
        assert_eq!(
            (both.level_reads, both.atlas_reads, both.resident_levels),
            (2, 2, 2)
        );
        let upper = std::ptr::from_ref(stream.level(UPPER).unwrap());
        select(&mut stream, &textures, &[UPPER, LOWER]);
        assert_eq!(std::ptr::from_ref(stream.active().unwrap()), upper);
        assert_eq!(
            stream.images().map(|i| i.handle).collect::<Vec<_>>(),
            handles
        );
        let warm = stream.stats();
        assert_eq!(warm.read_bytes, both.read_bytes);
        assert_eq!((warm.level_hits, warm.atlas_hits), (2, 2));
        assert_eq!(warm.peak_bytes, both.resident_bytes);
        select(&mut stream, &textures, &[LOWER]);
        assert_eq!(stream.stats().read_bytes, both.read_bytes);
        assert_eq!(stream.stats().level_unloads, 1);
        assert!(stream.level(UPPER).is_none());
    }
}

#[test]
fn zero_idle_quota_keeps_the_shared_slot_but_evicts_the_other_png() {
    let limits = Limits {
        max_idle_atlas_bytes: 0,
        ..Limits::default()
    };
    let (mut stream, textures, _) = open(Cursor::new(PACK), limits);
    select(&mut stream, &textures, &[UPPER]);
    select(&mut stream, &textures, &[LOWER]);
    assert!(!stream.stats().is_cached(0));
    assert_eq!(stream.stats().cached_atlases(), 1);
    let before = stream.stats().read_bytes;
    select(&mut stream, &textures, &[UPPER]);
    assert_eq!(stream.stats().read_bytes - before, 470 + 132);
    assert_eq!(
        (stream.stats().atlas_reads, stream.stats().atlas_hits),
        (3, 2)
    );
}

#[test]
fn budget_covers_both_sides_of_transition_and_allows_explicit_release() {
    let (mut reference, textures, _) = open(Cursor::new(PACK), Limits::default());
    select(&mut reference, &textures, &[LOWER, UPPER]);
    let exact = reference.stats().resident_bytes;
    for max_bytes in [exact, exact - 1] {
        let (mut stream, textures, _) = open(
            Cursor::new(PACK),
            Limits {
                max_bytes,
                ..Limits::default()
            },
        );
        select(&mut stream, &textures, &[LOWER]);
        let before = stream.stats().resident_bytes;
        stream.request(&[UPPER]).unwrap();
        if max_bytes == exact {
            drain(&mut stream, &textures).unwrap();
            assert_eq!(stream.stats().peak_bytes, exact);
        } else {
            assert!(matches!(
                drain(&mut stream, &textures),
                Err(Error::World(WorldError::Map(MapCookError::Limit {
                    field: "world stream bytes",
                    ..
                })))
            ));
            assert!(stream.level(LOWER).is_some());
            drain(&mut stream, &textures).unwrap();
            assert_eq!(stream.stats().resident_bytes, before);
            assert_eq!(stream.stats().atlas_reads, 1);
            select(&mut stream, &textures, &[]);
            select(&mut stream, &textures, &[UPPER]);
        }
        assert!(stream.level(UPPER).is_some());
        assert!(stream.stats().peak_bytes <= max_bytes);
    }
}

#[test]
fn invalid_selection_preserves_valid_work_and_equal_requests_coalesce() {
    let (mut stream, textures, _) = open(Cursor::new(PACK), Limits::default());
    let request = stream.request(&[LOWER]).unwrap();
    advance(&mut stream, &textures).unwrap();
    for invalid in [
        &["unknown"][..],
        &[""],
        &[UPPER, UPPER],
        &[LOWER; MAX_LOADED_LEVELS + 1],
    ] {
        assert!(stream.request(invalid).is_err());
    }
    assert_eq!(stream.request(&[LOWER]).unwrap(), request);
    assert!(stream.active().is_none());
    drain(&mut stream, &textures).unwrap();
    assert_eq!(stream.stats().level_reads, 1);
    stream.request(&[UPPER]).unwrap();
    advance(&mut stream, &textures).unwrap();
    advance(&mut stream, &textures).unwrap();
    stream.cancel();
    drain(&mut stream, &textures).unwrap();
    assert_eq!(stream.stats().resident_levels, 1);
    assert!(stream.level(LOWER).is_some());
}

#[cfg(feature = "source-import")]
pub(super) fn verify_lru(bytes: Vec<u8>) {
    // Three equally sized records. The inactive image from the first transition
    // fits the idle quota, but must make room for the third floor.
    let (mut probe, textures, _) = open(Cursor::new(bytes.clone()), Limits::default());
    select(&mut probe, &textures, &["floor-0", "floor-1"]);
    let exact = probe.stats().peak_bytes;
    let (mut tight, textures, _) = open(
        Cursor::new(bytes.clone()),
        Limits {
            max_bytes: exact,
            ..Limits::default()
        },
    );
    for iid in ["floor-0", "floor-1", "floor-2"] {
        select(&mut tight, &textures, &[iid]);
    }
    let stats = tight.stats();
    assert_eq!(stats.peak_bytes, exact);
    assert!(!stats.is_cached(0) && stats.is_cached(1) && stats.is_cached(2));
    assert_eq!(stats.atlas_evictions, 1);

    let limits = Limits {
        max_bytes: 32 * 1024,
        max_idle_atlas_bytes: 700,
    };
    let (mut stream, textures, _) = open(Cursor::new(bytes), limits);
    for iid in ["floor-0", "floor-1", "floor-0", "floor-63"] {
        select(&mut stream, &textures, &[iid]);
    }
    let stats = stream.stats();
    assert_eq!(
        (stats.atlas_reads, stats.atlas_hits, stats.atlas_evictions),
        (3, 1, 1)
    );
    assert!(stats.is_cached(63) && stats.is_cached(0) && !stats.is_cached(1));
    for i in 0..64 {
        select(&mut stream, &textures, &[&format!("floor-{i}")]);
        let stats = stream.stats();
        assert_eq!(stats.cached_atlases(), 2);
        assert_eq!(stats.resident_levels, 1);
        assert!(stats.is_cached(i) && stats.peak_bytes <= limits.max_bytes);
    }
}

#[cfg(feature = "source-import")]
pub(super) fn verify_aliases(bytes: Vec<u8>) {
    let (mut stream, textures, handles) = open(Cursor::new(bytes), Limits::default());
    assert_eq!(handles.len(), 1);
    for start in (0..64).step_by(MAX_LOADED_LEVELS) {
        let ids = (start..start + MAX_LOADED_LEVELS)
            .map(|i| format!("floor-{i}"))
            .collect::<Vec<_>>();
        let levels: Vec<_> = ids.iter().map(String::as_str).collect();
        select(&mut stream, &textures, &levels);
        for id in levels {
            let level = stream.level(id).unwrap().levels.active().unwrap();
            assert_eq!(level.map.regions()[0].texture(), handles[0]);
        }
        assert_eq!(stream.images().len(), 1);
    }
    let stats = stream.stats();
    assert_eq!(
        (stats.level_reads, stats.atlas_reads, stats.atlas_hits),
        (64, 1, 7)
    );
}

#[cfg(feature = "source-import")]
pub(super) fn measure_residency(bytes: Vec<u8>, count: usize) {
    let limits = Limits {
        max_bytes: 1024 * 1024,
        ..Limits::default()
    };
    let start = std::time::Instant::now();
    let (mut stream, textures, _) = open(Cursor::new(bytes), limits);
    let opening = start.elapsed();
    let start = std::time::Instant::now();
    for i in 0..64 {
        select(&mut stream, &textures, &[&format!("floor-{}", i % count)]);
        let stats = stream.stats();
        assert_eq!(stats.resident_levels, 1);
        assert!(stats.peak_bytes <= limits.max_bytes);
    }
    let stats = stream.stats();
    assert_eq!((stats.level_reads, stats.level_unloads), (64, 63));
    assert_eq!((stats.atlas_reads, stats.atlas_hits), (2, 62));
    println!(
        "stream_levels={count} open={opening:?} transitions64={:?} stats={stats:?}",
        start.elapsed()
    );
    select(&mut stream, &textures, &[]);
    assert_eq!(stream.stats().resident_bytes, 0);
}
