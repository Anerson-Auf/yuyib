//! Сравнение PBR на двух видах с независимыми эталонами, без окна.
//! `cargo run -p yuyib-render-3d --example pbr_instancing -- --shadows`

use std::error::Error;

use yuyib_assets::Assets;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::{
    AlphaMode, Material, MaterialIndex, Mesh, MeshPrimitive, Model, ModelTexture,
    ModelTextureIndex, NormalTextureBinding, TextureBinding,
};
use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer, RenderViewport};
use yuyib_render_3d::{
    DirectionalShadowPolicy, Game3dScene, Game3dSceneConfig, Game3dShading, SceneDrawStats,
    SceneSnapshot3d,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const WIDTH: u32 = 960;
const HEIGHT: u32 = 1080;
const OBJECTS: u64 = 513 * 2 + 2;

fn plane(mode: AlphaMode) -> Result<Model> {
    let quad = MeshPrimitive::new(
        vec![
            [-0.5, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
    )?
    .with_normals(vec![[0.0, 0.0, 1.0]; 4])?
    .with_tangents(vec![[1.0, 0.0, 0.0, -1.0]; 4])?
    .with_tex_coords_0(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])?
    .with_material(MaterialIndex::new(0));
    let pixels = if mode == AlphaMode::Blend {
        [8, 255, 24, 95].repeat(4)
    } else {
        vec![
            12, 64, 255, 255, 12, 64, 255, 0, 12, 64, 255, 0, 12, 64, 255, 255,
        ]
    };
    let material = Material::new()
        .with_double_sided(true)
        .with_metallic_roughness(0.1, 0.6)
        .with_alpha_mode(mode)
        .with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0))
        .with_normal_texture(NormalTextureBinding::new(
            TextureBinding::new(ModelTextureIndex::new(1), 0),
            0.7,
        ));
    Ok(Model::new(
        vec![Mesh::new(None, vec![quad])?],
        vec![material],
        vec![
            ModelTexture::decoded_rgba8(2, 2, pixels)?,
            ModelTexture::decoded_rgba8(1, 1, [155, 90, 240, 255])?,
        ],
    )?)
}

fn geometry(models: &mut Assets<Model>) -> Result<World> {
    let mut cube = Model::cube(0.5)?;
    cube.replace_material(
        MaterialIndex::new(0),
        Material::new()
            .with_base_color_factor([0.89, 0.05, 0.02, 1.0])
            .with_metallic_roughness(0.1, 0.56),
    )?;
    let solid = Model3d::new(models.insert(cube));
    let mask = Model3d::new(models.insert(plane(AlphaMode::Mask { cutoff: 0.5 })?));
    let blend = Model3d::new(models.insert(plane(AlphaMode::Blend)?));
    let mut world = World::new();
    for (layer, sign) in [(ViewMask::BASE, 1.0), (ViewMask::from_bits(2), -1.0)] {
        for i in 0..513_u16 {
            let x = (f32::from(i % 27) - 13.0) * 0.82;
            let y = (f32::from(i / 27) - 9.0) * 1.4;
            let (s, c) = (0.03 * f32::from(i % 9)).sin_cos();
            let scale = [sign * 0.66, 0.86 + f32::from(i % 3) * 0.08, 0.42];
            for (model, z) in [
                (solid.with_render_order(i32::from(i >= 128)), 0.0),
                (mask, 0.55),
            ] {
                world.spawn((
                    model,
                    Transform3d::from_translation([x, y, z])
                        .with_rotation([0.0, s, 0.0, c])
                        .with_scale(scale),
                    layer,
                ));
            }
        }
        // Две перекрывающиеся прозрачные поверхности всегда идут по одной.
        for z in [1.6, 1.2] {
            world.spawn((
                blend,
                Transform3d::from_translation([z - 1.4, 0.0, z]).with_scale([2.0, 3.0, 1.0]),
                layer,
            ));
        }
    }
    Ok(world)
}

fn capture(
    target: &mut OffscreenRenderer,
    models: &Assets<Model>,
    scene: &mut Game3dScene,
    snapshots: &[SceneSnapshot3d],
    order: &[usize],
) -> Result<(CapturedFrameRgba8, [SceneDrawStats; 2])> {
    let mut stats = [SceneDrawStats::default(); 2];
    let pixels =
        target.render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            for &i in order {
                let view =
                    RenderViewport::new(if i == 0 { 0 } else { WIDTH }, 0, WIDTH, HEIGHT).unwrap();
                stats[i] = frame
                    .with_viewport(view, |part| {
                        scene
                            .draw_snapshot(part, models, &snapshots[i])
                            .unwrap()
                            .draw
                    })
                    .unwrap();
            }
        })?;
    Ok((pixels, stats))
}

fn compare(expected: &CapturedFrameRgba8, actual: &CapturedFrameRgba8, view: usize) -> [usize; 3] {
    assert_eq!(expected.pixels().len(), actual.pixels().len());
    let mut mismatches = 0;
    let mut coverage = [0; 3];
    for (i, (a, b)) in expected
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(actual.pixels().as_chunks::<4>().0)
        .enumerate()
    {
        if i / WIDTH as usize % 2 != view {
            continue;
        }
        mismatches += usize::from(a != b);
        for channel in 0..3 {
            if a[channel] > 16
                && a[channel] > a[(channel + 1) % 3]
                && a[channel] > a[(channel + 2) % 3]
            {
                coverage[channel] += 1;
            }
        }
    }
    assert!(
        coverage.iter().all(|&count| count > 500),
        "view {view} coverage {coverage:?}"
    );
    assert_eq!(mismatches, 0, "view {view} RGBA8 mismatch");
    coverage
}

fn main() -> Result<()> {
    verify(std::env::args().any(|arg| arg == "--shadows"))
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn two_views_match_separate_submissions_with_and_without_shadows() {
    verify(false).unwrap();
    verify(true).unwrap();
}

fn verify(shadows: bool) -> Result<()> {
    let mut models = Assets::new();
    let mut world = geometry(&mut models)?;
    let config = Game3dSceneConfig::new(OBJECTS as usize)?.with_shading(Game3dShading::Pbr);
    let new_scene = |enabled| -> Result<_> {
        let scene = Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config.with_instancing(enabled))?;
        Ok(if shadows {
            scene.with_directional_shadow(
                DirectionalShadowPolicy::new(1024, [8.0; 3], 0.001, 0.0)?
                    .with_far_cascade([18.0; 3])?,
            )
        } else {
            scene
        })
    };
    let mut single = new_scene(false)?;
    let mut batched = new_scene(true)?;
    let mut views = Vec::new();
    for (layer, x) in [(ViewMask::BASE, 0.0), (ViewMask::from_bits(2), 1.0)] {
        batched.set_view_mask(layer);
        batched.camera_mut().position = [x * 2.0, 0.5 * x, 26.0 + x];
        batched.camera_mut().target = [x, 0.0, 0.0];
        views.push(batched.extract_snapshot(&mut world, &models, [WIDTH, HEIGHT])?);
    }
    world.clear_entities();
    let mut target = OffscreenRenderer::new(2 * WIDTH, HEIGHT)?;
    let (both_single, _) = capture(&mut target, &models, &mut single, &views, &[0, 1])?;
    let (forward, cold) = capture(&mut target, &models, &mut batched, &views, &[0, 1])?;
    let (reverse, warm) = capture(&mut target, &models, &mut batched, &views, &[1, 0])?;
    for i in 0..2 {
        let (reference, baseline) = capture(&mut target, &models, &mut single, &views, &[i])?;
        assert_eq!(baseline[i].draw_calls, OBJECTS);
        assert_eq!(baseline[i].instanced_draw_calls, 0);
        for stats in [cold[i], warm[i]] {
            assert_eq!(stats.primitive_draws, OBJECTS);
            assert_eq!(stats.model_instances, OBJECTS);
            assert_eq!(stats.triangles, 513 * (12 + 2) + 4);
            assert_eq!(stats.instanced_draw_calls, 3);
            assert_eq!(stats.instanced_instances, 1024);
            assert_eq!(stats.draw_calls, 7);
            assert_eq!(stats.instance_page_writes, 2);
            assert_eq!(stats.instance_fallback_draws, 0);
        }
        assert_eq!(warm[i].instance_buffer_allocations, 0);
        assert_eq!(warm[i].cache_misses, 0);
        compare(&reference, &both_single, i);
        let coverage = compare(&reference, &forward, i);
        compare(&reference, &reverse, i);
        println!(
            "view={i} reference={OBJECTS} coverage={coverage:?} {}",
            cold[i].summary_line()
        );
    }
    println!(
        "shadows={shadows} both orders match {} RGBA8 pixels",
        2 * WIDTH * HEIGHT
    );
    Ok(())
}
