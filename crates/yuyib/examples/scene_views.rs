//! View a TMX or a self-contained map pack as a 2D plan and a 3D blockout.

#![forbid(unsafe_code)]

#[path = "scene_views/map.rs"]
mod map;
#[path = "scene_views/pack.rs"]
mod pack;
#[path = "scene_views/route.rs"]
mod route;
#[cfg(test)]
#[path = "scene_views/tests.rs"]
mod tests;

use std::{cell::Cell, env, error::Error, fs::File, io::Write, path::PathBuf, rc::Rc};
use yuyib::{
    app::{RenderLoop, ViewHandle, ViewLayers, ViewLayout, ViewRect},
    ecs::prelude::{ViewMask, World},
    game::Game,
    image::encode_png_rgba8,
    platform::{
        WindowConfig,
        winit::{
            event::{ElementState, MouseButton, WindowEvent},
            keyboard::{KeyCode, PhysicalKey},
        },
    },
    render::{ClearColor, OffscreenRenderer, RenderViewport},
    render_2d::Camera2d,
    render_3d::{Camera3d, Game3dScene, Game3dSceneConfig},
    views::{SceneView2d, SceneView3d},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WIDTH: u32 = 1360;
const HEIGHT: u32 = 820;
const CLEAR: ClearColor = ClearColor::linear(0.009, 0.016, 0.027, 1.0);
const HELP: &str =
    "scene_views [map.tmx|map.ypack] [--mode split|2d|3d] [--route x,y x,y] [--headless] [--output new.png]
scene_views [map.tmx] --pack new.ypack
Tab cycles views, Left/Right orbit, Up/Down zoom, click the plan to focus, Home resets, Esc exits.";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Split,
    Plan,
    Volume,
}

impl Mode {
    fn next(self) -> Self {
        match self {
            Self::Split => Self::Volume,
            Self::Volume => Self::Plan,
            Self::Plan => Self::Split,
        }
    }
}

#[derive(Clone, Copy)]
struct Orbit {
    center: [f32; 2],
    angle: f32,
    zoom: f32,
}

impl Orbit {
    fn initial(size: [f32; 2]) -> Self {
        Self {
            center: size.map(|n| n * 0.5),
            angle: 0.49,
            zoom: 1.0,
        }
    }

    fn camera(self, size: [f32; 2], vp: RenderViewport) -> Camera3d {
        let (s, c) = self.angle.sin_cos();
        let (rise, run) = 0.78_f32.sin_cos();
        let fov = 0.68;
        let v = (0.5_f32 * fov).tan() * 0.91;
        let h = v * vp.width() as f32 / vp.height() as f32;
        // Solve the four frustum inequalities at all corners of the blockout.
        let mut fit = 0.0_f32;
        for x in [-1.0, 1.0] {
            for z in [-1.0, 1.0] {
                let x = x * (size[0] * 0.5 + 0.15);
                let z = z * (size[1] * 0.5 + 0.15);
                let forward = x * s + z * c;
                let right = x * c - z * s;
                for y in [-1.12, 1.32] {
                    let up = y * run - forward * rise;
                    let depth = forward * run + y * rise;
                    fit = fit.max(depth + (right.abs() / h).max(up.abs() / v));
                }
            }
        }
        let distance = (fit / self.zoom).max(3.0);
        let [x, z] = self.center;
        Camera3d::new(
            [
                x + distance * s * run,
                0.5 + distance * rise,
                z + distance * c * run,
            ],
            [x, 0.5, z],
            [0.0, 1.0, 0.0],
            fov,
            (distance * 0.001).min(1.0),
            distance + 500.0,
        )
    }
}

fn plan_camera([w, h]: [f32; 2], view: RenderViewport) -> Camera2d {
    let zoom = (view.width() as f32 / w).min(view.height() as f32 / h);
    Camera2d::new([w / 2.0, h / 2.0], zoom * 0.92)
}

struct Controls {
    layout: ViewLayout,
    plan: ViewHandle,
    volume: ViewHandle,
    split: [ViewRect; 2],
    orbit: Rc<Cell<Orbit>>,
    mode: Mode,
    size: [f32; 2],
}

impl Controls {
    fn show(&mut self, mode: Mode) {
        self.mode = mode;
        self.volume.set_visible(mode != Mode::Plan);
        self.plan.set_visible(mode != Mode::Volume);
        let [left, right] = if mode == Mode::Split {
            self.split
        } else {
            [ViewRect::FULL; 2]
        };
        self.volume.set_rect(left);
        self.plan.set_rect(right);
    }

    fn focus(&mut self, parent: RenderViewport, cursor: [f64; 2]) -> Option<()> {
        let (handle, local) = self.layout.hit_test(parent, cursor)?;
        if handle.name() != self.plan.name() {
            return None;
        }
        let view = handle.viewport(parent)?;
        let point = plan_camera(self.size, view)
            .screen_to_world(local.map(|v| v as f32), [view.width(), view.height()])
            .ok()?;
        if point
            .iter()
            .zip(self.size)
            .any(|(&n, max)| !(0.0..max).contains(&n))
        {
            return None;
        }
        self.orbit.set(Orbit {
            center: point,
            zoom: 2.4,
            ..self.orbit.get()
        });
        if self.mode == Mode::Plan {
            self.show(Mode::Split);
        }
        Some(())
    }

    fn key(&mut self, key: KeyCode) -> bool {
        let mut orbit = self.orbit.get();
        match key {
            KeyCode::Tab => self.show(self.mode.next()),
            KeyCode::Home => orbit = Orbit::initial(self.size),
            KeyCode::ArrowLeft => orbit.angle -= 0.15,
            KeyCode::ArrowRight => orbit.angle += 0.15,
            KeyCode::ArrowUp => orbit.zoom = (orbit.zoom * 1.15).min(8.0),
            KeyCode::ArrowDown => orbit.zoom = (orbit.zoom / 1.15).max(0.6),
            _ => return false,
        }
        self.orbit.set(orbit);
        true
    }
}

struct Preview {
    world: World,
    layers: ViewLayers<World>,
    controls: Controls,
}

impl Preview {
    fn new(map: map::Map, mode: Mode) -> Result<Self> {
        let map::Map {
            world,
            scene,
            models,
            size,
        } = map;
        let mut layers = ViewLayers::default();
        let split = [
            ViewRect::from_edges(0, 0, 6300, 10_000)?,
            ViewRect::from_edges(6300, 0, 10_000, 10_000)?,
        ];
        let orbit = Rc::new(Cell::new(Orbit::initial(size)));
        let camera = Rc::clone(&orbit);
        let scene3d = Game3dScene::new(".", Game3dSceneConfig::new(map::MAX_MODELS)?)?
            .with_view_mask(ViewMask::BASE);
        let volume = layers.add(
            "volume",
            split[0],
            SceneView3d::new(scene3d, models)
                .with_camera(move |_, vp| camera.get().camera(size, vp)),
        )?;
        let plan = layers.add(
            "plan",
            split[1],
            SceneView2d::new(scene).with_camera(move |_, vp| plan_camera(size, vp)),
        )?;
        let mut controls = Controls {
            layout: layers.layout().clone(),
            plan,
            volume,
            split,
            orbit,
            mode,
            size,
        };
        controls.show(mode);
        Ok(Self {
            world,
            layers,
            controls,
        })
    }

    fn capture(&mut self, target: &mut OffscreenRenderer) -> Result<Vec<u8>> {
        let mut draw = Ok(());
        let image = target.render_and_capture_rgba8(CLEAR, |frame| {
            draw = self
                .layers
                .prepare(&mut self.world, frame.viewport())
                .and_then(|()| self.layers.draw(frame));
        })?;
        draw?;
        Ok(image.pixels().to_vec())
    }

    fn run(self) -> Result<()> {
        let mut controls = self.controls;
        let mut pointer = None;
        let parent = Rc::new(Cell::new(None));
        let displayed = Rc::clone(&parent);
        Game::new().world(self.world).view_layers(self.layers)
            .render_loop(RenderLoop::OnDemand)
            .window(WindowConfig {
                title: "Yuyib   2D / 3D     Tab   смена вида     Стрелки   поворот и масштаб     Клик по плану   приблизить     Home   сброс".into(),
                width: WIDTH, height: HEIGHT, ..Default::default()
            }).clear_color(CLEAR)
            .on_render(move |frame| displayed.set(Some(frame.viewport())))
            .on_window_event(move |event, ctx| {
                match event {
                    WindowEvent::CursorMoved { position, .. } => pointer = Some([position.x, position.y]),
                    WindowEvent::CursorLeft { .. } | WindowEvent::Focused(false) => pointer = None,
                    WindowEvent::Resized(_) => parent.set(None),
                    WindowEvent::MouseInput { state: ElementState::Pressed, button: MouseButton::Left, .. } => {
                        if let Some((view, point)) = parent.get().zip(pointer)
                            && controls.focus(view, point).is_some() {
                            ctx.request_redraw();
                        }
                    }
                    WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                        if let PhysicalKey::Code(code) = event.physical_key {
                            if code == KeyCode::Escape {
                                ctx.request_exit();
                            } else if (code != KeyCode::Tab || !event.repeat) && controls.key(code) {
                                ctx.request_redraw();
                            }
                        }
                    }
                    _ => {}
                }
            }).run()?;
        Ok(())
    }
}

fn sample() -> Result<PathBuf> {
    let packaged = env::current_exe()?
        .with_file_name("examples")
        .join("survey.tmx");
    if packaged.is_file() {
        return Ok(packaged);
    }
    let source = PathBuf::from("tools/maps/examples/survey.tmx");
    if source.is_file() {
        return Ok(source);
    }
    Err("supply a TMX path or put survey.tmx in examples next to the executable".into())
}

// The offscreen target stores linear UNORM. Match the window's sRGB output
// without applying the transfer function to the alpha channel.
fn display_pixels(pixels: &mut [u8]) {
    let table: [u8; 256] = std::array::from_fn(|i| {
        let linear = i as f32 / 255.0;
        let srgb = if linear <= 0.003_130_8 {
            linear * 12.92
        } else {
            1.055 * linear.powf(1.0 / 2.4) - 0.055
        };
        (srgb * 255.0).round() as u8
    });
    for pixel in pixels.as_chunks_mut::<4>().0 {
        for value in &mut pixel[..3] {
            *value = table[usize::from(*value)];
        }
    }
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let mut input = None;
    let mut output = None;
    let mut headless = false;
    let mut mode = None;
    let mut package = None;
    let mut route = None;
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return Ok(());
        } else if arg == "--route" && route.is_none() {
            route = Some(route::Query::parse(&mut args)?);
        } else if arg == "--pack" && package.is_none() {
            package = Some(PathBuf::from(args.next().ok_or(HELP)?));
        } else if arg == "--mode" && mode.is_none() {
            mode = Some(match args.next().as_deref().and_then(|v| v.to_str()) {
                Some("split") => Mode::Split,
                Some("3d") => Mode::Volume,
                Some("2d") => Mode::Plan,
                _ => return Err(HELP.into()),
            });
        } else if arg == "--output" && output.is_none() {
            let path = PathBuf::from(args.next().ok_or(HELP)?);
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                return Err("output must be a new PNG file".into());
            }
            output = Some(path);
            headless = true;
        } else if arg == "--headless" {
            headless = true;
        } else if input.is_none() && !arg.to_string_lossy().starts_with('-') {
            input = Some(PathBuf::from(arg));
        } else {
            return Err(HELP.into());
        }
    }
    let path = match input {
        Some(path) => path,
        None => sample()?,
    };
    if let Some(output) = package {
        if headless || mode.is_some() || route.is_some() {
            return Err(HELP.into());
        }
        let length = pack::publish(&path, &output)?;
        println!("Packed {} bytes into {}", length, output.display());
        return Ok(());
    }
    let mut preview = Preview::new(map::Map::load(&path, route)?, mode.unwrap_or(Mode::Split))?;
    if !headless {
        return preview.run();
    }
    let mut pixels = preview.capture(&mut OffscreenRenderer::new(WIDTH, HEIGHT)?)?;
    if let Some(output) = output {
        display_pixels(&mut pixels);
        let png = encode_png_rgba8(WIDTH, HEIGHT, &pixels)?;
        File::create_new(output)?.write_all(&png)?;
    }
    println!("Rendered {} at {WIDTH}x{HEIGHT}", path.display());
    Ok(())
}
