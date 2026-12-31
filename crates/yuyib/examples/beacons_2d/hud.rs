//! A single focusable chart, ordinary typed buttons and a retained status
//! layer. Hover, camera motion and fractional steps need no new UI tree.

use std::{cell::RefCell, path::PathBuf, rc::Rc};
use yuyib::{
    app::{ApplicationUi, NativeUiTextConfig},
    input::{UiDpiPolicy, WinitUiAdapter},
    render::RenderViewport,
    ui::{
        CaptionAlign, CaptionStyle, Color, ColorToken, Dimension, Insets, LayoutConstraints,
        LayoutKind, Point, Rect, Size, UiBehaviorRegistry, UiImageId, Widget, WidgetId,
        WidgetStyle,
        components::{Component, Element, button},
    },
    ui_render::{UiBorder, UiClipRect, UiCustomPaintRegistry, UiPaintCanvas, UiVisualStyle},
    ui_text::{FontSet, FontSource, TextLimits},
};

use super::{
    Result, art,
    model::{CHART, Command, Game, MAP, SlotAction, Status, TIME},
    terrain::{DRAWBRIDGE, LIGHTS, NAMES},
};

#[path = "hud/access.rs"]
mod access;
pub use access::Announcements;
#[path = "hud/camera.rs"]
mod camera;
use camera::camera_controls;
#[path = "hud/dial.rs"]
mod dial;
#[path = "hud/layout.rs"]
mod layout;
pub use layout::{SIZE, viewport};
#[path = "hud/pause.rs"]
mod pause;
use pause::pause;
#[path = "hud/pins.rs"]
mod pins;
#[path = "hud/waypoints.rs"]
mod waypoints;

const BANNER: UiImageId = UiImageId::new(2);
const PANEL: Color = Color::rgb(11, 28, 43);
const INK: Color = Color::rgb(11, 32, 41);
const TEXT: Color = Color::rgb(233, 242, 238);
const MUTED: Color = Color::rgb(151, 185, 193);
const GOLD: Color = Color::rgb(255, 202, 106);
const MINT: Color = Color::rgb(111, 233, 201);
const BUTTON: Color = Color::rgb(26, 51, 67);
const TARGET: Color = Color::rgb(36, 76, 80);
pub const VISIT: u64 = 20;
pub const PAUSE: u64 = 30;
pub const REPLAY: u64 = 31;
pub const BRIDGE: u64 = 33;
pub const SAVE: u64 = 34;
pub const LOAD: u64 = 35;
pub const EXPLORE: u64 = 36;
pub const AUTO: u64 = 38;
pub const COURSE: u64 = 39;
pub const ISLAND: u64 = 40;
pub const APPEND: u64 = 41;
pub const UNDO: u64 = 42;

fn box_at(x: u32, y: u32, w: u32, h: u32) -> Rect {
    Rect {
        origin: Point::new(x as i32, y as i32),
        size: Size::new(w, h),
    }
}

fn at(rect: Rect) -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_width(Dimension::Points(rect.size.width))
        .with_height(Dimension::Points(rect.size.height))
        .with_absolute_position(rect.origin)
}

fn panel(id: u64, rect: Rect, color: Color) -> Widget {
    Widget::container(WidgetId::new(id), LayoutKind::Absolute)
        .with_constraints(at(rect))
        .with_style(WidgetStyle::default().with_background(ColorToken::Custom(color)))
}

fn caption(size: u16, align: CaptionAlign) -> CaptionStyle {
    CaptionStyle::new(size, size + 5)
        .unwrap()
        .with_alignment(align)
        .ellipsized()
}

fn label(id: u64, text: impl Into<String>, rect: Rect, size: u16, color: Color) -> Widget {
    Widget::label(WidgetId::new(id), text)
        .with_constraints(at(rect))
        .with_caption(caption(size, CaptionAlign::Left))
        .with_style(WidgetStyle::default().with_foreground(ColorToken::Custom(color)))
}

fn action(
    id: u64,
    text: impl Into<String>,
    cmd: Command,
    rect: Rect,
    bg: Color,
    fg: Color,
) -> Element<Command> {
    let destination = matches!(cmd, Command::Visit(_));
    let compact = rect.size.width < if destination { 156 } else { 136 };
    let line = if rect.size.height < 32 || compact {
        13
    } else {
        15
    };
    let side = if destination && !compact { 10 } else { 4 };
    let align = if destination {
        CaptionAlign::Left
    } else {
        CaptionAlign::Center
    };
    let top = rect.size.height.saturating_sub(u32::from(line) + 5) / 2;
    button(WidgetId::new(id), text, cmd)
        .with_constraints(at(rect))
        .with_caption(caption(line, align))
        .with_style(
            WidgetStyle::default()
                .with_background(ColorToken::Custom(bg))
                .with_foreground(ColorToken::Custom(fg))
                .with_padding(Insets {
                    left: side,
                    right: side,
                    top,
                    bottom: top,
                }),
        )
}

fn destinations(mut root: Element<Command>, game: &Game, area: Rect) -> Element<Command> {
    let Status {
        lit,
        paused,
        target,
        ..
    } = game.status;
    let [x, y] = [area.origin.x as u32, area.origin.y as u32];
    let row = area.size.height / 3;
    for (i, name) in NAMES.into_iter().enumerate() {
        let (prefix, bg, fg) = if lit[i] {
            ("✓".to_owned(), PANEL, GOLD)
        } else if target == Some(LIGHTS[i]) {
            ("→".to_owned(), TARGET, MINT)
        } else if game.route.waypoints().any(|goal| goal == LIGHTS[i]) {
            ("•".to_owned(), TARGET, GOLD)
        } else {
            ((i + 1).to_string(), BUTTON, TEXT)
        };
        let text = format!("{prefix}   {name}");
        let rect = box_at(x, y + i as u32 * row, area.size.width, row - 4);
        let fg = if paused && !lit[i] { MUTED } else { fg };
        root = root.child(
            action(VISIT + i as u64, text, Command::Visit(i), rect, bg, fg)
                .with_accessible_label(access::target_name(game, i))
                .with_enabled(!paused && !lit[i]),
        );
    }
    root
}

fn bridge(status: Status, rect: Rect) -> Element<Command> {
    let text = if status.raised {
        "Опустить мост"
    } else {
        "Поднять мост"
    };
    let fg = if status.paused || status.won() {
        MUTED
    } else if status.raised {
        GOLD
    } else {
        TEXT
    };
    action(BRIDGE, text, Command::Bridge, rect, BUTTON, fg)
        .with_enabled(!status.paused && !status.won())
}

fn notice(game: &Game) -> String {
    if let Some(message) = game.status.feedback {
        message.to_owned()
    } else if game.status.paused {
        "На паузе".to_owned()
    } else if game.status.won() {
        format!("Остров освещён  ·  {} шагов", game.steps)
    } else {
        game.status.message.to_owned()
    }
}

fn controls(mut root: Element<Command>, game: &Game, rect: Rect) -> Element<Command> {
    let status = game.status;
    if status.won() {
        return root.child(action(REPLAY, "Заново", Command::Replay, rect, GOLD, INK));
    }
    if status.paused {
        return root.child(action(PAUSE, "Продолжить", Command::Pause, rect, MINT, INK));
    }
    let mut pause = rect;
    if rect.size.width >= 126 {
        let width = (rect.size.width - 6) / 2;
        let left = Rect {
            size: Size::new(width, rect.size.height),
            ..rect
        };
        root = root.child(if status.target.is_some() {
            action(32, "Стоп", Command::Stop, left, BUTTON, TEXT)
                .with_accessible_label("Отменить весь путь")
        } else {
            let text = if width >= 68 {
                "Разведка"
            } else {
                "К краю"
            };
            action(EXPLORE, text, Command::Explore, left, BUTTON, MINT).with_accessible_label(
                if game.pad_hints {
                    "Разведка. Идти к ближайшей границе тумана, кнопка Y"
                } else {
                    "Разведка. Идти к ближайшей границе тумана, клавиша E"
                },
            )
        });
        pause.origin.x += (width + 6) as i32;
        pause.size.width -= width + 6;
    }
    root.child(action(PAUSE, "Пауза", Command::Pause, pause, BUTTON, TEXT))
}

fn chart(game: &Game, bounds: Rect, focused: bool, canvas: &mut UiPaintCanvas) {
    let Some(map) = game.map.projection(bounds) else {
        return;
    };
    let area = map.bounds();
    let clip = UiClipRect::new(area);
    canvas.image(area, CHART);
    let dot = |canvas: &mut UiPaintCanvas, p: Point, r: i32, color| {
        let bounds = Rect {
            origin: Point::new(p.x - r, p.y - r),
            size: Size::new((2 * r + 1) as u32, (2 * r + 1) as u32),
        };
        if let Some(rect) = clip.intersection(bounds) {
            canvas.rectangle(rect, color);
        }
    };
    let view = game.view;
    if let Ok(([x, y], [w, h])) = game
        .camera
        .camera(view)
        .viewport([view.width(), view.height()])
        && let Some(viewport) = map.viewport([x, y].map(f64::from), [x + w, y + h].map(f64::from))
    {
        canvas.border(viewport, Color::rgba(205, 248, 255, 194), 1);
    }
    for p in game.route.remaining() {
        dot(canvas, map.marker(p).unwrap(), 1, GOLD);
    }
    let mut last = map.marker(game.route.cell()).unwrap();
    for cell in game.preview_cells() {
        let p = map.marker(cell).unwrap();
        let mid = Point::new(last.x.midpoint(p.x), last.y.midpoint(p.y));
        dot(canvas, mid, 1, INK);
        dot(canvas, mid, 0, MINT);
        last = p;
    }
    for (lit, cell) in game.status.lit.into_iter().zip(LIGHTS) {
        let p = map.marker(cell).unwrap();
        dot(canvas, p, 5, INK);
        dot(canvas, p, 4, GOLD);
        if !lit {
            dot(canvas, p, 2, INK);
        }
    }
    if game.status.raised {
        let p = map.marker(DRAWBRIDGE).unwrap();
        dot(canvas, p, 4, INK);
        for i in -3..=3 {
            for dx in [-i, i] {
                dot(
                    canvas,
                    Point::new(p.x + dx, p.y + i),
                    0,
                    Color::rgb(255, 131, 102),
                );
            }
        }
    }
    pins::paint(game, map, canvas);
    let p = map.project(game.route.position()).unwrap();
    dot(canvas, p, 4, INK);
    dot(canvas, p, 3, MINT);
    dot(canvas, p, 1, TEXT);
    if let Some(cell) = game
        .map
        .hovered()
        .or_else(|| focused.then(|| game.map.cursor()))
    {
        let p = map.marker(cell).unwrap();
        let cursor = Rect {
            origin: Point::new(p.x - 6, p.y - 6),
            size: Size::new(13, 13),
        };
        if let Some(bounds) = clip.intersection(cursor) {
            canvas.border(bounds, TEXT, 1);
        }
    }
}

pub fn build(
    game: Rc<RefCell<Game>>,
    size: Size,
    displayed: Rc<std::cell::Cell<Announcements>>,
) -> Result<ApplicationUi> {
    let images = game.borrow().images.clone();
    images.insert_rgba8(BANNER, Size::new(art::SKY[0], art::SKY[1]), &art::sunset())?;
    let mut painters = UiCustomPaintRegistry::default();
    let paint = game.clone();
    painters.on_paint(MAP, move |ctx, canvas| {
        chart(&paint.borrow(), ctx.bounds(), ctx.is_focused(), canvas)
    });
    let mut behavior = UiBehaviorRegistry::default();
    dial::install(&game, &mut painters, &mut behavior);
    let input = game.clone();
    behavior.on_event(MAP, move |event| input.borrow_mut().map_event(event));
    let adapter = WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 1. })?;
    let style = UiVisualStyle::default()
        .with_control_tints(Color::rgba(121, 230, 218, 40), Color::rgba(0, 8, 24, 52))
        .with_focus_outline(Some(UiBorder::new(MINT, 2)?));
    let font = font_source()?;
    Ok(
        ApplicationUi::from_components(adapter, size, move |cmd, _, size| {
            let mut game = game.borrow_mut();
            if let Some(cmd) = cmd {
                game.command(cmd);
            }
            let tree = layout::view(&game, size);
            displayed.set(Announcements::from_game(&game));
            Ok(tree)
        })?
        .with_images(images)
        .with_behaviors(behavior)
        .with_custom_paint(painters)
        .with_visual_style(style)
        .with_text(NativeUiTextConfig::new(font))?,
    )
}

fn font_source() -> Result<FontSource> {
    if let Some(file) = std::env::var_os("YUYIB_DEMO_FONT") {
        return Ok(FontSource::file(file));
    }
    if let Some(dir) = std::env::var_os("WINDIR") {
        let fonts = PathBuf::from(dir).join("Fonts");
        return Ok(FontSource::Set(FontSet::new(
            [
                FontSource::file(fonts.join("segoeui.ttf")),
                FontSource::file(fonts.join("seguisym.ttf")),
            ],
            TextLimits::default().max_font_bytes,
        )?));
    }
    Err("Set YUYIB_DEMO_FONT to a font with Cyrillic glyphs".into())
}
