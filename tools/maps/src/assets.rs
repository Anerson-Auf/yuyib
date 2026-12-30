use crate::{
    Result, is_link,
    storage::{directory, read_limited},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    version: u32,
    assets: Vec<Asset>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Asset {
    path: String,
    author: String,
    source: String,
    distribution: String,
    comment: String,
}

#[derive(Debug, Serialize)]
pub struct AssetIssue {
    pub row: usize,
    pub path: String,
    pub code: &'static str,
    pub message: &'static str,
}

#[derive(Debug, Serialize)]
pub struct AssetReport {
    pub total: usize,
    pub internal: Vec<String>,
    pub issues: Vec<AssetIssue>,
}

type Problem = (&'static str, &'static str);

fn clean_text(text: &str, limit: usize) -> bool {
    !text.trim().is_empty() && text.chars().count() <= limit && !text.chars().any(char::is_control)
}

fn component_ok(s: &str) -> bool {
    let stem = s
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|n| {
            n.chars().count() == 1
                && n.chars()
                    .all(|c| c.is_ascii_digit() || matches!(c, '¹' | '²' | '³'))
        });
    !reserved
        && clean_text(s, 255)
        && !s.ends_with([' ', '.'])
        && !s.contains(['\\', ':', '?', '*', '"', '<', '>', '|'])
}

#[derive(Default)]
struct Names {
    exact: BTreeSet<String>,
    folded: BTreeSet<String>,
}

#[derive(Default)]
struct Index {
    folders: BTreeMap<PathBuf, Names>,
    entries: usize,
}

impl Index {
    fn names(&mut self, path: &Path) -> std::result::Result<&Names, Problem> {
        const ACCESS: Problem = ("ACCESS", "Нет доступа к папке ресурса");
        if !self.folders.contains_key(path) {
            let mut names = Names::default();
            for entry in fs::read_dir(path).map_err(|_| ACCESS)? {
                self.entries += 1;
                if self.entries > 32768 {
                    return Err(("LIMIT", "Больше 32 768 записей в папках ресурсов"));
                }
                if let Ok(name) = entry.map_err(|_| ACCESS)?.file_name().into_string() {
                    names.folded.insert(name.to_lowercase());
                    names.exact.insert(name);
                }
            }
            self.folders.insert(path.to_owned(), names);
        }
        Ok(&self.folders[path])
    }

    fn verify(&mut self, base: &Path, rel: &str) -> std::result::Result<(), Problem> {
        if rel.len() > 1024 || rel.split('/').count() > 64 || !rel.split('/').all(component_ok) {
            return Err((
                "PATH",
                "Задайте относительный путь через / внутри папки каталога",
            ));
        }
        let mut path = base.to_owned();
        let mut parts = rel.split('/').peekable();
        while let Some(part) = parts.next() {
            let names = self.names(&path)?;
            if !names.exact.contains(part) {
                if names.folded.contains(&part.to_lowercase()) {
                    return Err(("CASE", "Регистр пути отличается от имени на диске"));
                }
                return Err(("MISSING", "Файл или папка отсутствует"));
            }
            path.push(part);
            let meta =
                fs::symlink_metadata(&path).map_err(|_| ("ACCESS", "Нет доступа к записи"))?;
            if is_link(&meta) {
                return Err((
                    "LINK",
                    "Путь проходит через ссылку или точку повторной обработки",
                ));
            }
            if (parts.peek().is_some() && !meta.is_dir())
                || (parts.peek().is_none() && !meta.is_file())
            {
                return Err(("TYPE", "Путь должен вести к обычному файлу"));
            }
        }
        Ok(())
    }
}

/// Check local catalog entries and provenance fields. Source strings are never opened.
pub fn check_assets(path: &Path) -> Result<AssetReport> {
    let bytes = read_limited(path, 1024 * 1024)?;
    let catalog: Catalog =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes))
            .map_err(|e| format!("Ошибка каталога. {e}"))?;
    if catalog.version != 1 || !(1..=4096).contains(&catalog.assets.len()) {
        return Err("Для каталога версии 1 укажите от 1 до 4096 ресурсов".into());
    }
    let base = directory(path)?;
    let mut report = AssetReport {
        total: catalog.assets.len(),
        internal: Vec::new(),
        issues: Vec::new(),
    };
    let mut paths = BTreeSet::new();
    let mut index = Index::default();
    for (i, asset) in catalog.assets.into_iter().enumerate() {
        let label = if clean_text(&asset.path, 1024) {
            &asset.path
        } else {
            "(путь не указан или некорректен)"
        };
        let mut issue = |code, message| {
            report.issues.push(AssetIssue {
                row: i + 1,
                path: label.to_owned(),
                code,
                message,
            })
        };
        if !paths.insert(asset.path.to_lowercase()) {
            issue(
                "DUPLICATE",
                "Путь встречается повторно с учётом вариантов регистра",
            );
        }
        if let Err((code, message)) = index.verify(&base, &asset.path) {
            issue(code, message);
        }
        if !clean_text(&asset.author, 256) {
            issue("AUTHOR", "Укажите автора одной строкой до 256 символов");
        }
        if !clean_text(&asset.source, 1024) {
            issue("SOURCE", "Укажите источник одной строкой до 1024 символов");
        }
        if !asset.comment.is_empty() && !clean_text(&asset.comment, 1024) {
            issue(
                "COMMENT",
                "Комментарий должен занимать одну строку до 1024 символов",
            );
        }
        match asset.distribution.as_str() {
            "allowed" => {}
            "internal" => report.internal.push(label.to_owned()),
            "" | "unknown" => issue("UNKNOWN", "Нет сведений о разрешении на распространение"),
            _ => issue("DISTRIBUTION", "Укажите allowed, internal или unknown"),
        }
    }
    Ok(report)
}
