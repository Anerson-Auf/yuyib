use super::*;

impl Desk {
    pub(super) fn load(&mut self, path: &Path) -> Result<()> {
        let doc = if path.extension().is_some_and(|ext| {
            ext.eq_ignore_ascii_case("yworld") || ext.eq_ignore_ascii_case("zip")
        }) {
            WorldDocument::open(path)?
        } else {
            WorldDocument::from_map(path)?
        };
        self.session = Some(Session::new(doc));
        self.workspace = Workspace::default();
        self.notice = None;
        Ok(())
    }

    pub(super) fn request(&mut self, intent: Intent) {
        let confirm = matches!(intent, Intent::Remove | Intent::Rename(_)) || self.dirty();
        if confirm {
            self.pending = Some(intent);
        } else if let Err(why) = self.perform(intent) {
            self.error = Some(why);
        }
    }

    pub(super) fn perform(&mut self, intent: Intent) -> Result<()> {
        match intent {
            Intent::Back => self.event = Some(Event::Back),
            Intent::Quit => self.event = Some(Event::Quit),
            Intent::Open(path) => self.load(&path)?,
            Intent::Remove => {
                if let Some(s) = &mut self.session {
                    s.remove()?;
                }
            }
            Intent::Rename(name) => {
                if let Some(s) = &mut self.session {
                    s.rename(&name)?;
                }
            }
        }
        Ok(())
    }

    fn picker(&self, title: &str) -> FileDialog {
        let dialog = FileDialog::new().set_title(title);
        if let Some(s) = &self.session {
            dialog.set_directory(s.doc.folder())
        } else {
            dialog
        }
    }

    pub(super) fn choose(&mut self, new: bool) {
        let chooser = if new {
            self.picker("Первый этаж")
                .add_filter("Карта", &["tmx", "ypack"])
        } else {
            self.picker("Открыть проект этажей")
                .add_filter("Проект этажей", &["yworld", "zip"])
        };
        if let Some(path) = chooser.pick_file() {
            self.request(Intent::Open(path));
        }
    }

    pub(super) fn save(&mut self, copy: bool) -> Result<bool> {
        let Some(s) = &mut self.session else {
            return Ok(false);
        };
        if s.doc.plan().is_err() {
            return Err(s.doc.summary());
        }
        if copy || s.doc.path().is_none() || s.doc.is_bundle() {
            let dialog = FileDialog::new().set_directory(s.doc.folder());
            let dialog = if s.doc.is_bundle() {
                dialog
                    .set_title("Сохранить комплект в новом ZIP")
                    .set_file_name("Этажи.zip")
                    .add_filter("Комплект этажей", &["zip"])
            } else {
                dialog
                    .set_title("Сохранить рядом с картами")
                    .set_file_name("Этажи.yworld")
                    .add_filter("Проект этажей", &["yworld"])
            };
            let Some(path) = dialog.save_file() else {
                return Ok(false);
            };
            s.doc.save_as(&path)?;
        } else {
            s.doc.save()?;
        }
        Ok(true)
    }

    pub(super) fn save_current(&mut self, ctx: &Context, copy: bool) {
        match self.save(copy) {
            Ok(true) => self.notify(ctx, "Проект этажей сохранён"),
            Ok(false) => {}
            Err(why) => self.error = Some(why),
        }
    }

    pub(super) fn export(&mut self, ctx: &Context) {
        let Some(s) = &self.session else { return };
        if s.doc.plan().is_err() {
            self.error = Some(s.doc.summary());
            return;
        }
        let Some(path) = self
            .picker("Переносимый проект")
            .set_file_name("Этажи.zip")
            .add_filter("Архив ZIP", &["zip"])
            .save_file()
        else {
            return;
        };
        match s.doc.export_zip(&path) {
            Ok(()) => self.notify(
                ctx,
                "Комплект готов. ZIP можно открыть прямо в редакторе этажей",
            ),
            Err(why) => self.error = Some(why),
        }
    }

    pub(super) fn history(&mut self, undo: bool) {
        self.notice = None;
        if let Some(s) = &mut self.session
            && let Err(why) = s.history(undo)
        {
            self.error = Some(why);
        }
    }

    pub(super) fn act(&mut self, ctx: &Context, action: Action) {
        let Some(s) = &mut self.session else { return };
        self.notice = None;
        match action {
            Action::Add => {
                if let Some(path) = FileDialog::new()
                    .set_title("Добавить этаж из той же папки")
                    .set_directory(s.doc.folder())
                    .add_filter("Карта", &["tmx", "ypack"])
                    .pick_file()
                    && let Err(why) = s.add(&path)
                {
                    self.error = Some(why);
                }
            }
            Action::Rename => {
                self.focus_name = true;
                self.name_scope += 1;
                self.pending = Some(Intent::Rename(s.id().to_owned()));
            }
            Action::Remove => self.request(Intent::Remove),
            Action::Reload => match s.reload() {
                Ok(()) => self.notify(ctx, "Карты обновлены. Переходы оставлены без изменений"),
                Err(why) => self.error = Some(why),
            },
        }
    }

    pub(super) fn keys(&mut self, ctx: &Context) -> Result<()> {
        let take = |mods, key| ctx.input_mut(|i| i.consume_key(mods, key));
        let none = Modifiers::NONE;
        let cmd = Modifiers::COMMAND;
        let shift = cmd | Modifiers::SHIFT;
        if take(shift, Key::L) {
            self.request(Intent::Back);
        } else if take(cmd, Key::N) {
            self.choose(true);
        } else if take(cmd, Key::O) {
            self.choose(false);
        } else if take(shift, Key::S) {
            self.save_current(ctx, true);
        } else if take(cmd, Key::S) {
            self.save_current(ctx, false);
        } else if take(cmd, Key::E) {
            self.export(ctx);
        } else if take(cmd, Key::R) {
            self.act(ctx, Action::Reload);
        } else if take(cmd, Key::Z) {
            self.history(true);
        } else if take(cmd, Key::Y) || take(shift, Key::Z) {
            self.history(false);
        } else if take(none, Key::F2) {
            self.act(ctx, Action::Rename);
        } else if let Some(s) = &mut self.session {
            if take(none, Key::F5) {
                s.doc.plan().map_err(|_| s.doc.summary())?;
                self.event = Some(Event::Preview);
            } else if take(none, Key::PageUp) {
                s.cycle(false);
            } else if take(none, Key::PageDown) {
                s.cycle(true);
            } else if take(none, Key::F) {
                self.workspace.fit();
            } else if take(none, Key::Escape) {
                s.change_tool(Tool::Select);
                s.selected = None;
            } else if s.tool == Tool::Reach && take(Modifiers::SHIFT, Key::Enter) {
                if let Some(cell) = s.cursor {
                    s.toggle_obstacle(cell)?;
                }
            } else if s.tool == Tool::Reach && take(none, Key::Enter) {
                if let Some(cell) = s.cursor {
                    s.click(cell)?;
                }
            } else if s.tool == Tool::Reach
                && let Some((x, y)) = [
                    (Key::ArrowLeft, -1, 0),
                    (Key::ArrowRight, 1, 0),
                    (Key::ArrowUp, 0, -1),
                    (Key::ArrowDown, 0, 1),
                ]
                .into_iter()
                .find_map(|(key, x, y)| take(Modifiers::SHIFT, key).then_some((x, y)))
            {
                s.step_cursor(x, y);
                self.workspace.center();
            } else if let Some(index) = s.selected
                && s.tool == Tool::Select
                && take(none, Key::Delete)
            {
                s.delete(index)?;
            } else if let Some(down) = take(none, Key::ArrowDown)
                .then_some(true)
                .or_else(|| take(none, Key::ArrowUp).then_some(false))
            {
                let count = s.world().portals.len();
                if count > 0 {
                    let index = match s.selected {
                        None if down => 0,
                        None => count - 1,
                        Some(i) if down => (i + 1).min(count - 1),
                        Some(i) => i.saturating_sub(1),
                    };
                    s.focus(index, false);
                    self.workspace.center();
                }
            } else {
                for (key, tool) in [
                    (Key::B, Tool::Both),
                    (Key::D, Tool::Forward),
                    (Key::V, Tool::Select),
                    (Key::P, Tool::Route),
                    (Key::R, Tool::Reach),
                    (Key::E, Tool::Erase),
                ] {
                    if take(none, key) {
                        s.change_tool(tool);
                        self.notice = None;
                        break;
                    }
                }
            }
        }
        Ok(())
    }
}
