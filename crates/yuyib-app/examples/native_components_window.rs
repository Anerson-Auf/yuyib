//! Перемещение спрайта с привязкой к сетке через нативный ввод и WGPU.
//! `cargo run -p yuyib-app --features ui-text --example native_components_window`

use std::{cell::RefCell, error::Error, path::PathBuf, rc::Rc};

use yuyib_app::{Application, ApplicationUi, NativeUiTextConfig, RenderLoop};
use yuyib_input::{UiDpiPolicy, WinitUiAdapter};
use yuyib_platform::{
    WindowConfig,
    winit::{
        event::WindowEvent,
        keyboard::{Key, NamedKey},
    },
};
use yuyib_ui::{
    Color, ColorToken, Dimension, Insets, LayoutConstraints, LayoutKind, Point, Rect, Size,
    UiBehaviorRegistry, UiCustomEvent, UiCustomPointerEventKind, Widget, WidgetId, WidgetStyle,
    components::{Component, Element, button, column, custom, row},
};
use yuyib_ui_render::{UiCustomPaintRegistry, UiPaintCanvas};
use yuyib_ui_text::FontSource;

const SURFACE: Color = Color::rgb(5, 7, 11);
const CONTROL: Color = Color::rgb(12, 16, 23);
const ACTIVE: Color = Color::rgb(12, 146, 117);
const BOARD: WidgetId = WidgetId::new(1);
const BAR_HEIGHT: u32 = 52;
const GRID_LINE: Color = Color::rgb(133, 149, 151);

#[derive(Clone, Copy, Debug)]
enum Edit {
    Grid,
    Snap,
    Step(i32),
    Reset,
}

struct Scene {
    grid: bool,
    snap: bool,
    step: i32,
    offset: Point,
    grab: Option<Point>,
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            grid: true,
            snap: true,
            step: 32,
            offset: Point::default(),
            grab: None,
        }
    }
}

impl Scene {
    fn edit(&mut self, command: Edit) {
        match command {
            Edit::Grid => self.grid = !self.grid,
            Edit::Snap => self.snap = !self.snap,
            Edit::Step(step) => self.step = step,
            Edit::Reset => *self = Self::default(),
        }
    }

    fn pointer(&mut self, event: UiCustomEvent) {
        let UiCustomEvent::Pointer(pointer) = event else {
            self.offset = Point::default();
            self.grab = None;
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
                let dx = cursor.x.saturating_sub(self.offset.x);
                let dy = cursor.y.saturating_sub(self.offset.y);
                let pixel = pixel_size(size);
                let anchor = if dx.unsigned_abs() < 10 * pixel && dy.unsigned_abs() < 9 * pixel {
                    Point::new(dx, dy)
                } else {
                    Point::default()
                };
                self.grab = Some(anchor);
                self.grab
            }
            UiCustomPointerEventKind::Move => self.grab,
            UiCustomPointerEventKind::Release => self.grab.take(),
            _ => None,
        };
        if let Some(grab) = grab {
            self.offset = Point::new(
                cursor.x.saturating_sub(grab.x),
                cursor.y.saturating_sub(grab.y),
            );
        }
    }

    fn nudge(&mut self, key: &Key) -> bool {
        let step = if self.snap { self.step } else { 1 };
        let (x, y) = match key {
            Key::Named(NamedKey::ArrowUp) => (0, -step),
            Key::Named(NamedKey::ArrowDown) => (0, step),
            Key::Named(NamedKey::ArrowLeft) => (-step, 0),
            Key::Named(NamedKey::ArrowRight) => (step, 0),
            _ => return false,
        };
        self.offset.x = self.offset.x.saturating_add(x);
        self.offset.y = self.offset.y.saturating_add(y);
        true
    }

    fn constrain(&mut self, size: Size, pixel: u32) {
        let step = if self.snap { i64::from(self.step) } else { 1 };
        let align = |value: i32, available: u32| {
            let limit = i64::from(available / 2) / step;
            let nearest = (i64::from(value).abs() + step / 2) / step;
            (i64::from(value.signum()) * nearest.min(limit) * step) as i32
        };
        self.offset.x = align(self.offset.x, size.width.saturating_sub(20 * pixel));
        self.offset.y = align(self.offset.y, size.height.saturating_sub(18 * pixel));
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

struct Choice {
    id: WidgetId,
    label: &'static str,
    command: Edit,
    width: u32,
}

impl Component<Edit> for Choice {
    fn render(self) -> Element<Edit> {
        let left = if matches!(self.command, Edit::Step(_)) {
            13
        } else {
            58
        };
        custom(self.id, LayoutKind::Row, self.command)
            .with_constraints(size(Dimension::Points(self.width), Dimension::Fill))
            .child(
                Widget::label(self.id.child("label"), self.label)
                    .with_constraints(size(Dimension::Fill, Dimension::Fill))
                    .with_style(WidgetStyle::default().with_padding(Insets {
                        left,
                        top: 12,
                        ..Insets::default()
                    })),
            )
    }
}

fn controls(scene: &Rc<RefCell<Scene>>, paint: &mut UiCustomPaintRegistry) -> Element<Edit> {
    use Dimension::{Fill, Points};
    let root = WidgetId::from_key("placement");
    let bar = |name| {
        row(root.child(name))
            .with_constraints(size(Fill, Points(BAR_HEIGHT)))
            .with_style(WidgetStyle::default().with_gap(6))
    };
    let mut choice = |name, label, command, width| {
        let id = root.child(name);
        let scene = Rc::clone(scene);
        paint.on_paint(id, move |context, canvas| {
            let scene = scene.borrow();
            let bounds = context.bounds();
            let Point { x, y } = bounds.origin;
            canvas.fill(CONTROL);
            if let Edit::Step(step) = command {
                if step == scene.step {
                    canvas.fill(Color::rgb(3, 44, 38));
                    canvas.rectangle(
                        rect(x, y + bounds.size.height as i32 - 4, bounds.size.width, 4),
                        ACTIVE,
                    );
                }
            } else {
                let on = if matches!(command, Edit::Grid) {
                    scene.grid
                } else {
                    scene.snap
                };
                let track = if on { ACTIVE } else { Color::rgb(42, 48, 58) };
                canvas.rectangle(rect(x + 12, y + 16, 36, 20), track);
                canvas.rectangle(
                    rect(x + if on { 30 } else { 14 }, y + 18, 16, 16),
                    Color::rgb(245, 248, 255),
                );
            }
        });
        Choice {
            id,
            label,
            command,
            width,
        }
    };
    let toolbar = bar("toolbar")
        .child(choice("grid", "Сетка", Edit::Grid, 132))
        .child(choice("snap", "Привязка", Edit::Snap, 170));
    let steps = bar("steps")
        .child(
            Widget::label(root.child("step"), "Шаг")
                .with_constraints(size(Points(50), Fill))
                .with_style(WidgetStyle::default().with_padding(Insets {
                    top: 12,
                    ..Insets::default()
                })),
        )
        .child(choice("fine", "16", Edit::Step(16), 52))
        .child(choice("medium", "32", Edit::Step(32), 52))
        .child(choice("coarse", "64", Edit::Step(64), 52))
        .child(Widget::spacer(root.child("gap")).with_constraints(size(Fill, Fill)))
        .child(
            button(root.child("reset"), "Сброс", Edit::Reset)
                .with_constraints(size(Points(92), Fill))
                .with_style(panel(CONTROL).with_padding(Insets {
                    left: 15,
                    top: 12,
                    ..Insets::default()
                })),
        );
    let preview = Rc::clone(scene);
    paint.on_paint(BOARD, move |context, canvas| {
        draw(&mut preview.borrow_mut(), context.bounds(), canvas);
    });
    column(root)
        .with_style(panel(SURFACE).with_padding(Insets::all(16)).with_gap(12))
        .child(toolbar)
        .child(Widget::custom(BOARD, LayoutKind::Column).with_constraints(size(Fill, Fill)))
        .child(steps)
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
    scene.constrain(bounds.size, pixel);
    let left = x + scene.offset.x - 10 * pixel as i32;
    let top = y + scene.offset.y - 9 * pixel as i32;
    for (j, row) in FOX.iter().enumerate() {
        for (i, cell) in row.iter().enumerate() {
            let color = match cell {
                b'o' => Color::rgb(250, 60, 7),
                b'r' => Color::rgb(135, 20, 3),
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

fn board_input(scene: Rc<RefCell<Scene>>) -> UiBehaviorRegistry {
    let mut behaviors = UiBehaviorRegistry::default();
    behaviors.on_event(BOARD, move |event| scene.borrow_mut().pointer(event));
    behaviors
}

fn main() -> Result<(), Box<dyn Error>> {
    let scene = Rc::new(RefCell::new(Scene::default()));
    let mut paint = UiCustomPaintRegistry::default();
    let (tree, actions) = controls(&scene, &mut paint).build()?;
    let font = PathBuf::from(std::env::var("WINDIR")?)
        .join("Fonts")
        .join("segoeui.ttf");
    let input = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels)?;
    let commands = Rc::clone(&scene);
    let ui = ApplicationUi::new(tree)
        .with_text(NativeUiTextConfig::new(FontSource::file(font)).with_metrics(22.0, 28.0))?
        .with_custom_paint(paint)
        .with_behaviors(board_input(Rc::clone(&scene)))
        .with_winit_input(input, move |response| {
            if let Some(command) = actions.resolve(response) {
                commands.borrow_mut().edit(command);
                println!("{command:?}");
            }
        });
    let mut first_frame = true;
    Application::new()
        .window(WindowConfig {
            title: "Yuyib. Перемещение спрайта мышью и стрелками".into(),
            width: 800,
            height: 560,
            ..WindowConfig::default()
        })
        .render_loop(RenderLoop::OnDemand)
        .on_window_event(move |event, context| match event {
            WindowEvent::Focused(false) | WindowEvent::CursorLeft { .. } => {
                scene.borrow_mut().grab = None
            }
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed() && scene.borrow_mut().nudge(&event.logical_key) =>
            {
                context.request_redraw()
            }
            _ => {}
        })
        .on_render(move |frame| {
            if first_frame {
                let gpu = frame.device().adapter_info();
                println!(
                    "WGPU {} {:?} {:?} {:?}",
                    gpu.name,
                    gpu.backend,
                    gpu.device_type,
                    frame.surface_size()
                );
                first_frame = false;
            }
        })
        .ui(ui)
        .run()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use yuyib_platform::winit::{
        dpi::PhysicalPosition,
        event::{ElementState, MouseButton},
        keyboard::{KeyCode, PhysicalKey},
    };
    use yuyib_ui::UiInputState;

    #[test]
    fn winit_commands_update_the_draw_list_and_keep_the_grab_point() {
        let scene = Rc::new(RefCell::new(Scene::default()));
        let mut paint = UiCustomPaintRegistry::default();
        let (tree, actions) = controls(&scene, &mut paint).build().unwrap();
        let mut ui = ApplicationUi::new(tree).with_custom_paint(paint);
        let mut input = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap();
        let mut behaviors = board_input(Rc::clone(&scene));
        let mut state = UiInputState::default();
        let size = Size::new(800, 560);
        let layout = ui.layout_for(size).unwrap().clone();
        let mut frame = |input: &mut WinitUiAdapter| {
            for event in input.emit_frame(ui.tree(), &layout, &mut state).unwrap() {
                behaviors.dispatch(&event);
                if let Some(command) = actions.resolve(&event) {
                    scene.borrow_mut().edit(command);
                }
            }
            ui.extract_draw_list(size)
                .unwrap()
                .rectangles()
                .iter()
                .filter(|rect| rect.color == GRID_LINE)
                .count()
        };
        let initial = frame(&mut input);
        assert!(initial > 0);
        let key = |input: &mut WinitUiAdapter, code| {
            let _ = input.handle_key_code(PhysicalKey::Code(code), ElementState::Pressed);
        };
        key(&mut input, KeyCode::Tab);
        key(&mut input, KeyCode::Space);
        assert_eq!(frame(&mut input), 0);
        key(&mut input, KeyCode::Enter);
        assert_eq!(frame(&mut input), initial);

        let point = |input: &mut WinitUiAdapter, x: i32, y: i32| {
            let _ = input
                .handle_cursor_position(PhysicalPosition::new(f64::from(x), f64::from(y)))
                .unwrap();
        };
        let click = |input: &mut WinitUiAdapter, name| {
            let origin = layout
                .bounds(WidgetId::from_key("placement").child(name))
                .unwrap()
                .origin;
            point(input, origin.x + 8, origin.y + 8);
            let _ = input.handle_mouse_button(ElementState::Pressed, MouseButton::Left);
            let _ = input.handle_mouse_button(ElementState::Released, MouseButton::Left);
        };
        click(&mut input, "coarse");
        let coarse = frame(&mut input);
        assert!(coarse > 0 && coarse < initial);
        assert_eq!(scene.borrow().step, 64);
        click(&mut input, "snap");
        frame(&mut input);
        assert!(!scene.borrow().snap);
        point(&mut input, 420, 270);
        let _ = input.handle_mouse_button(ElementState::Pressed, MouseButton::Left);
        frame(&mut input);
        assert_eq!(scene.borrow().offset, Point::default());
        point(&mut input, 500, 220);
        let _ = input.handle_mouse_button(ElementState::Released, MouseButton::Left);
        frame(&mut input);
        assert_eq!(scene.borrow().offset, Point::new(80, -50));
        click(&mut input, "snap");
        frame(&mut input);
        assert_eq!(scene.borrow().offset, Point::new(64, -64));
        click(&mut input, "reset");
        assert_eq!(frame(&mut input), initial);
        assert_eq!(scene.borrow().offset, Point::default());
    }

    #[test]
    fn resized_window_keeps_controls_and_sprite_on_screen() {
        let scene = Rc::new(RefCell::new(Scene::default()));
        let mut paint = UiCustomPaintRegistry::default();
        let (tree, _) = controls(&scene, &mut paint).build().unwrap();
        let mut ui = ApplicationUi::new(tree).with_custom_paint(paint);
        for size in [Size::new(1400, 980), Size::new(360, 320)] {
            scene.borrow_mut().offset = Point::new(i32::MAX, i32::MIN);
            let list = ui.extract_draw_list(size).unwrap();
            let board = ui.cached_layout().unwrap().bounds(BOARD).unwrap();
            for item in list.rectangles() {
                let area = if item.widget == BOARD {
                    board
                } else {
                    Rect {
                        origin: Point::default(),
                        size,
                    }
                };
                assert!(area.contains(item.bounds.origin));
                assert!(area.contains(Point::new(
                    item.bounds.origin.x + item.bounds.size.width as i32 - 1,
                    item.bounds.origin.y + item.bounds.size.height as i32 - 1,
                )));
            }
        }
    }
}
