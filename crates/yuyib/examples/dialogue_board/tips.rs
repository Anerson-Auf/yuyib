//! Show shortcuts on keyboard focus or after hovering a control. No idle polling.
use std::time::Instant;
use yuyib::{
    app::{ApplicationUi, NativeUiTooltip, RedrawTimer},
    platform::winit::{
        event::{ElementState, WindowEvent},
        keyboard::{KeyCode, PhysicalKey},
    },
    ui::{Rect, WidgetId, components::Tooltip},
};

#[derive(Default, Clone, Copy)]
enum Source {
    #[default]
    None,
    Pointer,
    Keyboard,
}

#[derive(Default)]
pub(super) struct Tips {
    pub timer: RedrawTimer,
    state: Tooltip,
    source: Source,
    anchor: Rect,
    text: &'static str,
}

impl Tips {
    pub fn clear(&mut self) {
        self.source = Source::None;
        self.state.clear();
        self.timer.set_deadline(None);
    }

    pub fn event(&mut self, event: &WindowEvent) {
        use WindowEvent::*;
        match event {
            CursorLeft { .. }
            | Focused(false)
            | Occluded(true)
            | ScaleFactorChanged { .. }
            | Resized(_)
            | MouseInput { .. }
            | MouseWheel { .. } => self.clear(),
            CursorMoved { .. } => self.source = Source::Pointer,
            KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                if matches!(
                    event.physical_key,
                    PhysicalKey::Code(
                        KeyCode::Tab
                            | KeyCode::ArrowLeft
                            | KeyCode::ArrowRight
                            | KeyCode::ArrowUp
                            | KeyCode::ArrowDown
                    )
                ) {
                    self.source = Source::Keyboard;
                } else {
                    self.clear();
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, ui: &ApplicationUi, playing: bool, now: Instant) {
        let target = ui
            .input_state()
            .and_then(|input| {
                if input.pressed().is_some() {
                    return None;
                }
                match self.source {
                    Source::None => None,
                    Source::Pointer => input.hovered(),
                    Source::Keyboard => input.focused(),
                }
            })
            .and_then(|id| Some((id, ui.cached_layout()?.bounds(id)?, hint(id, playing)?)));
        let id = target.map(|t| t.0);
        if matches!(self.source, Source::Keyboard) {
            self.state.focus(id);
        } else {
            self.state.hover(id, now);
        }
        if let Some((_, anchor, text)) = target {
            self.anchor = anchor;
            self.text = text;
        }
        self.timer
            .set_deadline(self.state.remaining(now).and_then(|d| now.checked_add(d)));
    }

    pub fn visible(&self) -> Option<NativeUiTooltip<'_>> {
        let mut tip = NativeUiTooltip::new(self.state.visible()?, self.anchor, self.text);
        tip.foreground = super::control::SKY;
        tip.background = super::control::GOLD;
        tip.placement.gap = 6;
        Some(tip)
    }
}

fn hint(id: WidgetId, playing: bool) -> Option<&'static str> {
    Some(match id.get() {
        10 => "Весь граф  ·  Home",
        11 => "Найти реплику  ·  Ctrl+F",
        12 => "Отменить правку  ·  Ctrl+Z",
        13 => "Повторить правку  ·  Ctrl+Y",
        14 if playing => "Вернуться к правкам  ·  Esc",
        14 => "Пройти диалог  ·  F5",
        15 => "Сохранить копию  ·  Ctrl+S",
        16 => "Добавить реплику  ·  Ctrl+N",
        23 => "Изменить текст  ·  F2",
        30 => "Шаг назад  ·  Backspace",
        31 | 33 => "Пройти сначала  ·  F5",
        40 if playing => "Отдалить",
        41 if playing => "Приблизить",
        40 => "Отдалить  ·  −",
        41 => "Приблизить  ·  +",
        42 => "К выбранной реплике  ·  F",
        43 => "Вернуть исходную раскладку",
        83 => "Читать реплику целиком",
        _ => return None,
    })
}
