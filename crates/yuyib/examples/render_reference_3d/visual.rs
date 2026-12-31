use yuyib::render::CapturedFrameRgba8;

use super::{FULL, ODD, Result, SMALL, golden, scenes::Shot};

const MAX_ERROR: u8 = 5;
type Rgb = [u8; 3];

// The projection keeps vertical FOV. All coordinates refer to the 960 × 540 image.
#[derive(Clone, Copy)]
struct Probe(&'static str, [usize; 4], Rgb);

const SHADOW: Probe = Probe("тень под окном", [730, 289, 118, 12], [54, 30, 21]);
const COPPER: Probe = Probe("отражение на меди", [265, 299, 28, 21], [167, 77, 25]);
const SKY: Probe = Probe("небо", [546, 59, 96, 55], [158, 190, 209]);
const BACK: Probe = Probe("фон за стеклом", [197, 188, 28, 28], [13, 67, 102]);
const TUBE: Probe = Probe("открытая трубка", [590, 250, 20, 44], [249, 125, 42]);
const GLASS: Probe = Probe("трубка за стеклом", [373, 243, 21, 24], [135, 117, 104]);

const OUTDOOR: &[Probe] = &[
    SHADOW,
    Probe("свет на плитке", [625, 468, 68, 31], [230, 210, 174]),
    SKY,
    Probe("блик на кольце", [432, 156, 62, 34], [143, 99, 68]),
    Probe("тени колонн", [254, 360, 120, 56], [151, 146, 130]),
];
const INDOOR: &[Probe] = &[
    COPPER,
    Probe("керамика", [490, 220, 36, 65], [200, 198, 181]),
    Probe("сталь", [610, 262, 34, 46], [90, 107, 122]),
    Probe("постамент", [400, 390, 90, 8], [152, 138, 114]),
];
const DISPLAY: &[Probe] = &[
    TUBE,
    GLASS,
    BACK,
    Probe("полосы под стеклом", [219, 187, 115, 147], [59, 120, 153]),
    Probe("открытая полоса", [662, 190, 7, 70], [197, 239, 241]),
];

struct View<'a> {
    rgba: &'a [[u8; 4]],
    width: usize,
    height: usize,
}

impl<'a> View<'a> {
    fn new(rgba: &'a [u8], size: [u32; 2]) -> Result<Self> {
        if !matches!(size, FULL | SMALL | ODD) || rgba.len() != (size[0] * size[1] * 4) as usize {
            return Err(format!("Неверный размер RGBA8 {size:?}, {} байт", rgba.len()).into());
        }
        let rgba = rgba.as_chunks::<4>().0;
        if rgba.iter().any(|p| p[3] != 255) {
            return Err("Ожидался непрозрачный результат композиции".into());
        }
        Ok(Self {
            rgba,
            width: size[0] as usize,
            height: size[1] as usize,
        })
    }

    fn mean(&self, area: [usize; 4]) -> Result<Rgb> {
        let [x, y, width, height] = area;
        let [base_width, base_height] = SMALL.map(|v| v as usize);
        // Keep vertical FOV and round only after subtracting the horizontal crop.
        let crop = (base_width * self.height - self.width * base_height) / 2;
        if width == 0
            || height == 0
            || width > base_width.saturating_sub(x)
            || height > base_height.saturating_sub(y)
            || x * self.height < crop
            || (x + width) * self.height > crop + self.width * base_height
        {
            return Err(format!("Область {area:?} пуста или выходит за границы кадра").into());
        }
        let round = |value| (value + base_height / 2) / base_height;
        let [left, right] = [x, x + width].map(|u| round(u * self.height - crop));
        let [top, bottom] = [y, y + height].map(|v| round(v * self.height));
        let mut sum = [0u32; 3];
        for row in top..bottom {
            let start = row * self.width;
            for pixel in &self.rgba[start + left..start + right] {
                for (total, channel) in sum.iter_mut().zip(pixel) {
                    *total += u32::from(*channel);
                }
            }
        }
        let count = u32::try_from((right - left) * (bottom - top))?;
        let [red, green, blue] = sum.map(|v| (v + count / 2) / count);
        Ok([red.try_into()?, green.try_into()?, blue.try_into()?])
    }

    fn check(&self, probe: Probe) -> Result<()> {
        let Probe(label, area, expected) = probe;
        let rgb = self.mean(area)?;
        if errors(rgb, expected).into_iter().any(|d| d > MAX_ERROR) {
            return Err(format!(
                "{label} {area:?}, получено {rgb:?}, ожидалось {expected:?} ±{MAX_ERROR}"
            )
            .into());
        }
        Ok(())
    }

    fn compare(&self, shot: Shot) -> Result<(f64, u8)> {
        let (grid, probes) = match shot {
            Shot::Courtyard => (&golden::COURTYARD, OUTDOOR),
            Shot::Gallery => (&golden::GALLERY, INDOOR),
            Shot::Lightbox => (&golden::LIGHTBOX, DISPLAY),
            _ => return Err("Для изменённой сцены нет отдельного эталона".into()),
        };
        for &probe in probes {
            self.check(probe)?;
        }
        self.compare_grid(grid)
    }

    fn compare_grid(&self, grid: &[u32; 16 * 9]) -> Result<(f64, u8)> {
        let mut total = 0u32;
        let mut channels = 0;
        let mut maximum = 0;
        for (index, color) in grid.iter().enumerate() {
            let (x, y) = (index % 16, index / 16);
            // The narrower projection clips both outer columns.
            if self.width == ODD[0] as usize && (x == 0 || x == 15) {
                continue;
            }
            let [_, red, green, blue] = color.to_be_bytes();
            let rgb = self.mean([x * 60, y * 60, 60, 60])?;
            for delta in errors(rgb, [red, green, blue]) {
                if delta > MAX_ERROR {
                    return Err(format!(
                        "Плитка ({x}, {y}), получено {rgb:?}, ожидалось [{red}, {green}, {blue}] ±{MAX_ERROR}"
                    ).into());
                }
                maximum = maximum.max(delta);
                total += u32::from(delta);
                channels += 1;
            }
        }
        let mean = f64::from(total) / f64::from(channels);
        if mean > 1.0 {
            return Err(format!("Средняя ошибка RGB {mean:.2} выше 1").into());
        }
        Ok((mean, maximum))
    }
}

fn errors(a: Rgb, b: Rgb) -> Rgb {
    std::array::from_fn(|i| a[i].abs_diff(b[i]))
}

#[derive(serde::Serialize)]
pub(super) struct Grid {
    pub size: [u32; 2],
    pub mean_rgb_error: f64,
    pub max_rgb_error: u8,
}

pub(super) fn verify(shot: Shot, frame: &CapturedFrameRgba8) -> Result<Grid> {
    let size = [frame.width(), frame.height()];
    let (mean_rgb_error, max_rgb_error) = View::new(frame.pixels(), size)?.compare(shot)?;
    Ok(Grid {
        size,
        mean_rgb_error,
        max_rgb_error,
    })
}

#[derive(serde::Serialize)]
pub(super) struct Control {
    pub shot: Shot,
    pub region: &'static str,
    pub reference: Rgb,
    pub observed: Rgb,
}

pub(super) fn negative(shot: Shot, frame: &CapturedFrameRgba8) -> Result<Control> {
    let (parent, probe, changed, anchor) = match shot {
        Shot::NoShadow => (Shot::Courtyard, SHADOW, [141, 61, 34], SKY),
        Shot::NoReflection => (
            Shot::Gallery,
            COPPER,
            [7, 3, 1],
            Probe(
                "керамика без окружения",
                [490, 220, 36, 65],
                [195, 192, 175],
            ),
        ),
        Shot::NoEmission => (Shot::Lightbox, TUBE, [15, 18, 21], BACK),
        Shot::NoPane => (Shot::Lightbox, GLASS, [246, 121, 38], TUBE),
        _ => return Err("Ожидался отрицательный контроль".into()),
    };
    let view = View::new(frame.pixels(), [frame.width(), frame.height()])?;
    // A blank, unrelated or unchanged frame must never count as a successful control.
    view.check(anchor)?;
    view.check(Probe(probe.0, probe.1, changed))?;
    if view.check(probe).is_ok() || view.compare(parent).is_ok() {
        return Err(format!("{shot:?} прошёл проверку {parent:?}").into());
    }
    Ok(Control {
        shot,
        region: probe.0,
        reference: probe.2,
        observed: view.mean(probe.1)?,
    })
}

pub(super) fn restored(before: &[u8], after: &[u8]) -> Result<()> {
    if before.len() != (FULL[0] * FULL[1] * 4) as usize || before.len() != after.len() {
        return Err("Изменился размер полного кадра".into());
    }
    if let Some(i) = before.iter().zip(after).position(|(a, b)| a != b) {
        let x = i / 4 % FULL[0] as usize;
        let y = i / 4 / FULL[0] as usize;
        return Err(format!(
            "Изменился пиксель ({x}, {y}), канал {}, было {}, стало {}",
            i % 4,
            before[i],
            after[i]
        )
        .into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimensions_alpha_and_blank_images_are_checked_before_acceptance() {
        let mut pixels = [0, 0, 0, 255].repeat((SMALL[0] * SMALL[1]) as usize);
        assert!(View::new(&pixels, [u32::MAX, u32::MAX]).is_err());
        assert!(View::new(&pixels[1..], SMALL).is_err());
        let view = View::new(&pixels, SMALL).unwrap();
        for shot in Shot::SCENES {
            assert!(view.compare(shot).is_err());
        }
        pixels[3] = 0;
        assert!(View::new(&pixels, SMALL).is_err());
    }

    #[test]
    fn grid_rejects_a_single_bad_tile_and_global_bias() {
        let pixels = [32, 48, 64, 255].repeat((SMALL[0] * SMALL[1]) as usize);
        let view = View::new(&pixels, SMALL).unwrap();
        let mut grid = [0x20_30_40; 16 * 9];
        grid[143] = 0x25_30_40;
        assert!(view.compare_grid(&grid).is_ok());
        grid[143] = 0x26_30_40;
        assert!(view.compare_grid(&grid).is_err());
        assert!(view.compare_grid(&[0x22_32_42; 16 * 9]).is_err());
    }

    #[test]
    fn projection_keeps_the_center_at_odd_width() {
        let mut pixels = [16, 32, 48, 255].repeat((ODD[0] * ODD[1]) as usize);
        let center = 4 * ((ODD[1] / 2 * ODD[0] + ODD[0] / 2) as usize);
        pixels[center] = 172;
        let view = View::new(&pixels, ODD).unwrap();
        assert_eq!(view.mean([479, 269, 2, 2]).unwrap(), [33, 32, 48]);
        assert!(view.compare_grid(&[0x10_20_30; 16 * 9]).is_ok());
        assert!(view.mean([0, 0, 60, 60]).is_err());
        assert!(view.mean([900, 0, 60, 60]).is_err());
        assert!(view.mean([480, 270, 0, 2]).is_err());
    }

    #[test]
    fn resize_detects_even_one_changed_channel_in_the_last_pixel() {
        let first = vec![255; (FULL[0] * FULL[1] * 4) as usize];
        let mut second = first.clone();
        assert!(restored(&first, &second).is_ok());
        *second.last_mut().unwrap() = 254;
        let error = restored(&first, &second).unwrap_err().to_string();
        assert!(error.contains("(1919, 1079)"));
        assert!(restored(&first, &second[1..]).is_err());
    }
}
