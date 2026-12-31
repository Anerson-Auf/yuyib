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
    DirectionalShadowPolicy, Game3dScene, Game3dSceneConfig, Game3dSceneStats, Game3dShading,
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
) -> Result<(CapturedFrameRgba8, [Game3dSceneStats; 2])> {
    let mut stats = [Game3dSceneStats::default(); 2];
    let pixels =
        target.render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            for &i in order {
                let view =
                    RenderViewport::new(if i == 0 { 0 } else { WIDTH }, 0, WIDTH, HEIGHT).unwrap();
                stats[i] = frame
                    .with_viewport(view, |part| {
                        scene.draw_snapshot(part, models, &snapshots[i]).unwrap()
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
    let mut shadows = false;
    let mut bench = false;
    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--shadows" => shadows = true,
            "--bench" => bench = true,
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    verify(shadows, bench)
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn two_views_match_separate_submissions_with_and_without_shadows() {
    verify(false, false).unwrap();
    verify(true, false).unwrap();
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn shadow_uses_geometric_winding_and_only_authored_base_alpha() -> Result<()> {
    let mut target = OffscreenRenderer::new(240, 240)?;
    let mut render = |alpha: u8,
                      sign: f32,
                      double_sided: bool,
                      shadows: Option<DirectionalShadowPolicy>|
     -> Result<_> {
        let mut models = Assets::new();
        let mut world = World::new();
        let mut quad = plane(AlphaMode::Mask { cutoff: 0.5 })?;
        let material = quad.materials()[0]
            .clone()
            .without_base_color_texture()
            .with_double_sided(double_sided)
            .with_normal_texture(NormalTextureBinding::new(
                TextureBinding::new(ModelTextureIndex::new(1), 0),
                0.0,
            ));
        quad.replace_material(MaterialIndex::new(0), material)?;
        quad.replace_texture(
            ModelTextureIndex::new(1),
            ModelTexture::decoded_rgba8(1, 1, [128, 128, 255, alpha])?,
        )?;
        let quad = Model3d::new(models.insert(quad));
        let mut wall = Model::cube(0.5)?;
        wall.replace_material(
            MaterialIndex::new(0),
            Material::new().with_metallic_roughness(0.0, 1.0),
        )?;
        world.spawn((
            Model3d::new(models.insert(wall)),
            Transform3d::from_translation([0.0, 0.0, -0.1]).with_scale([3.5, 3.5, 0.2]),
        ));
        for x in [-0.6, 0.6] {
            world.spawn((
                quad,
                Transform3d::from_translation([x, 0.45, 0.48]).with_scale([sign * 0.7, 0.6, 1.0]),
            ));
        }
        let config = Game3dSceneConfig::new(3)?.with_shading(Game3dShading::Pbr);
        let mut scene = Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config)?;
        if let Some(policy) = shadows {
            scene.set_directional_shadow(policy);
        }
        let snapshot = scene.extract_snapshot(&mut world, &models, [240, 240])?;
        Ok(target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                scene.draw_snapshot(frame, &models, &snapshot).unwrap();
            })?
            .into_pixels())
    };
    let far = DirectionalShadowPolicy::new(512, [3.0; 3], 0.0001, 0.0)?;
    let reference = render(255, 1.0, true, Some(far))?;
    let differences = |frame: &[u8]| {
        reference
            .as_chunks::<4>()
            .0
            .iter()
            .zip(frame.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count()
    };
    assert!(differences(&render(255, 1.0, true, None)?) > 200);
    let alpha = differences(&render(0, 1.0, true, Some(far))?);
    let mirrored = differences(&render(255, -1.0, true, Some(far))?);
    assert_eq!(
        (alpha, mirrored),
        (0, 0),
        "normal-map alpha and negative scale"
    );
    assert_eq!(differences(&render(255, -1.0, false, Some(far))?), 0);

    // У карт одинаковый диапазон глубины. Между ними допустим плавный
    // переход, но грубый контур дальнего слоя не должен утолщать ближний.
    let near = DirectionalShadowPolicy::new(512, [0.85, 0.85, 3.0], 0.0001, 0.0)?;
    let detail = render(255, 1.0, true, Some(near))?;
    let both = render(255, 1.0, true, Some(near.with_far_cascade([3.0; 3])?))?;
    let mut near_pixels = 0;
    let mut far_pixels = 0;
    let mut finer_edge = 0;
    for ((a, b), c) in detail.iter().zip(&reference).zip(&both).step_by(4) {
        assert!((a.min(b).saturating_sub(1)..=a.max(b).saturating_add(1)).contains(c));
        if a.abs_diff(*b) > 2 {
            near_pixels += usize::from(c == a);
            far_pixels += usize::from(c == b);
            finer_edge += usize::from(c == a && a > b);
        }
    }
    println!("near={near_pixels} far={far_pixels} finer_edge={finer_edge} combined=57600");
    assert!(near_pixels > 50 && far_pixels > 50 && finer_edge > 10);
    Ok(())
}

fn verify(shadows: bool, bench: bool) -> Result<()> {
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
        assert_eq!(baseline[i].draw.draw_calls, OBJECTS);
        assert_eq!(baseline[i].draw.instanced_draw_calls, 0);
        assert_eq!(
            baseline[i].shadow.draw_calls,
            if shadows { 2052 } else { 0 }
        );
        for view in [cold[i], warm[i]] {
            let stats = view.draw;
            assert_eq!(stats.primitive_draws, OBJECTS);
            assert_eq!(stats.model_instances, OBJECTS);
            assert_eq!(stats.triangles, 513 * (12 + 2) + 4);
            assert_eq!(stats.instanced_draw_calls, 3);
            assert_eq!(stats.instanced_instances, 1024);
            assert_eq!(stats.draw_calls, 7);
            assert_eq!(stats.instance_page_writes, 2);
            assert_eq!(stats.instance_fallback_draws, 0);
            if shadows {
                let depth = view.shadow;
                assert_eq!(depth.primitive_draws, 2052);
                assert_eq!(depth.triangles, 2 * 513 * (12 + 2));
                assert_eq!(depth.render_passes, 6);
                assert_eq!(depth.draw_calls, 10);
                assert_eq!(depth.instanced_draw_calls, 8);
                assert_eq!(depth.instanced_instances, 2050);
                assert_eq!(depth.instance_page_writes, 3);
                assert_eq!(depth.instance_fallback_draws, 0);
            } else {
                assert_eq!(view.shadow, Default::default());
            }
        }
        assert_eq!(warm[i].draw.instance_buffer_allocations, 0);
        assert_eq!(warm[i].shadow.instance_buffer_allocations, 0);
        assert_eq!(warm[i].draw.cache_misses, 0);
        compare(&reference, &both_single, i);
        let coverage = compare(&reference, &forward, i);
        compare(&reference, &reverse, i);
        println!(
            "view={i} reference={OBJECTS}+{} coverage={coverage:?} {}",
            baseline[i].shadow.draw_calls,
            cold[i].summary_line()
        );
    }
    println!(
        "shadows={shadows} both orders match {} RGBA8 pixels",
        2 * WIDTH * HEIGHT
    );
    if bench {
        let mut samples = [Vec::with_capacity(21), Vec::with_capacity(21)];
        for i in 0..21 {
            for mode in [i % 2, 1 - i % 2] {
                let scene = if mode == 0 { &mut single } else { &mut batched };
                let start = std::time::Instant::now();
                let (pixels, stats) = capture(&mut target, &models, scene, &views, &[0, 1])?;
                samples[mode].push(start.elapsed());
                assert!(pixels.pixels() == forward.pixels());
                assert!(
                    stats
                        .iter()
                        .all(|view| view.draw.instance_buffer_allocations == 0
                            && view.shadow.instance_buffer_allocations == 0)
                );
            }
        }
        for (mode, mut times) in ["single", "instanced"].into_iter().zip(samples) {
            times.sort_unstable();
            println!(
                "{mode} capture+readback n=21 median={:?} p95={:?}",
                times[10], times[19]
            );
        }
    }
    Ok(())
}
