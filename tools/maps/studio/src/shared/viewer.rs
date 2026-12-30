//! Only the viewer shipped alongside the program may receive local scene files.
use mapkit::Result;
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::TempDir;

pub(crate) fn viewer(host: &Path) -> Result<PathBuf> {
    let name = if cfg!(windows) {
        "scene_views.exe"
    } else {
        "scene_views"
    };
    let path = host.with_file_name(name);
    let meta = fs::symlink_metadata(&path)
        .map_err(|_| format!("Для просмотра положите {name} рядом с программой"))?;
    if !path.is_absolute() || !meta.is_file() || meta.is_symlink() {
        return Err(format!("Нужен обычный файл {name} рядом с программой"));
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("Нельзя запускать просмотр через ссылку".into());
        }
    }
    Ok(path)
}

pub(crate) struct Snapshot(pub(crate) TempDir);

impl Snapshot {
    pub(crate) fn empty() -> Result<Self> {
        tempfile::Builder::new()
            .prefix("yuyib-view-")
            .tempdir()
            .map(Self)
            .map_err(|e| e.to_string())
    }

    pub(crate) fn command(&self, exe: &Path, file: Option<&Path>) -> Result<Command> {
        let path = file.map(input_path).transpose()?;
        let log =
            fs::File::create_new(self.0.path().join("preview.log")).map_err(|e| e.to_string())?;
        let mut command = Command::new(exe);
        command
            .current_dir(exe.parent().ok_or("Не найдена папка просмотра")?)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        if let Some(path) = path {
            command.arg(path);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW suppresses the console only.
        }
        Ok(command)
    }

    pub(crate) fn failure(&self) -> String {
        let mut bytes = vec![];
        if let Ok(log) = fs::File::open(self.0.path().join("preview.log")) {
            let _ = log.take(2048).read_to_end(&mut bytes);
        }
        let text = String::from_utf8_lossy(&bytes);
        let reason = text
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or("Проверьте карту и доступность графического адаптера");
        format!(
            "Просмотр 2D / 3D завершился с ошибкой. {}",
            reason.chars().take(350).collect::<String>()
        )
    }
}

fn input_path(path: &Path) -> Result<PathBuf> {
    if !path.extension().is_some_and(|ext| {
        ["tmx", "ypack", "yworld", "zip"]
            .iter()
            .any(|suffix| ext.eq_ignore_ascii_case(suffix))
    }) {
        return Err("Выберите TMX, YPACK, YWORLD или ZIP с этажами".into());
    }
    // A filename starting with a dash must stay a filename even after changing cwd.
    std::path::absolute(path).map_err(|e| e.to_string())
}
