use super::edits::{lower_commands, route};
use super::*;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use yuyib_tiled::cook::world::stream::{
    AutosaveError, LdtkAutosave, LevelEdit, Recovery, WorldEditError, WorldEditLimits,
};

const PRIMARY: &str = "world-edits.ypack";
const BACKUP: &str = "world-edits.backup.ypack";
type Session = LdtkAutosave<Cursor<&'static [u8]>>;

struct Profile(PathBuf);

impl Profile {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let path = std::env::temp_dir().join(format!(
                "ldtk-save-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&path) {
                Ok(()) => return Self(path),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => panic!("{e}"),
            }
        }
    }

    fn session(
        &self,
        limits: WorldEditLimits,
    ) -> Result<(Session, Assets<Texture>), AutosaveError> {
        let (textures, handles) = textures(&LdtkAtlasWorldPack::open(PACK).unwrap());
        let session = LdtkWorldReader::open(Cursor::new(PACK))
            .unwrap()
            .into_autosave(
                &textures,
                &handles,
                [1.; 2],
                Limits::default(),
                limits,
                &self.0,
            )?;
        Ok((session, textures))
    }

    fn open(&self) -> (Session, Assets<Texture>) {
        self.session(WorldEditLimits::default()).unwrap()
    }

    fn dirty(&self) -> (Session, Assets<Texture>) {
        let (mut session, textures) = self.open();
        show(&mut session, &textures, &[LOWER]);
        session.apply_batch(LOWER, &lower_commands()).unwrap();
        assert!(session.is_dirty());
        (session, textures)
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        for name in [PRIMARY, BACKUP, "world-edits.lock", ".ypack-0-0.tmp"] {
            let _ = fs::remove_file(self.0.join(name));
        }
        if !std::thread::panicking() {
            fs::remove_dir(&self.0).unwrap();
        }
    }
}

fn queued(session: &mut Session, textures: &Assets<Texture>) -> WorldJob {
    let mut task = None;
    assert_eq!(
        session
            .poll(textures, |job| {
                task = Some(job);
                Ok(())
            })
            .unwrap(),
        None
    );
    task.unwrap()
}

fn finish(session: &mut Session, textures: &Assets<Texture>) -> Result<(), AutosaveError> {
    let mut expected = session.stream().pending();
    for _ in 0..80 {
        if session.is_idle() {
            assert!(expected.is_none());
            return Ok(());
        }
        if let Some(ticket) = session.poll(textures, |job| {
            job();
            Ok(())
        })? {
            assert_eq!(expected.take(), Some(ticket));
        }
    }
    panic!("transition did not finish")
}

fn show(session: &mut Session, textures: &Assets<Texture>, ids: &[&str]) {
    session.request(ids).unwrap();
    finish(session, textures).unwrap();
}

#[test]
fn unload_waits_for_publication_and_the_latest_selection_wins() {
    let dir = Profile::new();
    let (mut s, t) = dir.dirty();
    assert_eq!(s.recovery(), Recovery::New);
    show(&mut s, &t, &[LOWER, UPPER]);
    assert_eq!(route(s.stream().active().unwrap()), 4);
    let primary = dir.0.join(PRIMARY);
    assert!(!primary.exists());
    s.request(&[UPPER]).unwrap();
    let job = queued(&mut s, &t);
    assert!(!primary.exists());
    assert!(matches!(
        s.apply_batch(LOWER, &[]),
        Err(AutosaveError::Busy)
    ));
    let last = s.request(&[]).unwrap();
    assert!(s.request(&["unknown"]).is_err());
    assert_eq!(s.stream().pending(), Some(last));
    assert_eq!(
        s.poll(&t, |_| panic!("duplicate submission")).unwrap(),
        None
    );
    assert_eq!(s.stream().stats().resident_levels, 2);
    job();
    assert!(s.is_dirty());
    assert!(s.stream().level(LOWER).is_some());
    let bytes = s.edits().encode().unwrap();
    assert_eq!(fs::read(&primary).unwrap(), bytes);
    assert_eq!(fs::read(dir.0.join(BACKUP)).unwrap(), bytes);
    finish(&mut s, &t).unwrap();
    assert!(!s.is_dirty());
    assert_eq!(s.stream().stats().resident_bytes, 0);
    drop(s);
    let (mut s, t) = dir.open();
    assert_eq!(s.recovery(), Recovery::Primary);
    show(&mut s, &t, &[LOWER]);
    assert_eq!(route(s.stream().active().unwrap()), 4);
    s.apply_batch(LOWER, &lower_commands()).unwrap();
    assert!(!s.is_dirty());
    s.apply_batch(LOWER, &[LevelEdit::ResetSolid { cell: [1, 0] }])
        .unwrap();
    show(&mut s, &t, &[UPPER]);
    assert!(!s.is_dirty());
    drop(s);
    assert_eq!(dir.open().0.edits().len(), 3);
}

#[test]
fn queue_full_dropped_job_and_cancel_leave_a_retryable_floor() {
    let dir = Profile::new();
    let (mut s, t) = dir.dirty();
    let ticket = s.request(&[]).unwrap();
    assert!(matches!(
        s.poll(&t, |_| Err(AssetLoadSubmitError::Full { capacity: 1 })),
        Err(AutosaveError::Stream(Error::Submit(_)))
    ));
    assert_eq!(s.stream().pending(), Some(ticket));
    drop(queued(&mut s, &t));
    assert!(matches!(finish(&mut s, &t), Err(AutosaveError::Dropped)));
    assert!(s.is_dirty() && s.is_idle());
    assert!(s.stream().level(LOWER).is_some());
    s.request(&[]).unwrap();
    let job = queued(&mut s, &t);
    s.cancel();
    assert!(!s.is_idle());
    job();
    finish(&mut s, &t).unwrap();
    assert!(s.stream().level(LOWER).is_some());
    assert!(!s.is_dirty());
}

#[test]
fn writer_lock_outlives_the_owner_until_the_queued_job_returns() {
    let dir = Profile::new();
    let (mut s, t) = dir.dirty();
    s.request(&[]).unwrap();
    let job = queued(&mut s, &t);
    drop(s);
    assert!(matches!(
        dir.session(WorldEditLimits::default()),
        Err(AutosaveError::Locked)
    ));
    job();
    assert_eq!(dir.open().0.edits().len(), 4);
}

#[test]
fn failed_rename_of_either_file_keeps_the_floor_and_allows_retry() {
    for name in [PRIMARY, BACKUP] {
        let dir = Profile::new();
        let (mut s, t) = dir.dirty();
        let blocker = dir.0.join(name);
        fs::create_dir(&blocker).unwrap();
        s.request(&[UPPER]).unwrap();
        assert!(matches!(finish(&mut s, &t), Err(AutosaveError::Write(_))));
        assert!(s.is_dirty() && s.is_idle());
        assert!(s.stream().level(LOWER).is_some());
        assert!(s.stream().level(UPPER).is_none());
        assert_eq!(dir.0.join(PRIMARY).is_file(), name == BACKUP);
        fs::remove_dir(&blocker).unwrap();
        show(&mut s, &t, &[UPPER]);
        assert!(!s.is_dirty());
        assert_eq!(
            fs::read(dir.0.join(PRIMARY)).unwrap(),
            fs::read(dir.0.join(BACKUP)).unwrap()
        );
    }
}

#[test]
fn truncated_missing_or_corrupt_primary_recovers_and_heals_without_using_staging_files() {
    let dir = Profile::new();
    let (mut s, t) = dir.dirty();
    show(&mut s, &t, &[]);
    let bytes = s.edits().encode().unwrap();
    drop(s);
    let primary = dir.0.join(PRIMARY);
    let scratch = dir.0.join(".ypack-0-0.tmp");
    fs::write(&scratch, b"incomplete").unwrap();
    let mut damaged = bytes.clone();
    *damaged.last_mut().unwrap() ^= 1;
    for input in [Some(damaged), Some(bytes[..30].to_vec()), None] {
        if let Some(input) = input {
            fs::write(&primary, input).unwrap();
        } else {
            fs::remove_file(&primary).unwrap();
        }
        let (mut s, t) = dir.open();
        assert_eq!(s.recovery(), Recovery::Backup);
        assert!(s.is_dirty());
        show(&mut s, &t, &[LOWER]);
        assert_eq!(route(s.stream().active().unwrap()), 4);
        show(&mut s, &t, &[]);
        assert_eq!(fs::read(&primary).unwrap(), bytes);
        assert_eq!(fs::read(&scratch).unwrap(), b"incomplete");
    }
    fs::write(&primary, b"bad").unwrap();
    fs::write(dir.0.join(BACKUP), b"bad").unwrap();
    assert!(dir.session(WorldEditLimits::default()).is_err());
    fs::remove_file(dir.0.join(BACKUP)).unwrap();
    assert!(dir.session(WorldEditLimits::default()).is_err());
}

#[test]
fn newer_primary_cannot_roll_back_on_wrong_world_or_smaller_limits() {
    let dir = Profile::new();
    let (mut s, t) = dir.dirty();
    show(&mut s, &t, &[]);
    let primary = dir.0.join(PRIMARY);
    let saved = fs::read(&primary).unwrap();
    drop(s);
    let (clean, _, _) = open(Cursor::new(PACK), Limits::default());
    let empty = clean
        .edits(WorldEditLimits::default())
        .unwrap()
        .encode()
        .unwrap();
    fs::write(dir.0.join(BACKUP), empty).unwrap();
    {
        let (s, _) = dir.open();
        assert_eq!(s.recovery(), Recovery::PrimaryOnly);
        assert!(s.is_dirty());
        assert_eq!(s.edits().len(), 4);
    }
    assert!(
        dir.session(WorldEditLimits {
            max_edits: 1,
            max_batch: 1
        })
        .is_err()
    );

    let mut future = saved.clone();
    future[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(&primary, &future).unwrap();
    assert!(dir.session(WorldEditLimits::default()).is_err());
    assert_eq!(fs::read(&primary).unwrap(), future);
    let other = malformed::altered_upper(|data| {
        let pos = data.windows(6).position(|w| w == b"Marker").unwrap();
        data[pos] = b'm';
    });
    let (other, _, _) = open(Cursor::new(other), Limits::default());
    let foreign = other
        .edits(WorldEditLimits::default())
        .unwrap()
        .encode()
        .unwrap();
    fs::write(&primary, &foreign).unwrap();
    assert!(matches!(
        dir.session(WorldEditLimits::default()),
        Err(AutosaveError::Edits(WorldEditError::WrongWorld))
    ));
    assert_eq!(fs::read(primary).unwrap(), foreign);
    assert_ne!(saved, foreign);
}

#[test]
fn interruption_between_renames_repairs_the_mirror_even_without_new_edits() {
    let dir = Profile::new();
    let (mut s, t) = dir.dirty();
    show(&mut s, &t, &[]);
    let saved = s.edits().encode().unwrap();
    drop(s);
    let backup = dir.0.join(BACKUP);
    let mut corrupt = saved.clone();
    *corrupt.last_mut().unwrap() ^= 1;
    for data in [None, Some(corrupt)] {
        if let Some(data) = data {
            fs::write(&backup, data).unwrap();
        } else {
            fs::remove_file(&backup).unwrap();
        }
        let (mut s, t) = dir.open();
        assert_eq!(s.recovery(), Recovery::PrimaryOnly);
        assert!(s.is_dirty());
        show(&mut s, &t, &[]);
        assert!(!s.is_dirty());
        assert_eq!(fs::read(&backup).unwrap(), saved);
        assert_eq!(fs::read(dir.0.join(PRIMARY)).unwrap(), saved);
    }
}

#[test]
fn clean_unload_skips_writes_and_resetting_the_last_row_persists_an_empty_save() {
    let dir = Profile::new();
    let (mut s, t) = dir.open();
    show(&mut s, &t, &[LOWER, UPPER]);
    assert!(
        s.apply_batch(
            LOWER,
            &[LevelEdit::Solid {
                cell: [9, 0],
                solid: true
            }]
        )
        .is_err()
    );
    assert!(!s.is_dirty());
    show(&mut s, &t, &[LOWER]);
    assert!(!dir.0.join(PRIMARY).exists() && !dir.0.join(BACKUP).exists());
    s.apply_batch(
        LOWER,
        &[LevelEdit::Solid {
            cell: [1, 0],
            solid: false,
        }],
    )
    .unwrap();
    show(&mut s, &t, &[]);
    drop(s);
    let (mut s, t) = dir.open();
    assert_eq!(s.edits().len(), 1);
    show(&mut s, &t, &[LOWER]);
    s.apply_batch(LOWER, &[LevelEdit::ResetSolid { cell: [1, 0] }])
        .unwrap();
    show(&mut s, &t, &[]);
    drop(s);
    let (mut s, t) = dir.open();
    assert_eq!(s.recovery(), Recovery::Primary);
    assert!(s.edits().is_empty() && !s.is_dirty());
    show(&mut s, &t, &[LOWER]);
    assert_eq!(route(s.stream().active().unwrap()), 8);
}
