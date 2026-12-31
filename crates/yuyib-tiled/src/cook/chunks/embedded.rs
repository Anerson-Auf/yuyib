//! YDIR 2 binds a single PNG by its dependency index in YMAP.
//! The framing checks below are shared with the multi-image directory.

use super::{ChunkError::Invalid, ImportedTiledMap, Result};
use crate::cook::atlas;
use yuyib_assets::CookManifest;

/// Сжатая текстура одного или нескольких тайлсетов, общая для всех окон карты.
/// Хост проверяет свой бюджет декодирования, CRC и фактический размер пикселей.
#[derive(Debug, Eq, PartialEq)]
pub struct ChunkAtlas {
    /// Логическое имя из Tiled. Не используйте его как путь к файлу.
    pub image_uri: String,
    /// Ожидаемые ширина и высота в пикселях, сверенные с IHDR.
    pub image_pixel_size: [u32; 2],
    /// Исходные байты PNG без декодирования пикселей.
    pub png: Vec<u8>,
}

fn binding<'a>(map: &ImportedTiledMap, scene: &'a CookManifest) -> Result<(u8, &'a str)> {
    if map.tilesets().len() != 1 || !(1..=2).contains(&scene.dependencies.len()) {
        return Err(Invalid("expected one tileset and its PNG dependency"));
    }
    let slot = scene
        .dependencies
        .iter()
        .position(|uri| uri == map.image_uri())
        .ok_or(Invalid(
            "chunk atlas URI missing from template dependencies",
        ))?;
    // The stamped manifest already guarantees equal lengths and unique names.
    Ok((
        u8::try_from(slot).map_err(|_| Invalid("PNG dependency index"))?,
        &scene.dependency_fingerprints[slot],
    ))
}

#[cfg(feature = "source-import")]
pub(super) fn source<'a>(
    plan: &crate::MapPlan,
    inputs: &crate::cook::cache::Inputs<'a>,
) -> Result<&'a [u8]> {
    let [tileset] = plan.tilesets.as_slice() else {
        return Err(Invalid("chunk atlas requires exactly one tileset"));
    };
    let uri = tileset.image_uri();
    let png = inputs
        .get(uri)
        .ok_or_else(|| super::MapCookError::MissingDependency(uri.to_owned()))?
        .bytes;
    if inputs.len() != plan.dependencies.len() {
        return Err(Invalid("unexpected chunk atlas input"));
    }
    super::limit("PNG bytes", png.len(), atlas::MAX_PNG_BYTES)?;
    check_source(tileset.image_pixel_size(), png)?;
    Ok(png)
}

#[cfg(feature = "source-import")]
pub(super) fn check_source(size: [u32; 2], png: &[u8]) -> Result<()> {
    // Reject damaged input before publishing a freshly stamped atlas.
    inspect_png(size, png, |block, expected| {
        let mut crc = flate2::Crc::new();
        crc.update(block);
        if crc.sum().to_be_bytes() != expected {
            return Err(Invalid("PNG source CRC mismatch"));
        }
        Ok(())
    })
}

#[cfg(feature = "source-import")]
pub(super) fn encode(
    map: &ImportedTiledMap,
    scene: &CookManifest,
    png: &[u8],
) -> Result<(u8, yuyib_assets::CookedArtifact)> {
    let (slot, hash) = binding(map, scene)?;
    Ok((
        slot,
        yuyib_assets::CookedArtifact {
            manifest: atlas::atlas_manifest(hash.to_owned()),
            bytes: png.to_vec(),
        },
    ))
}

pub(super) fn check_reference(
    map: &ImportedTiledMap,
    scene: &CookManifest,
    slot: u8,
    hash: &str,
) -> Result<()> {
    let (expected, fingerprint) = binding(map, scene)?;
    if slot != expected {
        return Err(Invalid("wrong PNG dependency index in chunk directory"));
    }
    if hash != fingerprint {
        return Err(Invalid(
            "chunk atlas does not match the template fingerprint",
        ));
    }
    Ok(())
}

// Opening already verified the full artifact against both the pack and YMAP.
// Pixel decoding and decoder-specific limits remain the responsibility of the host.
pub(in crate::cook) fn check_png(size: [u32; 2], png: &[u8]) -> Result<()> {
    inspect_png(size, png, |_, _| Ok(()))
}

pub(in crate::cook) fn check_header(size: [u32; 2], png: &[u8]) -> Result<()> {
    atlas::check_png_header(size, png)?;
    if size.iter().any(|&v| v == 0 || v > i32::MAX as u32) {
        return Err(Invalid("PNG dimensions out of range"));
    }
    // The complete first IHDR is present. Validate its format without inflating IDAT.
    match &png[24..29] {
        [1 | 2 | 4 | 8 | 16, 0, 0, 0, 0 | 1]
        | [1 | 2 | 4 | 8, 3, 0, 0, 0 | 1]
        | [8 | 16, 2 | 4 | 6, 0, 0, 0 | 1] => {}
        _ => return Err(Invalid("invalid PNG header parameters")),
    }
    Ok(())
}

// PNG 3, sections 5.3 and 11.2. CRC covers the type and data, excluding length.
// Keep zero-length IDATs in the sequence, but require some data overall.
fn inspect_png(
    size: [u32; 2],
    png: &[u8],
    check: impl Fn(&[u8], [u8; 4]) -> Result<()>,
) -> Result<()> {
    check_header(size, png)?;
    let chunks = &png[8..];
    let mut rest = chunks;
    let mut image_bytes = None;
    let mut ended = false;
    while let Some((length, tail)) = rest.split_first_chunk::<4>() {
        let len = u32::from_be_bytes(*length) as usize;
        let (block, tail) = len
            .checked_add(4)
            .and_then(|n| tail.split_at_checked(n))
            .ok_or(Invalid("truncated PNG chunk"))?;
        let (crc, next) = tail
            .split_first_chunk::<4>()
            .ok_or(Invalid("truncated PNG CRC"))?;
        check(block, *crc)?;
        match &block[..4] {
            b"IHDR" if rest.len() != chunks.len() => return Err(Invalid("duplicate PNG header")),
            b"IDAT" if ended => return Err(Invalid("non-contiguous PNG image data")),
            b"IDAT" => *image_bytes.get_or_insert(0) += len,
            b"IEND" if image_bytes.unwrap_or(0) == 0 => {
                return Err(Invalid("missing PNG image data"));
            }
            b"IEND" if len != 0 || !next.is_empty() => return Err(Invalid("invalid PNG end")),
            b"IEND" => return Ok(()),
            _ => ended = image_bytes.is_some(),
        }
        rest = next;
    }
    Err(Invalid("missing PNG end"))
}
