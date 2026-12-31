//! Bounded dialogue input and explicit, non-replacing exports.

use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};
use yuyib::gameplay::dialogue::json::{DialogueFile, DialogueFileError, MAX_SOURCE_BYTES};

#[cfg(test)]
#[path = "storage/tests.rs"]
mod tests;

const MAX_COPIES: usize = 100;
const MAX_STAGING_NAMES: usize = 16;
const READ_FAILED: &str = "Не удалось прочитать диалог. Проверьте путь и права доступа.";
const WRITE_FAILED: &str = "Не удалось записать копию. Проверьте папку, права и место на диске.";
const REGULAR_FILE: &str = "Выберите обычный файл диалога без символических ссылок.";

fn dialogue_error(error: DialogueFileError) -> String {
    match error {
        DialogueFileError::TooLarge => {
            format!("Сократите диалог до {} КиБ.", MAX_SOURCE_BYTES / 1024)
        }
        DialogueFileError::Version(_) => "Выберите диалог в формате версии 1.".into(),
        DialogueFileError::Json(error) => format!(
            "Проверьте JSON диалога в строке {}, столбце {}.",
            error.line(),
            error.column()
        ),
        DialogueFileError::Invalid { .. } | DialogueFileError::Graph(_) => {
            "Проверьте реплики, ответы и переходы диалога.".into()
        }
    }
}

fn check_file(meta: &fs::Metadata) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(REGULAR_FILE.into());
        }
    }
    if !meta.is_file() {
        return Err(REGULAR_FILE.into());
    }
    if meta.len() > MAX_SOURCE_BYTES as u64 {
        return Err(dialogue_error(DialogueFileError::TooLarge));
    }
    Ok(())
}

/// Read a regular file. The extra byte lets decode detect growth after the metadata check.
///
/// # Errors
/// Rejects links, unreadable files, oversized sources and invalid dialogues.
pub(super) fn read_dialogue(path: &Path) -> Result<DialogueFile, String> {
    check_file(&fs::symlink_metadata(path).map_err(|_| READ_FAILED)?)?;
    let file = File::open(path).map_err(|_| READ_FAILED)?;
    check_file(&file.metadata().map_err(|_| READ_FAILED)?)?;
    let mut bytes = Vec::new();
    file.take(MAX_SOURCE_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| READ_FAILED)?;
    DialogueFile::decode(&bytes).map_err(dialogue_error)
}

fn edited_path(input: Option<&Path>, number: usize) -> Result<PathBuf, &'static str> {
    let source = input.unwrap_or(Path::new("dialogue"));
    let mut name = source
        .file_stem()
        .ok_or("Укажите имя файла для копии.")?
        .to_owned();
    name.push("-edited");
    if number > 1 {
        name.push(format!("-{number}"));
    }
    name.push(".ydialogue");
    Ok(source.with_file_name(name))
}

// Only a successful create_new grants ownership of a temporary name.
struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_file(&self.0) {
            eprintln!(
                "Не удалось удалить временный файл {}. {error}",
                self.0.display()
            );
        }
    }
}

fn stage(target: &Path, bytes: &[u8]) -> Result<Staging, &'static str> {
    // Independent saves in this process should not contend for a file being deleted.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let pid = std::process::id();
    for _ in 0..MAX_STAGING_NAMES {
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = target.with_file_name(format!(".yuyib-dialogue-{pid}-{serial}.tmp"));
        let mut file = match File::create_new(&path) {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => return Err(WRITE_FAILED),
        };
        let staging = Staging(path);
        let result = file.write_all(bytes).and_then(|()| file.sync_all());
        drop(file);
        result.map_err(|_| WRITE_FAILED)?;
        return Ok(staging);
    }
    Err("Временные файлы заняты. Повторите сохранение позже.")
}

/// Export only on explicit request. An explicit output name is exact.
/// Otherwise try up to 100 numbered names beside the source or in the current directory.
///
/// # Errors
/// Rejects invalid documents, occupied names, failed writes and filesystems that
/// cannot publish a hard link. No existing destination is replaced.
pub(super) fn save_copy(
    file: &DialogueFile,
    input: Option<&Path>,
    out: Option<&Path>,
) -> Result<PathBuf, String> {
    let target = match out {
        Some(path) if Some(path) == input => {
            return Err("Для копии выберите имя, отличное от исходного файла.".into());
        }
        Some(path) => {
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("ydialogue"))
            {
                return Err("Укажите имя копии с расширением .ydialogue.".into());
            }
            path.to_owned()
        }
        None => edited_path(input, 1)?,
    };
    publish(
        file,
        target,
        if out.is_some() { 1..=1 } else { 1..=MAX_COPIES },
    )
}

/// Continue a series next to an explicit destination. Only the first export
/// may use that exact name, even if it has since been moved to another folder.
pub(super) fn save_next(file: &DialogueFile, target: &Path) -> Result<PathBuf, String> {
    publish(file, target.to_owned(), 2..=MAX_COPIES)
}

fn publish(
    file: &DialogueFile,
    target: PathBuf,
    numbers: std::ops::RangeInclusive<usize>,
) -> Result<PathBuf, String> {
    let bytes = file.encode().map_err(dialogue_error)?;
    let staging = stage(&target, &bytes)?;
    let stem = target.file_stem().ok_or("Укажите имя копии.")?;
    let exact = numbers.end() == &1;
    for number in numbers {
        let target = if number == 1 {
            target.clone()
        } else {
            let mut name = stem.to_owned();
            name.push(format!("-{number}.ydialogue"));
            target.with_file_name(name)
        };
        // The link itself arbitrates collisions. Never rename over a racing writer.
        match fs::hard_link(&staging.0, &target) {
            Ok(()) => return Ok(target),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                if exact {
                    return Err("Файл уже существует. Выберите другое имя копии.".into());
                }
            }
            Err(_) => {
                return Err(
                    "Выберите доступную для записи папку с поддержкой жёстких ссылок.".into(),
                );
            }
        }
    }
    Err("Все имена копий заняты. Укажите другое имя явно.".into())
}
