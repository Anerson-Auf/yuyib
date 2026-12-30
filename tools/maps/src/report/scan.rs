use super::Input;
use mapkit::is_link;
use serde::Serialize;
use std::{
    fs,
    path::{Path, PathBuf},
};

const MAX_FILES: usize = 4096;
const MAX_ENTRIES: usize = 32768;
const MAX_DEPTH: usize = 64;
const OMIT: &[&str] = &[
    ".git", "target", "dist", "out", "output", "outputs", "build", "export", "exports",
];

#[derive(Serialize)]
pub(super) struct Skip {
    pub path: String,
    pub reason: String,
    pub error: bool,
}
#[derive(Default)]
pub(super) struct Batch {
    pub files: Vec<Input>,
    pub skipped: Vec<Skip>,
    pub other_files: usize,
}

fn label(path: &Path) -> String {
    if path.as_os_str().is_empty() {
        ".".into()
    } else {
        path.components()
            .map(|p| p.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/")
    }
}

impl Batch {
    fn skip(&mut self, rel: &Path, reason: impl Into<String>, error: bool) {
        self.skipped.push(Skip {
            path: label(rel),
            reason: reason.into(),
            error,
        });
    }

    pub fn scan(root: &Path) -> Self {
        let mut batch = Self::default();
        for part in root
            .ancestors()
            .filter(|p| !p.as_os_str().is_empty())
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            if fs::symlink_metadata(part).is_ok_and(|m| is_link(&m)) {
                batch.skip(
                    Path::new(""),
                    "Выберите прямой путь к папке без ссылок",
                    true,
                );
                return batch;
            }
        }
        let mut folders = vec![PathBuf::new()];
        let mut entries = 0;
        'walk: while let Some(folder) = folders.pop() {
            let path = root.join(&folder);
            let dir = match fs::symlink_metadata(&path).and_then(|meta| {
                if is_link(&meta) || !meta.is_dir() {
                    return Err(std::io::Error::other("Нужна обычная папка без ссылок"));
                }
                fs::read_dir(&path)
            }) {
                Ok(list) => list,
                Err(e) => {
                    batch.skip(&folder, format!("Папка недоступна. {e}"), true);
                    continue;
                }
            };
            let mut children = Vec::new();
            for entry in dir {
                entries += 1;
                if entries > MAX_ENTRIES {
                    batch.skip(
                        Path::new(""),
                        format!("Превышен предел {MAX_ENTRIES} записей. Выберите меньшую папку"),
                        true,
                    );
                    batch.files.clear();
                    break 'walk;
                }
                match entry {
                    Ok(e) => children.push(e.file_name()),
                    Err(e) => batch.skip(&folder, format!("Запись недоступна. {e}"), true),
                }
            }
            children.sort();
            let mut subdirs = Vec::new();
            for name in children {
                let rel = folder.join(&name);
                let Some(name) = name.to_str() else {
                    batch.skip(&rel, "Имя не представимо в UTF-8", true);
                    continue;
                };
                let source = root.join(&rel);
                let meta = match fs::symlink_metadata(&source) {
                    Ok(meta) => meta,
                    Err(e) => {
                        batch.skip(&rel, format!("Нет доступа. {e}"), true);
                        continue;
                    }
                };
                if is_link(&meta) {
                    batch.skip(&rel, "Ссылка или точка повторной обработки", false);
                } else if meta.is_dir() {
                    if OMIT.iter().any(|d| d.eq_ignore_ascii_case(name)) {
                        batch.skip(&rel, "Служебная или выходная папка", false);
                    } else if rel.components().count() > MAX_DEPTH {
                        batch.skip(&rel, format!("Глубина больше {MAX_DEPTH} папок"), true);
                    } else {
                        subdirs.push(rel);
                    }
                } else if !meta.is_file() {
                    batch.skip(&rel, "Необычный тип файла", false);
                } else if rel
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("tmx"))
                {
                    if batch.files.len() == MAX_FILES {
                        batch.skip(
                            Path::new(""),
                            format!("Больше {MAX_FILES} карт. Выберите меньшую папку"),
                            true,
                        );
                        batch.files.clear();
                        break 'walk;
                    }
                    batch.files.push(Input {
                        source,
                        label: label(&rel),
                    });
                } else {
                    batch.other_files += 1;
                }
            }
            folders.extend(subdirs.into_iter().rev());
        }
        batch.files.sort_by(|a, b| a.label.cmp(&b.label));
        batch
            .skipped
            .sort_by(|a, b| (&a.path, &a.reason).cmp(&(&b.path, &b.reason)));
        batch
    }
}
