//! A 2D-only frame must survive an empty PBR phase after the last 3D camera.

use super::{CLEAR, FULL, ODD, Result, Scene, capture, pixels, policies};
use yuyib_render::{ColorPostProcess, OffscreenRenderer, wgpu};

fn draw_tiles(
    gpu: &mut OffscreenRenderer,
    tiles: &wgpu::RenderPipeline,
    empty: Option<&mut Scene>,
) -> Result<u64> {
    let mut result = Err("Кадр 2D пропущен".into());
    gpu.render_frame(CLEAR, |frame| {
        frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
            pass.set_pipeline(tiles);
            pass.draw(0..3, 0..1);
        });
        result = (|| {
            if let Some(scene) = empty {
                let stats = scene
                    .renderer
                    .render(frame, &mut scene.world, &scene.models)?;
                if stats.draw.primitive_draws != 0 {
                    return Err("В кадре 2D осталась геометрия 3D".into());
                }
            }
            Ok(frame.frame_serial())
        })();
    });
    result
}

pub(super) fn measure(gpu: &mut OffscreenRenderer) -> Result<()> {
    gpu.resize(FULL[0], FULL[1])?;
    let tiles = pixels::pipeline(gpu, "tiles", gpu.color_target_format());
    let mut scene = Scene::new()?;
    scene.renderer.set_ssao(policies()?[1]);
    capture(gpu, &mut scene)?;
    scene.world = yuyib_ecs::prelude::World::new();
    super::measure(gpu, "tiles", |gpu| draw_tiles(gpu, &tiles, None))?;
    super::measure(gpu, "empty PBR", |gpu| {
        draw_tiles(gpu, &tiles, Some(&mut scene))
    })
}

pub(super) fn check(gpu: &mut OffscreenRenderer) -> Result<()> {
    let mut worst = 0;
    let hdr = Some(ColorPostProcess::filmic().with_alpha_preservation(true));
    for (name, scene_config, tile_config) in [
        ("LDR", None, None),
        ("HDR", hdr, hdr),
        ("HDR в LDR", hdr, None),
    ] {
        gpu.set_color_post_process(tile_config);
        let tiles = pixels::pipeline(gpu, "tiles", gpu.color_target_format());
        let mut scene = Scene::new()?;
        for [width, height] in [FULL, ODD] {
            gpu.resize(width, height)?;
            gpu.set_color_post_process(tile_config);
            draw_tiles(gpu, &tiles, None)?;
            let baseline = gpu.capture_rgba8()?;
            for (mode, policy) in ["off", "linear", "bilateral"].into_iter().zip(policies()?) {
                gpu.set_color_post_process(scene_config);
                scene.renderer.set_ssao(policy);
                let before = capture(gpu, &mut scene)?;
                let world = std::mem::replace(&mut scene.world, yuyib_ecs::prelude::World::new());
                gpu.set_color_post_process(tile_config);
                draw_tiles(gpu, &tiles, Some(&mut scene))?;
                let after = gpu.capture_rgba8()?;
                let mut changed = 0;
                let mut delta = 0;
                for (a, b) in baseline
                    .pixels()
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(after.pixels().as_chunks::<4>().0)
                {
                    if a != b {
                        changed += 1;
                        for (&x, &y) in a.iter().zip(b) {
                            delta = delta.max(x.abs_diff(y));
                        }
                    }
                }
                worst = worst.max(delta);
                println!(
                    "3D в 2D  {width} × {height}  {name}  {mode}  изменено {changed}  ΔRGBA8 {delta}"
                );
                draw_tiles(gpu, &tiles, None)?;
                if gpu.capture_rgba8()? != baseline {
                    return Err("Чистый кадр 2D изменился после 3D".into());
                }
                scene.world = world;
                gpu.set_color_post_process(scene_config);
                if capture(gpu, &mut scene)? != before {
                    return Err("При возврате из 2D изменился кадр 3D".into());
                }
            }
        }
    }
    gpu.set_color_post_process(None);
    if worst != 0 {
        return Err(format!("Пустой проход PBR изменил слой 2D, максимум {worst}").into());
    }
    Ok(())
}
