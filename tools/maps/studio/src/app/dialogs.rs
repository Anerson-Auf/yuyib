use super::*;

pub(super) fn primary(ui: &mut Ui, label: &str) -> bool {
    ui.add(
        Button::new(RichText::new(label).color(CANVAS).font(title(14.)))
            .fill(GOLD)
            .min_size(vec2(96., 32.)),
    )
    .clicked()
}
impl Studio {
    pub(super) fn dialog(&mut self, ctx: &Context) {
        let Some(mut pending) = self.popup.take() else {
            return;
        };
        let mut next = None;
        let mut export = None;
        let mut done = false;
        let mut proceed = false;
        let dialog = Modal::new(Id::unique("popup")).frame(
            framed(PANEL, 22, 18)
                .corner_radius(10)
                .stroke(Stroke::new(1., HOVER)),
        );
        let response=dialog.show(ctx,|ui|{
            ui.set_width(408.);
            ui.spacing_mut().item_spacing=vec2(8.,10.);
            match &mut pending{
                Popup::Error(reason)=>{
                    ui.heading("Проверьте данные");
                    ui.label(&*reason);
                    small(ui,"Карта и несохранённые правки остались в редакторе.");
                    if primary(ui,"Понятно"){done=true}
                }
                Popup::Confirm(_)=>{
                    ui.heading("Сохранить изменения?");
                    ui.label(format!("В файле «{}» есть несохранённые правки.",self.name().trim_start_matches("* ")));
                    ui.horizontal(|ui|{
                        if primary(ui,"Сохранить"){done=true;proceed=self.save(ctx,false);}
                        if ui.button("Не сохранять").clicked(){proceed=true;done=true}
                        if ui.button("Отмена").clicked(){done=true}
                    });
                }
                Popup::Create{w,h}=>{
                    ui.heading("Новая карта");
                    small(ui,"Укажите размер в клетках. На новой карте уже будет пол.");
                    ui.horizontal(|ui|{
                        for (label,val) in [("Ширина",w as &mut u32),("Высота",h as &mut u32)]{
                            ui.label(label);ui.add_sized(vec2(94.,30.),DragValue::new(val).range(3..=128));
                        }
                    });
                    ui.horizontal(|ui|{
                        for (width,height) in [(12,8),(26,18),(48,32),(96,64)]{
                            if ui.button(format!("{width} × {height}")).clicked(){*w=width;*h=height}
                        }
                    });
                    small(ui,&format!("{} × {} пикселей. Плитка 32 × 32",*w*32,*h*32));
                    divider(ui);
                    ui.horizontal(|ui|{
                        if primary(ui,"Создать"){
                            match Map::new(*w,*h){Ok(map)=>self.change(Document::new(map),false),Err(e)=>self.error(e)}
                            done=true
                        }
                        if ui.button("Открыть пример").clicked(){next=Some(Action::Demo);done=true}
                        if ui.button("Отмена").clicked(){done=true}
                    });
                }
                Popup::Export=>{
                    ui.heading("Экспорт карты");
                    small(ui,"Используется текущее состояние всех слоёв.");
                    for (kind,name,detail) in [
                        (Output::Png,"PNG","Вид всей карты с точками"),
                        (Output::Json,"JSON","Данные слоёв и свойства точек"),
                        (Output::Glb,"GLB","3D-сцена с текстурами и точками"),
                        (Output::YPack,"YPACK","Карта и плитки для запуска в Yuyib"),
                        (Output::Zip,"ZIP","Карта TMX, набор плиток, JSON и вид PNG")
                    ]{
                        let (r,rsp)=ui.allocate_exact_size(vec2(ui.available_width(),62.),Sense::click());
                        let p=ui.painter();
                        p.rect_filled(r,6,if rsp.hovered(){HOVER}else{INPUT});
                        p.text(r.left_center()+vec2(15.,0.),Align2::LEFT_CENTER,name,mono(17.),GOLD);
                        p.text(r.left_center()+vec2(79.,0.),Align2::LEFT_CENTER,detail,body(14.),TEXT);
                        glyph(p,r.right_center()-vec2(20.,0.),Icon::Export,MUTED);
                        describe(ui,&rsp,&format!("{name}, {detail}"),None);
                        if rsp.clicked(){export=Some(kind);done=true}
                        rsp.on_hover_cursor(CursorIcon::PointingHand);
                    }
                    if ui.button("Отмена").clicked(){done=true}
                }
                Popup::Tiles(pair) => done = pair.show(ui, self),
                Popup::Drafts(browser) => done = browser.show(ui, self),
                Popup::Help=>{
                    ui.heading("Yuyib Maps");
                    ui.label("Выберите слой и инструмент слева. Чтобы изменить точку, выберите её на карте или в списке справа.");
                    ScrollArea::vertical().id_salt("shortcuts").max_height((ctx.content_rect().height()-220.).max(150.)).show(ui,|ui|{
                    ui.spacing_mut().item_spacing.y=4.;
                    ui.spacing_mut().interact_size.y=21.;
                    for (key,help) in [
                        ("1   2   3","Пол, стены, точки"),
                        ("V   B   R","Выбор, кисть, прямоугольник"),
                        ("G   E   H","Заливка, ластик, рука"),
                        ("M   Ctrl+C/V","Область, копия и вставка"),
                        ("P   Esc","Маршрут по полу, сброс пути"),
                        ("Пробел + ЛКМ","Передвинуть карту"),
                        ("Колесо   F","Масштаб и вид целиком"),
                        ("Ctrl+Z   Ctrl+Y","Отмена и повтор"),
                        ("Ctrl+N   Ctrl+O","Создать или открыть TMX, YPACK, YWORLD"),
                        ("Ctrl+S","Сохранить"),
                        ("Ctrl+Shift+S","Сохранить под новым именем"),
                        ("Ctrl+E","Экспортировать"),
                        ("F5","Открыть или обновить вид 2D / 3D"),
                        ("Ctrl+Shift+L","Этажи, переходы и маршруты"),
                        ("Ctrl+Shift+D","Макеты и анимация спрайтов"),
                        ("Ctrl+Shift+T","Собрать набор плиток"),
                        ("Ctrl+F","Найти точку, стрелки и Enter"),
                        ("Ctrl+L   Alt+←","Выбор ссылки и возврат"),
                        ("Ctrl+Shift+R","Открыть черновики"),
                        ("Esc","Отменить жест или снять выбор")
                    ]{
                        ui.horizontal(|ui|{
                            ui.add_sized(vec2(138.,19.),Label::new(RichText::new(key).font(mono(14.)).color(GOLD)));
                            ui.label(help);
                        });
                    }
                    });
                    small(ui,"Храните вместе файл TMX и PNG плиток. Для переноса между компьютерами используйте ZIP.");
                    done=primary(ui,"Закрыть");
                }
            }
        });
        if proceed && let Popup::Confirm(action) = pending {
            self.perform(ctx, action);
            return;
        }
        if let Some(kind) = export {
            self.export(ctx, kind)
        }
        if let Some(act) = next {
            self.perform(ctx, act)
        }
        if !done && !response.should_close() {
            self.popup = Some(pending)
        }
    }
}
