use super::{CapturedFrameRgba8, Result};

#[derive(Debug)]
struct Edge {
    steps: f64,
    contact: f64,
}

#[derive(Debug)]
struct Metrics {
    vertical: Edge,
    horizontal: Edge,
    wall: u8,
    sky: u8,
    rail: u8,
}

fn pixel(frame: &CapturedFrameRgba8, x: u32, y: u32) -> &[u8] {
    let i = (y * frame.width() + x) as usize * 4;
    &frame.pixels()[i..i + 4]
}

// The contact bands follow straight rails. Along each band a flat receiver
// should have steady occlusion, while the mean contact must remain visible.
fn edge(length: u32, darkening: impl Fn(u32, u32) -> u8) -> Edge {
    const BAND: u32 = 8;
    let mut contact = 0u32;
    let mut steps = 0u32;
    for offset in 0..BAND {
        let mut previous = darkening(offset, 0);
        contact += u32::from(previous);
        for i in 1..length {
            let current = darkening(offset, i);
            steps += u32::from(current.abs_diff(previous));
            contact += u32::from(current);
            previous = current;
        }
    }
    Edge {
        steps: f64::from(steps) / f64::from((length - 1) * BAND),
        contact: f64::from(contact) / f64::from(length * BAND),
    }
}

fn metrics(base: &CapturedFrameRgba8, image: &CapturedFrameRgba8) -> Result<Metrics> {
    let (w, h) = (base.width(), base.height());
    if (w, h) != (image.width(), image.height()) || w < h * 3 / 2 || h < 256 {
        return Err("Не совпали размеры или контактная область слишком мала".into());
    }
    let mut peaks = [0; 3];
    let mut counts = [0_u32; 3];
    // Classify the unoccluded readback by material, not by an assumed raster edge.
    for (a, b) in base
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(image.pixels().as_chunks::<4>().0)
    {
        if a[3] != b[3] {
            return Err("SSAO изменил альфа-канал".into());
        }
        let zone = if a[3] < 255 {
            0 // clear
        } else if a[2] > a[0] {
            1 // distant wall
        } else if a[0] > a[1].saturating_mul(2) {
            2 // raised rail
        } else {
            continue;
        };
        counts[zone] += 1;
        for channel in 0..3 {
            peaks[zone] = peaks[zone].max(a[channel].abs_diff(b[channel]));
        }
    }
    if counts.into_iter().any(|count| count < 1024) {
        return Err(format!("Недостаточно контрольных пикселей {counts:?}").into());
    }
    let [sky, wall, rail] = peaks;
    let darkening = |x, y| pixel(base, x, y)[0].saturating_sub(pixel(image, x, y)[0]);
    let x_edge = (w * 50 - h * 15 + 50) / 100;
    let y_edge = (h * 44 + 50) / 100;
    let vertical = edge(h / 2, |offset, i| darkening(x_edge - 1 - offset, h / 4 + i));
    let horizontal = edge(h / 3, |offset, i| {
        darkening(w / 2 - h * 62 / 100 + i, y_edge - 1 - offset)
    });
    Ok(Metrics {
        vertical,
        horizontal,
        wall,
        sky,
        rail,
    })
}

fn check(raw: &Metrics, smooth: &Metrics) -> Result<()> {
    for (axis, before, after) in [
        ("X", &raw.horizontal, &smooth.horizontal),
        ("Y", &raw.vertical, &smooth.vertical),
    ] {
        if before.steps < 1.0 || after.steps > 0.45 * before.steps {
            return Err(format!("Ступеньки по {axis}  {before:?} -> {after:?}").into());
        }
        if before.contact < 8.0 || !(0.60..=1.40).contains(&(after.contact / before.contact)) {
            return Err(format!("Потерян контакт по {axis}  {before:?} -> {after:?}").into());
        }
    }
    if raw.wall < 2 || raw.sky < 2 || raw.rail < 2 {
        return Err(format!("Контроль без фильтра не воспроизводит утечку {raw:?}").into());
    }
    if smooth.wall != 0 || smooth.sky != 0 || smooth.rail != 0 {
        return Err(format!("Размытие пересекло границу глубины {smooth:?}").into());
    }
    Ok(())
}

pub(super) fn compare(
    base: &CapturedFrameRgba8,
    linear: &CapturedFrameRgba8,
    filtered: &CapturedFrameRgba8,
) -> Result<()> {
    let raw = metrics(base, linear)?;
    let smooth = metrics(base, filtered)?;
    println!(
        "{} × {}  линейный и двусторонний фильтр",
        base.width(),
        base.height()
    );
    for (axis, a, b) in [
        ("X", &raw.horizontal, &smooth.horizontal),
        ("Y", &raw.vertical, &smooth.vertical),
    ] {
        println!(
            "  {axis}  ступеньки {:.2} -> {:.2}  контакт {:.2} -> {:.2}",
            a.steps, b.steps, a.contact, b.contact
        );
    }
    println!(
        "  Максимум ΔRGB  стена {} -> {}  небо {} -> {}  планка {} -> {}",
        raw.wall, smooth.wall, raw.sky, smooth.sky, raw.rail, smooth.rail
    );
    check(&raw, &smooth)
}
