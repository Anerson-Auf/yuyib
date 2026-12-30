//! Публикация массива целиком, смена текстур и порядок полупрозрачных спрайтов.

use wgpu::util::{DeviceExt, TextureDataOrder};
use yuyib_2d::{PixelPoint, Texture, TextureHandle, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{
    DrawBudget2d, Game2dScene, Game2dSceneConfig, Sprite2d, TextureArrayBindError2d,
    TextureCacheConfig2d, TextureQueueError2d, TileMap2d,
};
use yuyib_image::{DecodePolicy, decode_bytes, encode_png_rgba8};
use yuyib_render::{ClearColor, OffscreenRenderer, RenderFrame, wgpu};
use yuyib_render_2d::SpriteArrayError2d;

const CLEAR: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 1.0);

fn regions<const N: usize>() -> [TextureRegion; N] {
    let size = TextureSize::new(1, 1).unwrap();
    let mut assets = Assets::new();
    std::array::from_fn(|_| {
        let handle = assets.insert(Texture::new(size));
        TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap()
    })
}

fn bind(
    scene: &mut Game2dScene,
    frame: &RenderFrame<'_>,
    handles: &[TextureHandle],
    colors: &[[u8; 4]],
) -> Result<(), TextureArrayBindError2d> {
    let texture = frame.device().create_texture_with_data(
        frame.queue(),
        &wgpu::TextureDescriptor {
            label: Some("one pixel per logical tile"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: u32::try_from(colors.len()).unwrap(),
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        TextureDataOrder::LayerMajor,
        colors.as_flattened(),
    );
    let sampler = frame
        .device()
        .create_sampler(&wgpu::SamplerDescriptor::default());
    scene.bind_texture_array(frame, handles, &texture, &sampler)
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn every_layer_of_a_full_array_uses_one_slot_and_one_draw() {
    let mut host = OffscreenRenderer::new(256, 1).unwrap();
    let mut scene = Game2dScene::new(Game2dSceneConfig {
        texture_cache: TextureCacheConfig2d::new(1, 1, 1).unwrap(),
        draw_budget: DrawBudget2d::new(1, 256, 1).unwrap(),
        ..Default::default()
    });
    let regions = regions::<256>();
    let ids = regions.map(|region| region.texture());
    let colors: Vec<_> = (0..=255).map(|i| [i, 255 - i, i ^ 85, 255]).collect();
    let mut world = World::new();
    let map = TileMap2d::new(
        [256, 1],
        [1.0; 2],
        regions.to_vec(),
        (0..256).map(Some).collect(),
    )
    .unwrap()
    .with_position([-128.0, -0.5]);
    world.spawn(map);
    let frame = host
        .render_and_capture_rgba8(CLEAR, |frame| {
            bind(&mut scene, frame, &ids, &colors).unwrap();
            assert_eq!(
                bind(&mut scene, frame, &ids, &colors),
                Err(TextureArrayBindError2d::ResidentLimit { maximum: 1 })
            );
            let work = scene.render(frame, &mut world).unwrap();
            assert_eq!(
                (work.visible_tiles, work.drawn_sprites, work.draw_calls),
                (256, 256, 1)
            );
            assert_eq!((work.resident_textures, work.uploaded_bytes), (1, 0));
            assert_eq!(
                (work.missing_texture_draws, work.budget_limited_draws),
                (0, 0)
            );
        })
        .unwrap();
    assert_eq!(frame.pixels(), colors.as_flattened());
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn bindings_are_atomic_and_transparency_respects_d2_and_array_boundaries() {
    let mut host = OffscreenRenderer::new(8, 4).unwrap();
    let [red, green, blue, white] = regions();
    let [a, b, c, d] = [red, green, blue, white].map(|r| r.texture());
    let rg = [[255, 0, 0, 255], [0, 255, 0, 255]];
    let mut world = World::new();
    for (layer, region) in [(4, red), (2, white), (3, blue), (0, red), (1, green)] {
        let alpha = if layer == 0 { 1.0 } else { 0.5 };
        world.spawn(
            Sprite2d::new(region)
                .with_size([8.0, 4.0])
                .with_tint([1.0, 1.0, 1.0, alpha])
                .with_layer(layer),
        );
    }
    let png = encode_png_rgba8(1, 1, &[255; 4]).unwrap();
    let image = decode_bytes(&png, DecodePolicy::default()).unwrap();
    for (limit, expected) in [(1, [128, 128, 0, 255]), (4, [176, 48, 96, 255])] {
        let mut scene = Game2dScene::new(Game2dSceneConfig {
            draw_budget: DrawBudget2d::new(5, 1, limit).unwrap(),
            ..Default::default()
        });
        let capture = host
            .render_and_capture_rgba8(CLEAR, |frame| {
                scene.queue_texture(b, image.clone()).unwrap();
                assert_eq!(
                    bind(&mut scene, frame, &[a, b], &rg),
                    Err(TextureArrayBindError2d::AlreadyKnown(b))
                );
                assert_eq!(
                    (
                        scene.resident_texture_count(),
                        scene.pending_texture_count()
                    ),
                    (0, 1)
                );
                assert!(scene.remove_texture(b));
                assert!(matches!(
                    bind(&mut scene, frame, &[a, a], &rg),
                    Err(TextureArrayBindError2d::Array(
                        SpriteArrayError2d::DuplicateHandle { .. }
                    ))
                ));
                bind(&mut scene, frame, &[a, b], &rg).unwrap();
                assert_eq!(
                    bind(&mut scene, frame, &[c, b], &rg),
                    Err(TextureArrayBindError2d::AlreadyKnown(b))
                );
                assert_eq!(
                    scene.queue_texture(b, image.clone()),
                    Err(TextureQueueError2d::AlreadyKnown)
                );
                bind(&mut scene, frame, &[c], &[[0, 0, 255, 255]]).unwrap();
                scene.queue_texture(d, image.clone()).unwrap();
                let stats = scene.render(frame, &mut world).unwrap();
                assert_eq!((stats.resident_textures, stats.draw_calls), (3, limit));
                assert_eq!(
                    (stats.drawn_sprites, stats.budget_limited_draws),
                    (1 + limit, 4 - limit)
                );
            })
            .unwrap();
        for pixel in capture.pixels().as_chunks::<4>().0 {
            assert!(
                pixel.iter().zip(expected).all(|(&x, y)| x.abs_diff(y) <= 1),
                "{pixel:?}"
            );
        }
        assert!(scene.remove_texture(b));
        assert!(!scene.remove_texture(a));
        assert_eq!(scene.resident_texture_count(), 2);
        host.render_frame(CLEAR, |frame| {
            let stats = scene.render(frame, &mut world).unwrap();
            assert_eq!(stats.missing_texture_draws, if limit == 1 { 2 } else { 3 });
            bind(&mut scene, frame, &[b, a], &rg).unwrap();
            assert!(scene.remove_texture(b));
            scene.queue_texture(a, image.clone()).unwrap();
        });
    }
}
