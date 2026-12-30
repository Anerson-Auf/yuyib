use super::Studio;
use crate::features::edits::{Editor, RoutePreview, Tool};
use eframe::egui::Context;
use mapkit::{Map, Output, Result, RouteStatus};
use std::{
    env, fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;

fn viewer(studio: &Path) -> Result<PathBuf> {
    let name = if cfg!(windows) {
        "scene_views.exe"
    } else {
        "scene_views"
    };
    let path = studio.with_file_name(name);
    let meta = fs::symlink_metadata(&path)
        .map_err(|_| format!("Для просмотра положите {name} рядом с редактором"))?;
    if !path.is_absolute() || !meta.is_file() || meta.is_symlink() {
        return Err(format!("Нужен обычный файл {name} рядом с редактором"));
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

struct Snapshot(TempDir);

impl Snapshot {
    fn new(map: &Map) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("yuyib-view-")
            .tempdir()
            .map_err(|e| e.to_string())?;
        map.export(Output::YPack, &dir.path().join("view.ypack"))?;
        Ok(Self(dir))
    }

    fn command(&self, exe: &Path, editor: &Editor) -> Result<Command> {
        let log =
            fs::File::create_new(self.0.path().join("preview.log")).map_err(|e| e.to_string())?;
        let mut command = Command::new(exe);
        command
            .current_dir(exe.parent().ok_or("Не найдена папка просмотра")?)
            .arg(self.0.path().join("view.ypack"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(log);
        if editor.tool == Tool::Route
            && let RoutePreview::Complete(route) = &editor.route
            && route.status == RouteStatus::Found
        {
            command.arg("--route");
            for cell in [route.start, route.goal] {
                command.arg(format!("{},{}", cell.x, cell.y));
            }
        }
        #[cfg(test)]
        command.arg("--output").arg(self.0.path().join("split.png"));
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW suppresses the console only.
        }
        Ok(command)
    }

    fn failure(&self) -> String {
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

pub(super) struct Preview {
    child: Child,
    snapshot: Snapshot,
}

impl Preview {
    fn start(editor: &Editor) -> Result<Self> {
        // Never look for programs in the map directory or on PATH.
        let exe = viewer(&env::current_exe().map_err(|e| e.to_string())?)?;
        let snapshot = Snapshot::new(editor.map())?;
        let child = snapshot
            .command(&exe, editor)?
            .spawn()
            .map_err(|e| format!("Не удалось открыть просмотр. {e}"))?;
        Ok(Self { child, snapshot })
    }

    fn finished(&mut self) -> Result<bool> {
        match self.child.try_wait().map_err(|e| e.to_string())? {
            None => Ok(false),
            Some(status) if status.success() => Ok(true),
            Some(_) => Err(self.snapshot.failure()),
        }
    }
}

impl Drop for Preview {
    fn drop(&mut self) {
        // Retire only the viewer launched by this studio before deleting its input.
        if matches!(self.child.try_wait(), Ok(None)) && self.child.kill().is_ok() {
            let _ = self.child.wait();
        }
    }
}

impl Studio {
    pub(super) fn preview_scene(&mut self, ctx: &Context) {
        if !self.valid() {
            return;
        }
        match Preview::start(&self.ed) {
            Ok(view) => {
                self.preview = Some(view);
                self.notify(
                    ctx,
                    "Открыт снимок карты. F5 обновит просмотр, Tab сменит вид",
                );
                ctx.request_repaint_after(Duration::from_millis(300));
            }
            Err(e) => self.popup = Some(super::Popup::Error(e)),
        }
    }

    pub(super) fn poll_preview(&mut self, ctx: &Context) {
        let Some(view) = &mut self.preview else {
            return;
        };
        match view.finished() {
            Ok(false) => ctx.request_repaint_after(Duration::from_millis(300)),
            Ok(true) => self.preview = None,
            Err(e) if self.popup.is_none() && self.designer.is_none() => {
                self.preview = None;
                self.popup = Some(super::Popup::Error(e));
            }
            Err(_) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::*;
    use mapkit::{Cell, Document, Layer};

    #[test]
    fn only_a_complete_visible_route_adds_coordinates_to_f5() {
        let mut editor = Editor::new(Document::new(Map::demo()));
        let args = |ed: &Editor| {
            let snapshot = Snapshot::new(ed.map()).unwrap();
            let cmd = snapshot.command(&env::current_exe().unwrap(), ed).unwrap();
            cmd.get_args()
                .skip(1)
                .take_while(|s| *s != "--output")
                .map(|s| s.to_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };
        assert!(args(&editor).is_empty());
        editor.set_tool(Tool::Route);
        editor.begin(Cell::new(3, 14), false).unwrap();
        assert!(args(&editor).is_empty());
        editor.begin(Cell::new(0, 0), false).unwrap();
        assert!(args(&editor).is_empty());
        editor.begin(Cell::new(22, 14), false).unwrap();
        assert_eq!(args(&editor), ["--route", "3,14", "22,14"]);
        editor.set_tool(Tool::Brush);
        assert!(args(&editor).is_empty());
        assert!(!editor.doc.changed());
    }

    #[test]
    fn unsaved_snapshot_survives_independent_edits_and_cleans_up() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("уровень 1.tmx");
        let mut doc = Document::new(Map::demo());
        doc.save_as(&path).unwrap();
        let bytes = fs::read(&path).unwrap();
        let cell = Cell::new(1, 1);
        let full = doc.map.tile(Layer::Walls, cell).unwrap() != 0;
        assert!(doc.map.paint(Layer::Walls, cell, !full));
        let current = doc.map.to_bytes(Output::YPack).unwrap();
        let snapshot = Snapshot::new(&doc.map).unwrap();
        let folder = snapshot.0.path().to_owned();
        assert_eq!(doc.path().unwrap(), fs::canonicalize(&path).unwrap());
        assert!(doc.changed());
        doc.map.paint(Layer::Walls, cell, full);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
        assert_eq!(fs::read(folder.join("view.ypack")).unwrap(), current);
        assert_ne!(doc.map.to_bytes(Output::YPack).unwrap(), current);
        assert_eq!(fs::read(path).unwrap(), bytes);
        drop(snapshot);
        assert!(!folder.exists());
    }

    #[test]
    fn executable_must_be_a_regular_sibling_of_studio() {
        let dir = tempfile::tempdir().unwrap();
        let studio = dir.path().join("studio");
        let name = format!("scene_views{}", env::consts::EXE_SUFFIX);
        let data = dir.path().join("maps");
        fs::create_dir(&data).unwrap();
        fs::write(data.join(&name), b"map data").unwrap();
        assert!(viewer(&studio).is_err());
        fs::create_dir(dir.path().join(&name)).unwrap();
        assert!(viewer(&studio).is_err());
        assert!(viewer(Path::new("studio")).is_err());
    }

    #[test]
    #[ignore = "requires scene_views next to the test executable and a GPU"]
    fn f5_renders_the_modified_map_in_an_isolated_viewer() {
        let ctx = Context::default();
        let mut studio = Studio::new(&ctx, None);
        let cell = Cell::new(1, 1);
        let full = studio.ed.doc.map.tile(Layer::Walls, cell).unwrap() != 0;
        assert!(studio.ed.doc.map.paint(Layer::Walls, cell, !full));
        studio.ed.set_tool(Tool::Route);
        studio.ed.begin(Cell::new(3, 14), false).unwrap();
        studio.ed.begin(Cell::new(22, 14), false).unwrap();
        let input = |repeat| RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1360., 864.))),
            events: vec![Event::Key {
                key: Key::F5,
                physical_key: Some(Key::F5),
                pressed: true,
                repeat,
                modifiers: Modifiers::NONE,
            }],
            focused: true,
            ..Default::default()
        };
        ctx.run_ui(RawInput::default(), |ui| studio.draw(ui))
            .textures_delta
            .clear();
        ctx.run_ui(input(false), |ui| studio.draw(ui))
            .textures_delta
            .clear();
        if let Some(super::super::Popup::Error(why)) = &studio.popup {
            panic!("Failed to start viewer: {why}");
        }
        let preview = studio.preview.as_mut().expect("viewer started on F5");
        let pid = preview.child.id();
        let dir = preview.snapshot.0.path().to_owned();
        assert_eq!(
            fs::read(dir.join("view.ypack")).unwrap(),
            studio.ed.doc.map.to_bytes(Output::YPack).unwrap()
        );
        ctx.run_ui(input(true), |ui| studio.shortcuts(ui.ctx()))
            .textures_delta
            .clear();
        let preview = studio.preview.as_mut().unwrap();
        assert_eq!(pid, preview.child.id());
        let status = preview.child.wait().unwrap();
        assert!(status.success(), "{}", preview.snapshot.failure());
        let png = fs::read(dir.join("split.png")).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert!(png.len() > 10_000);
        let frame = yuyib_image::decode_bytes(&png, yuyib_image::DecodePolicy::default()).unwrap();
        let mut ink = [0; 2];
        let width = frame.texture().size().width() as usize;
        for (index, pixel) in frame.pixels().as_chunks::<4>().0.iter().enumerate() {
            if pixel[0] < 90 && pixel[1] > 165 && pixel[2] < pixel[1] {
                ink[usize::from(index % width >= width * 63 / 100)] += 1;
            }
        }
        assert!(ink[0] > 100 && ink[1] > 100, "Route pixels {ink:?}");
        if let Some(folder) = env::var_os("YUYIB_FRAME_DIR") {
            mapkit::write_new(&PathBuf::from(folder).join("f5-scene.png"), &png).unwrap();
        }
        studio.poll_preview(&ctx);
        assert!(studio.preview.is_none() && !dir.exists());
        assert!(studio.ed.doc.changed() && studio.ed.doc.path().is_none());
    }
}
