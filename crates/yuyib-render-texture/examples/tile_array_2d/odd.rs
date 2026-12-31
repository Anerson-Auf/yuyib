//! Короткие строки 7×3, все 256 слоёв, мипы 7×3, 3×1 и 1×1.
//! Красный канал хранит индекс слоя, два других кодируют столбец и строку.

use yuyib_render_texture::TextureMipmapPolicy;

use super::{
    Cell, OffscreenRenderer, PreparedTextureArrayUpload, Result, Texture, TextureArrayLimits,
    TextureColorSpace, TextureSamplingPreset, TextureSize, TextureUploader, WIDTH, bind, draw,
    wgpu,
};

const COLUMNS: [u8; 7] = [10, 30, 70, 90, 40, 50, 60];

pub fn verify(
    host: &mut OffscreenRenderer,
    uploader: &mut TextureUploader,
    pipeline: &wgpu::RenderPipeline,
) -> Result<()> {
    let tile = Texture::new(TextureSize::new(7, 3)?).with_color_space(TextureColorSpace::Linear);
    let sources: Vec<Vec<u8>> = (0..=u8::MAX)
        .map(|k| {
            [0, 60, 120]
                .into_iter()
                .flat_map(|row| COLUMNS.into_iter().flat_map(move |col| [k, col, row, 255]))
                .collect()
        })
        .collect();
    let layers: Vec<_> = sources
        .iter()
        .map(|pixels| (&tile, pixels.as_slice()))
        .collect();
    let sampler = TextureSamplingPreset::PixelArt
        .sampler()
        .with_mipmaps(TextureMipmapPolicy::Generate);
    let prepared =
        PreparedTextureArrayUpload::rgba8(&layers, sampler, TextureArrayLimits::default())?;
    let tiles = uploader.upload_array(&prepared)?;
    let group = host.with_raw_gpu(|device, _| bind(device, pipeline, &tiles));
    let groups = [group.clone(), group];
    if tiles.layer_count() != 256 || tiles.sampling_diagnostics().mip_level_count() != 3 {
        return Err("wrong level or layer count in rectangular array".into());
    }
    for first in [0, 2] {
        let mut cells = Vec::new();
        // LOD 3 проверяет ограничение последним уровнем.
        for panel in 0..2 {
            for layer in 0..256 {
                cells.push(Cell {
                    x: panel * WIDTH / 2 + layer % 16 * 16,
                    y: layer / 16 * 16,
                    side: 16,
                    layer,
                    lod: f32::from(u8::try_from(first + panel)?),
                });
            }
        }
        let pixels = draw(host, pipeline, &groups, &cells, tiles.layer_count())?;
        for (i, &actual) in pixels.as_chunks::<4>().0.iter().enumerate() {
            let x = i % WIDTH as usize;
            let y = i / WIDTH as usize;
            let layer = u8::try_from(y / 16 * 16 + x / 16 % 16)?;
            let level = first + u32::from(x >= WIDTH as usize / 2);
            let u = (x % 16) * 2 + 1;
            let v = (y % 16) * 2 + 1;
            let expected = match level {
                0 => [layer, COLUMNS[u * 7 / 32], [0, 60, 120][v * 3 / 32], 255],
                1 => [layer, [20, 80, 50][u * 3 / 32], 60, 255],
                _ => [layer, 50, 60, 255],
            };
            if actual != expected {
                return Err(format!(
                    "layer={layer} lod={level} ({x},{y}) got {actual:?}, expected {expected:?}"
                )
                .into());
            }
        }
    }
    println!("Linear 7x3 layers=256 levels=3 lod_clamp=2 pixels=262144 exact");
    Ok(())
}
