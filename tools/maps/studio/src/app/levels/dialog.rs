use super::*;

impl Desk {
    pub(super) fn dialog(&mut self, ctx: &Context) {
        let dialog = Modal::new(Id::unique("world.confirm")).frame(
            framed(PANEL, 22, 18)
                .corner_radius(8)
                .stroke(Stroke::new(1., HOVER)),
        );
        if let Some(error) = &self.error {
            let response = dialog.show(ctx, |ui| {
                ui.set_width(432.);
                ui.heading("Проверьте проект");
                ui.add_space(5.);
                ui.label(error);
                ui.add_space(16.);
                primary(ui, "Понятно")
            });
            if response.inner || response.should_close() {
                self.error = None;
            }
            return;
        }
        let name = self.name();
        let Some(pending) = &mut self.pending else {
            return;
        };
        let rename = matches!(pending, Intent::Rename(_));
        if rename && ctx.text_edit_focused() {
            Studio::text_clipboard(ctx);
        }
        let mut proceed = false;
        let mut cancel = false;
        let mut save = false;
        let response=dialog.show(ctx,|ui|{
            ui.set_width(416.);
            let mut accept="Сохранить";
            match pending {
                Intent::Rename(text)=>{
                    ui.heading("Имя этажа");
                    ui.add_space(6.);
                    let input=ui.add(TextEdit::singleline(text).id(Id::unique(("world.rename",self.name_scope))).desired_width(408.).char_limit(48));
                    if std::mem::take(&mut self.focus_name){input.request_focus();}
                    small(ui,"Буквы, цифры, дефис и подчёркивание. До 48 байт в UTF-8.");
                    accept="Применить";
                    if input.lost_focus() && ctx.input(|i|i.key_pressed(Key::Enter)){proceed=true;}
                }
                Intent::Remove=>{
                    ui.heading("Убрать этаж?");
                    if let Some(s)=&self.session{
                        ui.label(format!("Этаж «{}» и его переходы будут убраны из проекта. Файл карты останется на диске.",s.id()));
                    }
                    accept="Убрать";
                }
                _=>{
                    ui.heading("Сохранить изменения этажей?");
                    ui.label(name);
                }
            }
            ui.add_space(16.);
            ui.horizontal(|ui|{
                if matches!(pending,Intent::Rename(_)|Intent::Remove){
                    proceed|=primary(ui,accept);
                } else {
                    save=primary(ui,accept);
                    proceed=ui.button("Не сохранять").clicked();
                }
                cancel=ui.button("Отмена").clicked();
            });
        });
        if response.should_close() || cancel {
            self.pending = None;
        } else if save || proceed {
            if save {
                match self.save(false) {
                    Ok(true) => {}
                    Ok(false) => return,
                    Err(why) => {
                        self.error = Some(why);
                        return;
                    }
                }
            }
            if let Some(action) = self.pending.take()
                && let Err(why) = self.perform(action)
            {
                self.error = Some(why);
            }
        }
    }
}
