//! Отказ до первой записи цвета, включая исчерпание проходов в одном кадре.

use yuyib_2d::{PixelPoint, TextureRegion};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{DrawBudget2d, Game2dScene, Game2dSceneConfig, LitSceneError2d, Sprite2d};
use yuyib_image::{DecodePolicy, decode_bytes, encode_png_rgba8};
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_render_2d::{Lighting2d, LightingError2d};

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn rejected_lit_passes_leave_no_sprite_or_lighting_commands() {
    let mut target = OffscreenRenderer::new(8, 8).unwrap();
    target.with_raw_gpu(|device, _| {
        let adapter = device.adapter_info();
        println!("{} {:?}", adapter.name, adapter.backend);
    });
    let mut scene = Game2dScene::new(Game2dSceneConfig {
        draw_budget: DrawBudget2d::new(2, 1, 1).unwrap(),
        ..Default::default()
    });
    let mut world = World::new();
    let mut textures = Assets::new();
    let png = encode_png_rgba8(1, 1, &[255; 4]).unwrap();
    let image = || decode_bytes(&png, DecodePolicy::default()).unwrap();
    let size = image().texture().size();
    let mut sprite = |layer| {
        let handle = textures.insert(image().texture().clone());
        let region = TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap();
        let id = world
            .spawn(Sprite2d::new(region).with_size([8.0; 2]).with_layer(layer))
            .id();
        (id, handle)
    };
    let (_, first) = sprite(0);
    let (second_id, second) = sprite(1);
    scene.queue_texture(first, image()).unwrap();
    let light = Lighting2d::new([0.25; 3], &[], &[]);
    let clear = ClearColor::linear(0.0, 0.0, 1.0, 1.0);
    let rejected = target
        .render_and_capture_rgba8(clear, |frame| {
            let snapshot = scene
                .extract_lit_snapshot(&mut world, frame.viewport(), light)
                .unwrap();
            assert!(matches!(
                scene.draw_lit_snapshot(frame, &snapshot),
                Err(LitSceneError2d::Incomplete {
                    missing: 1,
                    over_budget: 0
                })
            ));
            scene.queue_texture(second, image()).unwrap();
            assert!(matches!(
                scene.draw_lit_snapshot(frame, &snapshot),
                Err(LitSceneError2d::Incomplete {
                    missing: 0,
                    over_budget: 1
                })
            ));
        })
        .unwrap();
    assert!(
        rejected
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 255, 255])
    );

    world.despawn(second_id);
    let exhausted = target
        .render_and_capture_rgba8(clear, |frame| {
            let mut empty = World::new();
            let pass = scene
                .extract_lit_snapshot(&mut empty, frame.viewport(), light)
                .unwrap();
            for _ in 0..16 {
                scene.draw_lit_snapshot(frame, &pass).unwrap();
            }
            assert!(matches!(
                scene.render_lit(frame, &mut world, light),
                Err(LitSceneError2d::Lighting(LightingError2d::BudgetExceeded {
                    resource: "passes per frame",
                    required: 17,
                    limit: 16
                }))
            ));
        })
        .unwrap();
    assert!(
        exhausted
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 0, 255])
    );

    let next = target
        .render_and_capture_rgba8(clear, |frame| {
            let stats = scene.render_lit(frame, &mut world, light).unwrap();
            assert_eq!((stats.scene.draw_calls, stats.lighting.draw_calls), (1, 1));
        })
        .unwrap();
    assert!(
        next.pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| p[..3].iter().all(|c| c.abs_diff(64) <= 1) && p[3] == 255)
    );
}
