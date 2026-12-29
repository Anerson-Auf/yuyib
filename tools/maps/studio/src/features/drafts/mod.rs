use crate::shared::storage::ensure_directory;
use mapkit::{Map, Result, is_link};
use std::{
    fs::{self, File, TryLockError},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

#[cfg(test)]
mod tests;

const MAGIC: &[u8; 8] = b"P07DRFT\x01";
const HEADER: usize = 24;
const MAX_TITLE: usize = 128 * 1024;
const MAX_XML: usize = 16 * 1024 * 1024;
const MAX_PNG: usize = 1024 * 1024;
const CORRUPT: &str = "Черновик повреждён или имеет неизвестную версию";

struct Header {
    label: String,
    xml: usize,
    png: usize,
    checksum: u32,
}

fn checksum(label: &str, xml: &[u8], png: &[u8]) -> u32 {
    let mut hash = crc32fast::Hasher::new();
    for data in [label.as_bytes(), xml, png] {
        hash.update(&(data.len() as u32).to_le_bytes());
        hash.update(data);
    }
    hash.finalize()
}

impl Header {
    fn read(file: &mut File) -> Result<Self> {
        let mut bytes = [0; HEADER];
        file.read_exact(&mut bytes).map_err(|_| CORRUPT)?;
        let word = |offset| u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
        let title = word(8) as usize;
        let xml = word(12) as usize;
        let png = word(16) as usize;
        if &bytes[..8] != MAGIC
            || !(1..=MAX_TITLE).contains(&title)
            || !(1..=MAX_XML).contains(&xml)
            || !(1..=MAX_PNG).contains(&png)
            || file.metadata().map_err(|e| e.to_string())?.len()
                != (HEADER + title + xml + png) as u64
        {
            return Err(CORRUPT.into());
        }
        let mut label = vec![0; title];
        file.read_exact(&mut label).map_err(|_| CORRUPT)?;
        let label = String::from_utf8(label).map_err(|_| CORRUPT)?;
        if label.chars().any(char::is_control) {
            return Err(CORRUPT.into());
        }
        Ok(Self {
            label,
            xml,
            png,
            checksum: word(20),
        })
    }
}

fn open_idle(path: &Path) -> Result<Option<File>> {
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() || is_link(&meta) {
        return Err("Нужен обычный файл черновика".into());
    }
    let lock = path.with_extension("lock");
    if lock.try_exists().map_err(|e| e.to_string())? {
        let meta = fs::symlink_metadata(&lock).map_err(|e| e.to_string())?;
        if is_link(&meta) || !meta.is_file() {
            return Err("Проверьте файл блокировки".into());
        }
        let file = File::open(lock).map_err(|e| e.to_string())?;
        match file.try_lock_shared() {
            Ok(()) => {}
            Err(TryLockError::WouldBlock) => return Ok(None),
            Err(TryLockError::Error(e)) => return Err(format!("Черновик недоступен. {e}")),
        }
    }
    File::open(path).map(Some).map_err(|e| e.to_string())
}

#[derive(Debug)]
pub struct Entry {
    pub(crate) path: PathBuf,
    pub label: String,
    pub modified: SystemTime,
    pub problem: Option<String>,
    checksum: Option<u32>,
}

impl Entry {
    pub fn read(&self) -> Result<Map> {
        let mut file = open_idle(&self.path)?.ok_or("Черновик используется в другом окне")?;
        let header = Header::read(&mut file)?;
        if Some(header.checksum) != self.checksum || header.label != self.label {
            return Err("Черновик изменился. Откройте список заново".into());
        }
        let mut xml = vec![0; header.xml];
        let mut png = vec![0; header.png];
        file.read_exact(&mut xml)
            .and_then(|_| file.read_exact(&mut png))
            .map_err(|_| CORRUPT)?;
        if checksum(&header.label, &xml, &png) != header.checksum {
            return Err(CORRUPT.into());
        }
        Map::from_draft(&xml, &png)
    }
}

struct Active {
    // An OS lock dies with the process. A second window cannot offer a live edit for recovery.
    _guard: tempfile::NamedTempFile,
    path: PathBuf,
    snapshot: Map,
}

pub struct Drafts {
    directory: PathBuf,
    active: Option<Active>,
}

impl Drafts {
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            active: None,
        }
    }

    pub fn list(&self) -> Result<Vec<Entry>> {
        if !self.directory.try_exists().map_err(|e| e.to_string())? {
            return Ok(Vec::new());
        }
        ensure_directory(&self.directory)?;
        let mut result = Vec::new();
        for (index, entry) in fs::read_dir(&self.directory)
            .map_err(|e| e.to_string())?
            .enumerate()
        {
            if index >= 4096 {
                return Err("В папке больше 4096 записей. Переместите старые копии в архив".into());
            }
            let entry = entry.map_err(|e| e.to_string())?;
            let path = entry.path();
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.starts_with("draft-")
                || !name.ends_with(".p07draft")
                || self
                    .active
                    .as_ref()
                    .is_some_and(|active| active.path == path)
            {
                continue;
            }
            let modified = fs::symlink_metadata(&path)
                .and_then(|m| m.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            let heading = match open_idle(&path) {
                Ok(Some(mut file)) => Header::read(&mut file),
                Ok(None) => continue,
                Err(why) => Err(why),
            };
            let (label, problem, checksum) = match heading {
                Ok(header) => (header.label, None, Some(header.checksum)),
                Err(why) => (name.to_owned(), Some(why), None),
            };
            result.push(Entry {
                path,
                label,
                modified,
                problem,
                checksum,
            });
        }
        result.sort_by(|a, b| {
            b.modified
                .cmp(&a.modified)
                .then_with(|| a.path.cmp(&b.path))
        });
        Ok(result)
    }

    pub fn current(&self, map: &Map) -> bool {
        self.active.as_ref().is_some_and(|a| a.snapshot == *map)
    }

    pub fn write(&mut self, label: &str, map: &Map) -> Result<()> {
        if self.current(map) {
            return Ok(());
        }
        if label.is_empty() || label.len() > MAX_TITLE || label.chars().any(char::is_control) {
            return Err("Недопустимое имя черновика".into());
        }
        let xml = map.draft_tmx()?;
        let png = map.atlas().bytes();
        if xml.len() > MAX_XML || png.len() > MAX_PNG {
            return Err("Черновик превышает предел размера".into());
        }
        ensure_directory(&self.directory)?;
        let mut temp = tempfile::Builder::new()
            .prefix("writing-")
            .rand_bytes(18)
            .tempfile_in(&self.directory)
            .map_err(|e| e.to_string())?;
        let mut header = Vec::with_capacity(HEADER);
        header.extend(MAGIC);
        for size in [label.len(), xml.len(), png.len()] {
            header.extend((size as u32).to_le_bytes());
        }
        header.extend(checksum(label, &xml, png).to_le_bytes());
        for part in [header.as_slice(), label.as_bytes(), &xml, png] {
            temp.write_all(part).map_err(|e| e.to_string())?;
        }
        temp.as_file().sync_all().map_err(|e| e.to_string())?;
        // Windows cannot atomically replace an open destination. Keep the
        // per-document lock on a separate random file, unrelated to the source TMX.
        if let Some(active) = &mut self.active {
            temp.persist(&active.path)
                .map_err(|e| e.error.to_string())?;
            active.snapshot = map.clone();
        } else {
            let guard = tempfile::Builder::new()
                .prefix("draft-")
                .suffix(".lock")
                .rand_bytes(18)
                .tempfile_in(&self.directory)
                .map_err(|e| e.to_string())?;
            guard.as_file().try_lock().map_err(|e| e.to_string())?;
            let path = guard.path().with_extension("p07draft");
            temp.persist_noclobber(&path)
                .map_err(|e| e.error.to_string())?;
            self.active = Some(Active {
                _guard: guard,
                path,
                snapshot: map.clone(),
            });
        }
        Ok(())
    }

    // Only retire the slot created by this window for its current document.
    pub fn finish(&mut self) -> Result<()> {
        if let Some(Active { _guard, path, .. }) = self.active.take() {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("Не удалось закрыть черновик. {e}")),
            }
        }
        Ok(())
    }
}
