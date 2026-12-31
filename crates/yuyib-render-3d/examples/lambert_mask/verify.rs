//! Compare every output pixel with analytic coverage and independent PBR depth.

use super::{BANDS, Band, CLEAR, COLUMNS, COPIES, Face, RAMP, ROWS, Result, Scene, copies, mask};
use yuyib_model::AlphaMode;
use yuyib_render::{
    CapturedFrameRgba8, OffscreenRenderer, RenderViewport, TextureReadbackFormat,
    read_texture_rgba8, wgpu,
};
use yuyib_render_3d::{Game3dSceneStats, Game3dShading};

// Reuse the lossless Depth32Float to RGBA8 copy from the camera regression.
#[path = "../ssao_bilateral/pixels.rs"]
mod pixels;

#[derive(Clone, Copy)]
struct View {
    area: RenderViewport,
    shifted: bool,
}

struct Shot {
    color: CapturedFrameRgba8,
    depth: Vec<Vec<u8>>,
    stats: Vec<Game3dSceneStats>,
}

fn capture(
    gpu: &mut OffscreenRenderer,
    scene: &mut Scene,
    views: &[View],
    depth_copy: &wgpu::RenderPipeline,
) -> Result<Shot> {
    let mut stats = Vec::new();
    let mut textures = Vec::new();
    let mut recorded: Result<()> = Err("Кадр пропущен".into());
    gpu.render_frame(CLEAR, |frame| {
        recorded = (|| {
            for view in views {
                let x = if view.shifted { 0.25 } else { 0.0 };
                stats.push(frame.with_viewport(view.area, |f| scene.draw(f, x))??);
            }
            // Read the first camera again only after both sets of draws are encoded.
            for view in views {
                textures
                    .push(frame.with_viewport(view.area, |f| pixels::copy_depth(f, depth_copy))?);
            }
            Ok(())
        })();
    });
    recorded?;
    let [width, height] = gpu.size();
    let mut depth = Vec::new();
    for texture in textures {
        depth.push(gpu.with_raw_gpu(|device, queue| {
            read_texture_rgba8(
                device,
                queue,
                &texture,
                width,
                height,
                TextureReadbackFormat::Rgba8,
            )
        })?);
    }
    Ok(Shot {
        color: gpu.capture_rgba8()?,
        depth,
        stats,
    })
}

fn expected(band: Band, texel: usize) -> Option<[f32; 4]> {
    let alpha = if band.textured {
        band.alpha * f32::from(RAMP[texel]) / 255.0
    } else {
        band.alpha
    };
    if band.face == Face::Culled
        || matches!(band.mode, AlphaMode::Mask { cutoff } if alpha < cutoff)
    {
        return None;
    }
    let light = if band.face == Face::Back { 0.25 } else { 1.0 };
    let red = !band.textured || texel % 2 == 0;
    let green = !band.textured || texel % 2 == 1;
    Some([
        if red { light } else { 0.0 },
        if green { light * 0.5 } else { 0.0 },
        light * 0.25,
        alpha,
    ])
}

fn sample(view: View, x: u32, y: u32) -> Option<[f32; 4]> {
    let side = view.area.width();
    let mut column = x * 8 / side + u32::from(view.shifted);
    if column >= 8 {
        return None;
    }
    let row = y * 32 / side;
    if row >= 16 {
        column = 7 - column;
    }
    expected(BANDS[(row % 16) as usize], column as usize)
}

fn check_pixel(
    rgba: [u8; 4],
    depth: [u8; 4],
    reference: Option<[f32; 4]>,
    x: u32,
    y: u32,
) -> Result<()> {
    let z = f32::from_le_bytes(depth);
    let valid = match reference {
        None => rgba == [0; 4] && depth == 1.0_f32.to_le_bytes(),
        Some(color) => {
            (0.0..1.0).contains(&z)
                && rgba
                    .into_iter()
                    .zip(color)
                    .all(|(byte, channel)| (f32::from(byte) - 255.0 * channel).abs() <= 1.0)
        }
    };
    if !valid {
        return Err(
            format!("В ({x}, {y}) получено {rgba:?}, z={z}, ожидалось {reference:?}").into(),
        );
    }
    Ok(())
}

fn compare(views: &[View], lambert: &Shot, pbr: &Shot, prepared: bool) -> Result<usize> {
    let rgb = lambert.color.pixels().as_chunks::<4>().0;
    let other = pbr.color.pixels().as_chunks::<4>().0;
    let width = lambert.color.width();
    let mut covered = 0;
    let mut visited = vec![false; rgb.len()];
    for (i, &view) in views.iter().enumerate() {
        let area = view.area;
        let z = lambert.depth[i].as_chunks::<4>().0;
        let z_pbr = pbr.depth[i].as_chunks::<4>().0;
        for y in 0..area.height() {
            for x in 0..area.width() {
                let index = ((area.y() + y) * width + area.x() + x) as usize;
                visited[index] = true;
                if z[index] != z_pbr[index] || rgb[index][3] != other[index][3] {
                    return Err(
                        format!("Вид {i}, ({x}, {y}), различие глубины или альфы с PBR").into(),
                    );
                }
                if prepared {
                    check_pixel(rgb[index], z[index], sample(view, x, y), x, y)?;
                }
                if z[index] != 1.0_f32.to_le_bytes() {
                    covered += 1;
                } else if rgb[index] != [0; 4] || other[index] != [0; 4] {
                    return Err(format!("Вид {i}, ({x}, {y}), изменился фон").into());
                }
            }
        }
        let stats = lambert.stats[i];
        let first = u64::from(!prepared && i == 0);
        if stats.visible_models != 2
            || stats.draw.model_instances != 2
            || stats.draw.draw_calls != 32
            || stats.draw.primitive_draws != 32
            || stats.draw.triangles != 64
            // Each model keeps its textured strip ahead of its eight solid draws.
            || stats.draw.render_passes != 18
            || stats.draw.instanced_draw_calls != 0
            || stats.draw.cache_misses != first
            || stats.draw.material_bind_group_creations != first
            || stats.draw.transient_uniform_buffer_allocations != 0
        {
            return Err(stats.summary_line().into());
        }
    }
    if covered == 0
        || covered == visited.iter().filter(|&&inside| inside).count()
        || visited
            .iter()
            .enumerate()
            .any(|(i, v)| !v && (rgb[i] != [0; 4] || other[i] != [0; 4]))
    {
        return Err("Неверное покрытие или запись за пределами камер".into());
    }
    Ok(covered)
}

pub(super) fn cameras(gpu: &mut OffscreenRenderer) -> Result<()> {
    let copy = pixels::pipeline(gpu, "copy_z", wgpu::TextureFormat::Rgba8Unorm);
    let mut lambert = Scene::new(Game3dShading::Lambert, &BANDS)?;
    let mut pbr = Scene::new(Game3dShading::Pbr, &BANDS)?;
    lambert.prepare(gpu)?;
    pbr.prepare(gpu)?;
    // The full-size camera and its shifted neighbour use the same material cache.
    let a = View {
        area: RenderViewport::new(3, 5, 256, 256)?,
        shifted: false,
    };
    let b = View {
        area: RenderViewport::new(259, 69, 128, 128)?,
        shifted: true,
    };
    gpu.resize(391, 263)?;
    let mut original = None;
    for views in [[a, b], [b, a]] {
        let lit = capture(gpu, &mut lambert, &views, &copy)?;
        let reference = capture(gpu, &mut pbr, &views, &copy)?;
        let count = compare(&views, &lit, &reference, true)?;
        if let Some(first) = &original
            && first != &lit.color
        {
            return Err("Перестановка камер изменила цвет".into());
        }
        println!(
            "Камеры  {count} пикселей с глубиной  отклонение цвета от CPU до 1  глубина и альфа совпали с PBR"
        );
        original = Some(lit.color);
    }
    // Ordinary on-demand loading uses the engine's filtered sampling preset.
    lambert.renderer.invalidate_model(lambert.handle);
    pbr.renderer.invalidate_model(pbr.handle);
    let lit = capture(gpu, &mut lambert, &[a, b], &copy)?;
    let reference = capture(gpu, &mut pbr, &[a, b], &copy)?;
    let count = compare(&[a, b], &lit, &reference, false)?;
    println!(
        "Lambert  фильтрация по умолчанию  {count} пикселей с глубиной  {}",
        lit.stats[0].summary_line()
    );
    Ok(())
}

pub(super) fn batches(gpu: &mut OffscreenRenderer) -> Result<()> {
    let copy = pixels::pipeline(gpu, "copy_z", wgpu::TextureFormat::Rgba8Unorm);
    for side in [16_u16, 17] {
        let size = u32::from(side) * 16;
        gpu.resize(size, size)?;
        let mut scene = Scene::empty(Game3dShading::Lambert, &BANDS[..2], true)?;
        scene.fill_grid([side, side], 1.0, &[scene.handle], false);
        scene.prepare(gpu)?;
        let view = View {
            area: RenderViewport::new(0, 0, size, size)?,
            shifted: false,
        };
        let shot = capture(gpu, &mut scene, &[view], &copy)?;
        let draw = shot.stats[0].draw;
        let calls = u64::from(side).pow(2) * 2;
        if draw.draw_calls != calls
            || draw.render_passes != calls.div_ceil(512)
            || draw.material_bind_group_creations != 0
            || draw.cache_misses != 0
        {
            return Err(draw.summary_line().into());
        }
        let color = shot.color.pixels().as_chunks::<4>().0;
        let depth = shot.depth[0].as_chunks::<4>().0;
        for y in 0..size {
            for x in 0..size {
                let i = (y * size + x) as usize;
                let wanted = expected(BANDS[(y as usize / 8) % 2], (x as usize / 2) % 8);
                check_pixel(color[i], depth[i], wanted, x, y)?;
            }
        }
        println!("Пакет  {}", draw.summary_line());
    }
    Ok(())
}

// The first item is opaque with alpha zero. Subsequent instances sharing
// that draw must still evaluate their own cutoff, including equality.
const SOLIDS: [Band; 8] = [
    BANDS[15],
    mask(false, 0.5, 0.5_f32.next_up()),
    mask(false, 0.5, 0.5),
    mask(false, 0.5, 0.5_f32.next_down()),
    BANDS[11],
    BANDS[12],
    BANDS[13],
    BANDS[8],
];

fn check_instances(
    view: View,
    index: usize,
    bands: &[Band],
    single: &Shot,
    batch: &Shot,
) -> Result<usize> {
    let count = u64::from(if view.shifted { COPIES - ROWS } else { COPIES });
    let calls = count.div_ceil(512);
    let reference = single.stats[index].draw;
    let draw = batch.stats[index].draw;
    if reference.draw_calls != count
        || reference.instanced_draw_calls != 0
        || reference.instance_page_writes != 0
        || draw.primitive_draws != count
        || draw.model_instances != count
        || draw.triangles != count * 2
        || draw.draw_calls != calls
        || draw.render_passes != calls
        || draw.instanced_draw_calls != 1
        || draw.instanced_instances != count.min(512)
        || draw.instance_page_writes != 1
        || draw.instance_fallback_draws != 0
        || draw.transient_uniform_buffer_allocations != 0
    {
        return Err(format!("Одиночные {reference:?}, пакет {draw:?}").into());
    }
    let area = view.area;
    let pixels = batch.color.pixels().as_chunks::<4>().0;
    let depth = batch.depth[index].as_chunks::<4>().0;
    let mut holes = 0;
    for y in 0..area.height() {
        for x in 0..area.width() {
            let i = ((area.y() + y) * batch.color.width() + area.x() + x) as usize;
            // Each cell is 16 by 8 pixels. The shifted camera drops one column.
            let source = x + if view.shifted { area.height() / 8 } else { 0 };
            let wanted = if source < area.width() {
                let cell = (y / 8) * u32::from(COLUMNS) + source / 16;
                let band = bands[cell as usize % bands.len()];
                let texel = (source % 16 / 2) as usize;
                expected(
                    band,
                    if band.face == Face::Back {
                        7 - texel
                    } else {
                        texel
                    },
                )
            } else {
                None
            };
            check_pixel(pixels[i], depth[i], wanted, x, y)?;
            holes += usize::from(wanted.is_none());
        }
    }
    Ok(holes)
}

pub(super) fn instances(gpu: &mut OffscreenRenderer) -> Result<()> {
    let width = COLUMNS * 16;
    let height = ROWS * 8;
    let aspect = f32::from(width) / f32::from(height);
    let (w, h) = (u32::from(width), u32::from(height));
    gpu.resize(w * 2 + 7, h + 9)?;
    let copy = pixels::pipeline(gpu, "copy_z", wgpu::TextureFormat::Rgba8Unorm);
    let a = View {
        area: RenderViewport::new(3, 5, w, h)?,
        shifted: false,
    };
    let b = View {
        area: RenderViewport::new(3 + w, 5, w, h)?,
        shifted: true,
    };
    for (name, bands) in [
        ("UV0", &BANDS[1..2]),
        ("UV0, порог 0", &BANDS[4..5]),
        ("UV0, порог 1", &BANDS[3..4]),
        ("UV0, обратная сторона", &BANDS[6..7]),
        ("UV0, без маски", &BANDS[7..8]),
        ("Однотонные", &SOLIDS[..]),
    ] {
        let mut single = copies(bands, aspect, false)?;
        let mut batch = copies(bands, aspect, true)?;
        if bands[0].textured {
            single.prepare(gpu)?;
            batch.prepare(gpu)?;
        }
        let mut original = None;
        for views in [[a, b], [b, a]] {
            let reference = capture(gpu, &mut single, &views, &copy)?;
            let shot = capture(gpu, &mut batch, &views, &copy)?;
            let mut holes = 0;
            for (index, &view) in views.iter().enumerate() {
                holes += check_instances(view, index, bands, &reference, &shot)?;
            }
            if shot.color != reference.color || shot.depth != reference.depth {
                return Err(format!(
                    "{name}, цвет или глубина не совпадают с одиночными командами"
                )
                .into());
            }
            if let Some(first) = &original {
                if first != &shot.color
                    || shot.stats.iter().any(|s| {
                        s.draw.instance_buffer_allocations != 0
                            || s.draw.cache_misses != 0
                            || s.draw.material_bind_group_creations != 0
                    })
                {
                    return Err(format!("{name}, перестановка камер изменила кадр или кэш").into());
                }
            } else {
                println!(
                    "{name}  пикселей фона {holes}  RGBA8 и глубина совпали  {}",
                    shot.stats[0].draw.summary_line()
                );
            }
            original = Some(shot.color);
        }
    }
    Ok(())
}
