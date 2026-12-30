use super::*;
use mapkit::Map;
use std::collections::BTreeMap;

pub(super) enum Action {
    Pick,
    Follow(u32),
}

pub(super) fn actions(ui: &mut Ui, row: Rect, map: &Map, key: &str, name: &str) -> Option<Action> {
    let pick = Rect::from_center_size(row.right_center() - vec2(80., 0.), vec2(58., 24.));
    let nav = Rect::from_center_size(row.right_center() - vec2(37., 0.), Vec2::splat(24.));
    let choose = ui.interact(pick, ui.scope_id().with("choose"), Sense::click());
    let jump = ui.interact(nav, ui.scope_id().with("follow"), Sense::click());
    let mut matches = map
        .markers()
        .iter()
        .filter(|m| !name.is_empty() && m.name == name);
    let first = matches.next();
    let ambiguous = matches.next().is_some();
    let target = first.filter(|_| !ambiguous);
    let tip = match target {
        Some(m) => format!("Перейти к {}  ({}, {})", m.name, m.cell.x, m.cell.y),
        None if ambiguous => "Несколько точек с этим именем".into(),
        None => "Цель не найдена. Выберите другую точку".into(),
    };
    if choose.hovered() {
        ui.painter().rect_filled(pick, 4, HOVER);
    }
    ui.painter().text(
        pick.center(),
        Align2::CENTER_CENTER,
        "Выбрать",
        body(13.),
        TEXT,
    );
    glyph(
        ui.painter(),
        nav.center(),
        Icon::Target,
        if target.is_none() {
            BAD
        } else if jump.hovered() {
            GREEN
        } else {
            GOLD
        },
    );
    describe(ui, &choose, &format!("Выбрать цель поля {key}"), None);
    describe(ui, &jump, &tip, None);
    let result = if choose.clicked() {
        Some(Action::Pick)
    } else if jump.clicked() {
        Some(target.map_or(Action::Pick, |m| Action::Follow(m.id)))
    } else {
        None
    };
    choose
        .on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(format!("Выбрать цель для {key}   Ctrl+L"));
    jump.on_hover_cursor(CursorIcon::PointingHand)
        .on_hover_text(tip);
    result
}

#[derive(Default)]
pub(super) struct Picker {
    open: bool,
    owner: u32,
    field: String,
    filter: String,
    current: Option<u32>,
    focus: bool,
    page: usize,
    sort: bool,
}

fn matches(m: &Marker, query: &str) -> bool {
    if query.is_empty() {
        return true;
    }
    if let Some((x, y)) = query.trim_matches(['(', ')']).split_once(',') {
        return x.trim().parse() == Ok(m.cell.x) && y.trim().parse() == Ok(m.cell.y);
    }
    if let Some(id) = query.strip_prefix('#') {
        return id.parse() == Ok(m.id);
    }
    m.name.to_lowercase().contains(query) || m.class.to_lowercase().contains(query)
}

impl Inspector {
    pub fn picking(&self) -> bool {
        self.picker.open
    }
    pub fn reference_dialog(&mut self, ctx: &Context, ed: &mut Editor) -> Result<()> {
        if self.picking() {
            self.picker.show(ctx, ed)?;
        }
        Ok(())
    }
}

impl Picker {
    pub(super) fn open(&mut self, owner: u32, field: String) {
        if self.owner != owner || self.field != field {
            self.filter.clear();
            self.current = None;
        }
        self.owner = owner;
        self.field = field;
        self.open = true;
        self.focus = true;
    }

    fn show(&mut self, ctx: &Context, ed: &mut Editor) -> Result<()> {
        let Some(origin) = ed
            .marker()
            .filter(|m| m.id == self.owner && m.fields.contains_key(&self.field))
        else {
            self.open = false;
            return Ok(());
        };
        let markers = ed.map().markers();
        let mut counts = BTreeMap::new();
        for m in markers {
            *counts.entry(m.name.as_str()).or_insert(0usize) += 1;
        }
        let unique = |m: &Marker| !m.name.is_empty() && counts[m.name.as_str()] == 1;
        if self.focus && self.filter.is_empty() {
            self.current = markers
                .iter()
                .find(|m| m.name == origin.fields[&self.field])
                .map(|m| m.id);
        }
        let mut cancel = ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape));
        let mut chosen = None;
        let popup = Modal::new(Id::unique("reference-picker")).frame(
            framed(PANEL, 20, 17)
                .corner_radius(10)
                .stroke(Stroke::new(1., HOVER)),
        );
        let response = popup.show(ctx, |ui| {
            ui.set_width(448.);
            ui.spacing_mut().item_spacing.y = 7.;
            ui.heading("Цель ссылки");
            let label = format!("{}  /  {}", origin.name, self.field);
            ui.add(Label::new(RichText::new(&label).font(mono(14.)).color(GOLD)).truncate())
                .on_hover_text(label);
            let id = ui.make_persistent_id("reference-search");
            let keyboard = self.focus || ctx.memory(|m| m.has_focus(id));
            let take = |key| keyboard && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
            let enter = take(Key::Enter);
            let key = [
                Key::ArrowUp,
                Key::ArrowDown,
                Key::PageUp,
                Key::PageDown,
                Key::Home,
                Key::End,
            ]
            .into_iter()
            .find(|k| take(*k));
            let mut scroll = self.focus || key.is_some();
            let query = ui.add(
                TextEdit::singleline(&mut self.filter)
                    .id(id)
                    .desired_width(f32::INFINITY)
                    .hint_text("Имя, класс, #ID или координаты 8, 8")
                    .char_limit(128)
                    .margin(Margin::symmetric(10, 7)),
            );
            if self.focus {
                query.request_focus();
                self.focus = false;
            }
            if query.changed() {
                self.current = None;
                scroll = true;
            }
            let filter = self.filter.trim().to_lowercase();
            let mut list = markers
                .iter()
                .filter(|m| matches(m, &filter))
                .collect::<Vec<_>>();
            ui.horizontal(|ui| {
                small(ui, &format!("Найдено {} из {}", list.len(), markers.len()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .button(if self.sort {
                            "По имени"
                        } else {
                            "По номеру"
                        })
                        .on_hover_text("Сменить сортировку")
                        .clicked()
                    {
                        self.sort = !self.sort;
                        scroll = true;
                        query.request_focus();
                    }
                });
            });
            if self.sort {
                list.sort_by_cached_key(|m| (m.name.to_lowercase(), m.id));
            } else {
                list.sort_by_key(|m| m.id);
            }
            let mut cursor = self
                .current
                .and_then(|id| list.iter().position(|m| m.id == id))
                .unwrap_or_default();
            let step = 43. + ui.spacing().item_spacing.y;
            let page = ((ctx.content_rect().height() - 272.) / step)
                .floor()
                .clamp(2., 9.) as usize;
            let height = step * page as f32 - ui.spacing().item_spacing.y;
            scroll |= self.page != page;
            self.page = page;
            let last = list.len().saturating_sub(1);
            cursor = match key {
                Some(Key::ArrowUp) => cursor.saturating_sub(1),
                Some(Key::ArrowDown) => (cursor + 1).min(last),
                Some(Key::PageUp) => cursor.saturating_sub(page),
                Some(Key::PageDown) => (cursor + page).min(last),
                Some(Key::Home) => 0,
                Some(Key::End) => last,
                _ => cursor,
            };
            let current = list.get(cursor).copied();
            self.current = current.map(|m| m.id);
            let mut rows = ScrollArea::vertical()
                .id_salt(("targets", self.owner, &self.field))
                .max_height(height)
                .min_scrolled_height(height)
                .auto_shrink([false, false]);
            if scroll {
                rows = rows
                    .vertical_scroll_offset((cursor as f32 * step + (step - height) * 0.5).max(0.));
            }
            rows.show_rows(ui, 43., list.len(), |ui, range| {
                if list.is_empty() {
                    ui.add_space(16.);
                    small(ui, "Совпадений нет. Измените запрос.");
                }
                for index in range {
                    let m = list[index];
                    let (r, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), 43.), Sense::hover());
                    let row = ui.interact(r, ui.scope_id().with(("target", m.id)), Sense::click());
                    let p = ui.painter();
                    let valid = unique(m);
                    let active = cursor == index;
                    let color = if !valid {
                        BAD
                    } else if active {
                        GOLD
                    } else {
                        TEXT
                    };
                    p.rect_filled(
                        r,
                        5,
                        if active {
                            TINT
                        } else if row.hovered() {
                            HOVER
                        } else {
                            INPUT
                        },
                    );
                    let id = p.layout_no_wrap(format!("#{}", m.id), mono(12.), MUTED);
                    let start = (id.size().x + 22.).max(57.);
                    p.galley(r.left_center() + vec2(10., -id.size().y * 0.5), id, MUTED);
                    let text_area = Rect::from_min_max(
                        r.left_top() + vec2(start, 0.),
                        r.right_bottom() - vec2(105., 0.),
                    );
                    let text = p.with_clip_rect(p.clip_rect().intersect(text_area));
                    text.text(
                        r.left_top() + vec2(start, 3.),
                        Align2::LEFT_TOP,
                        short(&m.name, (text_area.width() / 8.5) as usize),
                        mono(14.),
                        color,
                    );
                    text.text(
                        r.left_bottom() + vec2(start, -3.),
                        Align2::LEFT_BOTTOM,
                        short(&m.class, (text_area.width() / 8.) as usize),
                        body(13.),
                        MUTED,
                    );
                    p.text(
                        r.right_top() - vec2(11., -4.),
                        Align2::RIGHT_TOP,
                        format!("{}, {}", m.cell.x, m.cell.y),
                        mono(13.),
                        MUTED,
                    );
                    if !valid || origin.fields[&self.field] == m.name {
                        p.text(
                            r.right_bottom() - vec2(11., 3.),
                            Align2::RIGHT_BOTTOM,
                            if m.name.is_empty() {
                                "Нет имени"
                            } else if !valid {
                                "Повтор имени"
                            } else {
                                "Текущая цель"
                            },
                            body(12.),
                            if valid { GREEN } else { BAD },
                        );
                    }
                    let hint = format!(
                        "#{}  {}  /  {}  ({}, {})",
                        m.id, m.name, m.class, m.cell.x, m.cell.y
                    );
                    describe(ui, &row, &hint, Some(active));
                    if row.clicked() {
                        self.current = Some(m.id);
                        if valid {
                            chosen = Some(m.id);
                        } else {
                            query.request_focus();
                            ctx.request_repaint();
                        }
                    }
                    row.on_hover_cursor(if valid {
                        CursorIcon::PointingHand
                    } else {
                        CursorIcon::NotAllowed
                    })
                    .on_hover_text(hint);
                }
            });
            if current.is_some_and(|m| !unique(m)) {
                ui.colored_label(
                    BAD,
                    "Нужно уникальное имя. Исправьте его в свойствах точки.",
                );
            } else {
                small(ui, "Стрелки для выбора, Enter для записи, Esc для отмены.");
            }
            ui.horizontal(|ui| {
                let enabled = current.is_some_and(unique);
                let ok = ui.add_enabled(
                    enabled,
                    Button::new(
                        RichText::new("Записать ссылку")
                            .color(CANVAS)
                            .font(title(14.)),
                    )
                    .fill(GOLD)
                    .min_size(vec2(144., 31.)),
                );
                if (enter || ok.clicked()) && enabled {
                    chosen = self.current;
                }
                cancel |= ui.button("Отмена").clicked();
            });
        });
        if cancel || response.should_close() {
            self.open = false;
        } else if let Some(target) = chosen
            .and_then(|id| ed.map().marker(id))
            .filter(|m| unique(m))
        {
            let mut mark = origin.clone();
            mark.fields.insert(self.field.clone(), target.name.clone());
            self.open = false;
            ed.finish();
            ed.edit(mark)?;
            ed.finish();
        }
        Ok(())
    }
}
