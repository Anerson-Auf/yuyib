//! Render one editable label with two application-supplied fonts and read it back.
//! Run `font_fallback <primary> <fallback> [--bench]`, e.g. Consolas and Arial.

use std::{error::Error, hint::black_box, time::Instant};

use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer, wgpu};
use yuyib_ui_text::{
    FontSet, FontSource, SelectionRect, ShapedText, TextAffinity, TextEditLimits, TextEditor,
    TextEngine, TextLayoutOptions, TextLimits,
};
use yuyib_ui_text_render::{
    AtlasUpload, GlyphAtlasConfig, GpuGlyphAtlas, TextAtlasFrame, TextColor, TextGlyphDrawOptions,
    TextGlyphRenderLimits, TextGlyphRenderer, TextRasterizer, TextViewport,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const USAGE: &str = "font_fallback <primary> <fallback> [--bench]";
const LABEL: &str = "Слой е\u{301} ";
const PREVIEW: &str = "א\u{5b7}ב";
const CLEAR: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 1.0);

fn capture(
    host: &mut OffscreenRenderer,
    renderer: &mut TextGlyphRenderer,
    gpu: &mut GpuGlyphAtlas,
    raster: &TextRasterizer,
    text: &TextAtlasFrame,
) -> Result<CapturedFrameRgba8> {
    let mut draw = None;
    let options = TextGlyphDrawOptions::new(TextViewport::new(8, 8, 304, 64));
    let image = host.render_and_capture_rgba8(CLEAR, |frame| {
        draw = Some(renderer.update_and_draw(frame, gpu, raster.atlas(), text, options));
    })?;
    if draw.ok_or("no frame")??.quads == 0 || [image.width(), image.height()] != host.size() {
        return Err("invalid text draw or readback dimensions".into());
    }
    Ok(image)
}

fn check_preview(field: &TextEditor, layout: &ShapedText) -> Result<SelectionRect> {
    let set = layout.font_set().ok_or("missing font set")?;
    let mut used = [false; 2];
    for glyph in layout.lines().iter().flat_map(|line| &line.glyphs) {
        let expected = usize::from(glyph.text_range.start >= LABEL.len());
        if set.faces()[glyph.font_index as usize].source_index != expected {
            return Err(
                "expected Cyrillic from the first source and Hebrew from the second".into(),
            );
        }
        used[expected] = true;
    }
    if used != [true, true] || field.text() != LABEL {
        return Err("expected both fonts and an uncommitted preview".into());
    }
    let view = field
        .layout_at(layout, 8.0, 8.0)
        .ok_or("stale field layout")?;
    let right = view
        .caret(LABEL.len(), TextAffinity::After)
        .ok_or("missing RTL start")?;
    let end = LABEL.len() + "א\u{5b7}".len();
    let left = view
        .caret(end, TextAffinity::Before)
        .ok_or("missing RTL stop")?;
    let selection = field.display_selection().ok_or("missing preedit range")?;
    if right.x <= left.x
        || view
            .caret(LABEL.len() + 'א'.len_utf8(), TextAffinity::After)
            .is_some()
        || view
            .hit_test(left.x + 0.1, left.top + 2.0)
            .map(|h| h.caret.byte_index)
            != Some(end)
    {
        return Err("invalid bidi caret, selection or hit test".into());
    }
    let rects = view.selection_rects(selection.range());
    match rects.as_slice() {
        [rect] => Ok(*rect),
        _ => Err("expected one continuous selection".into()),
    }
}

fn ink(frame: &CapturedFrameRgba8, region: SelectionRect) -> (usize, usize) {
    let xs = f64::from(region.x)..f64::from(region.x + region.width);
    let ys = f64::from(region.top)..f64::from(region.top + region.height);
    let mut total = 0;
    let mut selected = 0;
    let pixels = frame.pixels().as_chunks::<4>().0;
    for (row, y) in pixels.chunks_exact(frame.width() as usize).zip(0_u32..) {
        for (pixel, x) in row.iter().zip(0_u32..) {
            if pixel[0] > 32 {
                total += 1;
                if xs.contains(&(f64::from(x) + 0.5)) && ys.contains(&(f64::from(y) + 0.5)) {
                    selected += 1;
                }
            }
        }
    }
    (total, selected)
}

fn benchmark(
    engine: &mut TextEngine,
    raster: &mut TextRasterizer,
    text: &str,
    options: TextLayoutOptions,
) -> Result<()> {
    for count in [1, 128] {
        let line = text.repeat(count);
        let warm = engine.shape(&line, options)?;
        raster.rasterize(&warm, TextColor::white())?;
        let start = Instant::now();
        for _ in 0..1000 {
            let layout = engine.shape(black_box(&line), options)?;
            let frame = raster.rasterize(&layout, TextColor::white())?;
            if black_box(frame).glyphs_added != 0 {
                return Err("unexpected atlas insertion after warmup".into());
            }
        }
        println!(
            "1000 layouts + rasterizations with a warm atlas, {} bytes per line, {:?}",
            line.len(),
            start.elapsed()
        );
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let primary = FontSource::file(args.next().ok_or(USAGE)?);
    let fallback = FontSource::file(args.next().ok_or(USAGE)?);
    let bench = match args.next() {
        None => false,
        Some(flag) if flag == "--bench" && args.next().is_none() => true,
        _ => return Err(USAGE.into()),
    };
    let limits = TextLimits::default();
    let fonts = FontSet::new([primary, fallback], limits.max_font_bytes)?;
    let source = FontSource::Set(fonts);
    let mut engine = TextEngine::from_source(source.clone(), limits)?;
    let mut raster = TextRasterizer::from_source(source.clone(), GlyphAtlasConfig::default())?;
    let mut field = TextEditor::new(LABEL, TextEditLimits::default())?;
    field.set_focused(true);
    let options = TextLayoutOptions {
        font_size: 30.0,
        line_height: 46.0,
        ..TextLayoutOptions::default()
    };
    let initial = engine.shape(field.text(), options)?;
    let label = raster.rasterize(&initial, TextColor::white())?;
    field.set_preedit(PREVIEW, Some((0, PREVIEW.len())))?;
    let mixed = engine.shape(field.display_text(), options)?;
    let region = check_preview(&field, &mixed)?;

    let mut host = OffscreenRenderer::new(320, 80)?;
    let info = host.with_raw_gpu(|device, _| device.adapter_info());
    if !matches!(info.backend, wgpu::Backend::Dx12 | wgpu::Backend::Vulkan)
        || info.device_type == wgpu::DeviceType::Cpu
    {
        return Err("expected a hardware Vulkan or DX12 device".into());
    }
    let mut renderer = None;
    host.render_frame(CLEAR, |frame| {
        renderer = Some(TextGlyphRenderer::new_for_frame(frame));
    });
    let mut renderer = renderer.ok_or("no renderer")?;
    let limits = TextGlyphRenderLimits::default();
    let mut gpu = renderer.create_atlas(raster.atlas(), limits)?;
    let first = capture(&mut host, &mut renderer, &mut gpu, &raster, &label)?;
    let preview = raster.rasterize(&mixed, TextColor::white())?;
    let image = capture(&mut host, &mut renderer, &mut gpu, &raster, &preview)?;
    let insertion = gpu.last_upload();
    if preview.glyphs_added == 0 || !matches!(insertion, AtlasUpload::Partial { .. }) {
        return Err("expected new fallback glyphs in the existing atlas".into());
    }
    let (before, empty) = ink(&first, region);
    let (after, selected) = ink(&image, region);
    if before == 0 || empty != 0 || selected == 0 || after <= selected {
        return Err("missing primary or fallback pixels".into());
    }

    field.replace_selection(PREVIEW)?;
    let confirmed = engine.shape(field.text(), options)?;
    let cached = raster.rasterize(&confirmed, TextColor::white())?;
    let committed = capture(&mut host, &mut renderer, &mut gpu, &raster, &cached)?;
    if confirmed != mixed
        || cached.glyphs_added != 0
        || gpu.last_upload() != AtlasUpload::Unchanged
        || committed.pixels() != image.pixels()
    {
        return Err("confirmed text did not reuse the preview".into());
    }
    let mut fresh = TextRasterizer::from_source(source, GlyphAtlasConfig::default())?;
    let expected = fresh.rasterize(&confirmed, TextColor::white())?;
    let mut full = renderer.create_atlas(fresh.atlas(), limits)?;
    let reference = capture(&mut host, &mut renderer, &mut full, &fresh, &expected)?;
    if reference.pixels() != image.pixels() || !field.undo() {
        return Err("full upload differs or undo failed".into());
    }
    let restored = engine.shape(field.text(), options)?;
    let old = raster.rasterize(&restored, TextColor::white())?;
    let undone = capture(&mut host, &mut renderer, &mut gpu, &raster, &old)?;
    if undone.pixels() != first.pixels() || gpu.last_upload() != AtlasUpload::Unchanged {
        return Err("undo failed to restore the original label".into());
    }
    println!(
        "{:?} {} {}x{}, {:.2}x{:.2} text, {before} -> {after} lit pixels ({selected} in selection), {} new glyphs, {} bytes then 0, full match, undo match",
        info.backend,
        info.name,
        image.width(),
        image.height(),
        mixed.metrics().width,
        mixed.metrics().height,
        preview.glyphs_added,
        insertion.bytes()
    );
    if bench {
        if !field.redo() {
            return Err("failed to restore the mixed line".into());
        }
        benchmark(&mut engine, &mut raster, field.text(), options)?;
    }
    Ok(())
}
