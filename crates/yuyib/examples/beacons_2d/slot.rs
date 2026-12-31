//! One in-memory checkpoint by default. An explicit local file opts into
//! persistence. Read once before opening the window, write on one worker.

use std::{
    fs::{self, File},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    thread::{Builder, JoinHandle},
    time::{Duration, Instant},
};

use super::{
    Result,
    model::{Game, MAX_SLOT_BYTES, SlotAction},
};

#[cfg(test)]
#[path = "slot/tests.rs"]
mod tests;

#[derive(Default)]
pub struct Slot {
    file: Option<PathBuf>,
    saved: Option<Vec<u8>>,
    writing: Option<JoinHandle<io::Result<Vec<u8>>>>,
    notice_until: Option<Instant>,
}

impl Slot {
    pub fn open(&mut self, path: PathBuf, game: &mut Game) -> Result<()> {
        let saved = read(&path)?;
        if let Some(bytes) = &saved {
            game.restore(bytes)?;
            self.notify(game, "Игра загружена");
        }
        self.saved = saved;
        self.file = Some(path);
        Ok(())
    }

    pub fn notify(&mut self, game: &mut Game, message: &'static str) {
        game.status.feedback = Some(message);
        self.notice_until = Some(Instant::now() + Duration::from_secs(3));
    }

    // True means the caller must discard old pointer capture and reset time.
    pub fn update(&mut self, game: &mut Game, now: Instant) -> bool {
        if self.notice_until.is_some_and(|until| now >= until) {
            self.notice_until = None;
            game.status.feedback = None;
        }
        if self.writing.as_ref().is_some_and(JoinHandle::is_finished) {
            match self.finish() {
                Ok(()) => self.notify(game, "Игра сохранена"),
                Err(error) => {
                    eprintln!("Не удалось записать игру. {error}");
                    let text = if error.kind() == ErrorKind::AlreadyExists {
                        "Файл занят или изменён"
                    } else {
                        "Проверьте путь к файлу"
                    };
                    self.notify(game, text);
                }
            }
        }
        let Some(action) = game.request.take() else {
            return false;
        };
        if self.writing.is_some() {
            self.notify(game, "Идёт запись…");
            return false;
        }
        let result = match action {
            SlotAction::Save => self.save(game),
            SlotAction::Load => {
                let Some(bytes) = &self.saved else {
                    self.notify(game, "Нет сохранения  ·  F5");
                    return false;
                };
                game.restore(bytes).map(|()| "Игра загружена")
            }
        };
        match result {
            Ok(message) => {
                self.notify(game, message);
                action == SlotAction::Load
            }
            Err(error) => {
                eprintln!("Не удалось обработать сохранение. {error}");
                self.notify(
                    game,
                    if action == SlotAction::Save {
                        "Не удалось сохранить"
                    } else {
                        "Сохранение повреждено"
                    },
                );
                false
            }
        }
    }

    fn save(&mut self, game: &Game) -> Result<&'static str> {
        let bytes = game.checkpoint()?;
        let Some(path) = self.file.clone() else {
            self.saved = Some(bytes);
            return Ok("Сохранено в памяти");
        };
        let previous = self.saved.clone();
        self.writing = Some(Builder::new().name("beacon-save".into()).spawn(move || {
            publish(&path, previous.as_deref(), &bytes)?;
            Ok(bytes)
        })?);
        Ok("Идёт запись…")
    }

    pub fn deadline(&self, now: Instant) -> Option<Instant> {
        if self.writing.is_some() {
            Some(now + Duration::from_millis(75))
        } else {
            self.notice_until
        }
    }

    // On the UI thread, join only after is_finished or after closing the window.
    pub fn finish(&mut self) -> io::Result<()> {
        if let Some(worker) = self.writing.take() {
            self.saved = Some(
                worker
                    .join()
                    .map_err(|_| io::Error::other("ошибка записи"))??,
            );
        }
        Ok(())
    }
}

fn read(path: &Path) -> io::Result<Option<Vec<u8>>> {
    let info = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    if !info.is_file() || info.len() > MAX_SLOT_BYTES as u64 {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "ожидается обычный файл до 16 КиБ",
        ));
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take(MAX_SLOT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_SLOT_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "слишком большой файл",
        ));
    }
    Ok(Some(bytes))
}

fn publish(path: &Path, previous: Option<&[u8]>, bytes: &[u8]) -> io::Result<()> {
    // Writers using this slot take the same exclusive sibling. A foreign or
    // interrupted write is never deleted. Keep the last successful save on
    // any failure, including changed files from another running instance.
    let mut name = path.as_os_str().to_os_string();
    name.push(".yuyib-part");
    let staging = Path::new(&name);
    let mut file = File::create_new(staging)?;
    let result = (|| {
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        if read(path)?.as_deref() != previous {
            return Err(io::Error::new(
                ErrorKind::AlreadyExists,
                "файл изменён другим приложением",
            ));
        }
        if previous.is_none() {
            // Publish a new name only if still vacant, without truncation.
            fs::hard_link(staging, path)
        } else {
            fs::rename(staging, path)
        }
    })();
    if previous.is_none() || result.is_err() {
        let _ = fs::remove_file(staging);
    }
    result
}
