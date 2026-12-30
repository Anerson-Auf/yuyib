//! Перемещение спрайта, выбор палитры и шага сетки в одном окне WGPU.
//! Во вкладке палитры F2 меняет порядок, F3 оставляет нечётные номера.
//! F6 возвращает фокус к выбранному образцу, если он остался в списке.
//! Page Up и Page Down перемещают фокус на страницу. Enter применяет цвет.
//! `cargo run -p yuyib-app --features ui-text --example native_components_window`

use std::{cell::RefCell, error::Error, num::NonZeroU32, path::PathBuf, rc::Rc};

use yuyib_app::{Application, RenderLoop};
use yuyib_input::{UiDpiPolicy, WinitUiAdapter};
use yuyib_platform::{
    WindowConfig,
    winit::{
        event::WindowEvent,
        keyboard::{Key, KeyCode, NamedKey, PhysicalKey},
    },
};
use yuyib_render::RenderFrame;
use yuyib_ui::{
    Color, ColorToken,
    Dimension::{self, Fill, Points},
    Insets, LayoutConstraints, LayoutKind, Point, Rect, Size, UiAction, UiCustomEvent,
    UiCustomPointerEventKind, UiError, UiInputState, UiTokens, Widget, WidgetId, WidgetStyle,
    components::{
        Choice, Element, ListKeys, Navigation, UniformList, View, ViewLayer, ViewState, button,
        column, custom, menu_button, row, tabs,
    },
};
use yuyib_ui_render::{
    UiClipRect, UiCustomPaintRegistry, UiPaintCanvas, UiRectangle, UiRenderLimits, UiRenderer,
    UiScale, UiVisualStyle, extract_draw_list_with_input_and_custom_paint,
};
use yuyib_ui_text::{FontSource, TextEngine, TextLayoutOptions, TextLimits};
use yuyib_ui_text_render::{
    GlyphAtlasConfig, GpuGlyphAtlas, TextClipRect, TextColor, TextDrawList, TextGlyphDrawOptions,
    TextGlyphRenderLimits, TextGlyphRenderer, TextRasterizer, TextViewport,
};

type Failure = Box<dyn Error>;
const FIELD: WidgetId = WidgetId::new(2);
const PALETTE: WidgetId = WidgetId::new(3);
const SETTINGS: WidgetId = WidgetId::new(4);
const LIST: WidgetId = WidgetId::new(5);
const GRID: WidgetId = WidgetId::new(6);
const SNAP: WidgetId = WidgetId::new(7);
const PALETTE_LEN: usize = 100_000;
const SWATCH_HEIGHT: u32 = 44;
const SWATCH_BASE: u64 = 10_000;
const GAP: u32 = 12;
const PADDING: u32 = 16;

const SURFACE: Color = Color::rgb(5, 7, 11);
const CONTROL: Color = Color::rgb(12, 16, 23);
const ACTIVE: Color = Color::rgb(12, 146, 117);
const INDICATOR: Color = Color::rgb(202, 225, 222);
const BOARD: WidgetId = WidgetId::new(1);
const BAR_HEIGHT: u32 = 52;
const GRID_LINE: Color = Color::rgb(133, 149, 151);

#[derive(Clone, Copy, Debug)]
enum Edit {
    Palette(bool),
    Color(usize),
    Grid,
    Snap,
    Step(i32),
    Reset,
}

#[derive(Clone, Debug, PartialEq)]
struct Scene {
    palette: bool,
    swatches: PaletteOrder,
    row_height: NonZeroU32,
    selected: usize,
    grid: bool,
    snap: bool,
    step: i32,
    offset: Point,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            palette: false,
            swatches: PaletteOrder::default(),
            row_height: NonZeroU32::new(SWATCH_HEIGHT).unwrap(),
            selected: 0,
            grid: true,
            snap: true,
            step: 32,
            offset: Point::default(),
        }
    }
}

impl Scene {
    fn pointer(&mut self, event: UiCustomEvent, anchor: &mut Option<Point>) {
        let UiCustomEvent::Pointer(pointer) = event else {
            self.offset = Point::default();
            *anchor = None;
            return;
        };
        let size = pointer.bounds().size;
        let local = pointer.local_position();
        let cursor = Point::new(
            local.x.saturating_sub((size.width / 2) as i32),
            local.y.saturating_sub((size.height / 2) as i32),
        );
        let grab = match pointer.kind() {
            UiCustomPointerEventKind::Press => {
                // При захвате за край спрайт остаётся под указателем без скачка.
                self.constrain(size);
                let dx = cursor.x.saturating_sub(self.offset.x);
                let dy = cursor.y.saturating_sub(self.offset.y);
                let pixel = pixel_size(size);
                *anchor = Some(
                    if dx.unsigned_abs() < 10 * pixel && dy.unsigned_abs() < 9 * pixel {
                        Point::new(dx, dy)
                    } else {
                        Point::default()
                    },
                );
                *anchor
            }
            UiCustomPointerEventKind::Move => *anchor,
            UiCustomPointerEventKind::Release => anchor.take(),
            _ => None,
        };
        if let Some(grab) = grab {
            self.offset = Point::new(
                cursor.x.saturating_sub(grab.x),
                cursor.y.saturating_sub(grab.y),
            );
            self.constrain(size);
        }
    }

    fn nudge(&mut self, nav: Navigation, size: Size) {
        let step = if self.snap { self.step } else { 1 };
        let (x, y) = match nav {
            Navigation::Up => (0, -step),
            Navigation::Down => (0, step),
            Navigation::Left => (-step, 0),
            Navigation::Right => (step, 0),
            _ => return,
        };
        self.constrain(size);
        self.offset.x = self.offset.x.saturating_add(x);
        self.offset.y = self.offset.y.saturating_add(y);
        self.constrain(size);
    }

    fn align_to_grid(&mut self) {
        if !self.snap {
            return;
        }
        let step = i64::from(self.step);
        let align = |value: i32| {
            let nearest = (i64::from(value).abs() + step / 2) / step;
            (i64::from(value.signum()) * nearest.min(i64::from(i32::MAX) / step) * step) as i32
        };
        self.offset = Point::new(align(self.offset.x), align(self.offset.y));
    }

    fn constrain(&mut self, size: Size) {
        self.align_to_grid();
        let pixel = pixel_size(size);
        let step = if self.snap { self.step } else { 1 };
        let limit = |available: u32| (available / 2) as i32 / step * step;
        let x = limit(size.width.saturating_sub(20 * pixel));
        let y = limit(size.height.saturating_sub(18 * pixel));
        self.offset.x = self.offset.x.clamp(-x, x);
        self.offset.y = self.offset.y.clamp(-y, y);
    }
}

fn size(width: Dimension, height: Dimension) -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_width(width)
        .with_height(height)
}

fn panel(color: Color) -> WidgetStyle {
    WidgetStyle::default().with_background(ColorToken::Custom(color))
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point::new(x, y),
        size: Size::new(width, height),
    }
}

fn swatch(index: usize) -> Color {
    if index == 0 {
        return Color::rgb(250, 60, 7);
    }
    let seed = (index as u64 * 71_357) % PALETTE_LEN as u64;
    Color::rgb(
        30 + (seed % 50) as u8 * 4,
        20 + (seed / 50 % 50) as u8 * 4,
        15 + (seed / 2500) as u8 * 5,
    )
}

fn swatch_id(index: usize) -> WidgetId {
    WidgetId::new(SWATCH_BASE + index as u64)
}

fn swatch_bounds(area: Rect) -> Result<Rect, UiError> {
    let inset = area.size.height.saturating_sub(28) / 2;
    let x = area
        .origin
        .x
        .checked_add(8)
        .ok_or(UiError::CoordinateOverflow)?;
    let y = area
        .origin
        .y
        .checked_add_unsigned(inset)
        .ok_or(UiError::CoordinateOverflow)?;
    Ok(rect(x, y, 28, 28))
}

fn swatch_index(id: WidgetId) -> Option<usize> {
    let index = id.get().checked_sub(SWATCH_BASE)?;
    (index < PALETTE_LEN as u64).then_some(index as usize)
}

#[derive(Clone, Debug, Default, PartialEq)]
struct PaletteOrder {
    keys: ListKeys,
    reversed: bool,
    filtered: bool,
}

impl PaletteOrder {
    fn new(reversed: bool, filtered: bool) -> Self {
        let mut ids = (0..PALETTE_LEN)
            .step_by(if filtered { 2 } else { 1 })
            .map(swatch_id)
            .collect::<Vec<_>>();
        if reversed {
            ids.reverse();
        }
        let keys = ListKeys::new(ids).expect("unique palette control IDs");
        Self {
            keys,
            reversed,
            filtered,
        }
    }
}

fn palette_list(viewport: Size, scene: &Scene) -> Result<UniformList, UiError> {
    let width = viewport.width.saturating_sub(2 * PADDING);
    let header = if width < 480 { 94 } else { 44 };
    let available = viewport.height.saturating_sub(2 * PADDING + header + GAP);
    let height = if width < 620 {
        available.saturating_sub(available / 3 + GAP)
    } else {
        available
    };
    UniformList::new(LIST, scene.swatches.keys.len(), scene.row_height, height)
}

fn switch(id: WidgetId, title: &str, action: Edit) -> Element<Edit> {
    custom(id, LayoutKind::Row, action)
        .with_constraints(size(Fill, Points(BAR_HEIGHT)))
        .child(
            Widget::label(id.child("label"), title)
                .with_constraints(size(Fill, Fill))
                .with_style(WidgetStyle::default().with_padding(Insets {
                    left: 58,
                    top: 12,
                    ..Insets::default()
                })),
        )
}

impl View for Scene {
    type Action = Edit;

    fn update(&mut self, command: Edit) {
        match command {
            Edit::Palette(open) => {
                if open && self.swatches.keys.is_empty() {
                    self.swatches = PaletteOrder::new(false, false);
                }
                self.palette = open;
            }
            Edit::Color(index) => self.selected = index,
            Edit::Grid => self.grid = !self.grid,
            Edit::Snap => {
                self.snap = !self.snap;
                self.align_to_grid();
            }
            Edit::Step(step) => {
                self.step = step;
                self.align_to_grid();
            }
            Edit::Reset => {
                *self = Self {
                    row_height: self.row_height,
                    ..Self::default()
                }
            }
        }
    }

    fn render(&self, viewport: Size, input: &mut UiInputState) -> Result<Element<Edit>, UiError> {
        let root = WidgetId::from_key("placement");
        let width = viewport.width.saturating_sub(2 * PADDING);
        let narrow = width < 480;
        let pages = tabs(
            root.child("pages"),
            if self.palette { PALETTE } else { FIELD },
            [
                Choice::new(FIELD, "Поле", Edit::Palette(false)),
                Choice::new(PALETTE, "Палитра", Edit::Palette(true)),
            ],
        );
        let steps = [16, 32, 64].map(|step| {
            Choice::new(
                SETTINGS.child(&step.to_string()),
                format!("Шаг {step} px"),
                Edit::Step(step),
            )
        });
        let menu = menu_button(
            SETTINGS,
            format!("Шаг {} px", self.step),
            steps.into_iter().chain([Choice::new(
                SETTINGS.child("reset"),
                "Сбросить",
                Edit::Reset,
            )]),
        )
        .with_constraints(size(if narrow { Fill } else { Points(180) }, Points(44)));
        let bar = root.child("header");
        let header = if narrow { column(bar) } else { row(bar) }
            .with_style(WidgetStyle::default().with_gap(6))
            .with_constraints(size(Fill, Points(if narrow { 94 } else { 44 })))
            .child(pages)
            .child(menu);
        let content = column(root)
            .with_style(
                panel(SURFACE)
                    .with_padding(Insets::all(PADDING))
                    .with_gap(GAP),
            )
            .child(header);
        let board = Widget::custom(BOARD, LayoutKind::Column).with_constraints(size(Fill, Fill));
        if !self.palette {
            let id = root.child("switches");
            let switches = if width < 340 { column(id) } else { row(id) }
                .with_style(WidgetStyle::default().with_gap(6))
                .with_constraints(size(
                    Fill,
                    Points(if width < 340 {
                        BAR_HEIGHT * 2 + 6
                    } else {
                        BAR_HEIGHT
                    }),
                ))
                .child(switch(GRID, "Сетка", Edit::Grid))
                .child(switch(SNAP, "Привязка", Edit::Snap));
            return Ok(content.child(board).child(switches));
        }
        let list =
            palette_list(viewport, self)?.keyed_rows(input, &self.swatches.keys, |_, id| {
                let index = swatch_index(id).expect("palette record");
                let background = if index == self.selected {
                    ColorToken::Accent
                } else {
                    ColorToken::SurfaceMuted
                };
                button(id, format!("Образец {}", index + 1), Edit::Color(index)).with_style(
                    WidgetStyle::default()
                        .with_background(background)
                        .with_padding(Insets {
                            left: 48,
                            top: self.row_height.get().saturating_sub(28) / 2,
                            ..Insets::default()
                        }),
                )
            })?;
        if width < 620 {
            Ok(content.child(board).child(list))
        } else {
            let constraints = size(Points(270), Fill);
            Ok(content.child(
                row(root.child("preview"))
                    .with_style(WidgetStyle::default().with_gap(GAP))
                    .child(list.with_constraints(constraints))
                    .child(board),
            ))
        }
    }
}

fn painters(scene: &Scene) -> UiCustomPaintRegistry {
    let mut paint = UiCustomPaintRegistry::default();
    for (id, on) in [(GRID, scene.grid), (SNAP, scene.snap)] {
        paint.on_paint(id, move |context, canvas| {
            let Point { x, y } = context.bounds().origin;
            canvas.fill(CONTROL);
            let track = if on { ACTIVE } else { Color::rgb(42, 48, 58) };
            canvas.rectangle(rect(x + 12, y + 16, 36, 20), track);
            canvas.rectangle(
                rect(x + if on { 30 } else { 14 }, y + 18, 16, 16),
                Color::rgb(245, 248, 255),
            );
        });
    }
    let mut preview = scene.clone();
    paint.on_paint(BOARD, move |context, canvas| {
        draw(&mut preview, context.bounds(), canvas)
    });
    paint
}

const FOX: [&[u8; 20]; 18] = [
    b"    rr        rr    ",
    b"    ror      ror    ",
    b"    rwor    rowr    ",
    b"    rwoooooooowr    ",
    b"   roooooooooooor   ",
    b"   roooooooooooor   ",
    b"  rooo##oooo##ooor  ",
    b"  rwoo##owwo##oowr  ",
    b"   rwwwww##wwwwwr   ",
    b"    rrwwwwwwwwrr    ",
    b"      rroooorr   ww ",
    b"     roowwwwoor wwww",
    b"     roowwwwoor roow",
    b"     roowwwwoor roor",
    b"     roowwwwoorrooor",
    b"     rrroooorrrooor ",
    b"     rrr    rrrrrr  ",
    b"     ###    ###     ",
];

fn pixel_size(Size { width, height }: Size) -> u32 {
    (width / 20)
        .min(height / 18)
        .min((height / 52).clamp(4, 18))
}

fn draw(scene: &mut Scene, bounds: Rect, canvas: &mut UiPaintCanvas) {
    canvas.fill(Color::rgb(209, 218, 216));
    let Size { width, height } = bounds.size;
    let x = bounds.origin.x + (width / 2) as i32;
    let y = bounds.origin.y + (height / 2) as i32;
    if scene.grid {
        let step = scene.step as u32;
        for col in ((width / 2) % step..width).step_by(step as usize) {
            canvas.rectangle(
                rect(bounds.origin.x + col as i32, bounds.origin.y, 1, height),
                GRID_LINE,
            );
        }
        for row in ((height / 2) % step..height).step_by(step as usize) {
            canvas.rectangle(
                rect(bounds.origin.x, bounds.origin.y + row as i32, width, 1),
                GRID_LINE,
            );
        }
    }
    let pixel = pixel_size(bounds.size);
    if pixel == 0 {
        return;
    }
    scene.constrain(bounds.size);
    let left = x + scene.offset.x - 10 * pixel as i32;
    let top = y + scene.offset.y - 9 * pixel as i32;
    for (j, row) in FOX.iter().enumerate() {
        for (i, cell) in row.iter().enumerate() {
            let color = match cell {
                b'o' => swatch(scene.selected),
                b'r' => {
                    let c = swatch(scene.selected);
                    Color::rgb(c.red / 2, c.green / 2, c.blue / 2)
                }
                b'w' => Color::rgb(255, 220, 162),
                b'#' => Color::rgb(1, 1, 2),
                _ => continue,
            };
            canvas.rectangle(
                rect(
                    left + i as i32 * pixel as i32,
                    top + j as i32 * pixel as i32,
                    pixel,
                    pixel,
                ),
                color,
            );
        }
    }
}

struct Demo {
    view: ViewState<Scene>,
    adapter: WinitUiAdapter,
    grab: Option<Point>,
}

impl Demo {
    fn new(size: Size) -> Result<Self, Failure> {
        Ok(Self {
            view: ViewState::new(Scene::default(), size)?,
            adapter: WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?,
            grab: None,
        })
    }

    fn shortcut(&mut self, key: &Key) -> Result<bool, UiError> {
        if self.view.model().palette && self.view.open_menu().is_none() {
            let order = &self.view.model().swatches;
            let next = match key {
                Key::Named(NamedKey::F6) => {
                    let selected = swatch_id(self.view.model().selected);
                    let found = self.view.focus_list_row(LIST, selected)?;
                    if found {
                        self.grab = None;
                    }
                    return Ok(found);
                }
                Key::Named(NamedKey::F2) => {
                    Some(PaletteOrder::new(!order.reversed, order.filtered))
                }
                Key::Named(NamedKey::F3) => {
                    Some(PaletteOrder::new(order.reversed, !order.filtered))
                }
                _ => None,
            };
            if let Some(next) = next {
                return self.view.update(|scene| scene.swatches = next);
            }
        }
        let nav = match key {
            Key::Named(NamedKey::ArrowUp) => Navigation::Up,
            Key::Named(NamedKey::ArrowDown) => Navigation::Down,
            Key::Named(NamedKey::ArrowLeft) => Navigation::Left,
            Key::Named(NamedKey::ArrowRight) => Navigation::Right,
            Key::Named(NamedKey::PageUp) => Navigation::PageUp,
            Key::Named(NamedKey::PageDown) => Navigation::PageDown,
            Key::Named(NamedKey::Home) => Navigation::Home,
            Key::Named(NamedKey::End) => Navigation::End,
            Key::Named(NamedKey::Escape) => Navigation::Escape,
            _ => return Ok(false),
        };
        if self.view.navigate(nav)? {
            self.grab = None;
            return Ok(true);
        }
        if self.view.open_menu().is_some() || nav == Navigation::Escape {
            return Ok(false);
        }
        if self.view.model().palette {
            return self.view.navigate_list(LIST, nav);
        }
        if let Some(bounds) = self.view.active().visible_bounds(BOARD) {
            return self.view.update(|scene| scene.nudge(nav, bounds.size));
        }
        Ok(false)
    }

    fn scale_changed(&mut self, scale: f64) -> Result<bool, Failure> {
        let dpi = UiScale::new(scale)
            .map_err(|_| yuyib_input::WinitUiError::InvalidScaleFactor(scale))?;
        // Ввод и поверхность остаются в физических пикселях. Высота строки
        // меняется вместе с масштабом, текст и цветовой образец остаются по центру.
        let area = dpi
            .physical_rect(rect(0, 0, 1, SWATCH_HEIGHT))
            .map_err(|_| UiError::CoordinateOverflow)?;
        let row = NonZeroU32::new(area.size.height).ok_or(UiError::CoordinateOverflow)?;
        UniformList::new(LIST, PALETTE_LEN, row, 0)?;
        Ok(self.view.update(|scene| scene.row_height = row)?)
    }

    fn resize(&mut self, size: Size) -> Result<bool, UiError> {
        let changed = self.view.resize(size)?;
        if changed {
            self.grab = None;
        }
        Ok(changed)
    }

    fn event(&mut self, event: &WindowEvent) -> Result<bool, Failure> {
        match event {
            WindowEvent::Resized(size) => {
                return Ok(self.resize(Size::new(size.width, size.height))?);
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                return self.scale_changed(*scale_factor);
            }
            WindowEvent::KeyboardInput {
                event,
                is_synthetic,
                ..
            } if event.state.is_pressed() => {
                if *is_synthetic
                    || event.repeat
                        && matches!(
                            event.physical_key,
                            PhysicalKey::Code(
                                KeyCode::Enter
                                    | KeyCode::NumpadEnter
                                    | KeyCode::Space
                                    | KeyCode::F2
                                    | KeyCode::F3
                                    | KeyCode::F6
                            )
                        )
                {
                    return Ok(false);
                }
                if self.shortcut(&event.logical_key)? {
                    return Ok(true);
                }
            }
            _ => {}
        }
        self.adapter.handle_window_event(event)?;
        if self.adapter.pending_len() == 0 {
            return Ok(false);
        }
        let paint_state = |view: &ViewState<Scene>| {
            let input = view.active().input();
            (
                view.revision(),
                input.focused(),
                input.hovered(),
                input.pressed(),
            )
        };
        let before = paint_state(&self.view);
        self.flush()?;
        Ok(paint_state(&self.view) != before)
    }

    // До следующего события дерево уже должно учитывать смену вкладки или прокрутку.
    fn flush(&mut self) -> Result<(), Failure> {
        let replies = self.view.route::<Failure>(|tree, layout, state| {
            Ok(self.adapter.emit_frame(tree, layout, state)?)
        })?;
        for response in replies {
            for event in response.actions() {
                if let UiAction::Custom(event) = event
                    && event.widget() == BOARD
                {
                    self.view
                        .update(|scene| scene.pointer(*event, &mut self.grab))?;
                }
            }
        }
        if self.view.active().input().pressed() != Some(BOARD) {
            self.grab = None;
        }
        Ok(())
    }
}

type Batch = (Option<TextClipRect>, TextDrawList);

struct Captions {
    engine: TextEngine,
    rasterizer: TextRasterizer,
    batches: Vec<Vec<Batch>>,
    revision: u64,
}

impl Captions {
    fn new(font: FontSource) -> Result<Self, Failure> {
        Ok(Self {
            engine: TextEngine::from_source(font.clone(), TextLimits::default())?,
            rasterizer: TextRasterizer::from_source(font, GlyphAtlasConfig::default())?,
            batches: Vec::new(),
            revision: 0,
        })
    }

    fn prepare(&mut self, view: &ViewState<Scene>) -> Result<(), Failure> {
        if self.revision == view.revision() {
            return Ok(());
        }
        let mut batches = Vec::new();
        for layer in view.layers() {
            let mut labels = Vec::new();
            self.collect(layer, layer.tree().root(), &mut labels)?;
            batches.push(labels);
        }
        self.batches = batches;
        self.revision = view.revision();
        Ok(())
    }

    fn collect(
        &mut self,
        layer: &ViewLayer<Edit>,
        widget: &Widget,
        labels: &mut Vec<Batch>,
    ) -> Result<(), Failure> {
        if let Some(text) = widget.text()
            && let Some(area) = layer.visible_bounds(widget.id())
        {
            let bounds = layer
                .layout()
                .bounds(widget.id())
                .ok_or(UiError::UnknownLayoutWidget(widget.id()))?;
            let pad = widget.style().padding;
            let shaped = self.engine.shape(
                text,
                TextLayoutOptions {
                    font_size: 22.0,
                    line_height: 28.0,
                    ..Default::default()
                },
            )?;
            let list = self
                .rasterizer
                .rasterize(&shaped, TextColor::white())?
                .draw_list()
                .translated(
                    bounds.origin.x as f32 + pad.left as f32,
                    bounds.origin.y as f32 + pad.top as f32,
                );
            // Целые подписи объединяются в один проход. На границах списка
            // обрезаем только выступающие глифы, не меняя порядок слоёв.
            let clip = list
                .quads()
                .iter()
                .any(|q| {
                    q.x < area.origin.x as f32
                        || q.y < area.origin.y as f32
                        || q.x + q.width > area.origin.x as f32 + area.size.width as f32
                        || q.y + q.height > area.origin.y as f32 + area.size.height as f32
                })
                .then(|| {
                    TextClipRect::new(
                        area.origin.x,
                        area.origin.y,
                        area.size.width,
                        area.size.height,
                    )
                });
            if let Some((prev, batch)) = labels.last_mut()
                && *prev == clip
            {
                batch.append(&list)?;
            } else {
                labels.push((clip, list));
            }
        }
        for child in widget.children() {
            self.collect(layer, child, labels)?;
        }
        Ok(())
    }
}

struct Gpu {
    ui: UiRenderer,
    text: TextGlyphRenderer,
    atlas: GpuGlyphAtlas,
    glyph_count: usize,
}

impl Gpu {
    fn new(frame: &RenderFrame<'_>, captions: &Captions) -> Result<Self, Failure> {
        let gpu = frame.device().adapter_info();
        println!(
            "WGPU {} {:?} {:?} {:?}",
            gpu.name,
            gpu.backend,
            gpu.device_type,
            frame.surface_size()
        );
        let text = TextGlyphRenderer::new_for_frame(frame);
        let source = captions.rasterizer.atlas();
        let atlas = text.upload_atlas(frame, source, TextGlyphRenderLimits::default())?;
        Ok(Self {
            ui: UiRenderer::new_for_frame(frame),
            text,
            atlas,
            glyph_count: source.glyph_count(),
        })
    }

    fn render(
        &mut self,
        frame: &mut RenderFrame<'_>,
        view: &ViewState<Scene>,
        captions: &Captions,
    ) -> Result<(), Failure> {
        let source = captions.rasterizer.atlas();
        if self.glyph_count != source.glyph_count() {
            self.text.update_atlas(
                frame,
                &mut self.atlas,
                source,
                TextGlyphRenderLimits::default(),
            )?;
            self.glyph_count = source.glyph_count();
        }
        let [width, height] = frame.surface_size();
        let viewport = TextViewport::new(0, 0, width, height);
        let mut paint = painters(view.model());
        for (layer, batches) in view.layers().zip(&captions.batches) {
            let list = rectangles(layer, &mut paint)?;
            self.ui.draw_list(frame, &list)?;
            let mut feedback = Vec::with_capacity(8);
            for item in layer.visible_list_rows(LIST) {
                let area = layer
                    .layout()
                    .bounds(item.id)
                    .ok_or(UiError::UnknownLayoutWidget(item.id))?;
                let clip = UiClipRect::new(item.bounds);
                let Some(bounds) = clip.intersection(swatch_bounds(area)?) else {
                    continue;
                };
                feedback.push(UiRectangle {
                    widget: item.id,
                    bounds,
                    color: swatch(swatch_index(item.id).expect("palette record")),
                    clip: Some(clip),
                });
            }
            if let Some(id) = layer.input().hovered().filter(|id| *id != BOARD)
                && let Some(bounds) = layer.visible_bounds(id)
            {
                let alpha = if layer.input().pressed() == Some(id) {
                    38
                } else {
                    14
                };
                feedback.push(UiRectangle {
                    widget: id,
                    bounds,
                    color: Color::rgba(255, 255, 255, alpha),
                    clip: None,
                });
            }
            if let Some(area) = layer.visible_bounds(SETTINGS)
                && area.size.width >= 148
                && area.size.height >= 16
            {
                // Шрифт интерфейса может не содержать символ раскрытия меню.
                let center = area.origin.y + (area.size.height / 2) as i32;
                let direction = if view.open_menu().is_some() { -1 } else { 1 };
                for col in -3_i32..=3 {
                    let x = area.origin.x + area.size.width as i32 - 24 + 2 * col;
                    let y = center + direction * (3 - 2 * col.abs());
                    feedback.push(UiRectangle {
                        widget: SETTINGS,
                        bounds: rect(x, y - 1, 2, 3),
                        color: INDICATOR,
                        clip: None,
                    });
                }
            }
            self.ui.draw_rectangles(frame, &feedback)?;
            for (clip, text) in batches {
                self.text.draw(
                    frame,
                    &self.atlas,
                    text,
                    TextGlyphDrawOptions::new(viewport).with_clip(*clip),
                )?;
            }
        }
        Ok(())
    }
}

fn rectangles(
    layer: &ViewLayer<Edit>,
    paint: &mut UiCustomPaintRegistry,
) -> Result<yuyib_ui_render::UiDrawList, yuyib_ui_render::UiRenderError> {
    let mut tokens = UiTokens::default();
    tokens.colors.surface_muted = CONTROL;
    tokens.colors.accent = Color::rgb(3, 54, 46);
    let mut visuals = UiVisualStyle::default().with_scroll_thumb(Some(ACTIVE));
    if let Some(id) = layer.input().focused()
        && layer.visible_bounds(id) != layer.layout().bounds(id)
    {
        visuals = visuals.with_focus_outline(None);
    }
    extract_draw_list_with_input_and_custom_paint(
        layer.tree().root(),
        layer.layout(),
        tokens,
        layer.input(),
        visuals,
        paint,
        UiRenderLimits::default(),
    )
}

fn system_captions() -> Result<Captions, Failure> {
    let font = PathBuf::from(std::env::var("WINDIR")?)
        .join("Fonts")
        .join("segoeui.ttf");
    Captions::new(FontSource::file(font))
}

fn main() -> Result<(), Failure> {
    let size = Size::new(800, 560);
    let demo = Rc::new(RefCell::new(Demo::new(size)?));
    let input = Rc::clone(&demo);
    let mut captions = system_captions()?;
    let mut gpu = None;
    let failure = Rc::new(RefCell::new(None));
    let events_failed = Rc::clone(&failure);
    let render_failed = Rc::clone(&failure);
    Application::new()
        .window(WindowConfig {
            title: "Yuyib. Перемещение спрайта мышью и стрелками".into(),
            width: size.width,
            height: size.height,
            ..WindowConfig::default()
        })
        .render_loop(RenderLoop::OnDemand)
        .on_window_event(move |event, context| {
            if events_failed.borrow().is_some() {
                context.request_exit();
                return;
            }
            match input.borrow_mut().event(event) {
                Ok(true) => context.request_redraw(),
                Ok(false) => {}
                Err(err) => {
                    *events_failed.borrow_mut() = Some(err);
                    context.request_exit();
                }
            }
        })
        .on_render(move |frame| {
            let mut render = || -> Result<(), Failure> {
                let [width, height] = frame.surface_size();
                let mut demo = demo.borrow_mut();
                demo.resize(Size::new(width, height))?;
                captions.prepare(&demo.view)?;
                let renderer = match &mut gpu {
                    Some(renderer) => renderer,
                    None => gpu.insert(Gpu::new(frame, &captions)?),
                };
                renderer.render(frame, &demo.view, &captions)
            };
            if let Err(err) = render() {
                eprintln!("{err}");
                *render_failed.borrow_mut() = Some(err);
            }
        })
        .run()?;
    if let Some(err) = failure.take() {
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use yuyib_platform::winit::{
        dpi::{PhysicalPosition, PhysicalSize},
        event::{DeviceId, ElementState, MouseButton, MouseScrollDelta, TouchPhase},
    };

    const WIDE: Size = Size::new(800, 560);
    const NARROW: Size = Size::new(360, 320);

    fn center(demo: &Demo, id: WidgetId) -> Point {
        let area = demo.view.active().visible_bounds(id).unwrap();
        Point::new(
            area.origin.x + (area.size.width / 2) as i32,
            area.origin.y + (area.size.height / 2) as i32,
        )
    }

    fn cursor(demo: &mut Demo, point: Point) {
        demo.event(&WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(f64::from(point.x), f64::from(point.y)),
        })
        .unwrap();
    }

    fn mouse(demo: &mut Demo, state: ElementState) {
        demo.event(&WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        })
        .unwrap();
    }

    fn click_at(demo: &mut Demo, point: Point) {
        cursor(demo, point);
        mouse(demo, ElementState::Pressed);
        mouse(demo, ElementState::Released);
    }

    fn click(demo: &mut Demo, id: WidgetId) {
        let point = center(demo, id);
        click_at(demo, point);
    }

    fn key(demo: &mut Demo, code: KeyCode) {
        let _ = demo
            .adapter
            .handle_key_code(PhysicalKey::Code(code), ElementState::Pressed);
        demo.flush().unwrap();
    }

    fn resize(demo: &mut Demo, size: Size) {
        demo.event(&WindowEvent::Resized(PhysicalSize::new(
            size.width,
            size.height,
        )))
        .unwrap();
    }

    fn grid_lines(demo: &Demo) -> usize {
        rectangles(demo.view.active(), &mut painters(demo.view.model()))
            .unwrap()
            .rectangles()
            .iter()
            .filter(|rect| rect.color == GRID_LINE)
            .count()
    }

    #[test]
    fn winit_tabs_menu_and_escape_use_only_the_active_layer() {
        let mut demo = Demo::new(WIDE).unwrap();
        key(&mut demo, KeyCode::Tab);
        assert_eq!(demo.view.active().input().focused(), Some(FIELD));
        assert!(!demo.shortcut(&Key::Named(NamedKey::PageUp)).unwrap());
        assert_eq!(demo.view.active().input().focused(), Some(FIELD));
        demo.shortcut(&Key::Named(NamedKey::ArrowRight)).unwrap();
        assert!(demo.view.model().palette);
        assert_eq!(demo.view.active().input().focused(), Some(PALETTE));
        demo.shortcut(&Key::Named(NamedKey::ArrowLeft)).unwrap();
        let initial = grid_lines(&demo);
        assert!(initial > 0);
        click(&mut demo, SETTINGS);
        assert_eq!(demo.view.open_menu(), Some(SETTINGS));
        let hidden = center(&demo, SETTINGS.child("16"));
        demo.shortcut(&Key::Named(NamedKey::ArrowDown)).unwrap();
        demo.shortcut(&Key::Named(NamedKey::ArrowDown)).unwrap();
        key(&mut demo, KeyCode::Enter);
        assert_eq!(demo.view.model().step, 64);
        assert!((1..initial).contains(&grid_lines(&demo)));
        assert_eq!(demo.view.active().input().focused(), Some(SETTINGS));
        assert_eq!(demo.view.open_menu(), None);
        key(&mut demo, KeyCode::Space);
        demo.shortcut(&Key::Named(NamedKey::Escape)).unwrap();
        assert_eq!(demo.view.active().input().focused(), Some(SETTINGS));
        assert!(!demo.shortcut(&Key::Named(NamedKey::Escape)).unwrap());
        click_at(&mut demo, hidden);
        assert_eq!(demo.view.model().step, 64);
        let grid = center(&demo, GRID);
        click(&mut demo, SETTINGS);
        click_at(&mut demo, grid);
        assert!(demo.view.model().grid);
        assert_eq!(demo.view.open_menu(), None);
        click(&mut demo, SETTINGS);
        demo.event(&WindowEvent::Focused(false)).unwrap();
        key(&mut demo, KeyCode::Enter);
        assert_eq!(demo.view.open_menu(), None);
        assert_eq!(demo.view.active().input().focused(), None);
        assert_eq!(demo.view.model().step, 64);
    }

    #[test]
    fn drag_preserves_the_anchor_and_switches_change_the_painted_board() {
        let mut demo = Demo::new(WIDE).unwrap();
        let initial = grid_lines(&demo);
        click(&mut demo, GRID);
        assert_eq!(grid_lines(&demo), 0);
        key(&mut demo, KeyCode::Space);
        assert_eq!(grid_lines(&demo), initial);
        click(&mut demo, SNAP);
        let p = center(&demo, BOARD);
        cursor(&mut demo, Point::new(p.x + 20, p.y - 10));
        mouse(&mut demo, ElementState::Pressed);
        assert_eq!(demo.view.model().offset, Point::default());
        cursor(&mut demo, Point::new(p.x + 100, p.y - 60));
        mouse(&mut demo, ElementState::Released);
        assert_eq!(demo.view.model().offset, Point::new(80, -50));
        assert!(demo.grab.is_none());
        click(&mut demo, SNAP);
        assert_eq!(demo.view.model().offset, Point::new(96, -64));
        demo.shortcut(&Key::Named(NamedKey::ArrowLeft)).unwrap();
        assert_eq!(demo.view.model().offset, Point::new(64, -64));
        click(&mut demo, SETTINGS);
        click(&mut demo, SETTINGS.child("reset"));
        assert_eq!(demo.view.model(), &Scene::default());
        assert_eq!(demo.view.active().input().focused(), Some(SETTINGS));
    }

    #[test]
    fn interrupted_drag_does_not_resume_on_hover_or_request_idle_redraws() {
        let mut demo = Demo::new(WIDE).unwrap();
        let p = center(&demo, BOARD);
        let revision = demo.view.revision();
        cursor(&mut demo, p);
        mouse(&mut demo, ElementState::Pressed);
        assert!(demo.grab.is_some());
        demo.event(&WindowEvent::Focused(false)).unwrap();
        assert!(demo.grab.is_none());
        cursor(&mut demo, Point::new(p.x + 120, p.y));
        let redraw = demo
            .event(&WindowEvent::CursorMoved {
                device_id: DeviceId::dummy(),
                position: PhysicalPosition::new(f64::from(p.x + 160), f64::from(p.y)),
            })
            .unwrap();
        assert!(!redraw);
        assert_eq!(demo.view.model().offset, Point::default());
        assert_eq!(demo.view.revision(), revision);
        cursor(&mut demo, p);
        mouse(&mut demo, ElementState::Pressed);
        resize(&mut demo, NARROW);
        cursor(&mut demo, Point::new(60, 160));
        mouse(&mut demo, ElementState::Released);
        assert_eq!(demo.view.model().offset, Point::default());
        assert!(demo.grab.is_none());
    }

    #[test]
    fn winit_wheel_can_reach_the_panel_beyond_the_last_swatch() -> Result<(), Failure> {
        use yuyib_ui::{components::Component, layout_with_input_state};

        let panel = LIST.child("panel");
        let viewport = Size::new(240, 2 * SWATCH_HEIGHT);
        let mut input = UiInputState::default();
        let mut scene = Scene::default();
        scene.update(Edit::Palette(true));
        let list = UniformList::new(LIST, PALETTE_LEN, scene.row_height, viewport.height)?;
        let mut adapter = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?;
        adapter.handle_window_event(&WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(16.0, 8.0),
        })?;
        let last = u32::try_from(PALETTE_LEN - 2)? * SWATCH_HEIGHT;
        for (vertical, target, inside, outside) in [
            (-4_400_000.0, LIST, last, 0),
            (-16.0, panel, last, 16),
            (4_400_000.0, LIST, 0, 16),
            (16.0, panel, 0, 0),
        ] {
            let rows = list.keyed_rows(&mut input, &scene.swatches.keys, |index, id| {
                button(id, index.to_string(), id)
            })?;
            let content = column(panel.child("body"))
                .with_constraints(size(Fill, Points(3 * SWATCH_HEIGHT)))
                .child(rows)
                .child(
                    button(SETTINGS, "Параметры", SETTINGS)
                        .with_constraints(size(Fill, Points(SWATCH_HEIGHT))),
                );
            let (tree, _) = Widget::scroll_view(panel).render().child(content).build()?;
            let layout = layout_with_input_state(&tree, viewport, &input)?;
            adapter.handle_window_event(&WindowEvent::MouseWheel {
                device_id: DeviceId::dummy(),
                delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, vertical)),
                phase: TouchPhase::Moved,
            })?;
            let replies = adapter.emit_frame(&tree, &layout, &mut input)?;
            let wheel = replies.last().unwrap();
            assert_eq!(wheel.target(), Some(target));
            assert_eq!(wheel.actions(), &[UiAction::Scrolled(target)]);
            assert_eq!(input.scroll_offset(LIST), inside);
            assert_eq!(input.scroll_offset(panel), outside);
        }
        Ok(())
    }

    #[test]
    fn winit_scroll_keeps_the_focused_record_through_reflow_and_tab_changes() {
        let mut demo = Demo::new(Size::new(1400, 980)).unwrap();
        click(&mut demo, PALETTE);
        let p = center(&demo, LIST);
        cursor(&mut demo, p);
        demo.event(&WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -2_200_000.0)),
            phase: TouchPhase::Moved,
        })
        .unwrap();
        assert_eq!(demo.view.active().input().scroll_offset(LIST), 2_200_000);
        assert!(demo.view.active().layout().paint_order().len() < 90);
        click(&mut demo, swatch_id(50_018));
        assert_eq!(demo.view.model().selected, 50_018);
        resize(&mut demo, NARROW);
        let layer = demo.view.active();
        assert!(layer.layout().paint_order().len() < 32);
        assert_eq!(layer.input().focused(), Some(swatch_id(50_018)));
        assert_eq!(
            layer.visible_bounds(swatch_id(50_018)).unwrap().size.height,
            44
        );
        assert_eq!(layer.visible_bounds(LIST).unwrap().size.height, 110);
        demo.shortcut(&Key::Named(NamedKey::ArrowDown)).unwrap();
        key(&mut demo, KeyCode::Enter);
        assert_eq!(demo.view.model().selected, 50_019);
        let offset = demo.view.active().input().scroll_offset(LIST);
        resize(&mut demo, Size::new(0, 0));
        key(&mut demo, KeyCode::Enter);
        resize(&mut demo, NARROW);
        assert_eq!(
            demo.view.active().input().focused(),
            Some(swatch_id(50_019))
        );
        assert_eq!(demo.view.active().input().scroll_offset(LIST), offset);
        click(&mut demo, FIELD);
        assert!(demo.view.active().layout().bounds(LIST).is_none());
        click(&mut demo, PALETTE);
        assert_eq!(demo.view.active().input().scroll_offset(LIST), offset);
        click(&mut demo, SETTINGS);
        resize(&mut demo, WIDE);
        assert_eq!(demo.view.open_menu(), None);
        assert_eq!(demo.view.active().input().focused(), Some(SETTINGS));
        assert_eq!(demo.view.active().input().scroll_offset(LIST), offset);
        assert_eq!(demo.view.model().selected, 50_019);
    }

    #[test]
    fn palette_keys_jump_to_ends_and_wheel_position_wins_over_hidden_focus() {
        let mut demo = Demo::new(WIDE).unwrap();
        click(&mut demo, PALETTE);
        demo.shortcut(&Key::Named(NamedKey::ArrowDown)).unwrap();
        assert_eq!(demo.view.active().input().focused(), Some(swatch_id(0)));
        demo.shortcut(&Key::Named(NamedKey::End)).unwrap();
        key(&mut demo, KeyCode::Enter);
        assert_eq!(demo.view.model().selected, PALETTE_LEN - 1);
        let revision = demo.view.revision();
        demo.shortcut(&Key::Named(NamedKey::ArrowDown)).unwrap();
        assert_eq!(demo.view.revision(), revision);
        demo.shortcut(&Key::Named(NamedKey::Home)).unwrap();
        assert_eq!(demo.view.active().input().scroll_offset(LIST), 0);
        let point = center(&demo, LIST);
        cursor(&mut demo, point);
        let _ = demo
            .adapter
            .handle_mouse_wheel(MouseScrollDelta::LineDelta(0.0, -1000.0));
        demo.flush().unwrap();
        resize(&mut demo, NARROW);
        assert_eq!(demo.view.active().input().scroll_offset(LIST), 24_000);
        key(&mut demo, KeyCode::Enter);
        assert_eq!(demo.view.model().selected, PALETTE_LEN - 1);
    }

    #[test]
    fn resize_and_outside_clicks_never_activate_a_hidden_control() {
        let mut demo = Demo::new(WIDE).unwrap();
        for size in [NARROW, Size::new(280, 500), WIDE, Size::new(1400, 980)] {
            resize(&mut demo, size);
            let revision = demo.view.revision();
            let x = size.width as i32;
            let y = size.height as i32;
            for p in [Point::new(-1, 25), Point::new(x, 25), Point::new(24, y)] {
                click_at(&mut demo, p);
            }
            assert_eq!(demo.view.revision(), revision);
            let layer = demo.view.active();
            for id in [FIELD, PALETTE, SETTINGS, BOARD, GRID, SNAP] {
                assert!(layer.visible_bounds(id).is_some());
                assert_eq!(layer.visible_bounds(id), layer.layout().bounds(id));
            }
            let mut scene = demo.view.model().clone();
            scene.offset = Point::new(i32::MAX, i32::MIN);
            let draw = rectangles(layer, &mut painters(&scene)).unwrap();
            let board = layer.visible_bounds(BOARD).unwrap();
            for item in draw.rectangles() {
                let area = if item.widget == BOARD {
                    board
                } else {
                    rect(0, 0, size.width, size.height)
                };
                assert!(area.contains(item.bounds.origin));
                assert!(area.contains(Point::new(
                    item.bounds.origin.x + item.bounds.size.width as i32 - 1,
                    item.bounds.origin.y + item.bounds.size.height as i32 - 1,
                )));
            }
        }
        click(&mut demo, SETTINGS);
        resize(&mut demo, Size::new(0, 0));
        key(&mut demo, KeyCode::Space);
        click_at(&mut demo, Point::new(16, 16));
        assert!(demo.view.open_menu().is_none());
        resize(&mut demo, WIDE);
        assert_eq!(demo.view.model(), &Scene::default());
    }

    fn check_rows(demo: &Demo, first: usize, current: usize, within: u32) {
        let layer = demo.view.active();
        let model = demo.view.model();
        let rows = layer.visible_list_rows(LIST).collect::<Vec<_>>();
        let mut visible = layer
            .layout()
            .focus_order()
            .filter(|&id| swatch_index(id).is_some() && layer.visible_bounds(id).is_some());
        assert_eq!(rows[0].id, swatch_id(first));
        assert_eq!(rows[0].bounds.size.height, model.row_height.get() - within);
        assert_eq!(layer.input().focused(), Some(swatch_id(current)));
        assert_eq!(rows.iter().filter(|r| r.focused).count(), 1);
        for row in rows {
            assert_eq!(visible.next(), Some(row.id));
            assert_eq!(row.count, model.swatches.keys.len());
            assert_eq!(row.id, model.swatches.keys.as_slice()[row.index]);
            assert_eq!(row.focused, row.id == swatch_id(current));
            let mut stack = vec![layer.tree().root()];
            let control = loop {
                let widget = stack.pop().unwrap();
                if widget.id() == row.id {
                    break widget;
                }
                stack.extend(widget.children());
            };
            assert!(control.enabled());
            assert_eq!(
                control.kind(),
                &yuyib_ui::WidgetKind::Button(format!(
                    "Образец {}",
                    swatch_index(row.id).unwrap() + 1
                ))
            );
        }
        assert!(visible.next().is_none());
        assert!(layer.layout().paint_order().len() <= 24);
    }

    fn reorder_palette(
        demo: &mut Demo,
        mut inspect: impl FnMut(&Demo) -> Result<(), Failure>,
    ) -> Result<(), Failure> {
        demo.view.dispatch(Edit::Palette(true))?;
        let p = center(demo, LIST);
        cursor(demo, p);
        demo.event(&WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta: MouseScrollDelta::PixelDelta(PhysicalPosition::new(0.0, -2_200_013.0)),
            phase: TouchPhase::Moved,
        })?;
        click(demo, swatch_id(50_001));
        demo.event(&WindowEvent::CursorLeft {
            device_id: DeviceId::dummy(),
        })?;
        check_rows(demo, 50_000, 50_001, 13);
        inspect(demo)?;
        assert!(demo.shortcut(&Key::Named(NamedKey::F2))?);
        check_rows(demo, 50_002, 50_001, 13);
        inspect(demo)?;
        assert!(demo.shortcut(&Key::Named(NamedKey::F3))?);
        check_rows(demo, 50_002, 50_000, 13);
        assert_eq!(demo.view.model().swatches.keys.len(), 50_000);
        inspect(demo)?;
        assert!(demo.scale_changed(1.25)?);
        check_rows(demo, 50_002, 50_000, 16);
        inspect(demo)?;
        assert!(demo.scale_changed(1.0)?);
        check_rows(demo, 50_002, 50_000, 13);
        assert_eq!(demo.view.model().selected, 50_001);
        // На странице помещается 2 или 10 целых шагов. Фильтр пропускает каждый второй ID.
        let rows = if demo.view.size() == NARROW { 2 } else { 10 };
        assert!(demo.shortcut(&Key::Named(NamedKey::PageDown))?);
        check_rows(demo, 50_002 - 2 * rows, 50_000 - 2 * rows, 13);
        inspect(demo)?;
        assert!(demo.shortcut(&Key::Named(NamedKey::PageUp))?);
        check_rows(demo, 50_002, 50_000, 13);
        inspect(demo)?;
        assert!(!demo.shortcut(&Key::Named(NamedKey::F6))?);
        check_rows(demo, 50_002, 50_000, 13);
        assert!(demo.shortcut(&Key::Named(NamedKey::F3))?);
        assert!(demo.shortcut(&Key::Named(NamedKey::End))?);
        let selected = swatch_id(50_001);
        assert_eq!(demo.view.active().layout().bounds(selected), None);
        let revision = demo.view.revision();
        assert!(demo.shortcut(&Key::Named(NamedKey::F6))?);
        assert_eq!(demo.view.revision(), revision + 1);
        check_rows(demo, 50_001, 50_001, 0);
        inspect(demo)?;
        assert!(demo.shortcut(&Key::Named(NamedKey::F3))?);
        assert_eq!(demo.view.model().selected, 50_001);
        assert!(demo.shortcut(&Key::Named(NamedKey::ArrowDown))?);
        key(demo, KeyCode::Enter);
        assert_eq!(demo.view.model().selected, 49_998);
        Ok(())
    }

    #[test]
    fn winit_keyed_rows_keep_accessible_buttons_focus_and_dpi() -> Result<(), Failure> {
        for size in [NARROW, WIDE] {
            let mut demo = Demo::new(size)?;
            reorder_palette(&mut demo, |_| Ok(()))?;
            let revision = demo.view.revision();
            for invalid in [0.0, -1.0, f64::NAN, f64::INFINITY, 1.0e12] {
                assert!(demo.scale_changed(invalid).is_err());
                assert_eq!(demo.view.revision(), revision);
            }
            click(&mut demo, SETTINGS);
            assert!(demo.view.active().visible_list_rows(LIST).next().is_none());
            let before = demo.view.active().input().clone();
            assert!(!demo.view.focus_list_row(LIST, swatch_id(49_998))?);
            for command in [NamedKey::PageUp, NamedKey::PageDown, NamedKey::F6] {
                assert!(!demo.shortcut(&Key::Named(command))?);
                assert_eq!(demo.view.active().input(), &before);
            }
            assert!(!demo.shortcut(&Key::Named(NamedKey::F3))?);
            assert!(demo.view.model().swatches.filtered);
        }
        Ok(())
    }

    #[test]
    fn swatch_scale_rounds_half_pixels_and_rejects_overflow_atomically() -> Result<(), Failure> {
        let mut demo = Demo::new(NARROW)?;
        let unit = f64::from(SWATCH_HEIGHT);
        let max_height = u32::try_from(i32::MAX)? / u32::try_from(PALETTE_LEN)?;
        for (physical, expected) in [(0.5, 1), (44.5, 45), (f64::from(max_height), max_height)] {
            assert!(demo.scale_changed(physical / unit)?);
            assert_eq!(demo.view.model().row_height.get(), expected);
        }
        let revision = demo.view.revision();
        for physical in [0.49, f64::from(max_height + 1), f64::MAX] {
            let err = demo.scale_changed(physical / unit).unwrap_err();
            assert_eq!(
                err.downcast_ref::<UiError>(),
                Some(&UiError::CoordinateOverflow)
            );
            assert_eq!(demo.view.revision(), revision);
            assert_eq!(demo.view.model().row_height.get(), max_height);
        }
        Ok(())
    }

    #[test]
    fn swatch_bounds_keep_signed_origins_and_reject_overflow() {
        assert_eq!(
            swatch_bounds(rect(-8, -20, 200, 55)),
            Ok(rect(0, -7, 28, 28))
        );
        assert_eq!(swatch_bounds(rect(0, 0, 200, 1)), Ok(rect(8, 0, 28, 28)));
        assert_eq!(
            swatch_bounds(rect(i32::MAX - 8, 14, 200, u32::MAX)),
            Ok(rect(i32::MAX, i32::MAX, 28, 28))
        );
        for area in [rect(i32::MAX - 7, 0, 200, 44), rect(0, 15, 200, u32::MAX)] {
            assert_eq!(swatch_bounds(area), Err(UiError::CoordinateOverflow));
        }
    }

    fn verify_chips(demo: &Demo, frame: &yuyib_render::CapturedFrameRgba8) {
        let layer = demo.view.active();
        for row in layer.visible_list_rows(LIST) {
            let area = layer.layout().bounds(row.id).unwrap();
            let top = area.origin.y + (area.size.height as i32 - 28) / 2;
            let color = swatch(swatch_index(row.id).unwrap());
            for y in row.bounds.origin.y..row.bounds.origin.y + row.bounds.size.height as i32 {
                for x in area.origin.x + 8..area.origin.x + 36 {
                    let i = (y as usize * frame.width() as usize + x as usize) * 4;
                    let pixel = &frame.pixels()[i..i + 3];
                    let expected_color = (top..top + 28).contains(&y);
                    assert_eq!(
                        pixel == [color.red, color.green, color.blue],
                        expected_color
                    );
                }
            }
        }
    }

    #[test]
    #[ignore = "requires Vulkan and Windows Segoe UI"]
    fn gpu_keyed_rows_vulkan() -> Result<(), Failure> {
        check_gpu_list(yuyib_render::OffscreenBackend::Vulkan)
    }

    #[test]
    #[ignore = "requires DX12 and Windows Segoe UI"]
    fn gpu_keyed_rows_dx12() -> Result<(), Failure> {
        check_gpu_list(yuyib_render::OffscreenBackend::Dx12)
    }

    // Выбор конкретного бэкенда доступен только у асинхронного конструктора.
    fn list_target(
        backend: yuyib_render::OffscreenBackend,
    ) -> Result<yuyib_render::OffscreenRenderer, Failure> {
        use std::{
            pin::pin,
            sync::Arc,
            task::{Context, Poll, Wake, Waker},
            thread,
        };
        use yuyib_render::{GpuTimingMode, OffscreenRenderer};

        struct Notify(thread::Thread);
        impl Wake for Notify {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Notify(thread::current())));
        let mut context = Context::from_waker(&waker);
        let mut init = pin!(OffscreenRenderer::new_async_with_backend(
            NARROW.width,
            NARROW.height,
            GpuTimingMode::Disabled,
            backend,
        ));
        loop {
            match init.as_mut().poll(&mut context) {
                Poll::Ready(result) => return Ok(result?),
                Poll::Pending => thread::park(),
            }
        }
    }

    fn check_gpu_list(backend: yuyib_render::OffscreenBackend) -> Result<(), Failure> {
        use yuyib_render::{CapturedFrameRgba8, ClearColor};
        let mut demo = Demo::new(NARROW)?;
        let mut target = list_target(backend)?;
        let mut captions = system_captions()?;
        let mut gpu = None;
        for size in [NARROW, WIDE] {
            target.resize(size.width, size.height)?;
            resize(&mut demo, size);
            let mut reference: Option<CapturedFrameRgba8> = None;
            reorder_palette(&mut demo, |demo| {
                captions.prepare(&demo.view)?;
                let clear = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
                let image = target.render_and_capture_rgba8(clear, |frame| {
                    let renderer = gpu.get_or_insert_with(|| Gpu::new(frame, &captions).unwrap());
                    renderer.render(frame, &demo.view, &captions).unwrap();
                })?;
                assert_eq!((image.width(), image.height()), (size.width, size.height));
                verify_chips(demo, &image);
                let list = demo.view.active().visible_bounds(LIST).unwrap();
                // За краями списка смена порядка и шага строк не меняет ни один канал.
                if let Some(before) = &reference {
                    let original = before.pixels().as_chunks::<4>().0;
                    let current = image.pixels().as_chunks::<4>().0;
                    for (i, (a, b)) in original.iter().zip(current).enumerate() {
                        if a != b {
                            let x = i % size.width as usize;
                            let y = i / size.width as usize;
                            assert!(
                                list.contains(Point::new(x as i32, y as i32)),
                                "pixel {x},{y}"
                            );
                        }
                    }
                } else {
                    reference = Some(image);
                }
                Ok(())
            })?;
            for key in [NamedKey::F3, NamedKey::F2, NamedKey::Home] {
                assert!(demo.shortcut(&Key::Named(key))?);
            }
            assert_eq!(demo.view.active().input().scroll_offset(LIST), 0);
        }
        Ok(())
    }

    #[test]
    #[ignore = "requires a Vulkan or DX12 adapter and Windows Segoe UI"]
    fn offscreen_gpu_paints_tab_text_menu_and_selected_swatch() -> Result<(), Failure> {
        use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer};

        fn pixels(frame: &CapturedFrameRgba8, area: Rect) -> impl Iterator<Item = &[u8; 4]> {
            frame
                .pixels()
                .chunks_exact(frame.width() as usize * 4)
                .skip(area.origin.y as usize)
                .take(area.size.height as usize)
                .flat_map(move |row| {
                    row.as_chunks::<4>()
                        .0
                        .iter()
                        .skip(area.origin.x as usize)
                        .take(area.size.width as usize)
                })
        }

        fn check_label(frame: &CapturedFrameRgba8, area: Rect) {
            let inside = rect(
                area.origin.x + 4,
                area.origin.y + 4,
                area.size.width - 8,
                area.size.height - 8,
            );
            let white = pixels(frame, inside)
                .filter(|pixel| pixel[..3].iter().all(|c| *c > 230))
                .count();
            assert!(white > 12, "missing label at {area:?}");
        }

        for size in [NARROW, WIDE] {
            let mut demo = Demo::new(size)?;
            let mut target = OffscreenRenderer::new(size.width, size.height)?;
            let mut captions = system_captions()?;
            let mut gpu = None;
            let mut frame = |demo: &Demo| -> Result<CapturedFrameRgba8, Failure> {
                captions.prepare(&demo.view)?;
                let clear = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
                Ok(target.render_and_capture_rgba8(clear, |frame| {
                    let renderer = gpu.get_or_insert_with(|| Gpu::new(frame, &captions).unwrap());
                    renderer.render(frame, &demo.view, &captions).unwrap();
                })?)
            };
            let field = frame(&demo)?;
            check_label(&field, demo.view.active().visible_bounds(FIELD).unwrap());
            let trigger = demo.view.active().visible_bounds(SETTINGS).unwrap();
            let arrow = rect(
                trigger.origin.x + trigger.size.width as i32 - 32,
                trigger.origin.y + 16,
                18,
                12,
            );
            let arrow_pixels = |image: &CapturedFrameRgba8| {
                pixels(image, arrow)
                    .filter(|p| p[..3] == [INDICATOR.red, INDICATOR.green, INDICATOR.blue])
                    .count()
            };
            assert_eq!(arrow_pixels(&field), 42);
            click(&mut demo, PALETTE);
            click(&mut demo, swatch_id(1));
            let palette = frame(&demo)?;
            let label = swatch_id(1);
            check_label(&palette, demo.view.active().visible_bounds(label).unwrap());
            let swatch = swatch(1);
            let board = demo.view.active().visible_bounds(BOARD).unwrap();
            let sprite_pixels = |image: &CapturedFrameRgba8| {
                pixels(image, board)
                    .filter(|p| p[..3] == [swatch.red, swatch.green, swatch.blue])
                    .count()
            };
            assert_eq!(sprite_pixels(&field), 0);
            let cells = FOX
                .iter()
                .flat_map(|row| row.iter())
                .filter(|&&c| c == b'o')
                .count();
            assert_eq!(
                sprite_pixels(&palette),
                cells * pixel_size(board.size).pow(2) as usize
            );
            click(&mut demo, SETTINGS);
            let popup = frame(&demo)?;
            assert_eq!(arrow_pixels(&popup), 42);
            assert!(pixels(&field, arrow).ne(pixels(&popup, arrow)));
            let item = SETTINGS.child("64");
            let area = demo.view.active().visible_bounds(item).unwrap();
            check_label(&popup, area);
            assert!(pixels(&palette, area).ne(pixels(&popup, area)));
            click(&mut demo, item);
            assert_eq!(demo.view.model().step, 64);
            let closed = frame(&demo)?;
            assert_eq!(sprite_pixels(&closed), sprite_pixels(&palette));
            check_label(
                &closed,
                demo.view.active().visible_bounds(SETTINGS).unwrap(),
            );
        }
        Ok(())
    }
}
