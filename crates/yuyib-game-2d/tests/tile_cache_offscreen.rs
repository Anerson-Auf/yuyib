//! Один и тот же индекс для двух камер, видимости пола и теней от маски.

use yuyib_2d::{PixelPoint, TextureRegion};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{
    Game2dScene, Game2dSceneConfig, TileCollisionLimits, TileLevel2d, TileLevels2d,
    TileMapComposer2d, TileQueryCache2d, TileStamp2d, TileViewport2d,
    extract_tile_collisions_in_2d,
};
use yuyib_image::{DecodePolicy, decode_bytes, encode_png_rgba8};
use yuyib_render::{ClearColor, OffscreenRenderer, RenderViewport};
use yuyib_render_2d::{Camera2d, LightRenderer2d, Lighting2d, PointLight2d, ShadowRect2d};

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn two_cameras_see_the_same_edited_tile_and_its_shadow() {
    let mut target = OffscreenRenderer::new(68, 18).unwrap();
    target.with_raw_gpu(|device, _| {
        let adapter = device.adapter_info();
        println!("{} {:?}", adapter.name, adapter.backend);
    });
    let mut textures = Assets::new();
    let png = encode_png_rgba8(1, 1, &[255; 4]).unwrap();
    let image = decode_bytes(&png, DecodePolicy::default()).unwrap();
    let handle = textures.insert(image.texture().clone());
    let size = image.texture().size();
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap();
    let mut scene = Game2dScene::new(Game2dSceneConfig::default());
    scene.queue_texture(handle, image).unwrap();
    let (map, collision) = TileMapComposer2d::new([65, 4], [4.0; 2], vec![region])
        .unwrap()
        .fill(Some(0))
        .build()
        .unwrap();
    let mut levels = TileLevels2d::default();
    levels
        .insert(TileLevel2d {
            id: "room".into(),
            name: "Зал".into(),
            map: map.with_position([-128.0, -8.0]),
            collision,
        })
        .unwrap();
    levels.activate("room").unwrap();
    let mut world = World::new();
    let id = world.spawn((levels, TileQueryCache2d::default())).id();
    let lights = [PointLight2d::new([-8.0, 2.0], 32.0, [1.0; 3])];
    let region = TileViewport2d::new([-40.0, -30.0], [64.0; 2]).unwrap();
    let mut renderer = None;
    for (step, blocked) in [false, true, false, true].into_iter().enumerate() {
        {
            let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
            match step {
                1 => {
                    let mut edit = levels.edit().unwrap();
                    edit.paint_world(
                        [2.0, 2.0],
                        TileStamp2d {
                            tile: None,
                            solid: true,
                        },
                    )
                    .unwrap();
                    edit.commit().unwrap();
                }
                2 => {
                    levels.undo().unwrap().unwrap();
                }
                3 => {
                    levels.redo().unwrap().unwrap();
                }
                _ => {}
            }
        }
        let walls: Vec<_> =
            extract_tile_collisions_in_2d(&mut world, region, TileCollisionLimits::default())
                .unwrap()
                .into_iter()
                .map(|r| ShadowRect2d::new(r.origin, r.size))
                .collect();
        let image = target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                for (x, center) in [(1, 0.0), (35, 4.0)] {
                    let viewport = RenderViewport::new(x, 1, 32, 16).unwrap();
                    frame
                        .with_viewport(viewport, |frame| {
                            let camera = Camera2d::new([center, 0.0], 1.0);
                            *scene.camera_mut() = camera;
                            let stats = scene.render(frame, &mut world).unwrap();
                            assert_eq!(stats.visible_tiles, 32 - usize::from(blocked));
                            let pass = renderer
                                .get_or_insert_with(|| LightRenderer2d::new_for_frame(frame));
                            pass.draw(frame, camera, Lighting2d::new([0.125; 3], &lights, &walls))
                                .unwrap();
                        })
                        .unwrap();
                }
            })
            .unwrap();
        // Центры пикселей соответствуют точкам (2.5, 2.5) и (8.5, 2.5) в обеих камерах.
        let red = |x: usize| image.pixels()[(11 * 68 + x) * 4];
        assert_eq!((red(19), red(25)), (red(49), red(55)));
        if blocked {
            assert_eq!(red(19), 0);
            assert!(red(25).abs_diff(32) <= 1);
        } else {
            assert!(red(19) > 160 && red(25) > 120);
        }
        assert_eq!((red(33), red(34)), (0, 0));
    }
    let stats = world.get::<TileQueryCache2d>(id).unwrap().stats();
    assert_eq!((stats.rebuilds, stats.patched_cells), (1, 3));
}
