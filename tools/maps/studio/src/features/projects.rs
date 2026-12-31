use mapkit::{Result, read_limited, write_new};
use std::{
    collections::VecDeque,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const HISTORY: usize = 48;
pub const MAX_DOCUMENT: u64 = 1024 * 1024;
pub const MAX_PNG: u64 = 16 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Gesture {
    Field(u64),
    Drag,
}

/// Presentation state (selection, zoom and playback) never enters the undo stack.
pub struct Project<T> {
    pub value: T,
    saved: T,
    history: VecDeque<T>,
    future: Vec<T>,
    source: Option<(PathBuf, Vec<u8>)>,
    grouping: Option<Gesture>,
}
impl<T: Clone + PartialEq> Project<T> {
    pub fn new(value: T) -> Self {
        Self {
            saved: value.clone(),
            value,
            history: VecDeque::new(),
            future: Vec::new(),
            source: None,
            grouping: None,
        }
    }
    pub fn load(path: &Path, decode: impl FnOnce(&[u8]) -> Result<T>) -> Result<Self> {
        let data = read_limited(path, MAX_DOCUMENT)?;
        let mut project = Self::new(decode(&data)?);
        project.source = Some((path.to_owned(), data));
        Ok(project)
    }
    pub fn path(&self) -> Option<&Path> {
        self.source.as_ref().map(|(p, _)| p.as_path())
    }
    pub fn dirty(&self) -> bool {
        self.value != self.saved
    }
    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }
    pub fn record(&mut self, old: T, group: Option<Gesture>) -> bool {
        let changed = old != self.value;
        if changed {
            if group.is_none() || self.grouping != group {
                if self.history.len() >= HISTORY {
                    self.history.pop_front();
                }
                self.history.push_back(old);
            }
            self.future.clear();
        }
        if changed || self.grouping != group {
            self.grouping = if changed { group } else { None };
        }
        changed
    }
    pub fn end_gesture(&mut self) {
        self.grouping = None;
    }
    pub fn undo(&mut self) {
        if let Some(old) = self.history.pop_back() {
            self.future.push(std::mem::replace(&mut self.value, old));
        }
        self.end_gesture();
    }
    pub fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.history
                .push_back(std::mem::replace(&mut self.value, next));
        }
        self.end_gesture();
    }
    pub fn save(&mut self, path: &Path, data: Vec<u8>, atlas: Option<(&str, &[u8])>) -> Result<()> {
        if data.len() as u64 > MAX_DOCUMENT {
            return Err("Документ превышает 1 МиБ".into());
        }
        let expected = if atlas.is_some() { "ysprite" } else { "yui" };
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(expected))
        {
            return Err(format!("Нужен файл .{expected}"));
        }
        let parent = path
            .parent()
            .filter(|s| !s.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let previous = self.source.as_ref().filter(|(p, _)| p == path);
        let unchanged = || -> Result<()> {
            if let Some((_, original)) = previous {
                if read_limited(path, MAX_DOCUMENT)? != *original {
                    return Err("Документ изменён извне. Сохраните копию под новым именем".into());
                }
            } else if path.try_exists().map_err(|e| e.to_string())? {
                return Err("Выберите свободное имя для копии".into());
            }
            Ok(())
        };
        unchanged()?;
        let mut file = NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        file.write_all(&data)
            .and_then(|_| file.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        if let Some((name, png)) = atlas {
            mapkit::validate_png_name(name)?;
            let target = parent.join(name);
            if target.try_exists().map_err(|e| e.to_string())? {
                if read_limited(&target, MAX_PNG)? != png {
                    return Err(format!(
                        "В папке уже есть другой {name}. Выберите другую папку"
                    ));
                }
            } else {
                write_new(&target, png)?;
            }
        }
        unchanged()?;
        if previous.is_some() {
            file.persist(path)
        } else {
            file.persist_noclobber(path)
        }
        .map_err(|e| e.error.to_string())?;
        self.source = Some((path.to_owned(), data));
        self.saved = self.value.clone();
        self.end_gesture();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_drag_is_one_edit_and_new_work_invalidates_redo() {
        let mut p = Project::new(1);
        for n in 2..40 {
            let old = p.value;
            p.value = n;
            p.record(old, Some(Gesture::Drag));
        }
        p.record(p.value, None);
        p.undo();
        assert_eq!(p.value, 1);
        assert!(!p.dirty());
        p.redo();
        assert_eq!(p.value, 39);
        assert!(p.dirty());
        p.undo();
        p.value = 50;
        p.record(1, None);
        assert!(!p.can_redo());
    }
}
