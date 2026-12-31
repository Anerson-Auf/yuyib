//! Проверка порога маски, записи глубины и ориентации граней в Unlit.

use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::{
    AlphaMode, Material, MaterialIndex, Mesh, MeshPrimitive, Model, ModelTexture,
    ModelTextureIndex, TextureBinding,
};
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_render_3d::{
    BaseColorSceneRenderError, Camera3d, DepthLoad, Game3dScene, Game3dSceneConfig,
    Game3dSceneError, Game3dShading, MeshRenderError, MeshRenderer3d, MeshTransform3d,
    TexturedMaterial3d, TexturedMeshRenderError, TexturedMeshRenderer3d,
};

fn part(left: f32, right: f32, material: usize) -> MeshPrimitive {
    MeshPrimitive::new(
        vec![
            [left, -0.8, 0.0],
            [right, -0.8, 0.0],
            [right, 0.8, 0.0],
            [left, 0.8, 0.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
    )
    .unwrap()
    .with_material(MaterialIndex::new(material))
}

fn panel(color: [f32; 4], alpha: AlphaMode, texture: Option<u8>) -> Model {
    let mut primitive = part(-0.8, 0.8, 0);
    let mut material = Material::new()
        .with_base_color_factor(color)
        .with_alpha_mode(alpha);
    let mut textures = Vec::new();
    if let Some(value) = texture {
        primitive = primitive.with_tex_coords_0(vec![[0.5; 2]; 4]).unwrap();
        material =
            material.with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
        textures.push(ModelTexture::decoded_rgba8(1, 1, [255, 255, 255, value]).unwrap());
    }
    Model::new(
        vec![Mesh::new(None, vec![primitive]).unwrap()],
        vec![material],
        textures,
    )
    .unwrap()
}

fn scene() -> Game3dScene {
    Game3dScene::new(
        env!("CARGO_MANIFEST_DIR"),
        Game3dSceneConfig::new(10)
            .unwrap()
            .with_shading(Game3dShading::Unlit),
    )
    .unwrap()
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn cutouts_write_depth_only_for_surviving_pixels() {
    let mut target = OffscreenRenderer::new(64, 64).unwrap();
    let mut scene = scene();
    let mut models = Assets::new();
    let blue = [0, 0, 255, 255];
    let red = [255, 0, 0, 255];
    let back = models.insert(panel([0.0, 0.0, 1.0, 1.0], AlphaMode::Opaque, None));
    let mask = AlphaMode::Mask { cutoff: 0.5 };
    for (mode, factor, texture, expected) in [
        (mask, 0.49, None, blue),
        (mask, 0.5, None, red),
        (mask, 0.5, Some(254), blue),
        (mask, 0.5, Some(255), red),
        (mask, 1.0, Some(127), blue),
        (mask, 1.0, Some(128), red),
        (AlphaMode::Mask { cutoff: 0.0 }, 0.0, Some(0), red),
        (AlphaMode::Mask { cutoff: 1.0 }, 1.0, None, red),
        (AlphaMode::Blend, 0.5, None, [128, 0, 128, 255]),
        (AlphaMode::Blend, 0.5, Some(255), [128, 0, 128, 255]),
    ] {
        let front = models.insert(panel([1.0, 0.0, 0.0, factor], mode, texture));
        for sign in [1.0, -1.0] {
            let mut world = World::new();
            world.spawn((
                Model3d::new(front),
                Transform3d::from_translation([0.0, 0.0, 0.2]).with_scale([sign, 1.0, 1.0]),
            ));
            world.spawn((
                Model3d::new(back).with_render_order(1),
                Transform3d::default(),
            ));
            let view = scene
                .extract_snapshot(&mut world, &models, [64, 64])
                .unwrap();
            let image = target
                .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                    let draw = scene.draw_snapshot(frame, &models, &view).unwrap().draw;
                    assert_eq!(
                        (draw.primitive_draws, draw.draw_calls, draw.render_passes),
                        (2, 2, 3)
                    );
                    assert_eq!(
                        draw.material_bind_group_creations,
                        u64::from(sign > 0.0 && texture.is_some())
                    );
                })
                .unwrap();
            let pixel = image.pixels().as_chunks::<4>().0[32 * 64 + 32];
            assert!(
                pixel
                    .into_iter()
                    .zip(expected)
                    .all(|(a, b)| a.abs_diff(b) <= 1),
                "mode={mode:?} factor={factor} texture={texture:?} scale={sign} pixel={pixel:?}"
            );
        }
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn texture_holes_reveal_blend_behind_a_mirrored_mask() {
    let mut target = OffscreenRenderer::new(64, 64).unwrap();
    let mut scene = scene();
    let mut models = Assets::new();
    let back = models.insert(panel([0.0, 0.0, 1.0, 1.0], AlphaMode::Opaque, None));
    let middle = models.insert(panel([0.0, 1.0, 0.0, 0.5], AlphaMode::Blend, None));
    for double_sided in [false, true] {
        let primitive = part(-0.8, 0.8, 0)
            .with_tex_coords_0(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])
            .unwrap();
        let material = Material::new()
            .with_double_sided(double_sided)
            .with_alpha_mode(AlphaMode::Mask { cutoff: 0.5 })
            .with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
        let front = models.insert(
            Model::new(
                vec![Mesh::new(None, vec![primitive]).unwrap()],
                vec![material],
                vec![ModelTexture::decoded_rgba8(2, 1, [255, 0, 0, 0, 255, 0, 0, 255]).unwrap()],
            )
            .unwrap(),
        );
        for (sign, hole, solid) in [(1.0, 24, 39), (-1.0, 39, 24)] {
            let mut world = World::new();
            world.spawn((
                Model3d::new(middle),
                Transform3d::from_translation([0.0, 0.0, 0.2]),
            ));
            world.spawn((
                Model3d::new(front).with_render_order(1),
                Transform3d::from_translation([0.0, 0.0, 0.4]).with_scale([sign, 1.0, 1.0]),
            ));
            world.spawn((
                Model3d::new(back).with_render_order(2),
                Transform3d::default(),
            ));
            let view = scene
                .extract_snapshot(&mut world, &models, [64, 64])
                .unwrap();
            let image = target
                .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                    let draw = scene.draw_snapshot(frame, &models, &view).unwrap().draw;
                    assert_eq!((draw.draw_calls, draw.triangles), (3, 6));
                })
                .unwrap();
            let pixels = image.pixels().as_chunks::<4>().0;
            for row in 24..40 {
                assert_eq!(pixels[row * 64 + solid], [255, 0, 0, 255]);
                let [r, g, b, a] = pixels[row * 64 + hole];
                assert_eq!([r, a], [0, 255]);
                assert!(g.abs_diff(128) <= 1 && b.abs_diff(128) <= 1, "g={g} b={b}");
            }
        }
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn shared_texture_keeps_separate_cutoffs_and_reloads_after_invalidation() {
    let mut target = OffscreenRenderer::new(64, 64).unwrap();
    let mut scene = scene();
    let mut models = Assets::new();
    let primitives = [(-0.8, 0.0), (0.0, 0.8)]
        .into_iter()
        .enumerate()
        .map(|(index, (left, right))| {
            part(left, right, index)
                .with_tex_coords_0(vec![[0.5; 2]; 4])
                .unwrap()
        })
        .collect();
    let materials = [0.25, 0.75]
        .into_iter()
        .map(|cutoff| {
            Material::new()
                .with_alpha_mode(AlphaMode::Mask { cutoff })
                .with_base_color_factor([1.0, 0.0, 0.0, 1.0])
                .with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0))
        })
        .collect();
    let front = models.insert(
        Model::new(
            vec![Mesh::new(None, primitives).unwrap()],
            materials,
            vec![ModelTexture::decoded_rgba8(1, 1, [255, 255, 255, 128]).unwrap()],
        )
        .unwrap(),
    );
    let back = models.insert(panel([0.0, 0.0, 1.0, 1.0], AlphaMode::Opaque, None));
    let mut world = World::new();
    world.spawn((
        Model3d::new(front),
        Transform3d::from_translation([0.0, 0.0, 0.2]),
    ));
    world.spawn((
        Model3d::new(back).with_render_order(1),
        Transform3d::default(),
    ));
    let snapshot = scene
        .extract_snapshot(&mut world, &models, [64, 64])
        .unwrap();
    for (misses, groups) in [(2, 1), (0, 0), (1, 1), (0, 0)] {
        if misses == 1 {
            assert!(scene.invalidate_model(front));
        }
        let image = target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                let draw = scene.draw_snapshot(frame, &models, &snapshot).unwrap().draw;
                assert_eq!(draw.cache_misses, misses);
                assert_eq!(draw.material_bind_group_creations, groups);
                assert_eq!(draw.draw_calls, 3);
            })
            .unwrap();
        let pixels = image.pixels().as_chunks::<4>().0;
        assert_eq!(pixels[32 * 64 + 25], [255, 0, 0, 255]);
        assert_eq!(pixels[32 * 64 + 38], [0, 0, 255, 255]);
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn invalid_masks_fail_before_drawing_and_do_not_consume_instance_slots() {
    let mut target = OffscreenRenderer::new(64, 64).unwrap();
    let mut scene = scene();
    let mut models = Assets::new();
    let invalid = [-0.01, 1.01, f32::NAN, f32::NEG_INFINITY, f32::INFINITY];
    for cutoff in invalid {
        let model = models.insert(panel([1.0; 4], AlphaMode::Mask { cutoff }, Some(255)));
        let mut world = World::new();
        world.spawn((Model3d::new(model), Transform3d::default()));
        let snapshot = scene
            .extract_snapshot(&mut world, &models, [64, 64])
            .unwrap();
        target.render_and_capture_rgba8(ClearColor::linear(0.0,0.0,0.0,1.0), |frame| {
            let err = scene.draw_snapshot(frame, &models, &snapshot).unwrap_err();
            assert!(matches!(err,Game3dSceneError::Unlit(BaseColorSceneRenderError::AlphaMaskUnsupported {
                model: bad, mesh_index:0, primitive_index:0, cutoff: actual
            }) if bad == model && actual.to_bits() == cutoff.to_bits()));
        }).unwrap();
    }
    let image = target
        .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            let solid = MeshRenderer3d::new_for_frame(frame);
            let textured = TexturedMeshRenderer3d::new_for_frame(frame);
            let mesh = part(-0.8, 0.8, 0);
            let gpu = solid.upload_mesh_for_frame(frame, &mesh).unwrap();
            let textured_mesh = textured
                .upload_mesh_for_frame(frame, &mesh.with_tex_coords_0(vec![[0.5; 2]; 4]).unwrap())
                .unwrap();
            let camera = Camera3d::default();
            let matrix = MeshTransform3d::default().matrix().unwrap();
            let color = [0.0, 1.0, 0.0, 0.5];
            for i in 0..=solid.batch_capacity() {
                let mode = AlphaMode::Mask {
                    cutoff: invalid[i % invalid.len()],
                };
                assert!(matches!(
                    solid.draw_with_alpha_mode(
                        frame,
                        camera,
                        &gpu,
                        matrix,
                        color,
                        DepthLoad::Clear,
                        false,
                        mode
                    ),
                    Err(MeshRenderError::InvalidAlphaCutoff)
                ));
            }
            assert!(matches!(
                textured.draw_with_alpha_mode(
                    frame,
                    camera,
                    &textured_mesh,
                    matrix,
                    TexturedMaterial3d::unbound(color),
                    DepthLoad::Clear,
                    false,
                    AlphaMode::Mask { cutoff: 0.5 }
                ),
                Err(TexturedMeshRenderError::MissingTexture)
            ));
            solid
                .draw_with_alpha_mode(
                    frame,
                    camera,
                    &gpu,
                    matrix,
                    color,
                    DepthLoad::Clear,
                    false,
                    AlphaMode::Mask { cutoff: 0.5 },
                )
                .unwrap();
        })
        .unwrap();
    assert_eq!(
        image.pixels().as_chunks::<4>().0[32 * 64 + 32],
        [0, 255, 0, 255]
    );
}
