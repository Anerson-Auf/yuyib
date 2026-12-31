//! Порядок смешивания проверяется в линейном цветовом буфере RGBA8.

use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::{
    AlphaMode, Material, MaterialIndex, Mesh, MeshPrimitive, Model, ModelTexture,
    ModelTextureIndex, TextureBinding,
};
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_render_3d::{
    DirectionalShadowPolicy, Game3dLighting, Game3dScene, Game3dSceneConfig, Game3dShading,
    LambertLighting3d, PbrBlendPolicy3d, PreparedSkybox3d,
};

fn quad(rgb: [f32; 3], alpha: f32, textured: bool, mode: AlphaMode) -> Model {
    let mut material = Material::new()
        .with_base_color_factor([0.0, 0.0, 0.0, alpha])
        .with_emissive_factor(rgb)
        .with_metallic_roughness(0.0, 1.0)
        .with_alpha_mode(mode);
    let mut primitive = MeshPrimitive::new(
        vec![
            [-0.8, -0.8, 0.0],
            [0.8, -0.8, 0.0],
            [0.8, 0.8, 0.0],
            [-0.8, 0.8, 0.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
    )
    .unwrap()
    .with_normals(vec![[0.0, 0.0, 1.0]; 4])
    .unwrap()
    .with_material(MaterialIndex::new(0));
    let mut textures = Vec::new();
    if textured {
        primitive = primitive.with_tex_coords_0(vec![[0.5; 2]; 4]).unwrap();
        textures.push(ModelTexture::decoded_rgba8(1, 1, [255; 4]).unwrap());
        material =
            material.with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
    }
    Model::new(
        vec![Mesh::new(None, vec![primitive]).unwrap()],
        vec![material],
        textures,
    )
    .unwrap()
}

fn scene(policy: PbrBlendPolicy3d) -> Game3dScene {
    let dark = LambertLighting3d::artistic([0.0, 0.0, -1.0], [1.0; 3], 0.0, [0.0; 3]).unwrap();
    let config = Game3dSceneConfig::new(4097)
        .unwrap()
        .with_shading(Game3dShading::Pbr)
        .with_pbr_blend_policy(policy)
        .with_lighting(Game3dLighting::Fixed(dark));
    Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config).unwrap()
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn explicit_factor_phase_validates_materials_and_keeps_depth_read_only() {
    use yuyib_render_3d::{
        Camera3d, DepthLoad, LitMeshInstance3d, PbrAlphaMode3d, PbrMaterial3d, PbrMeshRenderError,
        PbrMeshRenderer3d,
    };
    let mut target = OffscreenRenderer::new(32, 32).unwrap();
    let quad = quad([0.0; 3], 1.0, false, AlphaMode::Opaque);
    let image = target
        .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            let renderer = PbrMeshRenderer3d::new_for_frame(frame);
            let mesh = renderer
                .upload_mesh_for_frame(frame, &quad.meshes()[0].primitives()[0])
                .unwrap();
            let camera = Camera3d::default();
            let dark = LambertLighting3d::artistic([0.0, 0.0, -1.0], [1.0; 3], 0.0, [0.0; 3])
                .unwrap()
                .into();
            let mut matrix = LitMeshInstance3d::default().model_matrix;
            matrix[0] = -1.0;
            let solid = PbrMaterial3d::new([0.0, 0.0, 0.0, 0.5], 0.0, 1.0).unwrap();
            let blend = solid.with_alpha_mode(PbrAlphaMode3d::Blend);
            assert!(matches!(
                renderer.draw(frame, camera, &mesh, matrix, blend, dark),
                Err(PbrMeshRenderError::BlendRequiresTransparentPhase)
            ));
            let mut draw = |material, depth| {
                renderer.draw_blended(
                    frame, camera, &mesh, matrix, material, dark, depth, true, None, None,
                )
            };
            for material in [
                solid,
                solid.with_alpha_mode(PbrAlphaMode3d::mask(0.1).unwrap()),
            ] {
                assert!(matches!(
                    draw(material, DepthLoad::Clear),
                    Err(PbrMeshRenderError::TransparentPhaseRequiresBlend)
                ));
            }
            let red = blend.with_emissive([1.0, 0.0, 0.0]).unwrap();
            let blue = blend.with_emissive([0.0, 0.0, 1.0]).unwrap();
            assert_eq!(draw(red, DepthLoad::Clear).unwrap().triangles, 2);
            assert_eq!(draw(blue, DepthLoad::Load).unwrap().draw_calls, 1);
        })
        .unwrap();
    let center = image.pixels().as_chunks::<4>().0[16 * 32 + 16];
    assert!(
        center
            .into_iter()
            .zip([64, 0, 128, 255])
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "center {center:?}"
    );
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn equal_depth_keeps_order_across_page_and_uniform_ring_boundaries() {
    let mut target = OffscreenRenderer::new(32, 32).unwrap();
    let mut models = Assets::new();
    let mut world = World::new();
    let mut scene = scene(PbrBlendPolicy3d::strict());
    let red = models.insert(quad([1.0, 0.0, 0.0], 0.5, false, AlphaMode::Blend));
    let green = models.insert(quad([0.0, 1.0, 0.0], 0.5, true, AlphaMode::Blend));
    let blue = models.insert(quad([0.0, 0.0, 1.0], 0.5, false, AlphaMode::Blend));
    let invisible = models.insert(quad([1.0; 3], 0.0, false, AlphaMode::Blend));
    for order in (0..4097).rev() {
        let model = match order {
            0 => blue,
            4095 => green,
            4096 => red,
            _ => invisible,
        };
        world.spawn((
            Model3d::new(model).with_render_order(order),
            Transform3d::default(),
        ));
    }
    let snapshot = scene
        .extract_snapshot(&mut world, &models, [32, 32])
        .unwrap();
    for _ in 0..2 {
        let image = target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                let stats = scene.draw_snapshot(frame, &models, &snapshot).unwrap().draw;
                assert_eq!(stats.draw_calls, 4097);
                assert_eq!(stats.render_passes, 9);
                assert_eq!(stats.instanced_instances, 0);
                assert_eq!(stats.transient_uniform_buffer_allocations, 1);
            })
            .unwrap();
        let center = &image.pixels().as_chunks::<4>().0[16 * 32 + 16];
        assert!(
            center
                .iter()
                .zip([128, 64, 32, 255])
                .all(|(a, b)| a.abs_diff(b) <= 1),
            "center {center:?}"
        );
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn overlay_clears_depth_without_repainting_sky() {
    let mut target = OffscreenRenderer::new(64, 64).unwrap();
    let mut models = Assets::new();
    let mut world = World::new();
    let mut scene = scene(PbrBlendPolicy3d::strict());
    let sky =
        PreparedSkybox3d::from_rgba8(1, std::array::from_fn(|_| vec![0, 255, 0, 255])).unwrap();
    scene.set_skybox(sky);
    let blue = models.insert(quad([0.0, 0.0, 1.0], 1.0, false, AlphaMode::Opaque));
    let red = models.insert(quad([1.0, 0.0, 0.0], 0.5, false, AlphaMode::Blend));
    world.spawn((Model3d::new(blue), Transform3d::default()));
    world.spawn((
        Model3d::new(red).with_overlay(true),
        Transform3d::from_translation([0.0, 0.0, -0.5]),
    ));
    let snapshot = scene
        .extract_snapshot(&mut world, &models, [64, 64])
        .unwrap();
    let mut calls = 0;
    let image = target
        .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            calls = scene
                .draw_snapshot(frame, &models, &snapshot)
                .unwrap()
                .draw
                .draw_calls;
        })
        .unwrap();
    let pixels = image.pixels().as_chunks::<4>().0;
    assert!(pixels[0][1] > 220);
    let center = pixels[32 * 64 + 32];
    assert!(
        center
            .into_iter()
            .zip([128, 0, 128, 255])
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "center {center:?}"
    );
    assert_eq!(calls, 3);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn only_promoted_opaque_factors_enter_the_shadow_map() {
    let mut target = OffscreenRenderer::new(32, 32).unwrap();
    let mut models = Assets::new();
    let mut world = World::new();
    let white = models.insert(quad([1.0; 3], 1.0, false, AlphaMode::Blend));
    let glass = models.insert(quad([0.5; 3], 0.5, false, AlphaMode::Blend));
    for model in [white, white, glass] {
        world.spawn((Model3d::new(model), Transform3d::default()));
    }
    for (policy, promoted) in [
        (PbrBlendPolicy3d::strict(), 0),
        (PbrBlendPolicy3d::default(), 2),
    ] {
        let mut scene = scene(policy)
            .with_directional_shadow(DirectionalShadowPolicy::new(64, [2.0; 3], 0.0, 0.0).unwrap());
        let snapshot = scene
            .extract_snapshot(&mut world, &models, [32, 32])
            .unwrap();
        target.render_frame(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            for model in [white, glass] {
                let progress = scene
                    .prepare_model_for_frame_with_budget(frame, &models, model, Default::default())
                    .unwrap();
                assert!(progress.ready);
                assert_eq!(progress.total_texture_slots, 0);
            }
            let stats = scene.draw_snapshot(frame, &models, &snapshot).unwrap();
            assert_eq!(stats.draw.cache_misses, 0);
            assert_eq!(stats.draw.promoted_blend_draws, promoted);
            assert_eq!(stats.draw.instanced_instances, promoted);
            assert_eq!(stats.shadow.primitive_draws, promoted);
            assert_eq!(stats.shadow.draw_calls, promoted / 2);
            assert_eq!(stats.shadow.render_passes, 1);
        });
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn mixed_blend_order_and_opaque_depth_match_source_over() {
    let mut target = OffscreenRenderer::new(96, 96).unwrap();
    let mut models = Assets::new();
    let mut world = World::new();
    let mut scene = scene(PbrBlendPolicy3d::strict());
    for (rgb, z, textured) in [
        ([1.0, 0.0, 0.0], 0.5, false),
        ([0.0, 0.0, 1.0], -0.5, false),
        ([0.0, 1.0, 0.0], 0.0, true),
    ] {
        let handle = models.insert(quad(rgb, 0.5, textured, AlphaMode::Blend));
        world.spawn((
            Model3d::new(handle),
            Transform3d::from_translation([0.0, 0.0, z]).with_scale([-1.0, 1.0, 1.0]),
        ));
    }
    for covered in [false, true] {
        if covered {
            let wall = models.insert(quad([1.0; 3], 1.0, false, AlphaMode::Opaque));
            world.spawn((
                Model3d::new(wall),
                Transform3d::from_translation([0.0, 0.0, 0.25]),
            ));
        }
        let snapshot = scene
            .extract_snapshot(&mut world, &models, [96, 96])
            .unwrap();
        let image = target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                let stats = scene.draw_snapshot(frame, &models, &snapshot).unwrap().draw;
                assert_eq!(stats.draw_calls, 3 + u64::from(covered));
                assert_eq!(stats.render_passes, 1 + u64::from(covered));
                assert_eq!(stats.instanced_draw_calls, 0);
            })
            .unwrap();
        let expected = if covered {
            [255, 128, 128, 255]
        } else {
            [128, 64, 32, 255]
        };
        let center = &image.pixels().as_chunks::<4>().0[48 * 96 + 48];
        assert!(
            center.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 1),
            "center {center:?}"
        );
    }
}
