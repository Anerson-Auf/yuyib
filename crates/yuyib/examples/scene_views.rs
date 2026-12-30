//! Inspect a TMX, a cooked pack or several linked floors as a 2D plan and a 3D blockout.

#![forbid(unsafe_code)]

#[path = "scene_views/floor.rs"]
mod floor;
#[path = "scene_views/map.rs"]
mod map;
#[path = "scene_views/navigation.rs"]
mod navigation;
#[path = "scene_views/pack.rs"]
mod pack;
#[path = "scene_views/route.rs"]
mod route;
#[path = "scene_views/selection.rs"]
mod selection;
#[cfg(test)]
#[path = "scene_views/tests.rs"]
mod tests;
#[path = "scene_views/world_file.rs"]
mod world_file;
#[path = "scene_views/world_views.rs"]
mod world_views;

use std::{cell::Cell, env, error::Error, fs::File, io::Write, path::PathBuf, rc::Rc};
use yuyib::{
    app::{RenderLoop, ViewHandle, ViewLayers, ViewLayout, ViewRect},
    ecs::prelude::{ViewMask, World},
    game::Game,
    image::encode_png_rgba8,
    platform::{
        WindowConfig,
        winit::{
            event::{MouseButton, WindowEvent},
            keyboard::KeyCode,
        },
    },
    profile_2d::{
        MapCamera2d, WorldBounds2d,
        world_file::{Address, MAX_BLOCKS},
    },
    render::{ClearColor, OffscreenRenderer, RenderViewport},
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
scene_views <levels.yworld|world.zip> [--level id|--step n] [--block id x,y]... [--mode split|2d|3d] [--headless] [--output new.png]
ZIP support requires the world-bundle feature.
Without a path, use bundled examples/levels.yworld when present.
--pack and --route use examples/survey.tmx by default.
PageUp/PageDown change floors. Click a blue exit in either view and press Enter.
Purple tiles mark arrivals without a return link.
--block temporarily closes a walkable cell. A red marker shows the closure in both views.
Space/Backspace inspect route steps in either direction. --step 0 starts at the first cell.
Tab cycles views, Home resets both cameras, Esc exits. Scroll over a view to zoom.
2D: right-drag or WASD to pan, +/- to zoom, left-click a point to focus 3D.
3D: click geometry to locate the tile on the plan. Left/Right orbit, Up/Down zoom.";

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

struct Controls {
    navigation: Rc<Cell<MapCamera2d>>,
    selected: Rc<Cell<Option<[u32; 2]>>>,
    boxes: selection::Boxes,
    exits: world_file::Exits,
    pointer: Option<[f64; 2]>,
    panning: bool,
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
        self.panning = false;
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
        let view = self.plan_at(parent, cursor)?;
        let point = self.navigation.get().world_at(view, cursor)?;
        let cell = point.map(|n| n as u32);
        self.selected
            .set(self.exits.contains_key(&cell).then_some(cell));
        self.orbit.set(Orbit {
            center: point,
            zoom: self.orbit.get().zoom.max(2.4),
            ..self.orbit.get()
        });
        if self.mode == Mode::Plan {
            self.show(Mode::Split);
        }
        Some(())
    }

    fn event(
        &mut self,
        parent: &Cell<Option<RenderViewport>>,
        event: &WindowEvent,
        ctx: &mut yuyib::app::WindowEventContext,
    ) {
        if matches!(
            event,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. }
        ) {
            parent.set(None);
        }
        match event {
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                if let Some(code) = navigation::command(event.physical_key, &event.logical_key) {
                    if code == KeyCode::Escape {
                        ctx.request_exit();
                    } else if (code != KeyCode::Tab || !event.repeat)
                        && (parent.get().is_some_and(|vp| self.plan_key(vp, code))
                            || self.key(code))
                    {
                        ctx.request_redraw();
                    }
                }
            }
            _ => {
                if self.pointer_event(parent.get(), event) {
                    ctx.request_redraw();
                }
            }
        }
    }

    fn key(&mut self, key: KeyCode) -> bool {
        let mut orbit = self.orbit.get();
        match key {
            KeyCode::Tab => self.show(self.mode.next()),
            KeyCode::Home => {
                self.panning = false;
                self.selected.set(None);
                let mut nav = self.navigation.get();
                nav.reset();
                self.navigation.set(nav);
                orbit = Orbit::initial(self.size);
            }
            _ if self.mode == Mode::Plan => return false,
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
    outline: selection::Outline,
}

impl Preview {
    fn new(map: map::Map, mode: Mode) -> Result<Self> {
        let map::Map {
            mut world,
            scene,
            models,
            size,
            white,
        } = map;
        let boxes = selection::Boxes::from_world(&mut world);
        let outline = selection::Outline::new(&mut world, white);
        let mut layers = ViewLayers::default();
        let split = [
            ViewRect::from_edges(0, 0, 6300, 10_000)?,
            ViewRect::from_edges(6300, 0, 10_000, 10_000)?,
        ];
        let orbit = Rc::new(Cell::new(Orbit::initial(size)));
        let camera = Rc::clone(&orbit);
        let scene3d = Game3dScene::new(".", Game3dSceneConfig::new(map::MAX_MODELS + 4)?)?
            .with_view_mask(ViewMask::BASE);
        let volume = layers.add(
            "volume",
            split[0],
            SceneView3d::new(scene3d, models)
                .with_camera(move |_, vp| camera.get().camera(size, vp)),
        )?;
        let bounds = WorldBounds2d::from_origin_size([0.0; 2], size)?;
        let navigation = Rc::new(Cell::new(MapCamera2d::new(bounds, 0.92, 32.0)?));
        let map_camera = Rc::clone(&navigation);
        let plan = layers.add(
            "plan",
            split[1],
            SceneView2d::new(scene).with_camera(move |_, vp| map_camera.get().camera(vp)),
        )?;
        let mut controls = Controls {
            navigation,
            selected: Rc::new(Cell::new(None)),
            boxes,
            exits: world_file::Exits::default(),
            pointer: None,
            panning: false,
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
            outline,
        })
    }

    fn capture(&mut self, target: &mut OffscreenRenderer) -> Result<Vec<u8>> {
        self.outline
            .sync(&mut self.world, self.controls.selected.get());
        capture_views(&mut self.layers, &mut self.world, target)
    }

    fn run(self) -> Result<()> {
        let mut controls = self.controls;
        let selected = Rc::clone(&controls.selected);
        let mut outline = self.outline;
        let parent = Rc::new(Cell::new(None));
        let displayed = Rc::clone(&parent);
        Game::new().world(self.world).view_layers(self.layers)
            .render_loop(RenderLoop::OnDemand)
            .window(WindowConfig {
                title: "Yuyib   2D / 3D     Колесо   масштаб     ПКМ   сдвиг плана     ЛКМ   показать в другом виде     Tab   вид     Home   сброс".into(),
                width: WIDTH, height: HEIGHT, ..Default::default()
            }).clear_color(CLEAR)
            .on_frame(move |frame| outline.sync(frame.world(), selected.get()))
            .on_render(move |frame| displayed.set(Some(frame.viewport())))
            .on_window_event(move |event, ctx| controls.event(&parent, event, ctx))
            .run()?;
        Ok(())
    }
}

fn capture_views<S: 'static>(
    layers: &mut ViewLayers<S>,
    source: &mut S,
    target: &mut OffscreenRenderer,
) -> Result<Vec<u8>> {
    let mut draw = Ok(());
    let image = target.render_and_capture_rgba8(CLEAR, |frame| {
        draw = layers
            .prepare(source, frame.viewport())
            .and_then(|()| layers.draw(frame));
    })?;
    draw?;
    Ok(image.pixels().to_vec())
}

fn sample(allow_world: bool) -> Result<PathBuf> {
    let dir = env::current_exe()?.with_file_name("examples");
    let levels = dir.join("levels.yworld");
    if allow_world && levels.is_file() {
        return Ok(levels);
    }
    let packaged = dir.join("survey.tmx");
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

fn block_address(args: &mut impl Iterator<Item = std::ffi::OsString>) -> Result<Address> {
    let level = args.next().ok_or(HELP)?;
    let cell = args.next().ok_or(HELP)?;
    Ok(Address::parse(
        level.to_str().ok_or(HELP)?,
        cell.to_str().ok_or(HELP)?,
    )?)
}

fn output_png(path: PathBuf) -> Result<PathBuf> {
    if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
    {
        Ok(path)
    } else {
        Err("output must be a new PNG file".into())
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
    let mut level = None;
    let mut step = None;
    let mut blocked = Vec::new();
    while let Some(arg) = args.next() {
        if arg == "--help" || arg == "-h" {
            println!("{HELP}");
            return Ok(());
        } else if arg == "--route" && route.is_none() {
            route = Some(route::Query::parse(&mut args)?);
        } else if arg == "--block" {
            if blocked.len() == MAX_BLOCKS {
                return Err("at most 256 temporary obstacles are supported".into());
            }
            blocked.push(block_address(&mut args)?);
        } else if arg == "--step" && step.is_none() && level.is_none() {
            step = Some(
                args.next()
                    .and_then(|v| v.into_string().ok())
                    .and_then(|v| v.parse::<usize>().ok())
                    .ok_or("expected a nonnegative step index")?,
            );
        } else if arg == "--level" && level.is_none() && step.is_none() {
            level = Some(args.next().and_then(|v| v.into_string().ok()).ok_or(HELP)?);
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
            output = Some(output_png(args.next().ok_or(HELP)?.into())?);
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
        None => sample(package.is_none() && route.is_none())?,
    };
    if let Some(output) = package {
        if headless
            || mode.is_some()
            || route.is_some()
            || level.is_some()
            || step.is_some()
            || !blocked.is_empty()
        {
            return Err(HELP.into());
        }
        let length = pack::publish(&path, &output)?;
        println!("Packed {} bytes into {}", length, output.display());
        return Ok(());
    }
    let mode = mode.unwrap_or(Mode::Split);
    let mut pixels = if path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("yworld") || ext.eq_ignore_ascii_case("zip"))
    {
        if route.is_some() {
            return Err("set route in the world manifest".into());
        }
        let building = world_file::load(&path, level.as_deref(), &blocked)?;
        let mut preview = world_views::WorldPreview::new(building, mode)?;
        preview.start(step)?;
        if !headless {
            return preview.run();
        }
        preview.capture(&mut OffscreenRenderer::new(WIDTH, HEIGHT)?)?
    } else {
        if level.is_some() || step.is_some() || !blocked.is_empty() {
            return Err(
                "--level, --step and --block require a .yworld manifest or world ZIP".into(),
            );
        }
        let mut preview = Preview::new(map::Map::load(&path, route)?, mode)?;
        if !headless {
            return preview.run();
        }
        preview.capture(&mut OffscreenRenderer::new(WIDTH, HEIGHT)?)?
    };
    if let Some(output) = output {
        display_pixels(&mut pixels);
        let png = encode_png_rgba8(WIDTH, HEIGHT, &pixels)?;
        File::create_new(output)?.write_all(&png)?;
    }
    println!("Rendered {} at {WIDTH}x{HEIGHT}", path.display());
    Ok(())
}
