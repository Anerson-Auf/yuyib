use mapkit::{Result, is_link};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub fn app_data() -> Option<PathBuf> {
    let dir = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    };
    std::env::var_os(dir)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .map(|p| p.join("Yuyib").join("Maps"))
}

pub fn ensure_directory(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| format!("Не удалось создать папку данных. {e}"))?;
    let meta = fs::symlink_metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_dir() || is_link(&meta) {
        return Err("Для данных нужна обычная локальная папка без ссылок".into());
    }
    Ok(())
}
