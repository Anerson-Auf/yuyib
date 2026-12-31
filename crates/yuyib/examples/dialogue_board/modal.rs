use super::{
    control::*,
    model::{Action::*, Board, Confirm, Field},
};
use yuyib::ui::{Color, Rect, Size};

pub(super) fn area(size: Size, search: bool, confirm: bool) -> Rect {
    let w = size.width as i32;
    let h = size.height as i32;
    let width = (w - 20).clamp(1, if confirm { 480 } else { 540 });
    let height = (h - 14).clamp(
        1,
        if search {
            183
        } else if confirm {
            156
        } else {
            258
        },
    );
    rect(
        (w - width) / 2,
        if search {
            (h - height).clamp(0, 70)
        } else {
            (h - height) / 2
        },
        width,
        height,
    )
}

pub(super) fn field(size: Size, search: bool) -> Rect {
    let a = area(size, search, false);
    rect(
        a.origin.x + 12,
        a.origin.y + 43,
        a.size.width as i32 - 24,
        a.size.height as i32 - 124,
    )
}

pub(super) fn field_label(kind: Field) -> &'static str {
    match kind {
        Field::Text => "Текст реплики",
        Field::Caption(_) => "Текст ответа",
        Field::NewChoice => "Новый ответ",
        Field::NewNode(_) => "Новая реплика",
        Field::Speaker => "Кто говорит",
        Field::Search => "Поиск по диалогу",
        Field::Key => "Имя флага, счётчика или события",
        Field::Value => "Число",
    }
}

pub(super) fn draw(d: &mut Deck, b: &Board, size: Size) {
    if b.field.is_none() && b.confirm.is_none() {
        return;
    }
    let search = b.field == Some(Field::Search) && b.confirm.is_none();
    if !search {
        d.panel(
            rect(0, 0, size.width as i32, size.height as i32),
            Color::rgba(2, 7, 14, 174),
        );
    }
    let r = area(size, search, b.confirm.is_some());
    let x = r.origin.x + 12;
    let y = r.origin.y;
    let w = r.size.width as i32 - 24;
    let h = r.size.height as i32;
    d.panel(r, SURFACE);
    d.panel(
        rect(r.origin.x, y, r.size.width as i32, 2),
        if b.confirm.is_some() { CORAL } else { MINT },
    );
    let title = rect(x, y + 10, w, 27);
    let buttons = y + h - 44;
    if let Some(reason) = b.confirm {
        let numbered = reason == Confirm::SaveNumbered;
        let (heading, detail, accept) = match reason {
            Confirm::SaveNumbered => (
                "Имя уже занято",
                "Сохранить рядом копию с номером? Существующий файл останется без изменений.",
                "Сохранить",
            ),
            Confirm::Discard => (
                "Закрыть без сохранения?",
                "Правки и открытый черновик будут потеряны.",
                "Закрыть",
            ),
            Confirm::RemoveRule => (
                "Убрать правило?",
                "Порядок остальных правил сохранится.",
                "Убрать",
            ),
            Confirm::RemoveChoice(_) => (
                "Удалить ответ?",
                "Связанные с ответом условия и эффекты тоже исчезнут.",
                "Удалить",
            ),
            Confirm::RemoveNode => (
                "Удалить реплику?",
                "Действие можно отменить через Ctrl+Z.",
                "Удалить",
            ),
        };
        d.label(title, heading, 18, PAPER);
        for (i, s) in super::lines::wrap(detail, w.max(1) as u32, 14)
            .iter()
            .take(3)
            .enumerate()
        {
            d.label(rect(x, y + 41 + i as i32 * 19, w, 19), s, 14, MUTED);
        }
        let bw = ((w - 6) / 2).min(132);
        d.key(
            51,
            rect(x + w - 2 * bw - 6, buttons, bw, 32),
            "Отмена",
            Cancel,
        );
        d.control(
            match reason {
                Confirm::SaveNumbered => 59,
                Confirm::Discard => 55,
                Confirm::RemoveRule => 56,
                Confirm::RemoveChoice(_) => 57,
                Confirm::RemoveNode => 58,
            },
            rect(x + w - bw, buttons, bw, 32),
            accept,
            Accept,
            if numbered { Tone::Accent } else { Tone::Danger },
            true,
        );
        return;
    }
    let heading = field_label(b.field.unwrap());
    d.label(title, heading, 18, PAPER);
    let note = if b.warning {
        b.message.as_str()
    } else if search {
        "#остров   #финал   #условие   #эффект"
    } else if b.field == Some(Field::Speaker) {
        "Пустое поле уберёт имя говорящего"
    } else {
        "Ctrl+Enter — применить    ·    Esc — отменить"
    };
    d.label(
        rect(x, buttons - 29, w, 22),
        note,
        13,
        if b.warning { CORAL } else { MUTED },
    );
    if search {
        let count = b.results.len();
        let k = b
            .results
            .iter()
            .position(|&i| i == b.selected)
            .map_or(0, |i| i + 1);
        let caption = if count == 0 {
            "Нет совпадений".into()
        } else {
            format!("{k} / {count}")
        };
        let slot = (w - 12) / 4;
        d.label(
            rect(x, buttons + 6, slot + 14, 21),
            caption,
            13,
            if count > 0 { MINT } else { GOLD },
        );
        d.control(
            52,
            rect(x + slot + 17, buttons, slot - 8, 32),
            "Назад",
            Match(-1),
            Tone::Normal,
            count > 1,
        );
        d.control(
            53,
            rect(x + slot * 2 + 13, buttons, slot - 8, 32),
            "Далее",
            Match(1),
            Tone::Normal,
            count > 1,
        );
        d.control(
            51,
            rect(x + slot * 3 + 9, buttons, slot + 3, 32),
            "Готово",
            Cancel,
            Tone::Accent,
            true,
        );
    } else {
        let bw = ((w - 6) / 2).min(132);
        d.key(
            51,
            rect(x + w - 2 * bw - 6, buttons, bw, 32),
            "Отмена",
            Cancel,
        );
        d.control(
            50,
            rect(x + w - bw, buttons, bw, 32),
            "Применить",
            Accept,
            Tone::Accent,
            true,
        );
    }
}
