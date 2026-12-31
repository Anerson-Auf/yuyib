use super::*;
use crate::{Command, UiImages, hud, model::STEP, terrain::LIGHTS};

fn game() -> Game {
    Game::new(hud::viewport(hud::SIZE), UiImages::default()).unwrap()
}

fn press(slot: &mut Slot, game: &mut Game, action: SlotAction) -> bool {
    game.command(Command::Checkpoint(action));
    slot.update(game, Instant::now())
}

fn advance(game: &mut Game) {
    game.command(Command::Visit(1));
    game.tick(Duration::ZERO).unwrap();
    game.tick(STEP * 3 + STEP / 2).unwrap();
}

struct TestFile(PathBuf);

impl TestFile {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("yuyib-beacon-{name}-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        Self(dir.join("маршрут.ybcn"))
    }

    fn staging(&self) -> PathBuf {
        self.0.with_file_name("маршрут.ybcn.yuyib-part")
    }
}

impl Drop for TestFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.staging());
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_dir(self.0.parent().unwrap());
    }
}

#[test]
fn empty_and_completed_memory_slots_are_local_and_expire_the_notice() {
    let mut slot = Slot::default();
    let mut game = game();
    let before = game.checkpoint().unwrap();
    assert!(!press(&mut slot, &mut game, SlotAction::Load));
    assert_eq!(game.checkpoint().unwrap(), before);
    assert_eq!(game.status.feedback, Some("Нет сохранения  ·  F5"));
    advance(&mut game);
    let at = game.route.position();
    assert!(!press(&mut slot, &mut game, SlotAction::Save));
    assert!(slot.file.is_none() && slot.writing.is_none());
    game.command(Command::Stop);
    assert!(press(&mut slot, &mut game, SlotAction::Load));
    assert_eq!(game.route.position(), at);
    assert_eq!(game.route.destination(), Some(LIGHTS[1]));
    let until = slot.deadline(Instant::now()).unwrap();
    assert!(!slot.update(&mut game, until));
    assert!(game.status.feedback.is_none());
    assert_eq!(slot.deadline(until), None);
}

#[test]
fn disk_slot_survives_two_sessions_and_an_atomic_replacement() {
    let file = TestFile::new("roundtrip");
    let mut first = Slot::default();
    let mut trip = game();
    first.open(file.0.clone(), &mut trip).unwrap();
    assert!(!file.0.exists());
    advance(&mut trip);
    let bytes = trip.checkpoint().unwrap();
    assert!(bytes.len() < MAX_SLOT_BYTES);
    press(&mut first, &mut trip, SlotAction::Save);
    assert!(first.writing.is_some());
    first.finish().unwrap();
    assert_eq!(fs::read(&file.0).unwrap(), bytes);
    assert!(!file.staging().exists());

    let mut next = Slot::default();
    let mut resumed = game();
    next.open(file.0.clone(), &mut resumed).unwrap();
    assert_eq!(resumed.checkpoint().unwrap(), bytes);
    resumed.command(Command::Bridge);
    press(&mut next, &mut resumed, SlotAction::Save);
    next.finish().unwrap();
    let updated = resumed.checkpoint().unwrap();
    assert_ne!(bytes, updated);
    assert_eq!(fs::read(&file.0).unwrap(), updated);
    assert!(!file.staging().exists());

    // An older session cannot overwrite a more recent successful save.
    press(&mut first, &mut trip, SlotAction::Save);
    assert_eq!(first.finish().unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read(&file.0).unwrap(), updated);
    assert_eq!(first.saved, Some(bytes));
    assert!(!file.staging().exists());
}

#[test]
fn unrelated_oversized_and_pending_files_are_never_replaced() {
    let file = TestFile::new("busy");
    let mut slot = Slot::default();
    let mut trip = game();
    let snapshot = trip.checkpoint().unwrap();
    fs::write(&file.0, b"unrelated").unwrap();
    assert!(slot.open(file.0.clone(), &mut trip).is_err());
    press(&mut slot, &mut trip, SlotAction::Save);
    assert!(slot.file.is_none());
    assert_eq!(fs::read(&file.0).unwrap(), b"unrelated");
    fs::write(&file.0, vec![1; MAX_SLOT_BYTES + 1]).unwrap();
    assert_eq!(read(&file.0).unwrap_err().kind(), ErrorKind::InvalidData);
    assert_eq!(trip.checkpoint().unwrap(), snapshot);
    fs::write(&file.0, &snapshot).unwrap();
    slot.open(file.0.clone(), &mut trip).unwrap();
    fs::write(file.staging(), b"in use").unwrap();
    advance(&mut trip);
    press(&mut slot, &mut trip, SlotAction::Save);
    assert_eq!(slot.finish().unwrap_err().kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read(file.staging()).unwrap(), b"in use");
    assert_eq!(fs::read(&file.0).unwrap(), snapshot);
    assert!(press(&mut slot, &mut trip, SlotAction::Load));
    assert_eq!(trip.checkpoint().unwrap(), snapshot);
}
