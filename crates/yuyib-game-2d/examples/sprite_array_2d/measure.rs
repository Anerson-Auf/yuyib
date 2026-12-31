//! Один кадр в очереди. Интервалы по часам CPU, без чтения пикселей.

use std::time::{Duration, Instant};
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{Game2dScene, Game2dSceneStats, SceneSnapshot2d};
use yuyib_render::{OffscreenRenderer, wgpu};
use yuyib_render_2d::SpriteTarget2d;

use super::{CLEAR, FULL, HOME, Result, check_stats};

const WARMUP: usize = 12;
const N: usize = 60;

pub fn draw(
    host: &mut OffscreenRenderer,
    target: &SpriteTarget2d,
    scene: &mut Game2dScene,
    snapshot: &SceneSnapshot2d,
) -> Result<(Game2dSceneStats, [Duration; 3])> {
    let mut done = None;
    let start = Instant::now();
    host.render_frame(CLEAR, |frame| {
        let work = target.record(frame, CLEAR, |nested| scene.draw_snapshot(nested, snapshot));
        done = Some((work, Instant::now()));
    });
    let submitted = Instant::now();
    let (result, recorded) = done.ok_or("frame skipped")?;
    let stats = result??;
    host.with_raw_gpu(|device, _| {
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
    })?;
    Ok((
        stats,
        [recorded - start, submitted - recorded, submitted.elapsed()],
    ))
}

pub fn bench(
    label: &str,
    host: &mut OffscreenRenderer,
    target: &SpriteTarget2d,
    scene: &mut Game2dScene,
    world: &mut World,
    calls: usize,
    resident: usize,
) -> Result<()> {
    let mut samples = [[Duration::ZERO; N]; 5];
    for index in 0..WARMUP + N {
        let start = Instant::now();
        let snapshot = scene.extract_snapshot(world, FULL)?;
        let extract = start.elapsed();
        let (stats, [record, submit, wait]) = draw(host, target, scene, &snapshot)?;
        let total = start.elapsed();
        check_stats(stats, HOME, calls, resident)?;
        if index >= WARMUP {
            for (row, value) in samples
                .iter_mut()
                .zip([extract, record, submit, wait, total])
            {
                row[index - WARMUP] = value;
            }
        }
    }
    for (row, name) in
        samples
            .iter_mut()
            .zip(["extract", "record", "finish_submit", "wait", "total"])
    {
        row.sort_unstable();
        let ms = |i: usize| row[i].as_secs_f64() * 1_000.0;
        let median = (ms(N / 2 - 1) + ms(N / 2)) * 0.5;
        let p95 = ms((95 * N).div_ceil(100) - 1);
        println!("{label} {name} n={N} median_ms={median:.3} p95_ms={p95:.3}");
    }
    Ok(())
}
