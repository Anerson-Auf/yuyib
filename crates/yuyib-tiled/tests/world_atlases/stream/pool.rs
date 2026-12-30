use super::*;
use std::{
    convert::Infallible,
    io::{self, SeekFrom},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
};
use yuyib_assets::AssetLoader;

type Host = AssetLoader<(), Infallible>;

fn host() -> Host {
    #[expect(
        clippy::default_trait_access,
        reason = "TaskPoolConfig belongs to the host"
    )]
    let pool = Host::new(Default::default()).unwrap();
    assert_eq!(pool.task_pool_config().workers(), 1);
    pool
}

fn submit(host: &mut Host, job: WorldJob) -> Result<(), AssetLoadSubmitError> {
    host.try_load("floor", move |_| {
        job();
        Ok(())
    })
    .map(drop)
}

fn flush(host: &mut Host) {
    let (wake, event) = mpsc::sync_channel(1);
    submit(host, Box::new(move || wake.send(()).unwrap())).unwrap();
    event.recv().unwrap();
}

enum Action {
    Read,
    Fail,
    Panic,
}

struct Slow {
    file: Cursor<&'static [u8]>,
    gate: Option<(SyncSender<()>, Receiver<Action>)>,
    bytes: Arc<AtomicUsize>,
}

impl Read for Slow {
    fn read(&mut self, data: &mut [u8]) -> io::Result<usize> {
        if data.len() == 470
            && let Some((entered, release)) = self.gate.take()
        {
            entered.send(()).unwrap();
            match release.recv() {
                Ok(Action::Read) => {}
                Ok(Action::Panic) => panic!("controlled floor read panic"),
                Ok(Action::Fail) | Err(_) => {
                    return Err(io::Error::other("controlled read failure"));
                }
            }
        }
        let count = self.file.read(data)?;
        self.bytes.fetch_add(count, Ordering::SeqCst);
        Ok(count)
    }
}

impl Seek for Slow {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

struct Pending {
    stream: LdtkWorldStream<Slow>,
    textures: Assets<Texture>,
    release: SyncSender<Action>,
    bytes: Arc<AtomicUsize>,
}

fn during_upper_read(host: &mut Host) -> Pending {
    let (notify, entered) = mpsc::sync_channel(1);
    let (release, wait) = mpsc::sync_channel(1);
    let bytes = Arc::new(AtomicUsize::new(0));
    let reader = Slow {
        file: Cursor::new(PACK),
        gate: Some((notify, wait)),
        bytes: Arc::clone(&bytes),
    };
    let (mut stream, textures, _) = open(reader, Limits::default());
    let open_bytes = bytes.swap(0, Ordering::SeqCst);
    assert_eq!(open_bytes, stream.stats().opening_bytes);
    assert_eq!(open_bytes, PACK.len() - 298 - 470 - 251 + 2 * 33);
    select(&mut stream, &textures, &[LOWER]);
    assert_eq!(bytes.swap(0, Ordering::SeqCst), 298 + 119);
    stream.request(&[UPPER]).unwrap();
    assert!(
        stream
            .poll(&textures, |job| submit(host, job))
            .unwrap()
            .is_none()
    );
    entered.recv().unwrap();
    Pending {
        stream,
        textures,
        release,
        bytes,
    }
}

#[test]
fn rapid_changes_during_blocked_io_submit_one_job_and_skip_the_stale_png() {
    let mut host = host();
    let Pending {
        mut stream,
        textures,
        release,
        bytes,
    } = during_upper_read(&mut host);
    for _ in 0..256 {
        stream.request(&[UPPER, LOWER]).unwrap();
        stream.request(&[LOWER]).unwrap();
        assert!(
            stream
                .poll(&textures, |_| panic!("second job in flight"))
                .unwrap()
                .is_none()
        );
        assert!(stream.level(LOWER).is_some());
    }
    release.send(Action::Read).unwrap();
    flush(&mut host);
    drain(&mut stream, &textures).unwrap();
    assert_eq!(bytes.load(Ordering::SeqCst), 470);
    assert_eq!(stream.stats().level_hits, 1);
    assert_eq!(stream.stats().resident_levels, 1);
    assert_eq!(stream.stats().atlas_reads, 1);
    assert!(stream.level(UPPER).is_none());
}

#[test]
fn no_join_on_close_or_drop_during_a_read() {
    for close in [true, false] {
        let mut host = host();
        let Pending {
            mut stream,
            textures,
            release,
            bytes,
        } = during_upper_read(&mut host);
        if close {
            stream.close();
            stream.close();
            assert!(matches!(stream.request(&[UPPER]), Err(Error::Closed)));
            assert!(matches!(
                advance(&mut stream, &textures),
                Err(Error::Closed)
            ));
        }
        drop(stream);
        release.send(Action::Read).unwrap();
        flush(&mut host);
        assert_eq!(bytes.load(Ordering::SeqCst), 470);
    }
}

#[test]
fn failed_io_retries_but_reader_panic_requires_reopening() {
    for panic in [false, true] {
        let mut host = host();
        let Pending {
            mut stream,
            textures,
            release,
            ..
        } = during_upper_read(&mut host);
        release
            .send(if panic { Action::Panic } else { Action::Fail })
            .unwrap();
        flush(&mut host);
        let err = advance(&mut stream, &textures).unwrap_err();
        assert!(stream.level(LOWER).is_some());
        assert!(stream.level(UPPER).is_none());
        if panic {
            assert!(matches!(err, Error::WorkerPanicked));
            assert!(matches!(
                advance(&mut stream, &textures),
                Err(Error::WorkerPanicked)
            ));
        } else {
            assert!(matches!(err, Error::Io(_)));
            select(&mut stream, &textures, &[UPPER]);
            assert!(stream.level(UPPER).is_some());
        }
    }
}

#[test]
fn full_queue_lost_job_and_superseded_completion_do_not_publish() {
    let (mut stream, textures, _) = open(Cursor::new(PACK), Limits::default());
    let first = stream.request(&[LOWER]).unwrap();
    let full = AssetLoadSubmitError::Full { capacity: 1 };
    assert!(matches!(
        stream.poll(&textures, |_| Err(full)),
        Err(Error::Submit(_))
    ));
    assert_eq!(stream.pending(), Some(first));
    stream.poll(&textures, |_| Ok(())).unwrap();
    assert!(
        matches!(advance(&mut stream, &textures), Err(Error::TaskDropped(Some(id))) if id == first)
    );
    assert!(stream.active().is_none());
    stream.request(&[LOWER]).unwrap();
    advance(&mut stream, &textures).unwrap();
    advance(&mut stream, &textures).unwrap();
    // Complete response is waiting in the channel. The ID is already stale.
    stream.request(&[UPPER]).unwrap();
    advance(&mut stream, &textures).unwrap();
    assert!(stream.active().is_none());
    drain(&mut stream, &textures).unwrap();
    assert!(stream.level(UPPER).is_some());
    assert_eq!(stream.stats().resident_levels, 1);
}

#[test]
fn a_dropped_retirement_is_retried_without_republishing_or_reading() {
    let (mut stream, textures, _) = open(Cursor::new(PACK), Limits::default());
    select(&mut stream, &textures, &[LOWER]);
    let unload = stream.request(&[]).unwrap();
    advance(&mut stream, &textures).unwrap();
    assert_eq!(advance(&mut stream, &textures).unwrap(), Some(unload));
    assert!(stream.active().is_none());
    assert!(!stream.is_idle());
    stream.poll(&textures, |_| Ok(())).unwrap();
    assert!(matches!(
        advance(&mut stream, &textures),
        Err(Error::TaskDropped(None))
    ));
    assert!(!stream.is_idle());
    drain(&mut stream, &textures).unwrap();
    let stats = stream.stats();
    assert_eq!(
        (
            stats.resident_bytes,
            stats.level_unloads,
            stats.atlas_evictions
        ),
        (0, 1, 1)
    );
    assert_eq!(stats.read_bytes, 298 + 119);
}
