//! Интервалы по часам CPU на одном устройстве. В очереди один кадр.

use std::{
    sync::mpsc,
    time::{Duration, Instant},
};

use yuyib_render::{OffscreenRenderer, padded_bytes_per_row, wgpu};
use yuyib_render_2d::SpriteTarget2d;

use super::{
    Result,
    scene::{Control, Counts, Scene, Shot, clear},
};

const WARMUP: usize = 12;
const SAMPLES: usize = 100;
const TIMEOUT: Duration = Duration::from_secs(10);

pub fn wait(device: &wgpu::Device) -> Result<()> {
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(TIMEOUT),
    })?;
    Ok(())
}

pub fn render(
    host: &mut OffscreenRenderer,
    target: &SpriteTarget2d,
    scene: &mut Scene,
    shot: Shot,
    control: Control,
) -> Result<(Counts, [Duration; 3])> {
    let mut done = None;
    let start = Instant::now();
    host.render_frame(clear(), |frame| {
        let result = target.record(frame, clear(), |nested| scene.draw(nested, shot, control));
        done = Some((result, Instant::now()));
    });
    let submitted = Instant::now();
    let (result, recorded) = done.ok_or("frame callback was skipped")?;
    let counts = result??;
    host.with_raw_gpu(|device, _| wait(device))?;
    let waited = Instant::now();
    Ok((
        counts,
        [recorded - start, submitted - recorded, waited - submitted],
    ))
}

// Обычный read_texture_rgba8 объединяет копирование, ожидание и распаковку.
// Для измерения делим их на интервалы и повторно используем буферы.
struct Capture {
    buffer: wgpu::Buffer,
    pixels: Vec<u8>,
    stride: u32,
}

impl Capture {
    fn new(device: &wgpu::Device, [width, height]: [u32; 2]) -> Self {
        let stride = padded_bytes_per_row(width, 4);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("2D reference readback"),
            size: u64::from(stride) * u64::from(height),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            pixels: vec![0; width as usize * height as usize * 4],
            stride,
        }
    }

    fn read(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
    ) -> Result<[Duration; 4]> {
        let start = Instant::now();
        let mut encoder = device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(self.stride),
                    rows_per_image: Some(texture.height()),
                },
            },
            texture.size(),
        );
        let commands = encoder.finish();
        let encoded = Instant::now();
        queue.submit([commands]);
        let submitted = Instant::now();
        let slice = self.buffer.slice(..);
        let (sender, receiver) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |status| {
            let _ = sender.send(status);
        });
        wait(device)?;
        receiver.recv_timeout(TIMEOUT)??;
        let mapped = Instant::now();
        {
            let bytes = slice.get_mapped_range()?;
            let row = texture.width() as usize * 4;
            if row == self.stride as usize {
                self.pixels.copy_from_slice(&bytes);
            } else {
                for (out, padded) in self
                    .pixels
                    .chunks_exact_mut(row)
                    .zip(bytes.chunks_exact(self.stride as usize))
                {
                    out.copy_from_slice(&padded[..row]);
                }
            }
        }
        self.buffer.unmap();
        Ok([
            encoded - start,
            submitted - encoded,
            mapped - submitted,
            mapped.elapsed(),
        ])
    }
}

fn percentiles(values: &mut [Duration; SAMPLES]) -> (f64, f64) {
    values.sort_unstable();
    let ms = |i: usize| values[i].as_secs_f64() * 1000.0;
    let median = (ms((SAMPLES - 1) / 2) + ms(SAMPLES / 2)) * 0.5;
    (median, ms((95 * SAMPLES).div_ceil(100) - 1))
}

pub fn benchmark(
    host: &mut OffscreenRenderer,
    target: &SpriteTarget2d,
    scene: &mut Scene,
    shot: Shot,
    counts: Counts,
    expected: &[u8],
) -> Result<()> {
    let mut capture = host.with_raw_gpu(|device, _| Capture::new(device, shot.size));
    let mut samples = [[Duration::ZERO; SAMPLES]; 8];
    for i in 0..WARMUP + SAMPLES {
        let (work, [record, finish_submit, wait]) =
            render(host, target, scene, shot, Control::Normal)?;
        let [copy, submit, map, unpack] =
            host.with_raw_gpu(|device, queue| capture.read(device, queue, target.texture()))?;
        if work != counts || capture.pixels != expected {
            return Err(format!("{} frame {i} changed, {work:?}", shot.name).into());
        }
        if i >= WARMUP {
            for (row, value) in samples.iter_mut().zip([
                record,
                finish_submit,
                wait,
                copy,
                submit,
                map,
                unpack,
                copy + submit + map + unpack,
            ]) {
                row[i - WARMUP] = value;
            }
        }
    }
    println!(
        "{} warmup={WARMUP} samples={SAMPLES} median/p95 ms",
        shot.name
    );
    for (name, mut row) in [
        "cpu_record",
        "finish_submit",
        "frame_wait",
        "copy_encode",
        "copy_submit",
        "map_wait",
        "unpack",
        "readback_total",
    ]
    .into_iter()
    .zip(samples)
    {
        let (median, p95) = percentiles(&mut row);
        println!("  {name} {median:.6} {p95:.6}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn median_and_nearest_rank_p95_ignore_order() {
        let mut times = std::array::from_fn(|i| Duration::from_millis((SAMPLES - i) as u64));
        let (median, p95) = percentiles(&mut times);
        assert!((median - 50.5).abs() < 1e-8);
        assert!((p95 - 95.0).abs() < 1e-8);
    }
}
