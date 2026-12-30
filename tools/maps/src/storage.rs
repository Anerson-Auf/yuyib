use crate::{Atlas, Map, Result, format};
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

pub(crate) const MAX_TMX: u64 = 16 * 1024 * 1024;
/// Recognize links including Windows junctions before local file operations.
pub fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const REPARSE_POINT: u32 = 0x400;
        meta.file_attributes() & REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

/// Read a local regular file up to a caller-supplied byte budget.
pub fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}. {e}", path.display()))?;
    if !meta.file_type().is_file() || is_link(&meta) {
        return Err("Нужен обычный локальный файл без ссылок".into());
    }
    if meta.len() > limit {
        return Err(format!("Размер файла превышает {limit} байт"));
    }
    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|f| f.take(limit.saturating_add(1)).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > limit {
        return Err("Файл слишком большой".into());
    }
    Ok(bytes)
}
pub(crate) fn directory(path: &Path) -> Result<PathBuf> {
    let dir = path
        .parent()
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    dir.canonicalize()
        .map_err(|e| format!("Проверьте папку {}. {e}", dir.display()))
}
fn tmx_target(path: &Path) -> Result<PathBuf> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tmx"))
    {
        return Err("Для карты нужен файл с расширением .tmx".into());
    }
    Ok(directory(path)?.join(path.file_name().ok_or("Укажите имя карты")?))
}
pub(crate) fn stage(path: &Path, content: &[u8]) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new_in(directory(path)?).map_err(|e| e.to_string())?;
    file.write_all(content)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    Ok(file)
}
pub fn write_new(path: &Path, content: &[u8]) -> Result<()> {
    stage(path, content)?.persist_noclobber(path).map_err(|e| {
        format!(
            "Запись {} не удалась. Выберите новое имя. {}",
            path.display(),
            e.error
        )
    })?;
    Ok(())
}
fn ensure_atlas(map: &Map, folder: &Path) -> Result<()> {
    let target = folder.join(map.atlas.name());
    if target.try_exists().map_err(|e| e.to_string())? {
        if Atlas::local(folder, map.atlas.name())?.bytes() != map.atlas.bytes() {
            return Err(format!(
                "В папке уже есть другой {}. Сохраните в отдельную папку",
                map.atlas.name()
            ));
        }
        Ok(())
    } else {
        write_new(&target, map.atlas.bytes())
    }
}
pub fn read_map(path: &Path) -> Result<Map> {
    Ok(Document::open(path)?.map)
}

impl Map {
    /// Encode the editable TMX state for a private draft, including fixable
    /// validation errors. The caller must keep the original atlas bytes with it.
    pub fn draft_tmx(&self) -> Result<Vec<u8>> {
        if self.markers().iter().any(|m| {
            m.name.len() > 2048
                || m.class.len() > 2048
                || m.fields
                    .iter()
                    .any(|(k, v)| k.len() > 2048 || v.len() > 2048)
        }) {
            return Err("Поле черновика превышает структурный предел TMX".into());
        }
        let xml = format::encode(self).into_bytes();
        if Self::from_draft(&xml, self.atlas().bytes())? != *self {
            return Err("Не удалось сохранить черновик без потери данных".into());
        }
        Ok(xml)
    }

    /// Decode an in-memory pair without loading any path named inside the XML.
    /// Export and normal saves still require a valid map.
    pub fn from_draft(tmx: &[u8], png: &[u8]) -> Result<Self> {
        if tmx.len() as u64 > MAX_TMX {
            return Err("Размер TMX превышает 16 МиБ".into());
        }
        format::decode_with(tmx, |name| Atlas::from_png(name, png))
    }
}

#[derive(Debug)]
pub struct Document {
    pub map: Map,
    source: Option<(PathBuf, Vec<u8>)>,
    saved: Map,
}
impl Document {
    pub fn new(map: Map) -> Self {
        Self {
            saved: map.clone(),
            map,
            source: None,
        }
    }
    pub fn open(path: &Path) -> Result<Self> {
        let target = tmx_target(path)?;
        let bytes = read_limited(&target, MAX_TMX)?;
        let map = format::decode(&bytes, &directory(&target)?)?;
        Ok(Self {
            saved: map.clone(),
            map,
            source: Some((target, bytes)),
        })
    }
    pub fn path(&self) -> Option<&Path> {
        self.source.as_ref().map(|(p, _)| p.as_path())
    }
    pub fn changed(&self) -> bool {
        self.map != self.saved
    }
    /// State before a save can be restored, but its issued point IDs cannot be reused.
    pub fn restore_snapshot(&mut self, mut map: Map) {
        map.next_marker = map.next_marker.max(self.saved.next_marker);
        self.map = map;
    }
    pub fn save_as(&mut self, path: &Path) -> Result<()> {
        let path = tmx_target(path)?;
        self.map.ensure_valid()?;
        if path.try_exists().map_err(|e| e.to_string())? {
            return Err("Файл уже существует. Выберите новое имя".into());
        }
        let data = format::encode(&self.map).into_bytes();
        let file = stage(&path, &data)?;
        ensure_atlas(&self.map, &directory(&path)?)?;
        file.persist_noclobber(&path)
            .map_err(|e| e.error.to_string())?;
        self.source = Some((path, data));
        self.saved = self.map.clone();
        Ok(())
    }
    pub fn save(&mut self) -> Result<()> {
        self.map.ensure_valid()?;
        let (path, original) = self.source.as_mut().ok_or("Задайте имя новой карты")?;
        let data = format::encode(&self.map).into_bytes();
        let file = stage(path, &data)?;
        let folder = directory(path)?;
        let unchanged = || {
            if read_limited(path, MAX_TMX)? == *original {
                Ok(())
            } else {
                Err(String::from(
                    "TMX изменён извне. Сохраните свою версию под новым именем",
                ))
            }
        };
        unchanged()?;
        if Atlas::local(&folder, self.saved.atlas.name())?.bytes() != self.saved.atlas.bytes() {
            return Err("PNG изменён извне. Сохраните копию в другую папку".into());
        }
        ensure_atlas(&self.map, &folder)?;
        // Compare immediately before replacing. This check is not a multi-writer lock.
        unchanged()?;
        file.persist(&*path)
            .map_err(|e| format!("Не удалось сохранить карту. {}", e.error))?;
        *original = data;
        self.saved = self.map.clone();
        Ok(())
    }
}
