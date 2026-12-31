use crate::{Result, storage::read_limited};
use std::{
    io::Cursor,
    path::Path,
    sync::{Arc, OnceLock},
};

pub(crate) const MAX_PNG: u64 = 1024 * 1024;
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Atlas {
    name: String,
    encoded: Arc<[u8]>,
    rgba: Arc<[u8]>,
}

pub fn encode_rgba(width: u32, height: u32, data: &[u8]) -> Result<Vec<u8>> {
    if width == 0
        || height == 0
        || width > 4096
        || height > 4096
        || data.len() != (width * height * 4) as usize
    {
        return Err("Некорректный размер растра".into());
    }
    let mut buffer = Vec::new();
    let mut png = png::Encoder::new(&mut buffer, width, height);
    png.set_color(png::ColorType::Rgba);
    png.set_depth(png::BitDepth::Eight);
    let mut writer = png.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(data).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    Ok(buffer)
}

fn tile_pixels() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(64 * 32 * 4);
    for y in 0..32i32 {
        for u in 0..64i32 {
            let x = u % 32;
            let col = if u < 32 {
                match (x, y) {
                    (0, _) | (_, 0) => [29, 37, 48],
                    (1, _) | (_, 1) => [60, 74, 87],
                    (31, _) | (_, 31) => [32, 42, 54],
                    (4 | 28, 4 | 28) => [34, 43, 53],
                    (5 | 29, 4 | 28) => [66, 77, 89],
                    (9..=22, 16) | (16, 9..=22) => [48, 60, 74],
                    _ => {
                        let noise = (((x * 41 + y * 59 + x * y * 3) % 11) / 4) as u8;
                        [43 + noise, 55 + noise, 68 + noise]
                    }
                }
            } else {
                match (x, y) {
                    (0, _) | (_, 0) | (_, 31) | (31, _) => [20, 27, 36],
                    (_, 27..=30) => [54, 71, 86],
                    (_, 26) => [31, 44, 55],
                    (_, 24..=25) => [85, 105, 119],
                    (1..=30, 1..=2) | (1, 3..=23) => [178, 195, 205],
                    (30, 3..=23) => [83, 104, 121],
                    (4..=27, 5..=6) | (4..=27, 20..=21) => [96, 117, 131],
                    (5 | 26, 11..=14) => [76, 92, 104],
                    _ => [125, 146, 160],
                }
            };
            pixels.extend_from_slice(&[col[0], col[1], col[2], 255])
        }
    }
    pixels
}

impl Atlas {
    pub fn builtin() -> Self {
        static DEFAULT: OnceLock<Atlas> = OnceLock::new();
        DEFAULT
            .get_or_init(|| {
                let pixels = tile_pixels();
                Self {
                    name: "post07.png".into(),
                    encoded: encode_rgba(64, 32, &pixels).unwrap().into(),
                    rgba: pixels.into(),
                }
            })
            .clone()
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn bytes(&self) -> &[u8] {
        &self.encoded
    }
    pub fn pixels(&self) -> &[u8] {
        &self.rgba
    }
    pub fn open(path: &Path) -> Result<Self> {
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .ok_or("Укажите PNG")?;
        valid_name(name)?;
        let bytes = read_limited(path, MAX_PNG)?;
        Self::from_png(name, &bytes)
    }

    pub(crate) fn from_png(name: &str, bytes: &[u8]) -> Result<Self> {
        valid_name(name)?;
        if bytes.len() as u64 > MAX_PNG {
            return Err("Размер атласа превышает 1 МиБ".into());
        }
        let rgba = Self::decode(bytes, 64, 32)?;
        Ok(Self {
            name: name.into(),
            encoded: bytes.into(),
            rgba: rgba.into(),
        })
    }

    pub fn compose(floor: &Path, wall: &Path, out: &Path) -> Result<Self> {
        let name = out
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or("Задайте имя набора плиток")?;
        valid_name(name)?;
        let single = |path: &Path| {
            let bytes = read_limited(path, MAX_PNG)?;
            Self::decode(&bytes, 32, 32).map_err(|why| format!("{}. {why}", path.display()))
        };
        let left = single(floor)?;
        let right = single(wall)?;
        let mut rgba = Vec::with_capacity(64 * 32 * 4);
        for (a, b) in left
            .as_chunks::<128>()
            .0
            .iter()
            .zip(right.as_chunks::<128>().0)
        {
            rgba.extend_from_slice(a);
            rgba.extend_from_slice(b);
        }
        let encoded = encode_rgba(64, 32, &rgba)?;
        crate::write_new(out, &encoded)?;
        Ok(Self {
            name: name.into(),
            encoded: encoded.into(),
            rgba: rgba.into(),
        })
    }

    pub(crate) fn decode(bytes: &[u8], width: u32, height: u32) -> Result<Vec<u8>> {
        if !(1..=4096).contains(&width) || !(1..=4096).contains(&height) {
            return Err("Некорректный размер растра".into());
        }
        let size = (width * height * 4) as usize;
        let mut decoder = png::Decoder::new(Cursor::new(bytes));
        decoder.set_limits(png::Limits {
            bytes: size + 4 * 1024 * 1024,
        });
        decoder.set_ignore_text_chunk(true);
        decoder.set_ignore_iccp_chunk(true);
        decoder.set_transformations(png::Transformations::normalize_to_color8());
        let mut image = decoder
            .read_info()
            .map_err(|e| format!("Ошибка PNG. {e}"))?;
        if image.info().size() != (width, height) || image.info().animation_control.is_some() {
            return Err(format!("Нужен обычный PNG {width} × {height} пикселя"));
        }
        let mut raw = vec![0; size];
        let frame = image
            .next_frame(&mut raw)
            .map_err(|e| format!("Пиксели PNG не прочитаны. {e}"))?;
        image.finish().map_err(|e| format!("Повреждён PNG. {e}"))?;
        if frame.color_type == png::ColorType::Rgba {
            return Ok(raw);
        }
        let mut pixels = Vec::with_capacity(size);
        for px in raw[..frame.buffer_size()].chunks_exact(frame.color_type.samples()) {
            match px {
                [l] => pixels.extend([*l, *l, *l, 255]),
                [l, a] => pixels.extend([*l, *l, *l, *a]),
                [r, g, b] => pixels.extend([*r, *g, *b, 255]),
                [r, g, b, a] => pixels.extend([*r, *g, *b, *a]),
                _ => return Err("Проверьте цветовой формат PNG".into()),
            }
        }
        Ok(pixels)
    }
    pub(crate) fn local(folder: &Path, name: &str) -> Result<Self> {
        valid_name(name)?;
        let path = folder.join(name);
        if path.canonicalize().ok().as_deref().and_then(Path::parent) != Some(folder)
            || !std::fs::read_dir(folder)
                .map_err(|e| e.to_string())?
                .flatten()
                .any(|e| e.file_name() == name)
        {
            return Err(format!("Сверьте имя и регистр локального атласа {name}"));
        }
        Self::open(&path)
    }
}

/// Validate a portable atlas basename before joining it to a local directory.
pub fn valid_name(name: &str) -> Result<()> {
    let stem = name.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    if !name.ends_with(".png")
        || stem.is_empty()
        || name.len() > 80
        || reserved
        || !name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_.".contains(&c))
    {
        return Err("Имя атласа должно заканчиваться на .png и содержать только латиницу, цифры, дефис, точку и подчёркивание".into());
    }
    Ok(())
}
