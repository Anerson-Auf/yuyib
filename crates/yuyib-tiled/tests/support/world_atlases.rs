//! CPU frame extraction for the two-floor `LDtk` fixture.

use yuyib_2d::{PixelPoint, Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::{ExtractedTiles2d, TileViewport2d, extract_tiles_2d};
use yuyib_tiled::cook::world::{LdtkAtlasWorldPack, LoadedLdtkLevels2d};

pub const LOWER: &str = "00000000-0000-4000-8000-000000000001";
pub const UPPER: &str = "00000000-0000-4000-8000-000000000002";

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

pub fn frame(loaded: &LoadedLdtkLevels2d) -> Result<ExtractedTiles2d> {
    #[expect(
        clippy::default_trait_access,
        reason = "the ECS world is inferred from extract_tiles_2d without a direct ECS dependency"
    )]
    let mut scene = Default::default();
    let viewport = TileViewport2d::new([-40., -16.], [64., 48.])?;
    let Some(active) = loaded.levels.active() else {
        return Ok(extract_tiles_2d(&mut scene, viewport));
    };
    scene.spawn(active.map.clone());
    let layers = loaded.layers(&active.id).ok_or("missing active layers")?;
    for layer in &layers.additional {
        scene.spawn(layer.clone());
    }
    Ok(extract_tiles_2d(&mut scene, viewport))
}

#[expect(
    clippy::float_cmp,
    reason = "the fixture uses exactly representable whole pixels"
)]
pub fn transitions(pack: &LdtkAtlasWorldPack) -> Result<[usize; 3]> {
    let [tall, wide] = pack.atlases.images() else {
        return Err("expected two embedded PNGs".into());
    };
    if tall.image_pixel_size != [10, 19] || wide.image_pixel_size != [16, 8] {
        return Err("unexpected atlas sizes".into());
    }
    let mut textures = Assets::new();
    let mut handles = Vec::new();
    for image in pack.atlases.images() {
        // A renderer would decode image.png and upload it once under this handle.
        let [w, h] = image.image_pixel_size;
        handles.push(textures.insert(Texture::new(TextureSize::new(w, h)?)));
    }
    let mut loaded = pack.bind_levels(&[LOWER, UPPER], &textures, &handles, [1.; 2])?;
    if loaded.visual_cells() != 36 || !frame(&loaded)?.is_empty() {
        return Err("unexpected initial selection".into());
    }
    for (iid, expected) in [(LOWER, 8), (UPPER, 4)] {
        let path = loaded.navigation(iid)?.find_path([0, 0], [3, 0]);
        if path.is_none_or(|p| p.len() != expected) {
            return Err("unexpected route across floor".into());
        }
    }

    let start = loaded.activate_at_px(LOWER, [4., 4.])?;
    let saved = loaded.active_point(start).ok_or("missing return point")?;
    let lower = frame(&loaded)?;
    let marker = loaded
        .layers(UPPER)
        .and_then(|l| l.objects.first())
        .and_then(|layer| layer.objects().first())
        .ok_or("missing marker")?
        .position_px();
    let entry = loaded.activate_at_px(UPPER, marker)?;
    let upper = frame(&loaded)?;
    let back = loaded.activate_at_px(&saved.iid, saved.local_px)?;
    let restored = frame(&loaded)?;
    if lower == upper
        || lower != restored
        || back != start
        || start != [-28., -4.]
        || entry != [-20., -4.]
    {
        return Err("unexpected active frame or return point".into());
    }
    let [first, last] = lower.draws() else {
        return Err("expected two lower draws".into());
    };
    let [top, bottom, shared] = upper.draws() else {
        return Err("expected two upper draws and a shared overlay".into());
    };
    for (draw, image, [x, y], position, size) in [
        (first, 1, [8, 0], [-28., -4.], [-8., 8.]),
        (last, 1, [0, 0], [-4., 12.], [8., 8.]),
        (top, 0, [1, 1], [-20., -4.], [8., 8.]),
        (bottom, 0, [1, 10], [4., 12.], [-8., -8.]),
        (shared, 1, [8, 0], [-10., -5.], [8., -8.]),
    ] {
        if draw.region.texture() != handles[image]
            || draw.region.origin() != (PixelPoint { x, y })
            || draw.position != position
            || draw.size != size
        {
            return Err(format!("unexpected atlas or transform at {position:?}").into());
        }
    }
    Ok([lower.len(), upper.len(), restored.len()])
}
