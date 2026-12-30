use crate::{Map, PROFILE, Result, TILE, encode_rgba, format, write_new};
use serde::Serialize;
use std::{
    io::{Cursor, Write},
    path::Path,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Output {
    Png,
    Glb,
    Json,
    Zip,
}

impl Output {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Glb => "glb",
            Self::Json => "json",
            Self::Zip => "zip",
        }
    }
}
#[derive(Serialize)]
struct Export<'a> {
    format: &'static str,
    width: u32,
    height: u32,
    tile_size: u32,
    atlas: &'a str,
    floor: &'a [u8],
    walls: &'a [u8],
    logic: &'a [crate::Marker],
}

impl Map {
    pub fn export(&self, kind: Output, path: &Path) -> Result<()> {
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(kind.extension()))
        {
            return Err(format!("Выберите файл .{}", kind.extension()));
        }
        let bytes = self.to_bytes(kind)?;
        write_new(path, &bytes)
    }
    pub fn to_bytes(&self, kind: Output) -> Result<Vec<u8>> {
        self.ensure_valid()?;
        match kind {
            Output::Json => self.json(),
            Output::Png => self.preview(),
            Output::Glb => crate::blockout::encode(self),
            Output::Zip => self.bundle(),
        }
    }
    fn json(&self) -> Result<Vec<u8>> {
        let doc = Export {
            format: PROFILE,
            width: self.width,
            height: self.height,
            tile_size: TILE,
            atlas: self.atlas.name(),
            floor: &self.floor,
            walls: &self.walls,
            logic: &self.markers,
        };
        let mut bytes = serde_json::to_vec(&doc).map_err(|e| e.to_string())?;
        bytes.push(b'\n');
        Ok(bytes)
    }
    fn preview(&self) -> Result<Vec<u8>> {
        encode_rgba(
            self.width * TILE,
            self.height * TILE,
            &self.preview_pixels(),
        )
    }
    pub(crate) fn preview_pixels(&self) -> Vec<u8> {
        let (w, h) = (self.width * TILE, self.height * TILE);
        let mut pixels = vec![0u8; (w * h * 4) as usize];
        let source = self.atlas.pixels();
        for c in self.cells() {
            let wall = self.walls[self.index(c)] == 2;
            for dy in 0..TILE {
                let target = ((c.y * TILE + dy) * w + c.x * TILE) as usize * 4;
                let start = dy as usize * 64 * 4;
                let row = &mut pixels[target..target + 128];
                row.copy_from_slice(&source[start..start + 128]);
                if wall {
                    for (dst, src) in row
                        .as_chunks_mut::<4>()
                        .0
                        .iter_mut()
                        .zip(source[start + 128..start + 256].as_chunks::<4>().0)
                    {
                        over(dst, src);
                    }
                }
            }
        }
        for m in &self.markers {
            let (x, y) = m.cell.center();
            for dy in -10i32..=10 {
                for dx in -10i32..=10 {
                    let color = match dx.abs() + dy.abs() {
                        0..=3 => [28, 38, 47, 255],
                        4..=8 => [255, 195, 86, 255],
                        9..=10 => [18, 25, 32, 255],
                        _ => continue,
                    };
                    let pos = ((y as i32 + dy) * w as i32 + x as i32 + dx) as usize * 4;
                    pixels[pos..pos + 4].copy_from_slice(&color);
                }
            }
        }
        pixels
    }
    fn bundle(&self) -> Result<Vec<u8>> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut put = |name: &str, data: &[u8]| -> Result<()> {
            zip.start_file(
                name,
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
            )
            .map_err(|e| e.to_string())?;
            zip.write_all(data).map_err(|e| e.to_string())
        };
        put("map.tmx", format::encode(self).as_bytes())?;
        put(self.atlas.name(), self.atlas.bytes())?;
        put("map.json", &self.json()?)?;
        put("views/preview.png", &self.preview()?)?;
        Ok(zip.finish().map_err(|e| e.to_string())?.into_inner())
    }
}
fn over(dst: &mut [u8], src: &[u8]) {
    let a = src[3] as u32 * 255;
    let b = dst[3] as u32 * (255 - src[3] as u32);
    if a + b == 0 {
        return;
    }
    for i in 0..3 {
        dst[i] = ((src[i] as u32 * a + dst[i] as u32 * b + (a + b) / 2) / (a + b)) as u8;
    }
    dst[3] = ((a + b + 127) / 255) as u8;
}
