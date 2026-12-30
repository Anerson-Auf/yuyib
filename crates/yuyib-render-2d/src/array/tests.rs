use super::*;
use crate::{Camera2d, SpriteClipRect2d, SpriteDraw, pack_ordered, prepare_batch};
use wgpu::util::{DeviceExt, TextureDataOrder};
use yuyib_2d::{PixelPoint, Texture, TextureRegion};
use yuyib_assets::Assets;
use yuyib_render::{ClearColor, OffscreenRenderer};

fn handles<const N: usize>() -> [TextureHandle; N] {
    let mut assets = Assets::new();
    let size = TextureSize::new(8, 8).unwrap();
    std::array::from_fn(|_| assets.insert(Texture::new(size)))
}

fn draw(handle: TextureHandle) -> SpriteDraw {
    let size = TextureSize::new(8, 8).unwrap();
    SpriteDraw::new(TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap())
}

#[test]
fn layer_table_rejects_bad_counts_and_repeated_assets_before_packing() {
    let [a, b] = handles();
    let err =
        |ids: &[TextureHandle], depth, limit| SpriteLayers::new(ids, depth, limit).unwrap_err();
    assert_eq!(err(&[], 1, 256), SpriteArrayError2d::Empty);
    assert_eq!(
        err(&[a, b], 2, 1),
        SpriteArrayError2d::LayerLimit {
            actual: 2,
            maximum: 1
        }
    );
    assert_eq!(
        err(&[a; 257], 257, 512),
        SpriteArrayError2d::LayerLimit {
            actual: 257,
            maximum: 256
        }
    );
    assert_eq!(
        err(&[a], 2, 256),
        SpriteArrayError2d::LayerCount {
            handles: 1,
            layers: 2
        }
    );
    assert_eq!(
        err(&[a, b, a], 3, 256),
        SpriteArrayError2d::DuplicateHandle {
            first: 0,
            repeated: 2
        }
    );
}

#[test]
fn painter_order_is_independent_of_physical_layer_and_unknown_regions_fail() {
    let [a, b, c, missing] = handles();
    let layers = Arc::new(SpriteLayers::new(&[a, b, c], 3, 256).unwrap());
    let prepare = |draws| {
        prepare_batch(
            a,
            TextureSize::new(8, 8).unwrap(),
            Some(layers.clone()),
            draws,
        )
    };
    let batch = prepare(vec![
        draw(b).with_layer(9),
        draw(c),
        draw(a),
        draw(c),
        draw(b).with_layer(-1),
    ])
    .unwrap();
    let indices: Vec<_> = batch
        .instances
        .iter()
        .map(|instance| instance.array_layer)
        .collect();
    assert_eq!(indices, [1, 2, 0, 2, 1]);
    assert_eq!(
        prepare(vec![draw(missing)]).unwrap_err(),
        SpriteRenderError::DrawTextureMismatch {
            expected: a,
            actual: missing
        }
    );
    assert!(matches!(
        prepare_batch(a, TextureSize::new(4, 8).unwrap(), Some(layers), [draw(c)]),
        Err(SpriteRenderError::RegionOutsideBatchTexture { .. })
    ));
}

#[test]
fn ordered_run_stops_before_another_binding_and_always_makes_progress() {
    let [a, b, foreign] = handles();
    let layers = Arc::new(SpriteLayers::new(&[a, b], 2, 256).unwrap());
    let run = |draws: &[SpriteDraw]| {
        pack_ordered(
            a,
            TextureSize::new(8, 8).unwrap(),
            Some(layers.clone()),
            draws,
            true,
        )
    };
    let draws = [draw(b), draw(a), draw(foreign), draw(b)];
    let batch = run(&draws).unwrap();
    assert_eq!(batch.len(), 2);
    assert_eq!(batch.instances[0].array_layer, 1);
    assert_eq!(batch.instances[1].array_layer, 0);
    assert!(matches!(
        run(&draws[batch.len()..]),
        Err(SpriteRenderError::DrawTextureMismatch { actual, .. }) if actual == foreign
    ));
    assert!(run(&[]).unwrap().is_empty());
    assert_eq!(
        run(&[draw(a), draw(b).with_size([1.0, 0.0])]).unwrap_err(),
        SpriteRenderError::ZeroSizeDraw
    );
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_array_rejects_invalid_bindings_and_samples_full_mip_chain_inside_clip() {
    let mut host = OffscreenRenderer::new(16, 8).unwrap();
    let [a, b, c] = handles();
    let clear = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
    let image = host
        .render_and_capture_rgba8(clear, |frame| {
            let device = frame.device();
            let mut renderer = SpriteRenderer::new_for_frame(frame);
            let desc = wgpu::TextureDescriptor {
                label: Some("array layer and LOD probes"),
                size: wgpu::Extent3d {
                    width: 8,
                    height: 8,
                    depth_or_array_layers: 3,
                },
                mip_level_count: 4,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            };
            let mut data = Vec::new();
            for layer in 0..3 {
                for mip in 0..4 {
                    data.extend([32 + layer * 64, mip * 64, 0, 255].repeat(64 >> (2 * mip)));
                }
            }
            let texture = device.create_texture_with_data(
                frame.queue(),
                &desc,
                TextureDataOrder::LayerMajor,
                &data,
            );
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                min_filter: wgpu::FilterMode::Linear,
                mag_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..Default::default()
            });
            let compare = device.create_sampler(&wgpu::SamplerDescriptor {
                compare: Some(wgpu::CompareFunction::Less),
                ..Default::default()
            });
            let bind = |t, s| renderer.bind_texture_array(&[a, b, c], t, s);
            let wrong = device.create_texture(&wgpu::TextureDescriptor {
                format: wgpu::TextureFormat::R8Unorm,
                ..desc.clone()
            });
            assert!(matches!(
                bind(&wrong, &sampler),
                Err(SpriteArrayError2d::UnsupportedFormat(_))
            ));
            let unbound = device.create_texture(&wgpu::TextureDescriptor {
                usage: wgpu::TextureUsages::COPY_DST,
                ..desc
            });
            assert!(matches!(
                bind(&unbound, &sampler),
                Err(SpriteArrayError2d::MissingTextureBinding)
            ));
            assert!(matches!(
                bind(&texture, &compare),
                Err(SpriteArrayError2d::Validation(_))
            ));
            let gpu = bind(&texture, &sampler).unwrap();
            let swapped = renderer
                .bind_texture_array(&[a, c, b], &texture, &sampler)
                .unwrap();
            let mut batch = gpu
                .prepare([
                    draw(c).with_position([-6.0, -2.0]).with_size([-4.0, 4.0]),
                    draw(b).with_position([-3.0, -3.0]).with_size([2.0; 2]),
                    draw(c).with_position([-1.5, 0.5]),
                    draw(a).with_position([4.0, 0.0]).with_size([8.0; 2]),
                ])
                .unwrap();
            batch.clip = Some(SpriteClipRect2d::new(1, 1, 14, 6));
            let camera = Camera2d::default();
            assert_eq!(
                renderer.draw(frame, camera, &swapped, &batch),
                Err(SpriteRenderError::BatchTextureMismatch { batch: b, gpu: c })
            );
            let stats = renderer.draw(frame, camera, &gpu, &batch).unwrap();
            assert_eq!((stats.draw_calls, stats.sprites), (1, 4));
        })
        .unwrap();
    for (index, pixel) in image.pixels().as_chunks::<4>().0.iter().enumerate() {
        let expected = match (index % 16, index / 16) {
            (1..=3, 1..=3) => [160, 64, 0, 255],
            (4..=5, 1) => [96, 128, 0, 255],
            (6, 4) => [160, 192, 0, 255],
            (8..=14, 1..=6) => [32, 0, 0, 255],
            _ => [0, 0, 0, 255],
        };
        assert_eq!(*pixel, expected, "pixel {index}");
    }
}
