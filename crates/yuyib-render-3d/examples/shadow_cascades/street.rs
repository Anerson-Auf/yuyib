//! Плоская дорога и две линии кварталов. Направление первого света
//! сохраняет X, поэтому координаты теней на поперечном сечении известны.

use super::Result;
use yuyib_assets::Assets;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::{DirectionalLight3d, Model3d, Transform3d};
use yuyib_model::{
    Material, MaterialIndex, Mesh, MeshPrimitive, Model, ModelTexture, ModelTextureIndex,
    TextureBinding,
};
use yuyib_render::{ClearColor, OffscreenRenderer, RenderViewport};
use yuyib_render_3d::{
    Camera3d, DirectionalShadowPolicy, Game3dScene, Game3dSceneConfig, Game3dSceneStats,
    Game3dShading,
};

pub(super) const W: u32 = 1792;
pub(super) const H: u32 = 256;
pub(super) const PIXEL: f32 = 40.0 / H as f32;
pub(super) const N: u32 = 1024;
pub(super) const NEAR: [f32; 3] = [40.0, 40.0, 70.0];
pub(super) const FAR: [f32; 3] = [120.0, 120.0, 160.0];
const LAYERS: [ViewMask; 2] = [ViewMask::BASE, ViewMask::from_bits(2)];
const SUN: [[f32; 3]; 2] = [[0., -1., -0.75], [-0.58, -1., -0.77]];

pub(super) fn dual() -> Result<DirectionalShadowPolicy> {
    Ok(DirectionalShadowPolicy::street_city().with_far_cascade(FAR)?)
}

pub(super) fn views(step: i32) -> [Camera3d; 2] {
    let x = step as f32 * PIXEL;
    [
        Camera3d::new(
            [x, 20., 0.],
            [x, 0., 0.],
            [0., 0., -1.],
            std::f32::consts::FRAC_PI_2,
            0.2,
            350.,
        ),
        Camera3d::new(
            [x - 9., 5.8, 11. + x * 0.4],
            [x, 1.2, x * 0.4],
            [0., 1., 0.],
            0.90,
            0.2,
            350.,
        ),
    ]
}

fn road(textured: bool) -> Result<Model> {
    let surface = MeshPrimitive::new(
        vec![
            [-180., 0., 180.],
            [180., 0., 180.],
            [180., 0., -180.],
            [-180., 0., -180.],
        ],
        vec![0, 1, 2, 0, 2, 3],
    )?
    .with_normals(vec![[0., 1., 0.]; 4])?
    .with_tangents(vec![[1., 0., 0., 1.]; 4])?
    .with_tex_coords_0(vec![[0., 1.], [1., 1.], [1., 0.], [0., 0.]])?
    .with_material(MaterialIndex::new(0));
    let mut mat = Material::new()
        .with_base_color_factor([0.75, 0.75, 0.75, 1.])
        .with_metallic_roughness(0., 1.);
    let mut images = Vec::new();
    if textured {
        mat = mat.with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
        images.push(ModelTexture::decoded_rgba8(1, 1, [255; 4])?);
    }
    Ok(Model::new(
        vec![Mesh::new(None, vec![surface])?],
        vec![mat],
        images,
    )?)
}

pub(super) struct Street {
    pub scene: Game3dScene,
    world: World,
    models: Assets<Model>,
}

#[derive(Default)]
pub(super) struct Picture {
    pub rgba: Vec<u8>,
    pub matrices: [[[f32; 16]; 2]; 2],
    pub stats: [Game3dSceneStats; 2],
}

impl Picture {
    pub fn view(&self, i: usize) -> &[u8] {
        let stride = (W * H * 4) as usize;
        &self.rgba[stride * i..stride * (i + 1)]
    }

    pub fn line(&self, camera: usize, y: usize) -> &[[u8; 4]] {
        &self.view(camera).as_chunks::<4>().0[y * W as usize..(y + 1) * W as usize]
    }
}

impl Street {
    fn ground(policy: DirectionalShadowPolicy, textured: bool) -> Result<Self> {
        let config = Game3dSceneConfig::new(128)?.with_shading(Game3dShading::Pbr);
        let scene =
            Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config)?.with_directional_shadow(policy);
        let mut world = World::new();
        let mut models = Assets::new();
        world.spawn((
            Model3d::new(models.insert(road(textured)?)),
            Transform3d::default(),
            ViewMask::ALL,
        ));
        Ok(Self {
            scene,
            world,
            models,
        })
    }

    pub fn overhead(textured: bool, light: [f32; 3], cover: Option<Transform3d>) -> Result<Self> {
        let mut street = Self::ground(dual()?, textured)?;
        street.world.spawn((
            DirectionalLight3d::new(light, [1.; 3], 2.65)?,
            ViewMask::ALL,
        ));
        if let Some(transform) = cover {
            street.world.spawn((
                Model3d::new(street.models.insert(Model::cube(0.5)?)),
                transform,
                ViewMask::ALL,
            ));
        }
        Ok(street)
    }

    pub fn new(policy: DirectionalShadowPolicy, textured: bool) -> Result<Self> {
        let mut street = Self::ground(policy, textured)?;
        for (dir, layer) in SUN.into_iter().zip(LAYERS) {
            street
                .world
                .spawn((DirectionalLight3d::new(dir, [1.; 3], 2.65)?, layer));
        }
        let mut block = Model::cube(0.5)?;
        block.replace_material(
            MaterialIndex::new(0),
            Material::new()
                .with_base_color_factor([0.2, 0.24, 0.28, 1.])
                .with_metallic_roughness(0., 0.85),
        )?;
        let piece = Model3d::new(street.models.insert(block));
        let mut put = |position, scale| {
            street.world.spawn((
                piece,
                Transform3d::from_translation(position).with_scale(scale),
                ViewMask::ALL,
            ));
        };
        // Столбы пересекают центр, границу ближнего и внешнюю границу дальнего слоя.
        for x in [0., 40., 82., 120.] {
            put([x, 4., 4.], [2.5, 8., 0.75]);
        }
        // Обе балки выше камеры. Вторая лежит целиком до начала ближнего объёма света.
        put([12., 32., 24.], [2.5, 6., 1.5]);
        put([-12., 80., 60.], [2.5, 6., 1.5]);
        // Тонкая плита проходит через переднюю плоскость ближнего объёма при движении по Z.
        put([-24., 56., 42.], [3.75, 0.125, 6.]);
        for i in -10_i32..=10 {
            let height = 8. + (i * 7).rem_euclid(19) as f32;
            let x = i as f32 * 12.;
            put([x, height / 2., -17.], [9., height, 9.]);
            put([x + 3., 4., 17.], [7., 8., 8.]);
        }
        Ok(street)
    }

    pub fn capture(
        &mut self,
        target: &mut OffscreenRenderer,
        cameras: [Camera3d; 2],
        order: &[usize],
    ) -> Result<Picture> {
        let mut shot = Picture::default();
        let mut error = None;
        let pixels =
            target.render_and_capture_rgba8(ClearColor::linear(0., 0., 0., 1.), |frame| {
                for &i in order {
                    self.scene.set_view_mask(LAYERS[i]);
                    *self.scene.camera_mut() = cameras[i];
                    let region = RenderViewport::new(0, i as u32 * H, W, H).unwrap();
                    let result = frame
                        .with_viewport(region, |v| {
                            let snapshot = self.scene.extract_snapshot(
                                &mut self.world,
                                &self.models,
                                [W, H],
                            )?;
                            self.scene
                                .draw_snapshot(v, &self.models, &snapshot)
                                .map_err(Box::new)
                        })
                        .unwrap();
                    match result {
                        Ok(stats) => shot.stats[i] = stats,
                        Err(e) => {
                            error = Some(e);
                            break;
                        }
                    }
                    let shadow = self.scene.directional_shadow().unwrap();
                    shot.matrices[i] = [
                        shadow.light_view_proj_cascade(0),
                        shadow.light_view_proj_cascade(1),
                    ];
                }
            })?;
        if let Some(e) = error {
            return Err(e);
        }
        shot.rgba = pixels.into_pixels();
        Ok(shot)
    }
}
