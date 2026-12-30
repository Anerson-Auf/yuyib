//! TMX to GLB, production importer, static collision, bounded publication and GPU readback.
use mapkit::{Layer, Map, Output, encode_rgba, read_map, write_new};
use std::{error::Error, path::PathBuf, time::Duration};
use yuyib_physics::{Ray3d, Vec3};
use yuyib_profile_3d::{Game3dProfile, Game3dProfileConfig};
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_render_3d::{
    Camera3d, DirectionalShadowPolicy, Game3dLighting, Game3dSceneConfig, Game3dShading,
    LambertLighting3d, ModelUploadBudget3d,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WIDTH: u32 = 1920;
const HEIGHT: u32 = 1080;

fn camera(w: f32, h: f32) -> Camera3d {
    let (s, c) = 0.53_f32.sin_cos();
    let (rise, run) = 0.8_f32.sin_cos();
    let fov = 48_f32.to_radians();
    let vertical = (fov * 0.5).tan() * 0.86;
    let horizontal = vertical * WIDTH as f32 / HEIGHT as f32;
    let mut distance = 0.0_f32;
    let (mut top, mut bottom) = (f32::NEG_INFINITY, f32::INFINITY);
    // Fit all eight corners in perspective, centering the unequal near/far margins.
    for x in [-w / 2., w / 2.] {
        for z in [-h / 2., h / 2.] {
            for y in [-0.72, 0.72] {
                let along = x * s + z * c;
                let depth = along * run + y * rise;
                let up = y * run - along * rise;
                distance = distance.max(depth + (x * c - z * s).abs() / horizontal);
                top = top.max(up + vertical * depth);
                bottom = bottom.min(up - vertical * depth);
            }
        }
    }
    distance = distance.max((top - bottom) / (2. * vertical));
    let offset = (top + bottom) * 0.5;
    let x = w * 0.5 - offset * rise * s;
    let y = 0.72 + offset * run;
    let z = h * 0.5 - offset * rise * c;
    Camera3d::new(
        [
            x + distance * run * s,
            y + distance * rise,
            z + distance * run * c,
        ],
        [x, y, z],
        [0., 1., 0.],
        fov,
        0.05,
        640.,
    )
}

fn load(map: &Map, dir: &std::path::Path) -> Result<Game3dProfile> {
    let path = dir.join("plan.glb");
    map.export(Output::Glb, &path)?;
    let light =
        LambertLighting3d::artistic([-0.5, -1., -0.3], [1., 0.985, 0.96], 3.2, [0.2, 0.23, 0.27])?;
    let config = Game3dSceneConfig::default()
        .with_shading(Game3dShading::Pbr)
        .with_lighting(Game3dLighting::Fixed(light));
    let mut profile = Game3dProfile::new(Game3dProfileConfig::new(dir).with_scene(config))?;
    profile.start_gltf(&path)?;
    let loaded = profile.wait_ready(Duration::from_secs(30))?;
    let collider = loaded.collider().ok_or("Нет статической геометрии")?;
    for cell in map.cells() {
        let start = Vec3::new(cell.x as f32 + 0.5, 3., cell.y as f32 + 0.5);
        let ray = Ray3d::new(start, Vec3::new(0., -1., 0.))?;
        let hit = collider
            .mesh()
            .raycast(ray, 4.)?
            .ok_or("Пропуск в геометрии")?;
        let expected = if map.tile(Layer::Walls, cell) == Some(2) {
            1.44
        } else {
            0.
        };
        if (hit.position.y - expected).abs() > 0.001 || hit.normal.y < 0.99 {
            return Err(format!("Поверхность не совпала с картой в клетке {cell:?}").into());
        }
    }
    let (w, h) = (map.width() as f32, map.height() as f32);
    *profile.scene_mut().camera_mut() = camera(w, h);
    let span = w.max(h).max(4.);
    let shadows = DirectionalShadowPolicy::new(1024, [span * 0.3, span * 0.3, span], 0.0007, 0.)?
        .with_far_cascade([span, span, span * 1.5])?;
    profile.scene_mut().set_directional_shadow(shadows);
    println!(
        "Карта {} × {}, проверено клеток в коллайдере {}",
        map.width(),
        map.height(),
        map.width() * map.height()
    );
    Ok(profile)
}

/// Sample regions inside a lit tile, the middle corridor and a real wall shadow.
/// A shared cascade uniform used to project a second wall across the corridor.
fn check_survey_shadows(pixels: &[u8]) -> Result<()> {
    let green = |x: usize, y: usize| {
        let mut sum = 0u32;
        for row in y..y + 12 {
            for col in x..x + 16 {
                sum += u32::from(pixels[4 * (row * WIDTH as usize + col) + 1]);
            }
        }
        sum as f32 / 192.
    };
    let floor = green(1264, 701);
    let passage = green(988, 561);
    let shade = green(1390, 715);
    println!("Яркость G в линейной шкале. Пол {floor:.1}, проход {passage:.1}, тень {shade:.1}");
    if floor < 6. || passage < floor * 0.65 || shade > floor * 0.55 {
        return Err("Проверка двух каскадов теней не прошла".into());
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let map = args
        .next()
        .map(PathBuf::from)
        .map(|p| read_map(&p))
        .transpose()?
        .unwrap_or_else(Map::demo);
    let png = args.next().map(PathBuf::from);
    if args.next().is_some()
        || png.as_ref().is_some_and(|p| {
            !p.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        })
    {
        return Err("load_blockout [map.tmx] [output.png]".into());
    }
    render(&map, png)
}

fn render(map: &Map, png: Option<PathBuf>) -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut profile = load(map, dir.path())?;
    let mut gpu = OffscreenRenderer::new(WIDTH, HEIGHT)?;
    let clear = ClearColor::linear(0.009, 0.016, 0.027, 0.);
    let budget = ModelUploadBudget3d {
        maximum_primitives: 1,
        maximum_texture_slots: 1,
        ..Default::default()
    };
    for _ in 0..16 {
        let mut result = None;
        gpu.render_frame(clear, |frame| {
            result = Some(profile.prepare_for_frame(frame, budget))
        });
        let progress = result.ok_or("Кадр подготовки не получен")??;
        if !progress.ready {
            continue;
        }
        let mut draw = None;
        let frame =
            gpu.render_and_capture_rgba8(clear, |frame| draw = Some(profile.render_map(frame)))?;
        let stats = draw.ok_or("Сцена не отправлена на GPU")??;
        let pixels = frame
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count();
        if stats.visible_models == 0 || pixels == 0 {
            return Err("Пустой кадр после загрузки GLB".into());
        }
        if *map == Map::demo() {
            check_survey_shadows(frame.pixels())?;
        }
        println!(
            "Примитивов {}, текстур {}, пикселей {pixels}. {}",
            progress.completed_primitives,
            progress.completed_texture_slots,
            stats.summary_line()
        );
        if let Some(path) = png {
            let mut srgb = frame.pixels().to_vec();
            for pixel in srgb.as_chunks_mut::<4>().0 {
                for channel in &mut pixel[..3] {
                    let x = f32::from(*channel) / 255.;
                    let y = if x <= 0.0031308 {
                        12.92 * x
                    } else {
                        1.055 * x.powf(1. / 2.4) - 0.055
                    };
                    *channel = (255. * y).round() as u8;
                }
                pixel[3] = 255;
            }
            write_new(&path, &encode_rgba(WIDTH, HEIGHT, &srgb)?)?;
        }
        return Ok(());
    }
    Err("Публикация модели превысила 16 кадров".into())
}

#[test]
fn profile_collides_with_the_painted_cells_at_map_limits() -> Result<()> {
    use mapkit::Cell;

    for (width, height) in [(3, 3), (3, 128), (128, 3), (128, 128)] {
        let mut map = Map::new(width, height)?;
        for y in 0..height {
            for x in 0..width {
                if width != 3 && (x + y) % 2 == 0 {
                    map.paint(Layer::Walls, Cell::new(x, y), true);
                }
            }
        }
        let dir = tempfile::tempdir()?;
        load(&map, dir.path())?;
    }
    Ok(())
}

#[test]
fn route_steps_match_horizontal_clearance_in_the_exported_mesh() -> Result<()> {
    use mapkit::{Cell, RouteStatus};
    let c = Cell::new;
    let mut map = Map::new(9, 7)?;
    for y in 0..7 {
        map.paint(Layer::Walls, c(4, y), y != 5);
    }
    let start = c(1, 1);
    let goal = c(7, 1);
    let route = map.route(start, goal)?;
    assert_eq!(route.steps, Some(14));
    for sealed in [false, true] {
        map.paint(Layer::Walls, c(4, 5), sealed);
        let current = map.route(start, goal)?;
        assert_eq!(
            current.status,
            if sealed {
                RouteStatus::Unreachable
            } else {
                RouteStatus::Found
            }
        );
        let dir = tempfile::tempdir()?;
        let profile = load(&map, dir.path())?;
        let mesh = profile.loaded().unwrap().collider().unwrap().mesh();
        let mut blocked = Vec::new();
        for pair in route.path.windows(2) {
            let a = pair[0];
            let b = pair[1];
            let origin = Vec3::new(a.x as f32 + 0.5, 0.72, a.y as f32 + 0.5);
            let direction = Vec3::new(b.x as f32 - a.x as f32, 0., b.y as f32 - a.y as f32);
            if let Some(hit) = mesh.raycast(Ray3d::new(origin, direction)?, 1.)? {
                assert!((hit.position.x - 4.).abs() < 0.001 || (hit.position.x - 5.).abs() < 0.001);
                blocked.push(b);
            }
        }
        if sealed {
            assert!(blocked.contains(&c(4, 5)));
        } else {
            assert!(blocked.is_empty());
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a WGPU adapter with depth textures"]
fn two_shadow_cascades_leave_the_passage_open() -> Result<()> {
    render(&Map::demo(), None)
}
