//! A small palette and absolute UI primitives shared by the graph and inspector.

use super::model::Action;
use yuyib::ui::{
    CaptionAlign, CaptionStyle, Color, ColorToken, Dimension, Insets, LayoutConstraints,
    LayoutKind, Point, Rect, Size, Widget, WidgetId, WidgetStyle,
    components::{Component, Element, button},
};

pub(super) const SKY: Color = Color::rgb(10, 18, 30);
pub(super) const PANEL: Color = Color::rgb(17, 29, 44);
pub(super) const SURFACE: Color = Color::rgb(24, 40, 58);
pub(super) const BUTTON: Color = Color::rgb(34, 54, 74);
pub(super) const LINE: Color = Color::rgb(48, 69, 87);
pub(super) const MUTED: Color = Color::rgb(157, 181, 198);
pub(super) const PAPER: Color = Color::rgb(235, 242, 245);
pub(super) const MINT: Color = Color::rgb(102, 231, 198);
pub(super) const ACTIVE: Color = Color::rgb(30, 75, 79);
pub(super) const GOLD: Color = Color::rgb(255, 201, 121);
pub(super) const CORAL: Color = Color::rgb(255, 154, 139);
pub(super) const LILAC: Color = Color::rgb(191, 176, 255);
pub(super) const SEA: Color = Color::rgb(116, 198, 243);
pub(super) const CANVAS: WidgetId = WidgetId::new(1);

pub(super) fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect {
        origin: Point::new(x, y),
        size: Size::new(w.max(0) as u32, h.max(0) as u32),
    }
}
pub(super) fn at(r: Rect) -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_absolute_position(r.origin)
        .with_width(Dimension::Points(r.size.width))
        .with_height(Dimension::Points(r.size.height))
}
fn caption(px: u16, align: CaptionAlign) -> CaptionStyle {
    CaptionStyle::new(px, px + 5)
        .unwrap()
        .with_alignment(align)
        .ellipsized()
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Trigger {
    pub revision: u64,
    pub command: Action,
}

/// UI Automation caps names by UTF-8 bytes. Keep semantic captions intact
/// inside the document and shorten only the published control name.
pub(super) fn accessible(text: &str) -> std::borrow::Cow<'_, str> {
    #[cfg(all(windows, feature = "windows-accessibility"))]
    const LIMIT: usize = yuyib::app::WindowsTextAccess::MAX_CONTROL_LABEL_BYTES;
    #[cfg(not(all(windows, feature = "windows-accessibility")))]
    const LIMIT: usize = 256;
    if text.len() <= LIMIT {
        return text.into();
    }
    let end = text.floor_char_boundary(LIMIT - '…'.len_utf8());
    format!("{}…", &text[..end]).into()
}

pub(super) struct Deck {
    pub items: Vec<Element<Trigger>>,
    revision: u64,
    seq: u64,
    pub disabled: bool,
}

impl Deck {
    pub(super) fn new(revision: u64) -> Self {
        Self {
            items: Vec::new(),
            revision,
            seq: 10000,
            disabled: false,
        }
    }
    pub(super) fn finish(self) -> Element<Trigger> {
        Widget::container(WidgetId::new(0), LayoutKind::Absolute)
            .with_constraints(
                LayoutConstraints::auto()
                    .with_width(Dimension::Fill)
                    .with_height(Dimension::Fill),
            )
            .render()
            .children(self.items)
    }
    fn id(&mut self) -> WidgetId {
        self.seq += 1;
        WidgetId::new(self.seq)
    }

    pub(super) fn panel(&mut self, r: Rect, color: Color) {
        if r.size.width == 0 || r.size.height == 0 {
            return;
        }
        let panel = Widget::container(self.id(), LayoutKind::Absolute)
            .with_constraints(at(r))
            .with_style(WidgetStyle::default().with_background(ColorToken::Custom(color)));
        self.items.push(panel.render());
    }
    pub(super) fn label(&mut self, r: Rect, text: impl Into<String>, px: u16, color: Color) {
        if r.size.width < 5 || r.size.height < 5 {
            return;
        }
        let label = Widget::label(self.id(), text)
            .with_constraints(at(r))
            .with_caption(caption(px, CaptionAlign::Left))
            .with_style(WidgetStyle::default().with_foreground(ColorToken::Custom(color)));
        self.items.push(label.render());
    }
    pub(super) fn key(&mut self, id: u64, r: Rect, text: &str, cmd: Action) {
        self.control(id, r, text, cmd, Tone::Normal, true);
    }
    pub(super) fn control(
        &mut self,
        id: u64,
        r: Rect,
        text: &str,
        cmd: Action,
        tone: Tone,
        enabled: bool,
    ) {
        self.named(id, r, (text, text), cmd, tone, enabled);
    }
    pub(super) fn named(
        &mut self,
        id: u64,
        r: Rect,
        titles: (&str, &str),
        cmd: Action,
        tone: Tone,
        enabled: bool,
    ) {
        if r.size.width < 6 || r.size.height < 12 {
            return;
        }
        let (bg, fg) = match tone {
            Tone::Normal => (BUTTON, PAPER),
            Tone::Accent => (MINT, SKY),
            Tone::Warn => (GOLD, SKY),
            Tone::Danger => (Color::rgb(72, 40, 49), CORAL),
            Tone::Flat => (PANEL, MUTED),
            Tone::Active => (ACTIVE, MINT),
            Tone::Choice => (SURFACE, PAPER),
        };
        let left = matches!(tone, Tone::Choice);
        let align = if left {
            CaptionAlign::Left
        } else {
            CaptionAlign::Center
        };
        let font = if r.size.height >= 35 && r.size.width >= 88 {
            15
        } else {
            13
        };
        let v = r.size.height.saturating_sub(u32::from(font) + 5) / 2;
        let h = if left { 10 } else { 3 };
        let command = Trigger {
            revision: self.revision,
            command: cmd,
        };
        self.items.push(
            button(WidgetId::new(id), titles.0, command)
                .with_accessible_label(accessible(titles.1).as_ref())
                .with_enabled(enabled && !self.disabled)
                .with_constraints(at(r))
                .with_caption(caption(font, align))
                .with_style(
                    WidgetStyle::default()
                        .with_background(ColorToken::Custom(if enabled { bg } else { SURFACE }))
                        .with_foreground(ColorToken::Custom(if enabled { fg } else { MUTED }))
                        .with_padding(Insets {
                            left: h,
                            right: h,
                            top: v,
                            bottom: v,
                        }),
                ),
        );
    }
}

#[derive(Clone, Copy)]
pub(super) enum Tone {
    Normal,
    Flat,
    Accent,
    Active,
    Danger,
    Warn,
    Choice,
}
