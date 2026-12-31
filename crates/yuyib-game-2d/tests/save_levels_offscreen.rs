//! Проверка восстановленных клеток в WGPU с новым слотом текстуры.

use yuyib_2d::{PixelPoint, TextureRegion};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_2d::{
    Game2dScene, Game2dSceneConfig, TileFlip2d, TileLevel2d, TileLevels2d, TileMapComposer2d,
    TileQueryCache2d, TileStamp2d,
};
use yuyib_image::{DecodePolicy, decode_bytes, encode_png_rgba8};
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_render_2d::Camera2d;

fn levels(region: TextureRegion) -> TileLevels2d {
    let mut result = TileLevels2d::with_saves(11, Default::default(), Default::default());
    let (map, collision) = TileMapComposer2d::new([2, 1], [8.0; 2], vec![region])
        .unwrap()
        .stamp([0, 0, 1, 1], |_, _| Some(TileStamp2d::filled(0, false)))
        .unwrap()
        .build()
        .unwrap();
    result
        .insert(TileLevel2d {
            id: "upper".into(),
            name: "Этаж".into(),
            map: map.with_position([-8.0, -4.0]),
            collision,
        })
        .unwrap();
    result.activate("upper").unwrap();
    result
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn restored_orientation_and_atlas_reach_the_presented_pixels() {
    let mut target = OffscreenRenderer::new(16, 8).unwrap();
    target.with_raw_gpu(|device, _| {
        let adapter = device.adapter_info();
        println!("{} {:?}", adapter.name, adapter.backend);
    });
    let mut textures = Assets::new();
    let mut scene = Game2dScene::new(Game2dSceneConfig {
        camera: Camera2d::new([0.0; 2], 1.0),
        ..Default::default()
    });
    let mut upload = |rgba: &[u8]| {
        let png = encode_png_rgba8(2, 1, rgba).unwrap();
        let image = decode_bytes(&png, DecodePolicy::default()).unwrap();
        let size = image.texture().size();
        let texture = textures.insert(image.texture().clone());
        scene.queue_texture(texture, image).unwrap();
        TextureRegion::new(texture, size, PixelPoint::default(), size).unwrap()
    };
    // Старый слот остаётся синим. Правильный результат возможен только с новой привязкой.
    let old = upload(&[0, 0, 255, 255, 0, 0, 255, 255]);
    let new = upload(&[255, 0, 0, 255, 0, 255, 0, 255]);
    assert_ne!(old.texture(), new.texture());
    let mut source = levels(old);
    let initial = source.save_edits().unwrap();
    let mut edit = source.edit().unwrap();
    edit.set_flip(
        [0, 0],
        TileFlip2d {
            horizontal: true,
            ..TileFlip2d::NONE
        },
    )
    .unwrap();
    edit.paint_world([4.0, 0.0], TileStamp2d::filled(0, true))
        .unwrap();
    edit.commit().unwrap();
    let changed = source.save_edits().unwrap();
    let mut world = World::new();
    let id = world.spawn((levels(new), TileQueryCache2d::default())).id();
    for (bytes, flipped) in [(&initial, false), (&changed, true), (&initial, false)] {
        world
            .get_mut::<TileLevels2d>(id)
            .unwrap()
            .restore_edits(bytes)
            .unwrap();
        let image = target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                let stats = scene.render(frame, &mut world).unwrap();
                assert_eq!(stats.visible_tiles, 1 + usize::from(flipped));
            })
            .unwrap();
        let rgb = |x: usize| {
            let i = (4 * 16 + x) * 4;
            &image.pixels()[i..i + 3]
        };
        let red = &[255, 0, 0][..];
        let green = &[0, 255, 0][..];
        let black = &[0, 0, 0][..];
        let expected = if flipped {
            [green, red, red, green]
        } else {
            [red, green, black, black]
        };
        assert_eq!([rgb(1), rgb(6), rgb(9), rgb(14)], expected);
    }
    let stats = world.get::<TileQueryCache2d>(id).unwrap().stats();
    assert_eq!((stats.rebuilds, stats.patched_cells), (1, 4));
}
