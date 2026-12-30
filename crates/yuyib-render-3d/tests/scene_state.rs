//! Проверка восстановления через стандартный путь извлечения сцены и чтение RGBA8.

use yuyib_assets::Assets;
use yuyib_ecs::prelude::*;
use yuyib_game_3d::{
    LocalTransform3d, Model3d, Parent3d, RenderFlags3d, SceneSaveSet3d, SceneState3d,
    WorldTransform3d,
};
use yuyib_model::{Material, Model};
use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer};
use yuyib_render_3d::{Game3dScene, Game3dSceneConfig};

fn cube(color: [f32; 4]) -> Model {
    let mut model = Model::cube(0.35).unwrap();
    let slot = model
        .add_material(Material::new().with_base_color_factor(color))
        .unwrap();
    model.set_primitive_material(0, 0, slot).unwrap();
    model
}

fn frame(
    gpu: &mut OffscreenRenderer,
    order: [usize; 6],
    padding: usize,
    saved: Option<&[u8]>,
) -> (CapturedFrameRgba8, Vec<u8>) {
    let mut world = World::new();
    let mut models = Assets::new();
    for _ in 0..padding {
        world.spawn_empty();
        models.insert(cube([0.0, 1.0, 0.0, 1.0]));
    }
    let red = models.insert(cube([1.0, 0.0, 0.0, 1.0]));
    let blue = models.insert(cube([0.0, 0.0, 1.0, 1.0]));
    let mut set = SceneSaveSet3d::new(&world, 0x321).unwrap();
    let mut nodes = [Entity::PLACEHOLDER; 6];
    for index in order {
        let entity = world
            .spawn(LocalTransform3d::from_translation([50.0, 0.0, 0.0]))
            .id();
        if index != 0 {
            world
                .entity_mut(entity)
                .insert(Model3d::new(if index == 3 { blue } else { red }));
        }
        set.bind(0x100 + index as u128, entity).unwrap();
        nodes[index] = entity;
    }
    if let Some(bytes) = saved {
        let state = SceneState3d::from_bytes(bytes).unwrap();
        assert_eq!(set.restore(&mut world, &state).unwrap().restored, 6);
        assert_eq!(
            world
                .get::<WorldTransform3d>(nodes[1])
                .unwrap()
                .translation(),
            [-1.5, 0.0, 0.0]
        );
    } else {
        world
            .entity_mut(nodes[0])
            .insert(LocalTransform3d::IDENTITY.with_scale([-1.5, 1.0, 1.0]));
        for (index, x) in [(1, 1.0), (2, -1.0), (3, 0.0), (4, 1.5), (5, -1.5)] {
            world.entity_mut(nodes[index]).insert((
                Parent3d::new(nodes[0]),
                LocalTransform3d::from_translation([x, 0.0, 0.0]),
            ));
        }
        world
            .entity_mut(nodes[3])
            .get_mut::<Model3d>()
            .unwrap()
            .render_order = 10;
        world.entity_mut(nodes[4]).insert(ViewMask::from_bits(2));
        world.entity_mut(nodes[5]).insert(RenderFlags3d::NODRAW);
    }
    let bytes = set.capture(&world).unwrap().to_bytes();
    let config = Game3dSceneConfig::new(3).unwrap();
    let mut scene = Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config).unwrap();
    scene.set_view_mask(ViewMask::BASE);
    let view = scene
        .extract_snapshot(&mut world, &models, [192, 96])
        .unwrap();
    assert_eq!(view.models().model_count(), 3);
    assert_eq!(view.models().batches()[0].model(), red);
    assert_eq!(view.models().batches()[1].model(), blue);
    world.clear_entities();
    let pixels = gpu
        .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            let stats = scene.draw_snapshot(frame, &models, &view).unwrap().draw;
            assert_eq!(
                (
                    stats.primitive_draws,
                    stats.draw_calls,
                    stats.instanced_instances
                ),
                (3, 2, 2)
            );
        })
        .unwrap();
    (pixels, bytes)
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn restored_worlds_preserve_view_selection_and_gpu_pixels() {
    let mut gpu = OffscreenRenderer::new(192, 96).unwrap();
    let (reference, saved) = frame(&mut gpu, [0, 1, 2, 3, 4, 5], 0, None);
    let row = &reference.pixels().as_chunks::<4>().0[48 * 192..49 * 192];
    for x in [54, 138] {
        assert!(row[x][0] > 16 && row[x][2] == 0);
    }
    assert!(row[96][2] > 16 && row[96][0] == 0);
    for (padding, order) in [(1, [5, 4, 3, 2, 1, 0]), (3, [3, 0, 4, 1, 5, 2])] {
        let (image, round_trip) = frame(&mut gpu, order, padding, Some(&saved));
        assert_eq!(saved, round_trip);
        assert!(
            image.pixels() == reference.pixels(),
            "restored image differs"
        );
    }
}
