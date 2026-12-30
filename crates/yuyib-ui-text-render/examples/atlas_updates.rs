//! Compare incremental and full uploads by reading back actual text on one
//! requested native backend. Run `atlas_updates <vulkan|dx12> <font> [--fallback <font>] [--bench]`.

use std::{
    error::Error,
    future::Future,
    pin::pin,
    task::{Context, Poll, Waker},
    time::Instant,
};

use yuyib_render::{OFFSCREEN_COLOR_FORMAT, TextureReadbackFormat, read_texture_rgba8, wgpu};
use yuyib_ui_text::{FontSet, FontSource, TextEngine, TextLayoutOptions, TextLimits};
use yuyib_ui_text_render::{
    AtlasUpdateMode, AtlasUpload, GlyphAtlas, GlyphAtlasConfig, GlyphBitmap, GpuGlyphAtlas,
    TextColor, TextDrawList, TextGlyphDrawOptions, TextGlyphRenderLimits, TextGlyphRenderer,
    TextRasterizer, TextViewport,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WIDTH: u32 = 512;
const HEIGHT: u32 = 256;
const HEADER_ROWS: usize = 64;
const USAGE: &str = "atlas_updates <vulkan|dx12> <font> [--fallback <font>] [--bench]";
const SINGLE: [&str; 5] = [
    "Слой 7",
    "Слой 7 Р",
    "Слой 7 Ре",
    "Слой 7 Рек",
    "Слой 7 Река",
];
const MIXED: [&str; 5] = [
    "Слой 7",
    "Слой 7 ש",
    "Слой 7 של",
    "Слой 7 שלו",
    "Слой 7 שלום",
];

// Native wgpu-core resolves both requests synchronously. An asynchronous
// implementation would require a host executor, not a spin loop.
fn native<T, E: Error + 'static>(
    request: impl Future<Output = std::result::Result<T, E>>,
) -> Result<T> {
    match pin!(request).poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(value) => Ok(value?),
        Poll::Pending => Err("expected synchronous native WGPU initialization".into()),
    }
}

struct Target {
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Texture,
    renderer: TextGlyphRenderer,
}

impl Target {
    fn new(backend: wgpu::Backend) -> Result<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = backend.into();
        let instance = wgpu::Instance::new(desc);
        let adapter = native(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        }))?;
        let (device, queue) = native(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: yuyib_render::required_device_limits(),
            ..Default::default()
        }))?;
        let info = device.adapter_info();
        if info.backend != backend || info.device_type == wgpu::DeviceType::Cpu {
            return Err("required a hardware GPU on the selected backend".into());
        }
        println!("{:?} {} {:?}", info.backend, info.name, info.device_type);
        let surface = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("atlas comparison"),
            size: wgpu::Extent3d {
                width: WIDTH,
                height: HEIGHT,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let renderer = TextGlyphRenderer::new_for_gpu(&device, &queue, OFFSCREEN_COLOR_FORMAT);
        Ok(Self {
            device,
            queue,
            surface,
            renderer,
        })
    }

    fn capture(&self, atlas: &GpuGlyphAtlas, list: &TextDrawList) -> Result<Vec<u8>> {
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let view = self
            .surface
            .create_view(&wgpu::TextureViewDescriptor::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            let stats = self.renderer.draw_in_pass(
                &mut pass,
                [WIDTH, HEIGHT],
                atlas,
                list,
                TextGlyphDrawOptions::new(TextViewport::new(0, 0, WIDTH, HEIGHT)),
            )?;
            if stats.draw_calls != 1 || stats.quads == 0 {
                return Err("missing glyphs in the captured pass".into());
            }
        }
        self.queue.submit([encoder.finish()]);
        Ok(read_texture_rgba8(
            &self.device,
            &self.queue,
            &self.surface,
            WIDTH,
            HEIGHT,
            TextureReadbackFormat::Rgba8,
        )?)
    }
}

// Cache only the 42 cell labels inside this viewport. They must survive
// later atlas writes while the user types a layer name in the header.
fn visible_cells(engine: &mut TextEngine, rasterizer: &mut TextRasterizer) -> Result<TextDrawList> {
    let options = TextLayoutOptions {
        font_size: 14.0,
        line_height: 20.0,
        ..Default::default()
    };
    let mut list = TextDrawList::default();
    for row in 0_u16..7 {
        for col in 0_u16..6 {
            let label = format!("{}, {}", 712 + col, 384 + row);
            let shaped = engine.shape(&label, options)?;
            let cell = rasterizer.rasterize(&shaped, TextColor::white())?;
            let x = 12.0 + f32::from(col) * 84.0;
            let y = 68.0 + f32::from(row) * 26.0;
            list.append(&cell.draw_list().translated(x, y))?;
        }
    }
    Ok(list)
}

fn compare(target: &Target, font: FontSource) -> Result<()> {
    let labels = if matches!(font, FontSource::Set(_)) {
        MIXED
    } else {
        SINGLE
    };
    let mut engine = TextEngine::from_source(font.clone(), TextLimits::default())?;
    let mut rasterizer = TextRasterizer::from_source(font, GlyphAtlasConfig::default())?;
    let options = TextLayoutOptions {
        font_size: 32.0,
        line_height: 42.0,
        ..Default::default()
    };
    let limits = TextGlyphRenderLimits::default();
    let renderer = &target.renderer;
    let cells = visible_cells(&mut engine, &mut rasterizer)?;
    let mut previous = Vec::new();
    let mut sparse = renderer.create_atlas(rasterizer.atlas(), limits)?;
    let mut reference = renderer.create_atlas(rasterizer.atlas(), limits)?;
    let initial = sparse.last_upload().bytes();
    let mut uploaded = 0;
    let mut skipped = 0;
    let mut full = 0;
    let mut full_on_change = 0;
    for frame in 0..labels.len() * 4 {
        let label = labels[frame / 4];
        let shaped = engine.shape(label, options)?;
        if let Some(set) = shaped.font_set() {
            let mut used = [false; 2];
            for glyph in shaped.lines().iter().flat_map(|line| &line.glyphs) {
                used[set.faces()[glyph.font_index as usize].source_index] = true;
            }
            if used != [true, frame >= 4] {
                return Err(
                    "select a primary font without Hebrew and a fallback covering Hebrew".into(),
                );
            }
        }
        let text = rasterizer.rasterize(&shaped, TextColor::white())?;
        let mut list = text.draw_list().translated(12.0, 12.0);
        list.append(&cells)?;
        let atlas = rasterizer.atlas();
        let diff = renderer.update_atlas_with_mode(
            &mut sparse,
            atlas,
            limits,
            AtlasUpdateMode::Incremental,
        )?;
        let baseline = renderer.update_atlas_with_mode(
            &mut reference,
            atlas,
            limits,
            AtlasUpdateMode::Full,
        )?;
        let changed = frame % 4 == 0;
        if changed != (text.glyphs_added > 0)
            || changed != matches!(diff, AtlasUpload::Partial { .. })
            || !changed && diff != AtlasUpload::Unchanged
            || baseline != (AtlasUpload::Full { bytes: initial })
        {
            return Err(
                format!("unexpected uploads in frame {frame}: {diff:?}, {baseline:?}").into(),
            );
        }
        let pixels = target.capture(&sparse, &list)?;
        let expected = target.capture(&reference, &list)?;
        let header_bytes = WIDTH as usize * HEADER_ROWS * 4;
        let visible = |area: &[u8]| area.as_chunks::<4>().0.iter().any(|rgba| rgba[0] > 64);
        if pixels != expected
            || !visible(&pixels[..header_bytes])
            || !visible(&pixels[header_bytes..])
            || changed != (pixels != previous)
            || frame > 0 && pixels[header_bytes..] != previous[header_bytes..]
        {
            return Err(format!("invalid text readback in frame {frame}").into());
        }
        previous = pixels;
        if changed {
            full_on_change += baseline.bytes();
            println!(
                "Кадр {frame}, добавлено глифов {}, {diff:?}",
                text.glyphs_added
            );
        } else {
            skipped += 1;
        }
        uploaded += diff.bytes();
        full += baseline.bytes();
    }
    println!(
        "Совпали {} пар кадров с 42 подписями. Начальная загрузка {initial} байт на копию. Частично {uploaded} байт, без записи {skipped} кадров. Полностью при изменениях {full_on_change} байт, каждый кадр {full} байт.",
        labels.len() * 4,
    );
    Ok(())
}

// One 1x1 bitmap per change. Flush in bounded groups, including the final GPU
// wait in elapsed time. The initial texture, shaping and readback are excluded.
fn measure(target: &Target, mode: AtlasUpdateMode, interval: usize) -> Result<()> {
    let limits = TextGlyphRenderLimits::default();
    let mut cpu = GlyphAtlas::new(GlyphAtlasConfig {
        width: 512,
        height: 512,
        padding: 0,
        ..Default::default()
    })?;
    let dot = GlyphBitmap::new(1, 1, vec![255; 4])?;
    let mut gpu = target.renderer.create_atlas(&cpu, limits)?;
    target.queue.submit([]);
    target.device.poll(wgpu::PollType::wait_indefinitely())?;
    let mut bytes = 0;
    let mut writes = 0;
    let start = Instant::now();
    for step in 0..1000 {
        if step % interval == 0 {
            cpu.insert_bitmap(&dot)?;
        }
        let upload = target
            .renderer
            .update_atlas_with_mode(&mut gpu, &cpu, limits, mode)?;
        bytes += upload.bytes();
        writes += upload.writes();
        if step % 16 == 15 || step == 999 {
            target.queue.submit([]);
            target.device.poll(wgpu::PollType::wait_indefinitely())?;
        }
    }
    let elapsed = start.elapsed();
    let expected = match mode {
        AtlasUpdateMode::Incremental => (cpu.glyph_count(), cpu.glyph_count() * 4),
        AtlasUpdateMode::Full => (1000, 1000 * cpu.pixels().len()),
    };
    if (writes, bytes) != expected {
        return Err(format!("unexpected transfer count {writes}, {bytes} bytes").into());
    }
    println!(
        "{mode:?}, 1000 обновлений, вставок {}, записей {writes}, байт {bytes}, {elapsed:?}.",
        cpu.glyph_count()
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1).peekable();
    let backend = match args.next().as_deref().and_then(|b| b.to_str()) {
        Some("vulkan") => wgpu::Backend::Vulkan,
        Some("dx12") => wgpu::Backend::Dx12,
        _ => return Err(USAGE.into()),
    };
    let font = FontSource::file(args.next().ok_or(USAGE)?);
    let font = if args.next_if(|flag| flag == "--fallback").is_some() {
        let fallback = FontSource::file(args.next().ok_or(USAGE)?);
        FontSource::Set(FontSet::new(
            [font, fallback],
            TextLimits::default().max_font_bytes,
        )?)
    } else {
        font
    };
    let bench = match args.next() {
        Some(flag) if flag == "--bench" && args.next().is_none() => true,
        None => false,
        _ => return Err(USAGE.into()),
    };
    let target = Target::new(backend)?;
    compare(&target, font)?;
    if bench {
        measure(&target, AtlasUpdateMode::Incremental, 100)?;
        measure(&target, AtlasUpdateMode::Incremental, 1)?;
        measure(&target, AtlasUpdateMode::Full, 1)?;
    }
    Ok(())
}
