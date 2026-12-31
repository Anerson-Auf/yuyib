use super::{MAX_BUNDLE_BYTES, Source, WorldDocument, directory, target};
use crate::{Result, read_limited, storage::stage, write_new};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use yuyib_profile_2d::world_file::MAX_FILE;
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

impl WorldDocument {
    fn checked_manifest(&self) -> Result<Vec<u8>> {
        self.plan().map_err(|_| self.summary())?;
        for (name, sheet) in &self.state.sheets {
            sheet.checked_bytes(&self.dir.join(name), false)?;
        }
        self.manifest().encode().map_err(|e| e.to_string())
    }

    pub fn save_as(&mut self, path: &Path) -> Result<()> {
        if self.is_bundle() {
            let folder = directory(path)?;
            self.export_zip(path)?;
            self.dir = folder;
            if let Some((source, _)) = &mut self.source {
                *source = path.to_path_buf();
            }
            self.saved = Some(self.manifest().clone());
            return Ok(());
        }
        let path = target(path)?;
        if directory(&path)? != self.dir {
            return Err("Сохраните проект рядом с картами. Для переноса используйте ZIP".into());
        }
        let bytes = self.checked_manifest()?;
        write_new(&path, &bytes)?;
        self.source = Some((path, Source::Local(bytes)));
        self.saved = Some(self.manifest().clone());
        Ok(())
    }

    pub fn save(&mut self) -> Result<()> {
        let (path, Source::Local(original)) = self.source.as_ref().ok_or("Задайте имя проекта")?
        else {
            return Err("Сохраните изменения в новом ZIP".into());
        };
        let bytes = self.checked_manifest()?;
        let file = stage(path, &bytes)?;
        if read_limited(path, MAX_FILE as u64)? != *original {
            return Err("Проект изменён извне. Сохраните свою версию под новым именем".into());
        }
        file.persist(path).map_err(|e| e.error.to_string())?;
        self.source = Some((path.clone(), Source::Local(bytes)));
        self.saved = Some(self.manifest().clone());
        Ok(())
    }

    // Only the generated names enter a snapshot. Repeated instances of a map
    // share one pack while retaining distinct IDs, links and navigation grids.
    fn publish(&self, mut put: impl FnMut(&str, &[u8]) -> Result<()>) -> Result<()> {
        self.plan().map_err(|_| self.summary())?;
        if let Some(bundle) = self.archive() {
            // Keep member names stable across removal, save and undo.
            for name in self.state.sheets.keys() {
                put(
                    name,
                    bundle
                        .map_bytes(name)
                        .ok_or("Карты нет в комплекте этажей")?,
                )?;
            }
            return put(
                "world.yworld",
                &self.manifest().encode().map_err(|e| e.to_string())?,
            );
        }
        let mut world = self.manifest().clone();
        let mut packs = BTreeMap::<String, String>::new();
        for level in &mut world.levels {
            if let Some(name) = packs.get(&level.map) {
                level.map.clone_from(name);
                continue;
            }
            let name = format!("level-{}.ypack", packs.len() + 1);
            let sheet = &self.state.sheets[&level.map];
            let bytes = sheet.checked_bytes(&self.dir.join(&level.map), true)?;
            put(&name, &bytes)?;
            packs.insert(std::mem::replace(&mut level.map, name.clone()), name);
        }
        put("world.yworld", &world.encode().map_err(|e| e.to_string())?)
    }

    /// Build in a caller-owned empty scratch directory, e.g. a viewer session.
    /// The project is published last, so a failed session cannot be opened.
    pub fn snapshot(&self, folder: &Path) -> Result<PathBuf> {
        if fs::read_dir(folder)
            .map_err(|e| e.to_string())?
            .next()
            .is_some()
        {
            return Err("Для предпросмотра нужна пустая папка".into());
        }
        self.publish(|name, bytes| write_new(&folder.join(name), bytes))?;
        Ok(folder.join("world.yworld"))
    }

    /// Stream one pack at a time into a staging file. Never replace an existing ZIP.
    pub fn export_zip(&self, path: &Path) -> Result<()> {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            return Err("Для комплекта этажей нужен файл .zip".into());
        }
        let mut file = NamedTempFile::new_in(directory(path)?).map_err(|e| e.to_string())?;
        {
            let mut zip = ZipWriter::new(file.as_file_mut());
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            self.publish(|name, data| {
                zip.start_file(name, options).map_err(|e| e.to_string())?;
                zip.write_all(data).map_err(|e| e.to_string())
            })?;
            zip.finish().map_err(|e| e.to_string())?;
        }
        if file.as_file().metadata().map_err(|e| e.to_string())?.len() > MAX_BUNDLE_BYTES as u64 {
            return Err("Размер комплекта этажей превышает 96 МиБ".into());
        }
        file.as_file().sync_all().map_err(|e| e.to_string())?;
        file.persist_noclobber(path)
            .map_err(|e| format!("Выберите новое имя для архива. {}", e.error))?;
        Ok(())
    }
}
