//! Input selects a target. Tooltips never join the HUD's focus or hit test tree.

use std::{fmt::Write, time::Instant};

use super::{
    hud::{BRIDGE, LOAD, PAUSE, REPLAY, SAVE, VISIT},
    model::{Game, MAP},
    terrain::{self, Cell, DRAWBRIDGE, LIGHTS, NAMES, Tile},
};
use yuyib::{
    app::{ApplicationUi, NativeUiTooltip, RedrawTimer},
    platform::winit::{
        event::{ElementState, WindowEvent},
        keyboard::{KeyCode, PhysicalKey},
    },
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

    pub fn update(&mut self, ui: &ApplicationUi, game: &Game, now: Instant) {
        let hit = self.hit(ui, game);
        let id = hit.map(|(id, _, _)| id);
        if self.source == Source::Keyboard {
            self.state.focus(id);
        } else {
            self.state.hover(id, now);
        }
        self.timer
            .set_deadline(self.state.remaining(now).and_then(|d| now.checked_add(d)));
        if let Some((id, anchor, cell)) = hit
            && self.state.visible().is_some()
        {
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
            }
        }
    }

    pub fn visible(&self) -> Option<NativeUiTooltip<'_>> {
        let id = self.state.visible()?;
        let mut tip = NativeUiTooltip::new(id, self.anchor, &self.text);
        tip.foreground = Color::rgb(10, 34, 46);
        tip.background = Color::rgb(255, 224, 160);
        tip.placement.gap = 6;
        // Keep the entire chart and its neighbouring buttons usable. Land
        // immediately above the compact dock or beside the desktop chart.
        if id == MAP
            && let Some(panel) = self.dock
        {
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
        let cell = game.hover?;
        if !game.fog.is_explored(cell) || (!LIGHTS.contains(&cell) && cell != DRAWBRIDGE) {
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
        if cell != DRAWBRIDGE {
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

fn control(id: WidgetId, game: &Game) -> &'static str {
    match id.get() {
        8 => "Следовать за героем  ·  F",
        9 => "Весь остров  ·  M",
        SAVE => "Запомнить путь и карту",
        LOAD => "Вернуть сохранённый путь",
        PAUSE if game.status.paused => "Продолжить  ·  P",
        PAUSE => "Пауза и управление  ·  P",
        REPLAY => "Начать заново  ·  R",
        32 => "Отменить путь  ·  Esc",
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

fn describe(out: &mut String, game: &Game, cell: Cell, chart: bool, keyboard: bool) {
    if !game.fog.is_explored(cell) {
        out.push_str("Не разведано");
    } else if let Some(i) = LIGHTS.iter().position(|&p| p == cell) {
        out.push_str(NAMES[i]);
        if game.status.lit[i] {
            out.push_str("  ·  Маяк горит");
        } else if !chart {
            let _ = write!(out, "  ·  {}", i + 1);
        }
    } else if cell == DRAWBRIDGE {
        out.push_str(if game.status.raised {
            "Мост поднят"
        } else {
            "Мост опущен"
        });
        if !chart {
            out.push_str("  ·  B");
        }
    } else {
        out.push_str(match game.tiles[terrain::index(cell)] {
            Tile::Sea => "Вода",
            Tile::Pine => "Сосны",
            Tile::Rock => "Скалы",
            Tile::Grass => "Луг",
            Tile::Trail => "Тропа",
            Tile::Bridge => "Мост",
        });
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
            out.push_str("  ·  Enter");
        }
    }
}
