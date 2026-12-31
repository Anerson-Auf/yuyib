use super::{CLEAR, Fixture, H, Result, W, assert_same, camera, depth, joined, viewport};
use yuyib_assets::Assets;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::{DirectionalLight3d, Model3d, Transform3d};
use yuyib_model::{Material, MaterialIndex, Model};
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::{
    DirectionalShadowPolicy, Game3dLighting, Game3dScene, Game3dSceneConfig, Game3dSceneStats,
    Game3dShading, LambertLighting3d, MeshTransform3d, SceneSnapshot3d, SkinnedSceneDraw3d,
};

pub(super) const RESOLUTION: u32 = 256;
const CELLS: usize = RESOLUTION as usize * RESOLUTION as usize;
pub(super) const LAYERS: [ViewMask; 2] = [ViewMask::BASE, ViewMask::from_bits(2)];

pub(super) struct Stage {
    pub scene: Game3dScene,
    pub models: Assets<Model>,
    pub views: Vec<SceneSnapshot3d>,
}

pub(super) struct Capture {
    pub pixels: Vec<u8>,
    pub stats: [Game3dSceneStats; 2],
}

impl Stage {
    pub fn new(cascades: bool) -> Result<Self> {
        Self::with_mesh(cascades, None)
    }

    pub(super) fn with_mesh(cascades: bool, extra: Option<Model>) -> Result<Self> {
        let config = Game3dSceneConfig::new(1024)?
            .with_shading(Game3dShading::Pbr)
            .with_lighting(Game3dLighting::FirstDirectional {
                ambient: [0.09; 3],
                fallback: LambertLighting3d::default(),
            });
        let near = DirectionalShadowPolicy::new(RESOLUTION, [1.15, 1.15, 8.0], 0.001, 0.025)?;
        let policy = if cascades {
            near.with_far_cascade([5.0, 5.0, 10.0])?
        } else {
            near
        };
        let scene =
            Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config)?.with_directional_shadow(policy);
        Self::from_scene(scene, extra)
    }

    pub fn from_scene(mut scene: Game3dScene, extra: Option<Model>) -> Result<Self> {
        let mut world = World::new();
        for (dir, layer) in [[0.85, -1.0, 0.28], [-0.74, -1.0, 0.52]]
            .into_iter()
            .zip(LAYERS)
        {
            world.spawn((DirectionalLight3d::new(dir, [1.0; 3], 2.65)?, layer));
        }
        let mut models = Assets::new();
        let mut cube = Model::cube(0.5)?;
        cube.replace_material(
            MaterialIndex::new(0),
            Material::new()
                .with_metallic_roughness(0.0, 0.86)
                .with_base_color_factor([0.75, 0.75, 0.75, 1.0]),
        )?;
        let piece = Model3d::new(models.insert(cube));
        for (center, scale) in [
            ([0.0, -0.05, 0.0], [15.0, 0.1, 15.0]),
            ([-1.95, 0.36, -0.75], [0.44, 0.72, 0.44]),
            ([-1.95, 0.2, 0.55], [0.44, 0.4, 0.44]),
        ] {
            world.spawn((
                piece,
                Transform3d::from_translation(center).with_scale(scale),
                ViewMask::ALL,
            ));
        }
        if let Some(model) = extra {
            world.spawn((
                Model3d::new(models.insert(model)),
                Transform3d::default(),
                ViewMask::ALL,
            ));
        }
        let mut views = Vec::new();
        for (i, mask) in LAYERS.into_iter().enumerate() {
            scene.set_view_mask(mask);
            *scene.camera_mut() = camera(i);
            scene.camera_mut().target[0] = if i == 0 { 0.25 } else { -0.20 };
            views.push(scene.extract_snapshot(&mut world, &models, [W, H])?);
        }
        // При отрисовке фильтр уже взят из снимка.
        scene.set_view_mask(ViewMask::NONE);
        Ok(Self {
            scene,
            models,
            views,
        })
    }

    pub fn capture(
        &mut self,
        target: &mut OffscreenRenderer,
        skins: &[SkinnedSceneDraw3d<'_>],
        order: &[usize],
    ) -> Result<Capture> {
        let mut stats = [Game3dSceneStats::default(); 2];
        let mut error = None;
        let pixels = target.render_and_capture_rgba8(CLEAR, |frame| {
            for &i in order {
                let draw = frame
                    .with_viewport(viewport(i), |view| {
                        self.scene
                            .draw_snapshot_with_skins(view, &self.models, &self.views[i], skins)
                            .map_err(Box::new)
                    })
                    .unwrap();
                match draw {
                    Ok(draw) => stats[i] = draw,
                    Err(err) => {
                        error = Some(err);
                        break;
                    }
                }
            }
        })?;
        if let Some(err) = error {
            return Err(err);
        }
        Ok(Capture {
            pixels: pixels.into_pixels(),
            stats,
        })
    }
}

pub(super) fn root(i: usize) -> [f32; 16] {
    MeshTransform3d::new(
        if i == 0 {
            [-0.18, 0.0, 0.0]
        } else {
            [0.26, 0.0, -0.15]
        },
        [0.0, if i == 0 { 0.21 } else { -0.32 }, 0.0],
        [1.0; 3],
    )
    .matrix()
    .unwrap()
}

pub(super) fn coverage(a: &[f32], b: &[f32]) -> [usize; 2] {
    assert_eq!(a.len(), CELLS * 2);
    assert_eq!(a.len(), b.len());
    std::array::from_fn(|layer| {
        let first = CELLS * layer;
        (first..first + CELLS)
            .filter(|&i| (a[i] - b[i]).abs() > 0.00001)
            .count()
    })
}

pub(super) fn verify(f: &mut Fixture) -> Result<()> {
    let mut stage = Stage::new(true)?;
    let skins = [
        f.gpu
            .skin_draw(&f.poses[0], root(0))?
            .with_view_mask(LAYERS[0]),
        f.gpu
            .skin_draw(&f.poses[1], root(1))?
            .with_view_mask(LAYERS[1]),
    ];
    let left = stage.capture(&mut f.target, &skins, &[0])?;
    let left_depth = depth::read(&f.target, &stage.scene)?;
    let right = stage.capture(&mut f.target, &skins, &[1])?;
    let right_depth = depth::read(&f.target, &stage.scene)?;
    let reference = joined(&left.pixels, &right.pixels);
    for (i, (color, depth)) in [(&left.pixels, &left_depth), (&right.pixels, &right_depth)]
        .into_iter()
        .enumerate()
    {
        let model = super::reference::baked(f, i, &root(i))?;
        let mut cpu = Stage::with_mesh(true, Some(model))?;
        let frozen = cpu.capture(&mut f.target, &[], &[i])?;
        let silhouette = super::reference::silhouette_delta(color, &frozen.pixels);
        let depth_delta = coverage(depth, &depth::read(&f.target, &cpu.scene)?);
        println!("view={i} cpu_silhouette_diff={silhouette} cpu_depth_diff={depth_delta:?}");
        assert!(silhouette <= 4 && depth_delta.iter().all(|n| *n <= 4));
    }
    for order in [[0, 1], [1, 0]] {
        let together = stage.capture(&mut f.target, &skins, &order)?;
        assert_same(&together.pixels, &reference);
        let last = if order[1] == 0 {
            &left_depth
        } else {
            &right_depth
        };
        assert_eq!(
            coverage(&depth::read(&f.target, &stage.scene)?, last),
            [0, 0]
        );
        for stats in together.stats {
            assert!(stats.used_scene_light);
            assert_eq!(stats.directional_lights, 1);
            assert_eq!(stats.skinned.instances, 1);
            assert_eq!(stats.skinned.draw_calls, 2);
            assert_eq!(stats.skinned.shadow_draw_calls, 4);
            assert_eq!(stats.skinned.palette_writes, 1);
            assert_eq!(stats.skinned.joint_matrices, 2);
            assert!(stats.shadow.instanced_instances >= 4);
        }
    }

    let quiet = skins.map(|s| s.with_cast_shadows(false));
    let no_cast = stage.capture(&mut f.target, &quiet, &[0])?;
    let ground = depth::read(&f.target, &stage.scene)?;
    let base = stage.capture(&mut f.target, &[], &[0])?;
    assert_eq!(
        coverage(&depth::read(&f.target, &stage.scene)?, &ground),
        [0, 0]
    );
    assert_eq!(no_cast.stats[0].skinned.shadow_draw_calls, 0);
    let shadowed = coverage(&left_depth, &ground);
    let changed = |a: &[u8], b: &[u8]| {
        a.as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .filter(|(p, q)| p != q)
            .count()
    };
    let geometry = changed(&base.pixels, &no_cast.pixels);
    let receiver = left
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(no_cast.pixels.as_chunks::<4>().0)
        .filter(|(lit, flat)| {
            flat[0] == flat[1] && flat[1] == flat[2] && flat[0].saturating_sub(lit[0]) > 12
        })
        .count();
    let moved = [f.gpu.skin_draw(&f.poses[1], root(0))?];
    let other = stage.capture(&mut f.target, &moved, &[0])?;
    let delta = coverage(&left_depth, &depth::read(&f.target, &stage.scene)?);
    let motion = changed(&other.pixels, &left.pixels);
    println!(
        "geometry={geometry} receiver={receiver} depth={shadowed:?} pose_pixels={motion} pose_depth={delta:?}"
    );
    assert!(geometry > 500 && receiver > 50 && motion > 500);
    assert!(shadowed.iter().all(|n| *n > 70) && delta.iter().all(|n| *n > 50));
    println!(
        "views=2 orders=2 pixels={} identical, skin={:?}",
        2 * W * H,
        left.stats[0].skinned
    );
    Ok(())
}

/// Время всего кадра с подготовкой команд, ожиданием GPU и чтением RGBA.
pub(super) fn measure(f: &mut Fixture) -> Result<()> {
    use std::time::Instant;

    let mut stage = Stage::new(true)?;
    const SAMPLES: usize = 21;
    for side in [1_usize, 8, 16] {
        let n = side * side;
        let spacing = 3.0 / side as f32;
        let offset = (side - 1) as f32 * 0.5;
        let mut draws = Vec::with_capacity(n);
        for i in 0..n {
            let at = [(i % side) as f32 - offset, (i / side) as f32 - offset];
            let matrix = MeshTransform3d::new(
                [spacing * at[0], 0.0, spacing * at[1]],
                [0.0, 0.2, 0.0],
                [1.0 / side as f32; 3],
            )
            .matrix()?;
            draws.push(f.gpu.skin_draw(&f.poses[i % 2], matrix)?);
        }
        let color = draws
            .iter()
            .map(|d| d.with_cast_shadows(false))
            .collect::<Vec<_>>();
        let mut samples = [[0_u128; SAMPLES]; 2];
        for i in 0..SAMPLES + 3 {
            for j in 0..2 {
                let mode = (i + j) % 2;
                let inputs = if mode == 0 { &color } else { &draws };
                let begin = Instant::now();
                let c = stage.capture(&mut f.target, inputs, &[0])?;
                let micros = begin.elapsed().as_micros();
                let skin = c.stats[0].skinned;
                assert_eq!(skin.draw_calls, 2 * n);
                assert_eq!(skin.shadow_draw_calls, 4 * n * mode);
                assert_eq!(skin.palette_writes, n);
                if i >= 3 {
                    assert_eq!(skin.palette_allocations, 0);
                    samples[mode][i - 3] = micros;
                }
            }
        }
        for (i, times) in samples.iter_mut().enumerate() {
            times.sort_unstable();
            println!(
                "instances={n} draws={} casters={} samples={SAMPLES} frame_readback_us median={} p95={}",
                n * 2,
                n * 4 * i,
                times[SAMPLES / 2],
                times[(SAMPLES * 95).div_ceil(100) - 1]
            );
        }
    }
    Ok(())
}
