//! Сколько стоит подготовка одного снимка освещения на CPU.
//!
//! ```text
//! cargo run --locked -p yuyib-render-2d --example light_cones_2d -- --check
//! cargo run --locked --release -p yuyib-render-2d --example light_cones_2d -- --iterations 200
//! cargo test --locked -p yuyib-render-2d --example light_cones_2d
//! ```
//!
//! Без аргументов выполняется 60 замеров на вариант. Допустимо 20–10 000.
//! Режим `--check` проверяет все сцены по одному разу без таймера и прогрева.
//! Углы в выводе — внешние полууглы. В пределах одной плотности меняется
//! только форма света. В каждом раунде первым идёт следующий вариант.
//!
//! p50 и p95 считаются методом ближайшего ранга в наносекундах. Замер включает
//! создание снимка и его буферов. Подготовка входов, прогрев, проверка, удаление снимка и вывод
//! выполняются вне замера. GPU не используется, поэтому `uploaded_bytes`
//! равен нулю. `pixel_tests` — оценка бюджета, `upload_if_drawn_bytes` —
//! объём передачи снимка при одной успешной отрисовке. Время кадра здесь не измеряется.

use std::{
    error::Error,
    f32::consts::{FRAC_PI_2, PI},
    ffi::OsString,
    hint::black_box,
    time::{Duration, Instant},
};
use yuyib_render::RenderViewport;
use yuyib_render_2d::{
    Camera2d, LightCone2d, Lighting2d, LightingSnapshot2d, LightingStats2d, PointLight2d,
    ShadowRect2d,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Cones = [Option<LightCone2d>; 4];
const WARMUPS: usize = 5;
const SIDE: u32 = 256;
const RINGS: [u16; 3] = [1, 3, 7];
const CAMERA: Camera2d = Camera2d::new([0.0; 2], 1.0);
const DIRECTIONS: [f32; 4] = [0.0, FRAC_PI_2, PI, -FRAC_PI_2];

fn iterations(args: &[OsString]) -> Result<usize> {
    match args {
        [] => Ok(60),
        [arg] if arg == "--check" => Ok(0),
        [arg, n] if arg == "--iterations" => n
            .to_str()
            .and_then(|s| s.parse().ok())
            .filter(|n| (20..=10_000).contains(n))
            .ok_or_else(|| "Для --iterations укажите целое число от 20 до 10000".into()),
        _ => Err("light_cones_2d [--check | --iterations N]".into()),
    }
}

// Each 128×128 quadrant holds one radius-56 light. The 16 walls on each
// square perimeter are in reach of that light only, even on the outer row.
fn obstacles(lights: &[PointLight2d], rings: u16) -> Vec<ShadowRect2d> {
    let mut walls = Vec::with_capacity(lights.len() * usize::from(rings) * 16);
    for light in lights {
        let [cx, cy] = light.position;
        for ring in 0..rings {
            let step = 6.0 + 2.0 * f32::from(ring);
            for y in -2_i8..=2 {
                for x in -2_i8..=2 {
                    if x.abs().max(y.abs()) == 2 {
                        let origin = [
                            cx + f32::from(x) * step - 1.0,
                            cy + f32::from(y) * step - 1.0,
                        ];
                        walls.push(ShadowRect2d::new(origin, [2.0; 2]));
                    }
                }
            }
        }
    }
    walls
}

fn prepare(
    input: Lighting2d<'_>,
    view: RenderViewport,
    cones: Option<&Cones>,
) -> Result<LightingSnapshot2d> {
    let snapshot = match cones {
        Some(entries) => input.prepare_with_cones(CAMERA, view, entries)?,
        None => input.prepare(CAMERA, view)?,
    };
    snapshot.ok_or_else(|| "Ожидался непустой снимок освещения".into())
}

struct Trial {
    label: &'static str,
    cones: Option<Cones>,
    stats: LightingStats2d,
    upload_if_drawn_bytes: u64,
    samples: Vec<Duration>,
}

fn measure(
    input: Lighting2d<'_>,
    view: RenderViewport,
    trials: &mut [Trial],
    count: usize,
) -> Result<()> {
    let variants = trials.len();
    for round in 0..WARMUPS + count {
        for offset in 0..variants {
            let trial = &mut trials[(round + offset) % variants];
            let (scene, viewport, cones) = black_box((input, view, trial.cones.as_ref()));
            if round < WARMUPS {
                black_box(prepare(scene, viewport, cones)?);
                continue;
            }
            let start = Instant::now();
            let snapshot = black_box(prepare(scene, viewport, cones)?);
            let elapsed = start.elapsed();
            assert_eq!(snapshot.stats(), trial.stats, "{}", trial.label);
            trial.samples.push(elapsed);
        }
    }
    Ok(())
}

fn percentiles(samples: &mut [Duration]) -> [u128; 2] {
    samples.sort_unstable();
    [50_usize, 95].map(|p| samples[(p * samples.len()).div_ceil(100) - 1].as_nanos())
}

fn run(rings: u16, count: usize) -> Result<()> {
    let view = RenderViewport::new(0, 0, SIDE, SIDE)?;
    let lights = [[-64.0, -64.0], [64.0, -64.0], [64.0, 64.0], [-64.0, 64.0]]
        .map(|position| PointLight2d::new(position, 56.0, [0.8, 0.6, 0.3]));
    let walls = obstacles(&lights, rings);
    assert_eq!(walls.len(), 64 * usize::from(rings));
    let input = Lighting2d::new([0.1; 3], &lights, &walls);
    let mut trials = Vec::new();
    // Per ring: one axial wall, then symmetric pairs at atan(1/2), 45°
    // and atan(2). Wide beams conservatively retain the full circle.
    for (label, degrees, per_ring) in [
        ("radial", None, 16),
        ("cone15", Some(15.0_f32), 1),
        ("cone45", Some(45.0), 5),
        ("cone75", Some(75.0), 7),
        ("cone120", Some(120.0), 16),
    ] {
        let cones = degrees.map(|angle| {
            let outer = angle.to_radians();
            DIRECTIONS.map(|axis| Some(LightCone2d::new(axis, outer * 0.5, outer)))
        });
        let snapshot = prepare(input, view, cones.as_ref())?;
        let stats = snapshot.stats();
        let pairs = 4 * u32::from(rings) * per_ring;
        assert_eq!(stats.visible_lights, 4, "{label}");
        assert_eq!(stats.shadow_pairs, pairs, "{label}, rings={rings}");
        // All four footprints cover 4×4 cells, independent of the aperture.
        assert_eq!(
            stats.pixel_tests,
            u64::from(SIDE * SIDE) + u64::from(4 + pairs) * 128 * 128
        );
        assert_eq!((stats.draw_calls, stats.uploaded_bytes), (0, 0));
        trials.push(Trial {
            label,
            cones,
            stats,
            upload_if_drawn_bytes: snapshot.upload_bytes(),
            samples: Vec::with_capacity(count),
        });
    }
    if count > 0 {
        measure(input, view, &mut trials, count)?;
    }
    for mut trial in trials {
        let stats = trial.stats;
        print!(
            "walls={} mode={} | prepared visible_lights={} shadow_pairs={} uploaded_bytes={} | budget pixel_tests={} | upload_if_drawn_bytes={}",
            walls.len(),
            trial.label,
            stats.visible_lights,
            stats.shadow_pairs,
            stats.uploaded_bytes,
            stats.pixel_tests,
            trial.upload_if_drawn_bytes
        );
        if !trial.samples.is_empty() {
            let [p50, p95] = percentiles(&mut trial.samples);
            print!(" | prepare_cpu p50_ns={p50} p95_ns={p95}");
        }
        println!();
    }
    Ok(())
}

fn main() -> Result<()> {
    let count = iterations(&std::env::args_os().skip(1).collect::<Vec<_>>())?;
    if count == 0 {
        println!("CPU snapshot check, no timing");
    } else {
        println!("CPU snapshot preparation warmups={WARMUPS} iterations={count} per variant");
    }
    for rings in RINGS {
        run(rings, count)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn check_all_densities_and_apertures() -> Result<()> {
        for rings in RINGS {
            run(rings, 0)?;
        }
        Ok(())
    }

    #[test]
    fn projected_payload_includes_masks_and_optional_cone_slots() -> Result<()> {
        let lights = [PointLight2d::new([0.0; 2], 8.0, [1.0; 3]); 4];
        let input = Lighting2d::new([0.1; 3], &lights, &[]);
        let view = RenderViewport::new(0, 0, SIDE, SIDE)?;
        let smaller = RenderViewport::new(0, 0, SIDE / 2, SIDE / 2)?;
        let cones = DIRECTIONS.map(|axis| Some(LightCone2d::new(axis, 0.1, 0.2)));
        let radial = prepare(input, view, None)?;
        let beams = prepare(input, view, Some(&cones))?;
        assert_eq!(radial.stats(), beams.stats());
        assert_eq!(beams.stats().uploaded_bytes, 0);
        assert!(beams.upload_bytes() > radial.upload_bytes());
        assert!(radial.upload_bytes() > prepare(input, smaller, None)?.upload_bytes());
        Ok(())
    }

    #[test]
    fn iterations_are_bounded_and_check_is_exclusive() {
        let parse = |value: &str| iterations(&["--iterations".into(), value.into()]);
        assert_eq!(iterations(&["--check".into()]).unwrap(), 0);
        assert_eq!(parse("20").unwrap(), 20);
        assert_eq!(parse("10000").unwrap(), 10_000);
        for value in ["19", "10001", "-1", "x"] {
            assert!(parse(value).is_err());
        }
        assert!(iterations(&["--check".into(), "--iterations".into(), "20".into()]).is_err());
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let mut times: Vec<_> = (1..=20).rev().map(Duration::from_nanos).collect();
        assert_eq!(percentiles(&mut times), [10, 19]);
    }
}
