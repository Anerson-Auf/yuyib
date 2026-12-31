//! An inspector for the current graph selection, answer, rule or live preview.
use super::{
    control::*,
    lines,
    model::{Action::*, Board, Confirm, Field},
    rules::List,
};
use yuyib::ui::Rect;

struct Column<'a> {
    d: &'a mut Deck,
    x: i32,
    y: i32,
    w: i32,
    bottom: i32,
    dense: bool,
}

impl Column<'_> {
    fn row(&mut self, h: i32) -> Rect {
        let r = rect(self.x, self.y, self.w, h);
        self.y += h + 5;
        r
    }
    fn slots(&mut self, n: i32, h: i32) -> impl Fn(i32) -> Rect + use<> {
        let start = self.x;
        let width = self.w + 5;
        let y = self.y;
        self.y += h + 5;
        move |i| {
            rect(
                start + width * i / n,
                y,
                width * (i + 1) / n - width * i / n - 5,
                h,
            )
        }
    }
    fn title(&mut self, s: &str) {
        let px = if self.dense { 15 } else { 19 };
        let r = self.row(if self.dense { 21 } else { 28 });
        self.d.label(r, s, px, MINT);
    }
    fn note(&mut self, s: &str, c: yuyib::ui::Color) {
        let r = self.row(18);
        self.d.label(r, s, 13, c);
    }

    fn pages(&mut self, b: &mut Board, count: usize, height: i32) -> std::ops::Range<usize> {
        let available = self.bottom - self.y;
        let mut per = (available / height).max(1) as usize;
        if count <= per {
            b.page = 0;
            return 0..count;
        }
        per = ((available - 31) / height).max(1) as usize;
        let pages = count.div_ceil(per);
        b.page = b.page.min(pages - 1);
        let x = self.x;
        let y = self.bottom - 27;
        self.d.control(
            70,
            rect(x, y, 63, 27),
            "Назад",
            Page(-1),
            Tone::Flat,
            b.page > 0,
        );
        self.d.label(
            rect(x + self.w / 2 - 26, y + 4, 74, 20),
            format!("{} / {}", b.page + 1, pages),
            13,
            MUTED,
        );
        self.d.control(
            71,
            rect(x + self.w - 63, y, 63, 27),
            "Далее",
            Page(1),
            Tone::Flat,
            b.page + 1 < pages,
        );
        let first = b.page * per;
        first..count.min(first + per)
    }

    fn read(&mut self, b: &mut Board) {
        self.title("Реплика целиком");
        let text = lines::wrap(&b.file().nodes[b.selected].text, self.w as u32, 16);
        self.bottom -= 39;
        for i in self.pages(b, text.len(), 22) {
            self.d
                .label(rect(self.x, self.y, self.w, 22), &text[i], 16, PAPER);
            self.y += 22;
        }
        self.d.key(
            94,
            rect(self.x, self.bottom + 6, self.w, 31),
            "Вернуться",
            Cancel,
        );
    }

    fn preview(&mut self, b: &mut Board) {
        let p = b.play.as_ref().unwrap();
        let steps = p.steps();
        let back = p.can_back();
        let active = p.node().is_some();
        let answers = p.visible().to_vec();
        let nav = self.slots(2, 30);
        self.d
            .control(30, nav(0), "Шаг назад", Back, Tone::Normal, back);
        if active {
            self.d.key(31, nav(1), "Сначала", Restart);
        } else {
            self.d
                .control(33, nav(1), "Ещё раз", Restart, Tone::Accent, true);
        }
        if !self.dense {
            self.y += 12;
            self.note(&format!("ПРОХОЖДЕНИЕ    /    ШАГОВ  {steps}"), GOLD);
        }
        if !active {
            self.title("Разговор окончен");
            self.note(&format!("Пройдено шагов   {steps}"), PAPER);
            return;
        }
        let speaker = b.file().nodes[b.selected]
            .speaker
            .as_deref()
            .unwrap_or("Голос");
        self.speech(b, speaker, if self.dense { 2 } else { 7 });
        if answers.is_empty() {
            let r = self.row(35);
            self.d
                .control(32, r, "Завершить", Finish, Tone::Accent, true);
        } else {
            let height = if self.dense { 32 } else { 46 };
            for slot in self.pages(b, answers.len(), height) {
                let i = answers[slot];
                let text = &b.file().nodes[b.selected].choices[i].text;
                let title = format!("{}    {text}", slot + 1);
                let r = self.row(height - 5);
                self.d.named(
                    100 + i as u64,
                    r,
                    (&title, text),
                    Choose(i),
                    Tone::Choice,
                    true,
                );
            }
        }
    }

    fn speech(&mut self, b: &Board, speaker: &str, limit: usize) {
        let text = &b.file().nodes[b.selected].text;
        let px = if self.dense { 14 } else { 16 };
        let rows = lines::wrap(text, self.w as u32, px);
        let hidden = rows.len() > limit;
        let height = i32::from(px) + 5;
        if hidden {
            let h = if self.dense { 21 } else { 28 };
            let width = if self.dense { 72 } else { 126 };
            let title = self.row(h);
            self.d.label(
                rect(self.x, title.origin.y, self.w - width - 8, h),
                speaker,
                if self.dense { 15 } else { 19 },
                MINT,
            );
            self.d.named(
                83,
                rect(self.x + self.w - width, title.origin.y, width, h),
                (
                    if self.dense {
                        "Читать"
                    } else {
                        "Читать целиком"
                    },
                    "Читать целиком",
                ),
                Read,
                Tone::Active,
                true,
            );
        } else {
            self.title(speaker);
        }
        for (i, l) in rows.iter().take(limit).enumerate() {
            let line = if hidden && i + 1 == limit {
                format!("{}…", l.trim_end_matches('…'))
            } else {
                l.clone()
            };
            self.d
                .label(rect(self.x, self.y, self.w, height), line, px, PAPER);
            self.y += height;
        }
        self.y += if self.dense { 5 } else { 12 };
    }

    fn choice(&mut self, b: &Board, i: usize) {
        let c = &b.file().nodes[b.selected].choices[i];
        self.title(&format!("Ответ  {}   ·   {}", i + 1, c.id));
        if !self.dense {
            self.note("ТЕКСТ ОТВЕТА", MUTED);
            for l in lines::wrap(&c.text, self.w as u32, 16).into_iter().take(4) {
                let r = self.row(20);
                self.d.label(r, l, 16, PAPER);
            }
            self.y += 12;
        }
        let target = match &c.next {
            Some(to) => format!("К узлу   →   {to}"),
            None => "Конец разговора".into(),
        };
        let r = self.row(32);
        self.d
            .control(61, r, &target, Follow(i), Tone::Active, c.next.is_some());
        let a = self.slots(3, 30);
        self.d.key(62, a(0), "Текст", Write(Field::Caption(i)));
        self.d.key(63, a(1), "Связать", Link(i));
        self.d
            .control(64, a(2), "В финал", End(i), Tone::Normal, c.next.is_some());
        let r = self.row(30);
        self.d.control(
            65,
            r,
            "+ Новая реплика после ответа",
            Write(Field::NewNode(Some(i))),
            Tone::Active,
            true,
        );
        let a = self.slots(2, 30);
        self.d.key(
            66,
            a(0),
            &format!("Условия  {}", c.requires.len()),
            Rules(List::Requires(i)),
        );
        self.d.key(
            67,
            a(1),
            &format!("Эффекты  {}", c.effects.len()),
            Rules(List::Effects(i)),
        );
        let a = self.slots(2, 30);
        self.d.control(
            68,
            a(0),
            "Убрать ответ",
            Ask(Confirm::RemoveChoice(i)),
            Tone::Danger,
            true,
        );
        self.d.key(69, a(1), "Назад", Cancel);
    }

    fn node(&mut self, b: &mut Board) {
        let n = &b.file().nodes[b.selected];
        let first = b.graph.layout.start == b.selected;
        if !self.dense {
            self.note(
                &format!("РЕПЛИКА   {:02}    /    {}", b.selected + 1, n.id),
                if first { GOLD } else { MUTED },
            );
            self.y += 6;
        }
        let name = n.speaker.as_deref().unwrap_or(&n.id);
        self.speech(b, name, if self.dense { 1 } else { 4 });
        let height = if self.dense { 26 } else { 33 };
        let edit = self.slots(3, height);
        self.d.key(23, edit(0), "Текст", Write(Field::Text));
        self.d.key(24, edit(1), "Голос", Write(Field::Speaker));
        self.d.control(
            22,
            edit(2),
            "В начало",
            Start,
            if first { Tone::Active } else { Tone::Normal },
            !first,
        );
        let facts = self.slots(2, height);
        self.d.key(
            26,
            facts(0),
            &format!("При входе  {}", n.enter.len()),
            Rules(List::Enter),
        );
        self.d.control(
            27,
            facts(1),
            "Удалить",
            Ask(Confirm::RemoveNode),
            Tone::Danger,
            !first,
        );
        if !self.dense {
            self.y += 18;
        }
        let count = n.choices.len();
        let h = self.row(height);
        let x = if self.dense { self.w / 2 } else { self.w - 150 };
        self.d.label(
            rect(self.x, h.origin.y + 4, x - 2, 21),
            format!("ОТВЕТЫ   {count}"),
            13,
            MUTED,
        );
        self.d.named(
            25,
            rect(self.x + x, h.origin.y, self.w - x, height),
            (
                if self.dense {
                    "+ Ответ"
                } else {
                    "+ Добавить ответ"
                },
                "Добавить ответ",
            ),
            Write(Field::NewChoice),
            Tone::Active,
            count < 32,
        );
        if count == 0 {
            self.note("Любой путь сюда завершает беседу", LILAC);
        } else {
            let height = if self.dense { 29 } else { 58 };
            for i in self.pages(b, count, height) {
                let c = &b.file().nodes[b.selected].choices[i];
                let end = c.next.as_deref().unwrap_or("Финал");
                let title = format!("{}    {}", i + 1, c.text);
                let label = format!("Ответ {}. {}. Переход — {end}", i + 1, c.text);
                let r = self.row(if self.dense { 25 } else { 32 });
                self.d.named(
                    200 + i as u64,
                    r,
                    (&title, &label),
                    Open(i),
                    Tone::Choice,
                    true,
                );
                if self.dense {
                    self.y -= 1;
                } else {
                    let detail = if c.requires.is_empty() && c.effects.is_empty() {
                        format!("→   {end}")
                    } else {
                        format!(
                            "→   {end}     ·     условий {}     ·     эффектов {}",
                            c.requires.len(),
                            c.effects.len()
                        )
                    };
                    self.d.label(
                        rect(self.x + 10, self.y - 3, self.w - 16, 19),
                        detail,
                        13,
                        if c.next.is_some() { MUTED } else { LILAC },
                    );
                    self.y += 21;
                }
            }
        }
        let nav = |i: i32| {
            rect(
                self.x + (self.w + 6) * i / 2,
                self.bottom + 6,
                (self.w - 6) / 2,
                29,
            )
        };
        self.d.named(
            21,
            nav(0),
            ("← Назад", "Предыдущая"),
            Next(-1),
            Tone::Flat,
            b.file().nodes.len() > 1,
        );
        self.d.named(
            20,
            nav(1),
            ("Далее →", "Следующая"),
            Next(1),
            Tone::Flat,
            b.file().nodes.len() > 1,
        );
    }

    fn rules(&mut self, b: &mut Board) {
        let sheet = b.sheet.as_ref().unwrap();
        let list = sheet.list;
        self.title(match list {
            List::Requires(_) => "Показать ответ, если",
            List::Effects(_) => "После ответа",
            List::Enter => "При входе в реплику",
        });
        if let Some(rule) = sheet.draft.as_ref() {
            let nav = self.slots(2, 29);
            self.d.key(301, nav(0), "← Тип", Kind(-1));
            self.d.key(302, nav(1), "Тип →", Kind(1));
            self.note(rule.kind.title(), GOLD);
            let name = if rule.key.is_empty() {
                "Указать имя".into()
            } else {
                format!("Имя    {}", rule.key)
            };
            let r = self.row(30);
            self.d
                .control(303, r, &name, Write(Field::Key), Tone::Choice, true);
            if rule.kind.numeric() {
                let r = self.row(30);
                self.d.control(
                    304,
                    r,
                    &format!("Значение    {}", rule.value),
                    Write(Field::Value),
                    Tone::Choice,
                    true,
                );
            }
            let nav = self.slots(3, 30);
            self.d.control(
                305,
                nav(0),
                "Удалить",
                Ask(Confirm::RemoveRule),
                Tone::Danger,
                sheet.index.is_some(),
            );
            self.d.key(306, nav(1), "Отмена", Cancel);
            self.d
                .control(307, nav(2), "Готово", ApplyRule, Tone::Accent, true);
        } else {
            let node = &b.file().nodes[b.selected];
            let count = list.len(node);
            let nav = self.slots(2, 29);
            self.d.key(310, nav(0), "Вернуться", Cancel);
            self.d.control(
                311,
                nav(1),
                "+ Правило",
                Rule(None),
                Tone::Active,
                count < 32,
            );
            if count == 0 {
                self.note(
                    match list {
                        List::Requires(_) => "Ответ виден всегда",
                        _ => "Состояние не изменится",
                    },
                    MUTED,
                );
                return;
            }
            for i in self.pages(b, count, 37) {
                let node = &b.file().nodes[b.selected];
                if let Some(rule) = list.get(node, i) {
                    let r = self.row(32);
                    self.d.control(
                        320 + i as u64,
                        r,
                        &rule.describe(),
                        Rule(Some(i)),
                        Tone::Choice,
                        true,
                    );
                }
            }
        }
    }
}

pub(super) fn draw(d: &mut Deck, b: &mut Board, r: Rect, narrow: bool) {
    d.panel(r, PANEL);
    if narrow {
        d.panel(rect(0, r.origin.y, r.size.width as i32, 1), LINE);
    } else {
        d.panel(rect(r.origin.x, r.origin.y, 1, r.size.height as i32), LINE);
    }
    let dense = r.size.height < 460;
    let pad = if dense { 8 } else { 18 };
    let mut col = Column {
        d,
        x: r.origin.x + pad,
        y: r.origin.y + pad,
        w: r.size.width as i32 - 2 * pad,
        bottom: r.origin.y + r.size.height as i32 - pad,
        dense,
    };
    if b.reading {
        col.read(b);
    } else if b.sheet.is_some() {
        col.rules(b);
    } else if b.play.is_some() {
        col.preview(b);
    } else if b.linking.is_some() {
        col.title("Куда ведёт этот ответ?");
        col.note("Выберите реплику на карте", PAPER);
        let row = col.slots(2, 30);
        col.d.key(91, row(0), "← Назад", Next(-1));
        col.d.key(92, row(1), "Далее →", Next(1));
        if let Some(i) = b.graph.target {
            let r = col.row(32);
            col.d.control(
                93,
                r,
                &format!("Связать   →   {}", b.file().nodes[i].id),
                Select(i),
                Tone::Accent,
                true,
            );
        }
        let r = col.row(30);
        col.d.key(69, r, "Отмена", Cancel);
    } else if let Some(i) = b.choice {
        col.choice(b, i);
    } else {
        col.bottom -= 36;
        col.node(b);
    }
}
