//! Input selects a target. Tooltips never join the HUD's focus or hit test tree.

use std::{fmt::Write, time::Instant};

use super::{
    hud::{APPEND, BRIDGE, COURSE, EXPLORE, ISLAND, LOAD, PAUSE, REPLAY, SAVE, UNDO, VISIT},
    model::{Game, MAP, MAX_WAYPOINTS},
    terrain::{self, Cell, DRAWBRIDGE, LIGHTS, NAMES, Tile},
};
use yuyib::{
    app::{ApplicationUi, NativeUiTooltip, RedrawTimer},
    platform::winit::{
        event::{ElementState, WindowEvent},
        keyboard::{KeyCode, PhysicalKey},
    },
    prelude::TileRouteOutcome2d,
    ui::{Color, Point, Rect, Size, WidgetId, components::Tooltip},
};

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Source {
    #[default]
    None,
    Pointer,
    Keyboard,
}

#[derive(Default)]
pub struct Tips {
    pub timer: RedrawTimer,
    state: Tooltip,
    source: Source,
    anchor: Rect,
    dock: Option<Rect>,
    text: String,
}

impl Tips {
    #[cfg(feature = "gamepad-2d")]
    pub fn controller(&mut self, show: bool) {
        self.clear();
        if show {
            self.source = Source::Keyboard;
        }
    }

    pub fn clear(&mut self) {
        self.source = Source::None;
        self.state.clear();
        self.timer.set_deadline(None);
    }

    pub fn dismiss(&mut self) -> bool {
        let open = self.state.visible().is_some();
        self.state.dismiss();
        self.timer.set_deadline(None);
        open
    }

    pub fn event(&mut self, event: &WindowEvent, held: bool) -> bool {
        use WindowEvent::*;
        match event {
            CursorLeft { .. }
            | Focused(false)
            | Occluded(true)
            | ScaleFactorChanged { .. }
            | Resized(_)
            | MouseInput { .. }
            | MouseWheel { .. } => self.clear(),
            CursorMoved { .. } if !held => self.source = Source::Pointer,
            KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                return self.key(event.physical_key, event.repeat, held);
            }
            _ => {}
        }
        false
    }

    pub fn key(&mut self, key: PhysicalKey, repeat: bool, held: bool) -> bool {
        use KeyCode::*;
        match key {
            PhysicalKey::Code(Escape) if !repeat && !held => return self.dismiss(),
            PhysicalKey::Code(
                Tab | ArrowLeft | ArrowRight | ArrowUp | ArrowDown | Home | End | PageUp | PageDown,
            ) if !held => self.source = Source::Keyboard,
            _ => self.clear(),
        }
        false
    }

    pub fn update(&mut self, ui: &ApplicationUi, game: &mut Game, now: Instant) {
        let hit = self.hit(ui, game);
        let id = hit.map(|(id, _, _)| id);
        if self.source == Source::Keyboard {
            self.state.focus(id);
        } else {
            self.state.hover(id, now);
        }
        self.timer
            .set_deadline(self.state.remaining(now).and_then(|d| now.checked_add(d)));
        let visible = hit.filter(|_| self.state.visible().is_some());
        let goal = visible.and_then(|(id, _, cell)| {
            if let Some(cell) = cell {
                return Some(cell);
            }
            let i = usize::try_from(id.get().checked_sub(VISIT)?).ok()?;
            LIGHTS.get(i).copied().filter(|_| !game.status.lit[i])
        });
        if visible.is_some_and(|(id, _, _)| id.get() == EXPLORE) {
            game.suggest_exploration();
        } else {
            game.suggest(goal);
        }
        if let Some((id, anchor, cell)) = visible {
            self.anchor = anchor;
            self.dock = ui
                .cached_layout()
                .and_then(|layout| layout.visible_bounds(WidgetId::new(1)));
            self.text.clear();
            if let Some(cell) = cell {
                describe(
                    &mut self.text,
                    game,
                    cell,
                    id == MAP,
                    self.source == Source::Keyboard,
                );
            } else {
                self.text.push_str(control(id, game));
                if matches!(id.get(), 9 | COURSE) {
                    travel_times(&mut self.text, game);
                }
                if id.get() == 9
                    && game.status.target.is_some()
                    && ui
                        .cached_layout()
                        .and_then(|l| l.visible_bounds(WidgetId::new(ISLAND)))
                        .is_none()
                {
                    self.text.push_str(if game.pad_hints {
                        "\nВесь остров  ·  Select"
                    } else {
                        "\nВесь остров  ·  M"
                    });
                }
            }
            if let Some(goal) = goal
                && game.extending()
            {
                let count = game.route.waypoints().len();
                if game.status.target == Some(goal) {
                    self.text.push_str("\nЭто уже последняя точка");
                } else if count == MAX_WAYPOINTS {
                    self.text.push_str("\nВ пути уже четыре точки");
                } else if game.preview_outcome().is_some() && game.preview_goal() == Some(goal) {
                    let _ = write!(self.text, "\nТочка {} из {MAX_WAYPOINTS}", count + 1);
                }
            }
            match game.preview_outcome() {
                Some(TileRouteOutcome2d::Ready(0)) => self.text.push_str("\nВы уже здесь"),
                Some(TileRouteOutcome2d::Ready(n)) => {
                    let _ = write!(self.text, "\n{n} {}", steps(n));
                    if let Some(duration) = game.preview_duration() {
                        let tenths = duration.as_nanos().div_ceil(100_000_000);
                        let _ = write!(self.text, "  ·  {},{} с", tenths / 10, tenths % 10);
                        if let Some(arrival) = game.arrival_time(duration) {
                            let minutes = arrival.as_secs() / 60;
                            let _ =
                                write!(self.text, "  ·  к {:02}:{:02}", minutes / 60, minutes % 60);
                        }
                    }
                    if id.get() == EXPLORE {
                        self.text.push_str("\nдо границы тумана");
                    } else if game.preview_goal() != goal {
                        self.text.push_str("\nдо последнего маяка");
                    }
                }
                Some(TileRouteOutcome2d::Unreachable) if id.get() == EXPLORE => {
                    self.text.push_str("\nВсё доступное разведано")
                }
                Some(TileRouteOutcome2d::Unreachable) => self.text.push_str("\nПуть перекрыт"),
                Some(TileRouteOutcome2d::BudgetExhausted) => {
                    self.text.push_str("\nВыберите цель поближе")
                }
                None => {}
            }
        }
    }

    pub fn visible(&self) -> Option<NativeUiTooltip<'_>> {
        let id = self.state.visible()?;
        let mut tip = NativeUiTooltip::new(id, self.anchor, &self.text);
        tip.foreground = Color::rgb(10, 34, 46);
        tip.background = Color::rgb(255, 224, 160);
        tip.placement.gap = 6;
        // Even a long route hint must leave the entire dock usable. The
        // anchor can be in the dock or next to its edge in the world.
        if let Some(panel) = self.dock {
            if panel.origin.y > 0 {
                tip.placement.margin.bottom += panel.size.height;
            } else {
                tip.placement.margin.right += panel.size.width;
            }
        }
        Some(tip)
    }

    fn hit(&self, ui: &ApplicationUi, game: &Game) -> Option<(WidgetId, Rect, Option<Cell>)> {
        let input = ui.input_state()?;
        let layout = ui.cached_layout()?;
        let selected = match self.source {
            Source::None => return None,
            Source::Keyboard => input.focused(),
            Source::Pointer => input.hovered(),
        };
        if let Some(id) = selected {
            let anchor = layout.visible_bounds(id)?;
            if id == MAP {
                let cell = if self.source == Source::Keyboard {
                    game.map.cursor()
                } else {
                    game.map.hovered()?
                };
                let point = game.map.projection(layout.bounds(id)?)?.marker(cell)?;
                return Some((id, marker(point, 7), Some(cell)));
            }
            if !control(id, game).is_empty() {
                return Some((id, anchor, None));
            }
        }
        if self.source != Source::Pointer {
            return None;
        }
        if game.indicator_hot
            && let Some(arrow) = game.indicator()
        {
            let [x, y] = arrow
                .position
                .map(|p| (p / ui.scale().factor()).round() as i32);
            let radius =
                (f64::from(game.indicator_size()) / (2. * ui.scale().factor())).ceil() as i32;
            return Some((
                WidgetId::new(COURSE),
                marker(Point::new(x, y), radius),
                None,
            ));
        }
        let cell = game.hover?;
        let tower = LIGHTS.contains(&cell);
        if !game.fog.is_explored(cell)
            || (!tower
                && cell != DRAWBRIDGE
                && (game.tiles[terrain::index(cell)].solid()
                    || (game.travelling() && game.following && !game.extending())))
        {
            return None;
        }
        let view = game.view;
        let size = [view.width(), view.height()];
        let camera = game.camera.camera(view);
        let center = terrain::center(cell);
        let project = |pos| {
            camera
                .world_to_screen(pos, size)
                .ok()
                .map(|pair| pair.map(|v| (f64::from(v) / ui.scale().factor()).round() as i32))
        };
        let [x, y] = project(center)?;
        let [next, _] = project([center[0] + 1., center[1]])?;
        let radius = ((next - x) / 2).max(4);
        let mut anchor = marker(Point::new(x, y), radius);
        if tower {
            anchor.origin.y -= radius * 3;
            anchor.size.height += radius as u32 * 3;
        }
        Some((
            WidgetId::new(1000 + terrain::index(cell) as u64),
            anchor,
            Some(cell),
        ))
    }
}

fn marker(point: Point, radius: i32) -> Rect {
    let edge = (2 * radius + 1) as u32;
    Rect {
        origin: Point::new(point.x - radius, point.y - radius),
        size: Size::new(edge, edge),
    }
}

fn steps(count: usize) -> &'static str {
    match (count % 100, count % 10) {
        (11..=14, _) => "шагов",
        (_, 1) => "шаг",
        (_, 2..=4) => "шага",
        _ => "шагов",
    }
}

fn control(id: WidgetId, game: &Game) -> &'static str {
    if id.get() == APPEND {
        return match (game.status.appending, game.pad_hints) {
            (true, true) => "Отменить выбор  ·  B",
            (true, false) => "Отменить выбор  ·  Esc",
            (false, true) => "Добавить точку  ·  Y",
            (false, false) => "Добавить точку  ·  Q или Shift + клик",
        };
    }
    if id.get() == UNDO {
        return if game.pad_hints {
            "Убрать последнюю точку  ·  A"
        } else {
            "Убрать последнюю точку  ·  Backspace"
        };
    }
    if (VISIT..VISIT + 3).contains(&id.get()) && game.extending() {
        return if game.pad_hints {
            "Добавить маяк  ·  A"
        } else {
            "Добавить маяк к пути"
        };
    }
    if id.get() == 32 && game.status.appending {
        return "Отменить весь путь";
    }
    if game.pad_hints {
        return match id.get() {
            8 => "Следовать за героем  ·  L3",
            9 | COURSE if game.status.target.is_some() => "Показать весь путь  ·  R3",
            9 | ISLAND => "Весь остров  ·  Select",
            SAVE => "Сохранить  ·  A",
            LOAD => "Загрузить  ·  A",
            PAUSE if game.status.paused => "Продолжить  ·  Start",
            PAUSE => "Пауза и управление  ·  Start",
            REPLAY => "Начать заново  ·  Start",
            32 => "Отменить путь  ·  B",
            EXPLORE => "Разведка  ·  Y",
            BRIDGE if game.status.raised => "Опустить мост  ·  X",
            BRIDGE => "Поднять мост  ·  X",
            n if (VISIT..VISIT + 3).contains(&n) => "Идти к маяку  ·  A",
            _ => "",
        };
    }
    match id.get() {
        8 => "Следовать за героем  ·  F",
        9 | COURSE if game.status.target.is_some() => "Показать весь путь  ·  V",
        9 | ISLAND => "Весь остров  ·  M",
        SAVE => "Запомнить путь и карту",
        LOAD => "Вернуть сохранённый путь",
        PAUSE if game.status.paused => "Продолжить  ·  P",
        PAUSE => "Пауза и управление  ·  P",
        REPLAY => "Начать заново  ·  R",
        32 => "Отменить путь  ·  Esc",
        EXPLORE => "Разведка  ·  E",
        BRIDGE if game.status.raised => "Открыть короткий путь  ·  B",
        BRIDGE => "Перекрыть короткий путь  ·  B",
        n if (VISIT..VISIT + 3).contains(&n) => [
            "Идти к маяку  ·  1",
            "Идти к маяку  ·  2",
            "Идти к маяку  ·  3",
        ][(n - VISIT) as usize],
        _ => "",
    }
}

pub fn cell_name(game: &Game, cell: Cell) -> &'static str {
    if !game.fog.is_explored(cell) {
        "Не разведано"
    } else if let Some(i) = LIGHTS.iter().position(|&p| p == cell) {
        NAMES[i]
    } else if cell == DRAWBRIDGE {
        if game.status.raised {
            "Мост поднят"
        } else {
            "Мост опущен"
        }
    } else {
        match game.tiles[terrain::index(cell)] {
            Tile::Sea => "Вода",
            Tile::Pine => "Сосны",
            Tile::Rock => "Скалы",
            Tile::Grass => "Луг",
            Tile::Trail => "Тропа",
            Tile::Bridge => "Мост",
        }
    }
}

fn describe(out: &mut String, game: &Game, cell: Cell, chart: bool, keyboard: bool) {
    out.push_str(cell_name(game, cell));
    if game.fog.is_explored(cell) {
        if let Some(i) = LIGHTS.iter().position(|&p| p == cell) {
            if game.status.lit[i] {
                out.push_str("  ·  Маяк горит");
            } else if !chart {
                let _ = write!(out, "  ·  {}", i + 1);
            }
        } else if !chart && cell == DRAWBRIDGE {
            out.push_str("  ·  B");
        }
    }
    if chart {
        let _ = write!(out, "  ·  {}, {}", cell[0] + 1, cell[1] + 1);
        if keyboard
            && !game.status.paused
            && !game.status.won()
            && game.fog.is_explored(cell)
            && !game.tiles[terrain::index(cell)].solid()
            && !(game.status.raised && cell == DRAWBRIDGE)
        {
            out.push_str(if game.pad_hints {
                "  ·  A"
            } else {
                "  ·  Enter"
            });
        }
    }
}

fn travel_times(text: &mut String, game: &Game) {
    if game.route.waypoints().len() < 2 {
        return;
    }
    let narrow = game.view.width() as f32 / game.dpi < 260.;
    for (i, (cell, eta)) in game.route.waypoint_arrivals().enumerate() {
        let _ = write!(text, "\n{}. ", i + 1);
        if !narrow && let Some(n) = LIGHTS.iter().position(|&p| p == cell) {
            text.push_str(NAMES[n]);
        } else {
            let _ = write!(text, "{}, {}", cell[0] + 1, cell[1] + 1);
        }
        if let Some(time) = eta {
            let t = time.as_nanos().div_ceil(100_000_000);
            let _ = write!(text, "  ·  {},{} с", t / 10, t % 10);
        }
    }
}
