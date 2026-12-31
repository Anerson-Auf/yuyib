use std::collections::BTreeSet;

use yuyib_ui::{UiError, WidgetId, components::ListKeys};

pub const COUNT: u64 = 100_000;
pub const BASE: u64 = 1_000;
const NAMES: [(&str, &str); 10] = [
    ("Фонари", "Набережная"),
    ("Вода", "Северный канал"),
    ("Крыши", "Старый город"),
    ("Трамваи", "Площадь"),
    ("Облака", "Горизонт"),
    ("Витрины", "Галерея"),
    ("Деревья", "Летний сад"),
    ("Тени", "Вокзал"),
    ("Лодки", "Пристань"),
    ("Отражения", "Южный мост"),
];

pub fn number(id: WidgetId) -> u64 {
    id.get() - BASE
}

fn name_index(id: WidgetId) -> usize {
    ((number(id) - 1) % NAMES.len() as u64) as usize
}

pub fn name(id: WidgetId) -> (&'static str, &'static str) {
    NAMES[name_index(id)]
}

#[derive(Clone, Copy)]
pub enum Command {
    Reverse,
    Favorites(bool),
    Star(WidgetId, bool),
}

pub struct Layers {
    all: ListKeys,
    pub keys: ListKeys,
    pub stars: BTreeSet<WidgetId>,
    pub descending: bool,
    pub only_stars: bool,
    pub hint: bool,
    pub notice: Option<&'static str>,
    query: String,
    rebuild: bool,
}

impl Layers {
    pub fn new() -> Result<Self, UiError> {
        let all = ListKeys::new((1..=COUNT).map(|n| WidgetId::new(BASE + n)).collect())?;
        Ok(Self {
            keys: all.clone(),
            all,
            stars: [2, 6, 25, 713, 91_857]
                .map(|n| WidgetId::new(BASE + n))
                .into(),
            descending: false,
            only_stars: false,
            hint: true,
            notice: None,
            query: String::new(),
            rebuild: false,
        })
    }

    // Only the committed value filters the list. An IME preview hides the
    // placeholder without changing the order or the current scroll anchor.
    pub fn edit(&mut self, value: &str, empty: bool, notice: Option<&'static str>) -> bool {
        let query = value.trim().to_lowercase();
        let changed = self.query != query;
        self.rebuild |= changed;
        let redraw = changed || self.hint != empty || self.notice != notice;
        self.hint = empty;
        self.notice = notice;
        self.query = query;
        redraw
    }

    pub fn update(&mut self, command: Option<Command>) -> Result<(), UiError> {
        match command {
            Some(Command::Reverse) => {
                self.descending = !self.descending;
                self.rebuild = true;
            }
            Some(Command::Favorites(value)) => {
                self.only_stars = value;
                self.rebuild = true;
            }
            Some(Command::Star(id, value)) => {
                if value {
                    self.stars.insert(id);
                } else {
                    self.stars.remove(&id);
                }
                self.rebuild |= self.only_stars;
            }
            None => {}
        }
        if self.rebuild {
            self.keys = self.filtered()?;
            self.rebuild = false;
        }
        Ok(())
    }

    fn filtered(&self) -> Result<ListKeys, UiError> {
        if self.query.is_empty() && !self.only_stars && !self.descending {
            return Ok(self.all.clone());
        }
        let query = self.query.trim_start_matches('№').trim();
        if let Ok(n) = query.parse::<u64>() {
            if (1..=COUNT).contains(&n) {
                let id = WidgetId::new(BASE + n);
                if !self.only_stars || self.stars.contains(&id) {
                    return ListKeys::new(vec![id]);
                }
            }
            return Ok(ListKeys::default());
        }
        // Each district repeats across tiles. Match each distinct name once
        // per query. Do not format a hundred thousand strings per keystroke.
        let matches = NAMES.map(|(layer, zone)| {
            let text = format!("{layer} {zone}").to_lowercase();
            query.split_whitespace().all(|word| text.contains(word))
        });
        let accepts = |id: &WidgetId| matches[name_index(*id)];
        let mut keys: Vec<_> = if self.only_stars {
            self.stars.iter().copied().filter(accepts).collect()
        } else {
            self.all
                .as_slice()
                .iter()
                .copied()
                .filter(accepts)
                .collect()
        };
        if self.descending {
            keys.reverse();
        }
        ListKeys::new(keys)
    }
}
