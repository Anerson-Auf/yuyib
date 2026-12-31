//! Измерение двух каскадов в движении без внешних ресурсов и окна.

mod checks;
mod options;
mod street;
use options::{HELP, Options, USAGE};
use std::{process::ExitCode, time::Instant};
use street::{H, Street, W, dual, views};
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::DirectionalShadowPolicy;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn verify(target: &mut OffscreenRenderer, textured: bool) -> Result<()> {
    checks::motion(target, textured)?;
    checks::borders(target, textured)
}

// Полный кадр с двумя видами, ожиданием GPU и чтением RGBA8 на CPU.
fn measure(target: &mut OffscreenRenderer) -> Result<()> {
    const FRAMES: usize = 41;
    let policies = [DirectionalShadowPolicy::street_city(), dual()?];
    let mut scenes = [
        Street::new(policies[0], true)?,
        Street::new(policies[1], true)?,
    ];
    let mut times = [[0u128; FRAMES]; 2];
    for i in 0..FRAMES + 5 {
        let camera = views(i as i32 - 25);
        for index in [i % 2, 1 - i % 2] {
            let start = Instant::now();
            let shot = scenes[index].capture(target, camera, &[0, 1])?;
            let elapsed = start.elapsed().as_micros();
            if i >= 5 {
                times[index][i - 5] = elapsed;
                let layers = index as u64 + 1;
                for stats in shot.stats {
                    assert_eq!(stats.shadow.draw_calls, 2 * layers);
                    assert_eq!(stats.shadow.instanced_instances, 49 * layers);
                    assert_eq!(stats.shadow.instance_fallback_draws, 0);
                    assert_eq!(stats.shadow.instance_buffer_allocations, 0);
                }
            }
        }
    }
    for (policy, mut samples) in policies.into_iter().zip(times) {
        samples.sort_unstable();
        let config = policy.config_for_camera(views(0)[0])?;
        let layers = config.cascade_count();
        println!(
            "views=2 layers={layers} depth_bytes={} shadow_draws={} frames={FRAMES} median_us={} p95_us={}",
            config.depth_texture_bytes()?,
            4 * layers,
            samples[FRAMES / 2],
            samples[(FRAMES * 95).div_ceil(100) - 1]
        );
    }
    Ok(())
}

fn main() -> ExitCode {
    let options = match Options::parse(std::env::args_os().skip(1)) {
        Ok(Some(options)) => options,
        Ok(None) => {
            println!("{USAGE}\n{HELP}");
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("{error}\n{USAGE}\nСправка по флагам доступна через --help.");
            return ExitCode::from(2);
        }
    };
    match run(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run(options: Options) -> Result<()> {
    let mut target = OffscreenRenderer::new(W, 2 * H)?;
    let info = target.with_raw_gpu(|device, _| device.adapter_info());
    options.check(info.backend)?;
    println!("backend={:?} type={:?}", info.backend, info.device_type);
    verify(&mut target, false)?;
    verify(&mut target, true)?;
    if options.bench {
        measure(&mut target)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn both_cascades_are_stable_across_moving_views() -> Result<()> {
    let mut target = OffscreenRenderer::new(W, 2 * H)?;
    verify(&mut target, false)?;
    verify(&mut target, true)
}
