//! Compare the actual rendered bytes, including both sides of the seam.

use super::{
    BACKGROUND, BASE, CapturedFrameRgba8, ColorPostProcess, FILTER, OffscreenRenderer, Pattern,
    RenderViewport, Result, Scene, capture, split,
};

fn row(image: &CapturedFrameRgba8, x: u32, y: u32, width: u32) -> &[[u8; 4]] {
    assert!(x + width <= image.width() && y < image.height());
    let start = (y * image.width() + x) as usize;
    &image.pixels().as_chunks::<4>().0[start..start + width as usize]
}

pub(super) fn delta(
    frame: &CapturedFrameRgba8,
    area: RenderViewport,
    other: &CapturedFrameRgba8,
    [x, y]: [u32; 2],
) -> u8 {
    let mut worst = 0;
    for line in 0..area.height() {
        let src = row(frame, area.x(), area.y() + line, area.width());
        let dst = row(other, x, y + line, area.width());
        for (&a, &b) in src.as_flattened().iter().zip(dst.as_flattened()) {
            worst = worst.max(a.abs_diff(b));
        }
    }
    worst
}

pub(super) fn alpha_matches(a: &CapturedFrameRgba8, b: &CapturedFrameRgba8) -> bool {
    a.pixels()
        .iter()
        .skip(3)
        .step_by(4)
        .eq(b.pixels().iter().skip(3).step_by(4))
}

// Count new intermediate red levels on the diagonals, away from the seam.
// A copy of the input or an effect limited to the boundary must fail.
fn softened(plain: &CapturedFrameRgba8, filtered: &CapturedFrameRgba8, width: u32) -> usize {
    let mut original = [false; 256];
    for y in 0..plain.height() {
        for pixel in row(plain, 0, y, width) {
            original[usize::from(pixel[0])] = true;
        }
    }
    let mut count = 0;
    for y in 5..plain.height() - 5 {
        let src = row(plain, 5, y, width - 10);
        let dst = row(filtered, 5, y, width - 10);
        for (a, b) in src.iter().zip(dst) {
            if a[0].abs_diff(b[0]) >= 2 && !original[usize::from(b[0])] {
                count += 1;
            }
        }
    }
    count
}

pub(super) fn isolated(
    gpu: &mut OffscreenRenderer,
    scene: &Scene,
    area: RenderViewport,
    post: ColorPostProcess,
    geometry: bool,
    register: bool,
) -> Result<CapturedFrameRgba8> {
    gpu.resize(area.width(), area.height())?;
    gpu.set_color_post_process(Some(post));
    let mut result = Ok(());
    let image = gpu.render_and_capture_rgba8(BACKGROUND, |view| {
        if geometry {
            scene.beams(view);
        } else {
            scene.sprites(view, false);
        }
        if register {
            result = view.add_fxaa_view();
        }
    })?;
    result?;
    Ok(image)
}

pub(super) fn split_frame(gpu: &mut OffscreenRenderer, scene: &Scene) -> Result<()> {
    let size @ [width, height] = gpu.size();
    let halves @ [left, right] = split(size)?;
    let plain = capture(gpu, scene, BASE, &[], Pattern::Normal)?;
    let global = capture(gpu, scene, FILTER, &[], Pattern::Normal)?;
    let scope = &halves[..1];
    let filtered = capture(gpu, scene, FILTER, scope, Pattern::Normal)?;
    let edge = right.x();
    let stripe = RenderViewport::new(edge, 0, 5, height)?;
    let seam_change =
        |a: &CapturedFrameRgba8, b: &CapturedFrameRgba8| delta(a, stripe, b, [edge, 0]);
    let bleed = seam_change(
        &global,
        &capture(gpu, scene, FILTER, &[], Pattern::HideBeams)?,
    );
    let scoped_bleed = seam_change(
        &filtered,
        &capture(gpu, scene, FILTER, scope, Pattern::HideBeams)?,
    );
    let outside = delta(&filtered, right, &plain, [edge, 0]);
    let colour_leak = delta(
        &global,
        RenderViewport::new(edge - 5, 0, 5, height)?,
        &capture(gpu, scene, FILTER, &[], Pattern::InvertSprites)?,
        [edge - 5, 0],
    );
    let inside = delta(
        &filtered,
        left,
        &capture(gpu, scene, FILTER, scope, Pattern::InvertSprites)?,
        [0, 0],
    );
    let smooth = softened(&plain, &filtered, left.width());
    let single = isolated(gpu, scene, left, FILTER, true, true)?;
    let standalone = delta(&filtered, left, &single, [0, 0]);
    let legacy = delta(
        &filtered,
        left,
        &isolated(gpu, scene, left, FILTER, true, false)?,
        [0, 0],
    );
    println!("{width} × {height}  промежуточные оттенки на диагоналях  {smooth} пикселей");
    println!("  Влияние 3D на полосу 2D  общий {bleed}  раздельный {scoped_bleed}");
    println!("  Влияние цвета спрайта на 3D  общий {colour_leak}  раздельный {inside}");
    println!(
        "  Максимум ΔRGBA8  спрайты {outside}  отдельный вид {standalone}  полноэкранный {legacy}"
    );
    if smooth < height as usize
        || bleed == 0
        || colour_leak == 0
        || scoped_bleed != 0
        || outside != 0
        || inside != 0
        || standalone != 0
        || legacy > 1
        || !alpha_matches(&plain, &filtered)
    {
        return Err("Не совпали границы, сглаживание или альфа".into());
    }
    gpu.resize(size[0], size[1])?;
    if filtered != capture(gpu, scene, FILTER, scope, Pattern::Normal)?
        || global != capture(gpu, scene, FILTER, &[], Pattern::Normal)?
        || plain != capture(gpu, scene, BASE, &[], Pattern::Normal)?
    {
        return Err("Размер, регистрация или отключение изменили контрольный кадр".into());
    }
    Ok(())
}
