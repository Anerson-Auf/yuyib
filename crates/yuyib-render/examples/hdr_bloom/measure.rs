use super::{LIGHT, Result, SPLIT, pair, policies, record};
use yuyib_render::{OffscreenRenderer, wgpu};
#[path = "../support/frame_measure.rs"]
mod timing;
use timing::{SAMPLES, WARMUP, series};

pub(super) fn compare(gpu: &mut OffscreenRenderer, pipeline: &wgpu::RenderPipeline) -> Result<()> {
    timing::prepare(gpu)?;
    let [off, fixed, adaptive] = policies()?;
    println!("1920 × 1080  прогрев {WARMUP}  замеров {SAMPLES}");
    for (name, config, split) in [
        ("без bloom", off, false),
        ("fixed", fixed, false),
        ("adaptive", adaptive, false),
        ("fixed 2 вида", fixed, true),
        ("adaptive 2 вида", adaptive, true),
    ] {
        gpu.set_color_post_process(Some(config));
        println!("{name}");
        series(gpu, |gpu| {
            if split {
                pair(gpu, pipeline, SPLIT, true, false)
            } else {
                Ok(record(gpu, pipeline, LIGHT))
            }
        })?;
    }
    Ok(())
}
