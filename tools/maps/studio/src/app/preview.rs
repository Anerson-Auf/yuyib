use super::Studio;
use crate::{
    features::edits::{Editor, RoutePreview, Tool},
    shared::viewer::{Snapshot, viewer},
};
use eframe::egui::Context;
use mapkit::{Map, Output, Result, RouteStatus};
use std::{
    env,
    path::Path,
    process::{Child, Command},
    time::Duration,
};

impl Snapshot {
    fn new(map: &Map) -> Result<Self> {
        let snapshot = Self::empty()?;
        map.export(Output::YPack, &snapshot.0.path().join("view.ypack"))?;
        Ok(snapshot)
    }

    fn map_command(&self, exe: &Path, editor: &Editor) -> Result<Command> {
        let mut command = self.command(exe, Some(&self.0.path().join("view.ypack")))?;
        if editor.tool == Tool::Route
            && let RoutePreview::Complete(route) = &editor.route
            && route.status == RouteStatus::Found
        {
            command.arg("--route");
            for cell in [route.start, route.goal] {
                command.arg(format!("{},{}", cell.x, cell.y));
            }
        }
        Ok(command)
    }
}

pub(super) struct Preview {
    child: Child,
    snapshot: Snapshot,
}

impl Preview {
    fn start(editor: &Editor) -> Result<Self> {
        let exe = viewer(&env::current_exe().map_err(|e| e.to_string())?)?;
        let snapshot = Snapshot::new(editor.map())?;
        let command = snapshot.map_command(&exe, editor)?;
        Self::spawn(snapshot, command)
    }

    pub(super) fn world(session: &crate::features::levels::Session) -> Result<Self> {
        let exe = viewer(&env::current_exe().map_err(|e| e.to_string())?)?;
        let snapshot = Snapshot::empty()?;
        let project = session.doc.snapshot(snapshot.0.path())?;
        let mut command = snapshot.command(&exe, Some(&project))?;
        command.arg("--level").arg(session.id());
        for at in session.obstacles() {
            let [x, y] = at.cell;
            command
                .arg("--block")
                .arg(&at.level)
                .arg(format!("{x},{y}"));
        }
        Self::spawn(snapshot, command)
    }

    fn from_file(path: &Path) -> Result<Self> {
        let exe = viewer(&env::current_exe().map_err(|e| e.to_string())?)?;
        let snapshot = Snapshot::empty()?;
        let command = snapshot.command(&exe, Some(path))?;
        Self::spawn(snapshot, command)
    }

    fn spawn(snapshot: Snapshot, mut command: Command) -> Result<Self> {
        #[cfg(test)]
        command
            .arg("--output")
            .arg(snapshot.0.path().join("split.png"));
        let child = command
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
        self.show_preview(
            ctx,
            Preview::start(&self.ed),
            "Открыт снимок карты. F5 обновит просмотр, Tab сменит вид",
        );
    }

    pub(super) fn open_preview(&mut self, ctx: &Context, path: &Path) {
        self.show_preview(
            ctx,
            Preview::from_file(path),
            "Просмотр в отдельном окне. Открытая карта остаётся в редакторе",
        );
    }

    fn show_preview(&mut self, ctx: &Context, preview: Result<Preview>, message: &str) {
        match preview {
            Ok(view) => {
                self.preview = Some(view);
                self.notify(ctx, message);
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
            Err(why) if self.levels.is_some() => {
                self.preview = None;
                if let Some(desk) = &mut self.levels {
                    desk.error = Some(why);
                }
            }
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
    use std::{fs, path::PathBuf};

    #[test]
    fn only_a_complete_visible_route_adds_coordinates_to_f5() {
        let mut editor = Editor::new(Document::new(Map::demo()));
        let args = |ed: &Editor| {
            let snapshot = Snapshot::new(ed.map()).unwrap();
            let cmd = snapshot
                .map_command(&env::current_exe().unwrap(), ed)
                .unwrap();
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
    fn only_ready_packs_and_worlds_bypass_the_editable_document() {
        for name in ["basement.YPack", "Два этажа.yworld", "Два этажа.ZIP"] {
            assert!(Studio::preview_only(Path::new(name)));
        }
        for name in ["map.tmx", "scene.yworld.bak", "untitled"] {
            assert!(!Studio::preview_only(Path::new(name)));
        }
    }

    #[test]
    #[ignore = "requires scene_views next to the test executable and a GPU"]
    fn opening_levels_or_a_pack_preserves_dirty_work_and_reports_broken_input() {
        let ctx = Context::default();
        let mut studio = Studio::new(&ctx, None);
        let cell = Cell::new(1, 1);
        let occupied = studio.ed.doc.map.tile(Layer::Walls, cell).unwrap() != 0;
        assert!(studio.ed.doc.map.paint(Layer::Walls, cell, !occupied));
        let before = studio.ed.doc.map.to_bytes(Output::YPack).unwrap();
        let work = tempfile::tempdir().unwrap();
        let pack = work.path().join("Один этаж.YPACK");
        fs::write(&pack, &before).unwrap();
        let bad = work.path().join("ошибка.yworld");
        fs::write(&bad, b"{}").unwrap();
        let world = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples/levels.yworld");
        let zip = work.path().join("Два этажа.zip");
        mapkit::world::WorldDocument::open(&world)
            .unwrap()
            .export_zip(&zip)
            .unwrap();
        let mut images = vec![];
        for (file, ok) in [(&world, true), (&pack, true), (&zip, true), (&bad, false)] {
            studio.open_file(&ctx, file.clone());
            assert!(studio.popup.is_none());
            let preview = studio.preview.as_mut().expect("launched viewer");
            let dir = preview.snapshot.0.path().to_path_buf();
            assert!(!dir.join("view.ypack").exists());
            assert_eq!(preview.child.wait().unwrap().success(), ok);
            let image = dir.join("split.png");
            assert_eq!(image.exists(), ok);
            if ok {
                images.push(fs::read(image).unwrap());
            }
            studio.poll_preview(&ctx);
            assert!(studio.preview.is_none() && !dir.exists());
            if !ok {
                assert!(matches!(studio.popup, Some(super::super::Popup::Error(_))));
            }
            assert!(studio.ed.doc.changed() && studio.ed.doc.path().is_none());
            assert_eq!(studio.ed.doc.map.to_bytes(Output::YPack).unwrap(), before);
        }
        assert!(images[0] != images[1]);
        assert!(images[0] == images[2]);
        assert_eq!(fs::read(pack).unwrap(), before);
        assert_eq!(fs::read(bad).unwrap(), b"{}");
    }

    #[test]
    #[ignore = "requires scene_views next to the test executable and a GPU"]
    fn f5_draws_temporary_barriers_in_both_views_without_saving_them() {
        use crate::features::levels::{Session, Tool};
        use mapkit::world::WorldDocument;
        let path = Path::new("../examples/levels.yworld");
        let original = fs::read(path).unwrap();
        let mut s = Session::new(WorldDocument::open(path).unwrap());
        s.change_tool(Tool::Reach);
        s.switch(1);
        s.click([13, 5]).unwrap();
        s.toggle_obstacle([6, 5]).unwrap();
        s.switch(0);
        s.toggle_obstacle([21, 14]).unwrap();
        for floor in [0, 1] {
            s.switch(floor);
            let mut view = Preview::world(&s).unwrap();
            let dir = view.snapshot.0.path().to_owned();
            let status = view.child.wait().unwrap();
            assert!(status.success(), "{}", view.snapshot.failure());
            let snapshot = WorldDocument::open(&dir.join("world.yworld")).unwrap();
            assert_eq!(snapshot.plan().unwrap().steps(), Some(35));
            let png = fs::read(dir.join("split.png")).unwrap();
            let frame =
                yuyib_image::decode_bytes(&png, yuyib_image::DecodePolicy::default()).unwrap();
            let width = frame.texture().size().width() as usize;
            let mut bars = [0usize; 2];
            let mut green = 0;
            for (index, &[r, g, b, _]) in frame.pixels().as_chunks::<4>().0.iter().enumerate() {
                if r > 165 && g < 95 && b < 95 {
                    bars[usize::from(index % width >= width * 63 / 100)] += 1;
                }
                green += usize::from(r < 90 && g > 165 && b < g);
            }
            eprintln!("Floor {floor} barrier pixels {bars:?}, obsolete path {green}");
            assert!(bars.iter().all(|n| *n > 30));
            assert_eq!(green, 0);
            if let Some(folder) = env::var_os("YUYIB_FRAME_DIR") {
                mapkit::write_new(
                    &PathBuf::from(folder).join(format!("f5-closed-{floor}.png")),
                    &png,
                )
                .unwrap();
            }
            drop(view);
            assert!(!dir.exists());
        }
        assert!(!s.doc.changed() && !s.can_undo());
        assert_eq!(fs::read(path).unwrap(), original);
    }

    #[test]
    #[ignore = "requires scene_views next to the test executable and a GPU"]
    fn world_f5_starts_on_active_floor_and_keeps_unsaved_links() {
        use mapkit::world::WorldDocument;
        let path = Path::new("../examples/levels.yworld");
        let original = fs::read(path).unwrap();
        let mut doc = WorldDocument::open(path).unwrap();
        let mut world = doc.manifest().clone();
        world.portals.remove(1);
        world.route.as_mut().unwrap().goal.cell = [5, 5];
        doc.replace(world).unwrap();
        assert_eq!(doc.plan().unwrap().steps(), Some(2));
        let mut session = crate::features::levels::Session::new(doc);
        session.switch(1);
        let mut preview = Preview::world(&session).unwrap();
        let doc = &session.doc;
        let dir = preview.snapshot.0.path().to_owned();
        let status = preview.child.wait().unwrap();
        assert!(status.success(), "{}", preview.snapshot.failure());
        let snapshot = WorldDocument::open(&dir.join("world.yworld")).unwrap();
        assert_eq!(snapshot.manifest().portals, doc.manifest().portals);
        assert_eq!(snapshot.plan().unwrap().steps(), Some(2));
        let png = fs::read(dir.join("split.png")).unwrap();
        let frame = yuyib_image::decode_bytes(&png, yuyib_image::DecodePolicy::default()).unwrap();
        let width = frame.texture().size().width() as usize;
        let mut ink = [0usize; 2];
        for (index, pixel) in frame.pixels().as_chunks::<4>().0.iter().enumerate() {
            if pixel[0] < 90 && pixel[1] > 165 && pixel[2] < pixel[1] {
                ink[usize::from(index % width >= width * 63 / 100)] += 1;
            }
        }
        // Only the upper floor has a route in this snapshot.
        assert!(ink[0] > 100 && ink[1] > 100, "Route pixels {ink:?}");
        if let Some(folder) = env::var_os("YUYIB_FRAME_DIR") {
            mapkit::write_new(&PathBuf::from(folder).join("f5-world.png"), &png).unwrap();
        }
        drop(preview);
        assert!(!dir.exists() && doc.changed());
        assert_eq!(fs::read(path).unwrap(), original);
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
