use super::{
    AlphaMode, AnimationClipIndex, CLEAR, Fixture, GltfAnimationPreviewGpu, ModelTextureLoader,
    Result, assert_same, depth, reference, rig, sample_animation, viewport,
    world::{Stage, coverage, root},
};
use yuyib_ecs::ViewMask;
use yuyib_gltf::NodeIndex;
use yuyib_model::{Material, MaterialIndex};
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::{
    Game3dScene, Game3dSceneConfig, Game3dSceneError, Game3dShading, GltfAnimationPreviewGpuError,
    MAX_SKIN_DRAWS_PER_FRAME, MAX_SKIN_JOINTS, MAX_SKIN_PALETTES_PER_FRAME, MeshRenderError,
    SkeletalPrimitive3d, SkeletalVisibilityMask3d, SkinnedMeshRenderError, SkinnedSceneDraw3d,
    SkinnedSceneError3d,
};

const MASK: AlphaMode = AlphaMode::Mask { cutoff: 0.5 };

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn textured_skin_receives_a_soft_outer_cascade_edge() -> Result<()> {
    use yuyib_assets::Assets;
    use yuyib_ecs::prelude::World;
    use yuyib_game_3d::{DirectionalLight3d, Model3d, Transform3d};
    use yuyib_render_3d::{Camera3d, DirectionalShadowPolicy, MeshTransform3d};

    // Вне кадра крыша. Красная секция пересекает край её тени,
    // синяя секция и фон в измерение не входят.
    let mut f = Fixture::new(AlphaMode::Opaque)?;
    let mut world = World::new();
    let mut models = Assets::new();
    world.spawn((DirectionalLight3d::new([0., -1., 0.], [1.; 3], 0.72)?,));
    world.spawn((
        Model3d::new(models.insert(yuyib_model::Model::cube(0.5)?)),
        Transform3d::from_translation([0., 4., 0.]).with_scale([8., 0.2, 8.]),
    ));
    let policy = DirectionalShadowPolicy::new(256, [0.4, 0.4, 5.], 0.001, 0.0)?
        .with_far_cascade([1.2, 1.2, 6.])?;
    let cfg = Game3dSceneConfig::new(4)?.with_shading(Game3dShading::Pbr);
    let mut scene =
        Game3dScene::new(env!("CARGO_MANIFEST_DIR"), cfg)?.with_directional_shadow(policy);
    *scene.camera_mut() = Camera3d::new([0., 1.3, 4.], [0., 1.3, 0.], [0., 1., 0.], 0.82, 0.1, 25.);
    let snapshot = scene.extract_snapshot(&mut world, &models, [super::W, super::H])?;
    let mut stage = Stage {
        scene,
        models,
        views: vec![snapshot],
    };
    let model = MeshTransform3d::new([0.55, 0., 0.], [0.; 3], [1.; 3]).matrix()?;
    let skin = f.gpu.skin_draw(&f.poses[0], model)?;
    let image = stage.capture(&mut f.target, &[skin], &[0])?;
    let mut dark = 0;
    let mut band = 0;
    let mut lit = 0;
    for &[r, g, b, _] in image.pixels.as_chunks::<4>().0 {
        if r > g && r > b {
            dark += usize::from(r < 25);
            band += usize::from((40..=160).contains(&r));
            lit += usize::from(r > 165);
        }
    }
    println!("red_dark={dark} red_lit={lit} edge_pixels={band}");
    assert!(dark > 500 && lit > 500 && band > 25);
    Ok(())
}

fn rejected(
    stage: &mut Stage,
    target: &mut OffscreenRenderer,
    skins: &[SkinnedSceneDraw3d<'_>],
) -> Game3dSceneError {
    let Err(err) = stage.capture(target, skins, &[0]) else {
        panic!("unexpected success")
    };
    *err.downcast::<Game3dSceneError>().unwrap()
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn visibility_and_alpha_apply_to_color_and_each_cascade() -> Result<()> {
    let mut f = Fixture::new(MASK)?;
    let mut stage = Stage::new(true)?;
    let input = f.gpu.skin_draw(&f.poses[0], root(0))?;
    let base = stage.capture(&mut f.target, &[], &[0])?;
    let ground = depth::read(&f.target, &stage.scene)?;
    let mut hidden = SkeletalVisibilityMask3d::new();
    hidden.hide_node(NodeIndex::new(0));
    for skip in [
        input.with_visibility(&hidden),
        input.with_view_mask(ViewMask::NONE),
    ] {
        let c = stage.capture(&mut f.target, &[skip], &[0])?;
        assert_same(&c.pixels, &base.pixels);
        assert_eq!(c.stats[0].skinned, Default::default());
        assert_eq!(depth::read(&f.target, &stage.scene)?, ground);
    }
    hidden.show_node(NodeIndex::new(0));
    hidden.hide_primitive(SkeletalPrimitive3d::new(NodeIndex::new(0), 0, 1));
    let lower = stage.capture(&mut f.target, &[input.with_visibility(&hidden)], &[0])?;
    let lower_depth = depth::read(&f.target, &stage.scene)?;
    assert_eq!(lower.stats[0].skinned.draw_calls, 1);
    assert_eq!(lower.stats[0].skinned.shadow_draw_calls, 2);
    let blend = Fixture::prepare(&mut f.target, &rig::rig(AlphaMode::Blend)?)?;
    let translucent = stage.capture(
        &mut f.target,
        &[blend.skin_draw(&f.poses[0], root(0))?],
        &[0],
    )?;
    assert_eq!(translucent.stats[0].skinned.draw_calls, 2);
    assert_eq!(translucent.stats[0].skinned.shadow_draw_calls, 2);
    assert!(reference::silhouette_delta(&lower.pixels, &translucent.pixels) > 100);
    assert_eq!(depth::read(&f.target, &stage.scene)?, lower_depth);

    let masked = stage.capture(&mut f.target, &[input], &[0])?;
    let mask_depth = depth::read(&f.target, &stage.scene)?;
    let solid = Fixture::prepare(&mut f.target, &rig::rig(AlphaMode::Opaque)?)?;
    let full = stage.capture(
        &mut f.target,
        &[solid.skin_draw(&f.poses[0], root(0))?],
        &[0],
    )?;
    let solid_depth = depth::read(&f.target, &stage.scene)?;
    assert_eq!(
        full.stats[0].shadow.material_bind_group_creations,
        base.stats[0].shadow.material_bind_group_creations
    );
    assert_eq!(
        masked.stats[0].shadow.material_bind_group_creations,
        full.stats[0].shadow.material_bind_group_creations + 1
    );
    let cut = coverage(&mask_depth, &solid_depth);
    let holes = reference::silhouette_delta(&masked.pixels, &full.pixels);
    println!("alpha_cutout={holes} shadow_cutout={cut:?}");
    assert!(holes > 50 && cut.iter().all(|n| *n > 20));
    assert!(
        mask_depth
            .iter()
            .zip(solid_depth)
            .all(|(&a, b)| a + 0.00001 >= b)
    );

    for (alpha, draws) in [(0.49, 1), (0.5, 2)] {
        let mut asset = rig::rig(MASK)?;
        asset.model.replace_material(
            MaterialIndex::new(0),
            Material::new()
                .with_alpha_mode(MASK)
                .with_base_color_factor([0.0, 0.0, 1.0, alpha]),
        )?;
        let gpu = Fixture::prepare(&mut f.target, &asset)?;
        let c = stage.capture(&mut f.target, &[gpu.skin_draw(&f.poses[0], root(0))?], &[0])?;
        assert_eq!(c.stats[0].skinned.draw_calls, draws);
        assert_eq!(c.stats[0].skinned.shadow_draw_calls, draws * 2);
        let d = depth::read(&f.target, &stage.scene)?;
        if draws == 2 {
            assert_eq!(d, mask_depth);
        } else {
            assert!(coverage(&d, &mask_depth).into_iter().all(|x| x > 30));
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn invalid_input_fails_without_losing_the_previous_shadow() -> Result<()> {
    use Game3dSceneError::Skin;
    use SkinnedSceneError3d::{Data, IncompatiblePose, MorphWeights, Palette, UnsupportedShading};
    let mut f = Fixture::new(MASK)?;
    let mut stage = Stage::new(true)?;
    let pose = &f.poses[0];
    let input = f.gpu.skin_draw(pose, root(0))?;
    let loader = ModelTextureLoader::new(env!("CARGO_MANIFEST_DIR"))?;
    let pending = GltfAnimationPreviewGpu::new(loader.prepare(&f.asset.model)?);
    assert!(matches!(
        pending.skin_draw(pose, root(0)),
        Err(GltfAnimationPreviewGpuError::NotReady)
    ));
    let good = stage.capture(&mut f.target, &[input], &[0])?;
    let original = depth::read(&f.target, &stage.scene)?;
    let mut invalid = root(0);
    invalid[12] = f32::NAN;
    let bad = f.gpu.skin_draw(pose, invalid)?;
    assert!(matches!(
        rejected(&mut stage, &mut f.target, &[input, bad]),
        Skin(Data(MeshRenderError::InvalidModelMatrix))
    ));
    let skipped = stage.capture(
        &mut f.target,
        &[input, bad.with_view_mask(ViewMask::NONE)],
        &[0],
    )?;
    assert_same(&good.pixels, &skipped.pixels);
    let mut broken = rig::rig(MASK)?;
    broken.model.replace_material(
        MaterialIndex::new(0),
        Material::new()
            .with_alpha_mode(MASK)
            .with_base_color_factor([1.0, 1.0, 1.0, f32::NEG_INFINITY]),
    )?;
    let gpu = Fixture::prepare(&mut f.target, &broken)?;
    let draw = gpu.skin_draw(pose, root(0))?;
    assert!(matches!(
        rejected(&mut stage, &mut f.target, &[draw]),
        Skin(Data(MeshRenderError::InvalidInstanceColor))
    ));
    for cutoff in [f32::NAN, -0.01, 1.01] {
        let asset = rig::rig(AlphaMode::Mask { cutoff })?;
        let gpu = Fixture::prepare(&mut f.target, &asset)?;
        let draw = gpu.skin_draw(pose, root(0))?;
        assert!(matches!(
            rejected(&mut stage, &mut f.target, &[draw]),
            Skin(Data(MeshRenderError::InvalidAlphaCutoff))
        ));
    }
    for (joints, morph) in [(3, false), (2, true), (MAX_SKIN_JOINTS + 1, false)] {
        let asset = rig::variant(MASK, 1, joints, morph)?;
        let other = sample_animation(&asset.scene, AnimationClipIndex::new(0), 0.5)?;
        let gpu = Fixture::prepare(&mut f.target, &asset)?;
        let draw = gpu.skin_draw(&other, root(1))?;
        let err = if joints == 3 {
            rejected(
                &mut stage,
                &mut f.target,
                &[input, f.gpu.skin_draw(&other, root(1))?],
            )
        } else {
            rejected(&mut stage, &mut f.target, &[input, draw])
        };
        match err {
            Skin(IncompatiblePose { instance: 1 }) if joints == 3 => (),
            Skin(MorphWeights { instance: 1, node }) if morph => {
                assert_eq!(node, NodeIndex::new(0))
            }
            Skin(Palette(SkinnedMeshRenderError::PaletteLimitExceeded {
                actual,
                maximum: MAX_SKIN_JOINTS,
            })) => assert_eq!(actual, MAX_SKIN_JOINTS + 1),
            _ => panic!("unexpected rejection {err}"),
        }
    }
    assert_eq!(depth::read(&f.target, &stage.scene)?, original);
    let mut other = Stage::from_scene(
        Game3dScene::new(env!("CARGO_MANIFEST_DIR"), Game3dSceneConfig::default())?,
        None,
    )?;
    assert!(matches!(
        rejected(&mut other, &mut f.target, &[input]),
        Skin(UnsupportedShading(Game3dShading::Lambert))
    ));
    let mut small = Stage::from_scene(
        Game3dScene::new(
            env!("CARGO_MANIFEST_DIR"),
            Game3dSceneConfig::new(3)?.with_shading(Game3dShading::Pbr),
        )?,
        None,
    )?;
    assert!(matches!(
        rejected(&mut small, &mut f.target, &[input]),
        Game3dSceneError::VisibleModelLimitExceeded {
            maximum: 3,
            actual: 4
        }
    ));
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn offscreen_pose_casts_and_disabling_the_policy_keeps_color() -> Result<()> {
    let mut f = Fixture::new(MASK)?;
    let mut stage = Stage::new(true)?;
    let base = stage.capture(&mut f.target, &[], &[0])?;
    let mut transform = root(0);
    transform[12] = -4.3;
    let input = f.gpu.skin_draw(&f.poses[0], transform)?;
    let quiet = stage.capture(&mut f.target, &[input.with_cast_shadows(false)], &[0])?;
    let active = stage.capture(&mut f.target, &[input], &[0])?;
    let shadow = active
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(base.pixels.as_chunks::<4>().0)
        .filter(|(p, q)| q[0].saturating_sub(p[0]) > 12)
        .count();
    println!(
        "offscreen_shadow={shadow} silhouette={}",
        reference::silhouette_delta(&quiet.pixels, &base.pixels)
    );
    assert_same(&quiet.pixels, &base.pixels);
    assert!(shadow > 80);
    let mut mirror = root(0);
    for v in &mut mirror[..3] {
        *v = -*v;
    }
    let mirrored = f.gpu.skin_draw(&f.poses[0], mirror)?;
    let mut one = Stage::new(false)?;
    let near_empty = one.capture(&mut f.target, &[], &[0])?;
    let near_active = one.capture(&mut f.target, &[input], &[0])?;
    assert_same(&near_empty.pixels, &near_active.pixels);
    let c = one.capture(&mut f.target, &[mirrored], &[0])?;
    assert_eq!(c.stats[0].skinned.shadow_draw_calls, 2);
    assert_eq!(one.scene.directional_shadow().unwrap().cascade_count(), 1);
    let frozen = reference::baked(&f, 0, &mirror)?;
    let mut cpu = Stage::with_mesh(false, Some(frozen))?;
    let expected = cpu.capture(&mut f.target, &[], &[0])?;
    assert!(reference::silhouette_delta(&expected.pixels, &c.pixels) <= 4);
    let actual = depth::read(&f.target, &one.scene)?;
    let expected = depth::read(&f.target, &cpu.scene)?;
    assert_eq!(actual.len(), 256 * 256);
    assert!(
        actual
            .iter()
            .zip(expected)
            .filter(|(a, b)| (*a - *b).abs() > 1e-5)
            .count()
            <= 4
    );
    let mut unshadowed = Stage::from_scene(
        Game3dScene::new(
            env!("CARGO_MANIFEST_DIR"),
            Game3dSceneConfig::default().with_shading(Game3dShading::Pbr),
        )?,
        None,
    )?;
    let plain = unshadowed.capture(&mut f.target, &[mirrored], &[0])?;
    assert_eq!(plain.stats[0].skinned.draw_calls, 2);
    assert_eq!(plain.stats[0].skinned.shadow_draw_calls, 0);
    assert!(unshadowed.scene.directional_shadow().is_none());
    assert!(reference::silhouette_delta(&plain.pixels, &base.pixels) > 500);
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn frame_limits_reject_without_rewriting_an_earlier_view() -> Result<()> {
    let mut f = Fixture::new(MASK)?;
    let mut stage = Stage::new(true)?;
    let wide = rig::variant(MASK, 1, MAX_SKIN_JOINTS, false)?;
    let pose = sample_animation(&wide.scene, AnimationClipIndex::new(0), 0.0)?;
    let gpu = Fixture::prepare(&mut f.target, &wide)?;
    let mut max_joints = Stage::new(true)?;
    let full = max_joints.capture(&mut f.target, &[gpu.skin_draw(&pose, root(0))?], &[0])?;
    assert_eq!(full.stats[0].skinned.joint_matrices, MAX_SKIN_JOINTS);
    let repeated = rig::variant(MASK, 8, 2, false)?;
    let gpu = Fixture::prepare(&mut f.target, &repeated)?;
    let item = gpu.skin_draw(&f.poses[0], root(0))?;
    let mut inputs = vec![item; MAX_SKIN_PALETTES_PER_FRAME + 1];
    let overflow = rejected(&mut stage, &mut f.target, &inputs);
    assert!(matches!(
        overflow,
        Game3dSceneError::Skin(SkinnedSceneError3d::Data(
            MeshRenderError::UniformRingFull {
                uniform: "skin inputs",
                capacity: MAX_SKIN_PALETTES_PER_FRAME
            }
        ))
    ));
    inputs.pop();
    let limit = stage.capture(&mut f.target, &inputs, &[0])?;
    assert_same(&full.pixels, &limit.pixels);
    let stats = limit.stats[0].skinned;
    println!("budget={stats:?}");
    assert_eq!(stats.draw_calls, MAX_SKIN_DRAWS_PER_FRAME);
    assert_eq!(stats.shadow_draw_calls, 2 * MAX_SKIN_DRAWS_PER_FRAME);
    assert_eq!(stats.palette_allocations, MAX_SKIN_PALETTES_PER_FRAME);
    assert_eq!(stats.palette_writes, MAX_SKIN_PALETTES_PER_FRAME);
    assert_eq!(stats.joint_matrices, MAX_SKIN_PALETTES_PER_FRAME * 2);
    let original = depth::read(&f.target, &stage.scene)?;
    let more = f
        .gpu
        .skin_draw(&f.poses[1], root(1))?
        .with_view_mask(ViewMask::ALL);
    let pixels=f.target.render_and_capture_rgba8(CLEAR, |frame| {
        let first = frame.with_viewport(viewport(0),|view|stage.scene.draw_snapshot_with_skins(view,&stage.models,&stage.views[0],&inputs)).unwrap().unwrap();
        assert_eq!(first.skinned.palette_allocations,0);
        // Повтор последней палитры не требует записи, но превышает лимит примитивов.
        for (next,label,cap) in [(item.with_view_mask(ViewMask::ALL),"skin draws",MAX_SKIN_DRAWS_PER_FRAME),(more,"skin palettes",MAX_SKIN_PALETTES_PER_FRAME)] {
            let err=frame.with_viewport(viewport(1),|view|stage.scene.draw_snapshot_with_skins(view,&stage.models,&stage.views[1],&[next])).unwrap().unwrap_err();
            assert!(matches!(err,Game3dSceneError::Skin(SkinnedSceneError3d::Data(MeshRenderError::UniformRingFull{uniform,capacity})) if uniform==label && capacity==cap));
        }
    })?;
    assert_same(&pixels.into_pixels(), &limit.pixels);
    assert_eq!(depth::read(&f.target, &stage.scene)?, original);
    let after = stage.capture(&mut f.target, &[more], &[0, 1])?;
    assert_eq!(after.stats[0].skinned.palette_writes, 1);
    assert_eq!(after.stats[1].skinned.palette_writes, 0);
    assert_eq!(after.stats[1].skinned.draw_calls, 2);
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn transparent_skins_interleave_with_world_without_writing_shadow_depth() -> Result<()> {
    use yuyib_assets::Assets;
    use yuyib_ecs::prelude::World;
    use yuyib_game_3d::{Model3d, Transform3d};
    use yuyib_model::{Mesh, MeshPrimitive, Model};
    use yuyib_render_3d::{
        Camera3d, DirectionalShadowPolicy, Game3dLighting, LambertLighting3d, MeshTransform3d,
    };

    let mut f = Fixture::new(AlphaMode::Blend)?;
    let mut colored = |color| -> Result<_> {
        let mut asset = rig::rig(AlphaMode::Blend)?;
        asset.model.replace_material(
            MaterialIndex::new(0),
            Material::new()
                .with_alpha_mode(AlphaMode::Blend)
                .with_base_color_factor(color),
        )?;
        Fixture::prepare(&mut f.target, &asset)
    };
    let red = colored([1.0, 0.0, 0.0, 0.5])?;
    let blue = colored([0.0, 0.0, 1.0, 0.5])?;
    let mut mask = SkeletalVisibilityMask3d::new();
    mask.hide_primitive(SkeletalPrimitive3d::new(NodeIndex::new(0), 0, 1));
    let at = |z| {
        MeshTransform3d::new([0.0, 0.0, z], [0.0; 3], [1.0; 3])
            .matrix()
            .unwrap()
    };
    let far = red.skin_draw(&f.poses[0], at(-1.0))?.with_visibility(&mask);
    let near = blue.skin_draw(&f.poses[0], at(1.0))?.with_visibility(&mask);
    let pane = MeshPrimitive::new(
        vec![[-1., 0., 0.], [1., 0., 0.], [1., 1., 0.], [-1., 1., 0.]],
        vec![0, 1, 2, 0, 2, 3],
    )?
    .with_normals(vec![[0., 0., 1.]; 4])?
    .with_material(MaterialIndex::new(0));
    let green = Material::new()
        .with_base_color_factor([0.0, 0.0, 0.0, 0.5])
        .with_emissive_factor([0.0, 1.0, 0.0])
        .with_metallic_roughness(0.0, 1.0)
        .with_alpha_mode(AlphaMode::Blend);
    let mut models = Assets::new();
    let mut world = World::new();
    world.spawn((
        Model3d::new(models.insert(Model::new(
            vec![Mesh::new(None, vec![pane])?],
            vec![green],
            vec![],
        )?)),
        Transform3d::default(),
    ));
    let light = LambertLighting3d::artistic([0.0, -1.0, 0.5], [1.0; 3], 0.0, [1.0; 3])?;
    let config = Game3dSceneConfig::default()
        .with_shading(Game3dShading::Pbr)
        .with_lighting(Game3dLighting::Fixed(light))
        .with_camera(Camera3d::new(
            [0., 0.62, 5.],
            [0., 0.62, 0.],
            [0., 1., 0.],
            0.79,
            0.1,
            50.0,
        ));
    let policy = DirectionalShadowPolicy::new(128, [2., 2., 6.], 0.001, 0.02)?
        .with_far_cascade([5., 5., 12.])?;
    let mut scene =
        Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config)?.with_directional_shadow(policy);
    let view = scene.extract_snapshot(&mut world, &models, [super::W, super::H])?;
    let mut stage = Stage {
        scene,
        models,
        views: vec![view],
    };
    for order in [[near, far], [far, near]] {
        let c = stage.capture(&mut f.target, &order, &[0])?;
        let center = c.pixels.as_chunks::<4>().0[(super::H * super::W + super::W / 2) as usize];
        println!("red_green_blue={center:?}");
        assert!(
            center
                .into_iter()
                .zip([32, 64, 128, 255])
                .all(|(a, b)| a.abs_diff(b) <= 1)
        );
        assert_eq!(c.stats[0].draw.draw_calls, 3);
        assert_eq!(c.stats[0].shadow.draw_calls, 0);
        assert!(
            depth::read(&f.target, &stage.scene)?
                .iter()
                .all(|d| *d == 1.0)
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn two_moving_poses_in_one_view_match_baked_meshes() -> Result<()> {
    use yuyib_model::Model;
    use yuyib_render_3d::MeshTransform3d;

    let mut f = Fixture::new(MASK)?;
    let mut stage = Stage::new(true)?;
    let left = MeshTransform3d::new([-0.88, 0.0, -0.23], [0.0, 0.24, 0.0], [0.7; 3]).matrix()?;
    let right = MeshTransform3d::new([0.89, 0.0, 0.2], [0.0, -0.25, 0.0], [0.8; 3]).matrix()?;
    let a = reference::baked(&f, 0, &left)?;
    let b = reference::baked(&f, 1, &right)?;
    let combined = Model::new(
        vec![a.meshes()[0].clone(), b.meshes()[0].clone()],
        a.materials().to_vec(),
        a.textures().to_vec(),
    )?;
    let mut cpu = Stage::with_mesh(true, Some(combined))?;
    let expected = cpu.capture(&mut f.target, &[], &[0])?;
    let maps = depth::read(&f.target, &cpu.scene)?;
    let l = f.gpu.skin_draw(&f.poses[0], left)?;
    let r = f.gpu.skin_draw(&f.poses[1], right)?;
    for pair in [[l, r], [r, l]] {
        let c = stage.capture(&mut f.target, &pair, &[0])?;
        let stats = c.stats[0].skinned;
        assert_eq!(
            (
                stats.palette_writes,
                stats.draw_calls,
                stats.shadow_draw_calls
            ),
            (2, 4, 8)
        );
        let color_diff = reference::silhouette_delta(&expected.pixels, &c.pixels);
        let map_diff = coverage(&maps, &depth::read(&f.target, &stage.scene)?);
        println!("paired_silhouette_diff={color_diff} paired_depth_diff={map_diff:?}");
        assert!(color_diff <= 4 && map_diff.iter().all(|n| *n <= 4));
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn textured_blend_can_cover_an_equal_depth_surface() -> Result<()> {
    let mut f = Fixture::new(AlphaMode::Blend)?;
    let mut green = rig::rig(AlphaMode::Opaque)?;
    let tint = green.model.materials()[1]
        .clone()
        .with_base_color_factor([0.0, 1.0, 0.0, 1.0]);
    green.model.replace_material(MaterialIndex::new(1), tint)?;
    let backing = Fixture::prepare(&mut f.target, &green)?;
    let mut stage = Stage::new(true)?;
    let surface = backing
        .skin_draw(&f.poses[0], root(0))?
        .with_cast_shadows(false);
    let decal = f.gpu.skin_draw(&f.poses[0], root(0))?;
    let plain = stage.capture(&mut f.target, &[surface], &[0])?;
    let overlay = stage.capture(&mut f.target, &[surface, decal], &[0])?;
    let red = overlay
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(plain.pixels.as_chunks::<4>().0)
        .filter(|(p, q)| q[0] == 0 && p[0] > 128 && p[0] > p[2])
        .count();
    println!("equal_depth_overlay={red}");
    assert!(red > 200);
    Ok(())
}
