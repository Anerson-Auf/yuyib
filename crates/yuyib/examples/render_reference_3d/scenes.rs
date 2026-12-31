use std::f32::consts::FRAC_1_SQRT_2;

use yuyib::{
    assets::Assets,
    ecs::prelude::World,
    game_3d::{Model3d, Transform3d},
    model::{
        AlphaMode, Material, MaterialIndex, Mesh, MeshPrimitive, Model, ModelHandle, ModelTexture,
        ModelTextureIndex, TextureBinding,
    },
    render::RenderFrame,
    render_3d::{
        Camera3d, DiffuseIrradianceSh3d, DirectionalShadowPolicy, Game3dLighting, Game3dScene,
        Game3dSceneConfig, Game3dSceneStats, Game3dShading, GgxCookConfig, LambertLighting3d,
        PbrBlendPolicy3d, PbrLighting3d, PreparedEquirectEnvironment3d, PreparedSpecularIbl3d,
        SsaoPolicy, cook_ggx_specular_ibl,
    },
};

use super::{Result, geometry};

type V3 = [f32; 3];
pub(super) const MODEL_LIMIT: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq, Debug, serde::Serialize)]
pub(super) enum Shot {
    Courtyard,
    NoShadow,
    Gallery,
    NoReflection,
    Lightbox,
    NoEmission,
    NoPane,
}

impl Shot {
    pub(super) const SCENES: [Self; 3] = [Self::Courtyard, Self::Gallery, Self::Lightbox];

    pub(super) fn controls(self) -> &'static [Self] {
        match self {
            Self::Courtyard => &[Self::NoShadow],
            Self::Gallery => &[Self::NoReflection],
            Self::Lightbox => &[Self::NoEmission, Self::NoPane],
            _ => &[],
        }
    }

    pub(super) fn build(self) -> Result<Scene> {
        match self {
            Self::Courtyard | Self::NoShadow => courtyard(self == Self::Courtyard),
            Self::Gallery | Self::NoReflection => gallery(self == Self::Gallery),
            Self::Lightbox | Self::NoEmission | Self::NoPane => lightbox(self),
        }
    }
}

pub(super) struct Scene {
    renderer: Game3dScene,
    world: World,
    models: Assets<Model>,
}

impl Scene {
    fn new(eye: V3, target: V3, fov: f32, direct: LambertLighting3d, bounce: V3) -> Result<Self> {
        let camera = Camera3d::new(eye, target, [0.0, 1.0, 0.0], fov.to_radians(), 0.05, 64.0);
        let lighting = PbrLighting3d::new(direct, DiffuseIrradianceSh3d::constant(bounce)?)
            .with_specular_ibl_strength(1.0);
        let config = Game3dSceneConfig::new(MODEL_LIMIT)?
            .with_camera(camera)
            .with_shading(Game3dShading::Pbr)
            .with_pbr_blend_policy(PbrBlendPolicy3d::strict())
            .with_lighting(Game3dLighting::FixedPbr(lighting));
        Ok(Self {
            renderer: Game3dScene::new(".", config)?,
            world: World::new(),
            models: Assets::new(),
        })
    }

    pub(super) fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<Game3dSceneStats> {
        Ok(self.renderer.render(frame, &mut self.world, &self.models)?)
    }

    fn model(
        &mut self,
        shape: MeshPrimitive,
        mut material: Material,
        texture: Option<ModelTexture>,
    ) -> Result<ModelHandle> {
        if texture.is_some() {
            material =
                material.with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
        }
        let mesh = Mesh::new(None, vec![shape.with_material(MaterialIndex::new(0))])?;
        Ok(self.models.insert(Model::new(
            vec![mesh],
            vec![material],
            texture.into_iter().collect(),
        )?))
    }

    fn block(&mut self, rgb: V3) -> Result<ModelHandle> {
        self.model(MeshPrimitive::cube(0.5)?, finish(rgb, 0.0, 0.76), None)
    }

    fn place(&mut self, model: ModelHandle, center: V3, size: V3) {
        self.world.spawn((
            Model3d::new(model),
            Transform3d::from_translation(center).with_scale(size),
        ));
    }

    fn upright(&mut self, model: ModelHandle, center: V3) {
        let transform = Transform3d::from_translation(center).with_rotation([
            FRAC_1_SQRT_2,
            0.0,
            0.0,
            FRAC_1_SQRT_2,
        ]);
        self.world.spawn((Model3d::new(model), transform));
    }

    fn floor(&mut self, color: V3) -> Result<()> {
        let mut pixels = Vec::with_capacity(256 * 256 * 4);
        for y in 0..256 {
            for x in 0..256 {
                let value = if x % 32 == 0 || y % 32 == 0 { 182 } else { 248 };
                pixels.extend([value, value, value, 255]);
            }
        }
        let tiles = ModelTexture::decoded_rgba8(256, 256, pixels)?;
        let floor = self.model(
            MeshPrimitive::cube(0.5)?,
            finish(color, 0.0, 0.65),
            Some(tiles),
        )?;
        self.place(floor, [0.0, -0.1, 0.0], [12.0, 0.2, 12.0]);
        Ok(())
    }
}

fn finish([r, g, b]: V3, metallic: f32, roughness: f32) -> Material {
    Material::new()
        .with_base_color_factor([r, g, b, 1.0])
        .with_metallic_roughness(metallic, roughness)
}

fn environment(sample: impl Fn(f32, f32) -> V3) -> Result<PreparedSpecularIbl3d> {
    let mut rgb = Vec::with_capacity(128 * 64 * 3);
    for y in 0..64_u16 {
        for x in 0..128_u16 {
            rgb.extend(sample(
                (f32::from(x) + 0.5) / 128.0,
                (f32::from(y) + 0.5) / 64.0,
            ));
        }
    }
    let probe = PreparedEquirectEnvironment3d::from_linear_rgb_f32(128, 64, rgb)?;
    Ok(cook_ggx_specular_ibl(&probe, GgxCookConfig::quality())?)
}

fn courtyard(shadows: bool) -> Result<Scene> {
    let sun = LambertLighting3d::artistic([0.85, -1.0, -0.5], [1.0, 0.89, 0.72], 3.9, [0.0; 3])?;
    let mut scene = Scene::new(
        [3.4, 2.65, 7.8],
        [0.0, 1.52, 0.0],
        40.0,
        sun,
        [0.26, 0.33, 0.43],
    )?;
    let sky = environment(|_, v| {
        let haze = (v - 0.3).clamp(0.0, 0.25) * 4.0;
        [0.08 + 0.68 * haze, 0.46 + 0.95 * haze, 1.25 + 0.88 * haze]
    })?;
    scene.renderer = scene.renderer.with_environment(sky)?;
    if shadows {
        let map = DirectionalShadowPolicy::new(2048, [7.0, 7.0, 12.0], 0.0007, 0.0)?;
        scene.renderer = scene.renderer.with_directional_shadow(map);
    }
    scene.floor([0.87, 0.8, 0.68])?;
    let stone = scene.block([0.85, 0.75, 0.58])?;
    let clay = scene.block([0.79, 0.31, 0.15])?;
    let slate = scene.block([0.14, 0.19, 0.22])?;
    scene.place(stone, [0.0, 0.44, -4.75], [12.0, 0.88, 0.28]);
    scene.place(stone, [-5.7, 0.44, 0.0], [0.28, 0.88, 9.5]);
    scene.place(clay, [3.15, 0.58, -4.1], [3.6, 1.16, 0.45]);
    scene.place(clay, [3.15, 3.0, -4.1], [3.6, 0.4, 0.45]);
    for x in [1.61, 4.69] {
        scene.place(clay, [x, 1.98, -4.1], [0.52, 1.64, 0.45]);
    }
    scene.place(stone, [3.15, 1.15, -3.78], [2.8, 0.12, 0.3]);
    for i in (-3_i16..=1).map(f32::from) {
        scene.place(stone, [-3.1, 1.65, i * 1.4], [0.48, 3.3, 0.48]);
    }
    scene.place(stone, [-3.1, 3.47, -1.4], [0.68, 0.34, 6.45]);
    for i in (-6_i16..=2).map(f32::from) {
        scene.place(clay, [-3.1, 3.79, i * 0.7], [3.3, 0.3, 0.24]);
    }
    scene.place(stone, [0.25, 0.12, 0.0], [3.1, 0.24, 1.64]);
    scene.place(slate, [0.25, 0.34, 0.0], [2.5, 0.2, 1.1]);
    let hoop = scene.model(
        geometry::ring(1.0, 0.22)?,
        finish([0.76, 0.24, 0.07], 0.65, 0.33),
        None,
    )?;
    scene.upright(hoop, [0.25, 1.65, 0.0]);
    Ok(scene)
}

fn gallery(reflections: bool) -> Result<Scene> {
    let key = LambertLighting3d::artistic([-0.7, -0.83, -1.34], [0.94, 0.98, 1.0], 2.3, [0.0; 3])?;
    let mut scene = Scene::new(
        [-1.45, 1.98, 7.2],
        [0.0, 1.58, 0.0],
        35.5,
        key,
        [0.41, 0.37, 0.34],
    )?;
    if reflections {
        // Tall windows opposite the display and a warm strip under the ceiling.
        let room = environment(|u, v| {
            if (0.12..0.40).contains(&u) && (0.2..0.53).contains(&v) && (u * 24.0).fract() < 0.82 {
                [1.0, 0.97, 0.84]
            } else if (0.12..0.21).contains(&v) {
                [0.9, 0.58, 0.28]
            } else if v > 0.56 {
                [0.17, 0.12, 0.08]
            } else {
                [0.13, 0.23, 0.32]
            }
        })?;
        scene.renderer = scene.renderer.with_specular_environment(room);
    }
    scene.renderer = scene
        .renderer
        .with_directional_shadow(DirectionalShadowPolicy::new(
            2048,
            [6.0, 6.0, 12.0],
            0.0007,
            0.0,
        )?)
        .with_ssao(SsaoPolicy::new(0.55, 0.1, 0.55, 16)?);
    scene.floor([0.38, 0.31, 0.23])?;
    let wall = scene.block([0.19, 0.32, 0.39])?;
    let oak = scene.block([0.54, 0.28, 0.13])?;
    let dais = scene.block([0.78, 0.72, 0.6])?;
    let dark = scene.block([0.07, 0.11, 0.14])?;
    scene.place(wall, [0.0, 2.0, -2.25], [9.2, 4.0, 0.25]);
    for sign in [-1.0, 1.0] {
        scene.place(wall, [4.6 * sign, 2.0, 0.0], [0.2, 4.0, 5.0]);
    }
    scene.place(dark, [0.0, 4.0, -0.8], [9.2, 0.2, 3.2]);
    let cove = finish([0.05; 3], 0.0, 0.8).with_emissive_factor([0.98, 0.75, 0.45]);
    let lamp = scene.model(MeshPrimitive::cube(0.5)?, cove, None)?;
    scene.place(lamp, [0.0, 3.66, -1.80], [8.95, 0.055, 0.12]);
    scene.place(dark, [0.0, 3.82, -1.75], [8.98, 0.26, 0.35]);
    for i in (-8_i16..=8).map(f32::from) {
        scene.place(oak, [i * 0.48, 2.0, -2.0], [0.11, 4.0, 0.25]);
    }
    scene.place(dark, [0.0, 0.21, 0.0], [5.3, 0.42, 1.52]);
    scene.place(dais, [0.0, 0.52, 0.0], [5.5, 0.2, 1.68]);
    scene.place(oak, [0.0, 0.35, 0.765], [5.3, 0.055, 0.035]);
    for (x, height, radius, material) in [
        (-1.6, 1.0, 1.1, finish([0.91, 0.42, 0.14], 1.0, 0.22)),
        (0.0, 1.74, 0.98, finish([0.78, 0.78, 0.72], 0.02, 0.62)),
        (1.55, 1.32, 1.18, finish([0.68, 0.79, 0.89], 1.0, 0.46)),
    ] {
        let vessel = scene.model(geometry::vessel()?, material, None)?;
        scene.place(vessel, [x, 0.62, 0.0], [radius, height, radius]);
    }
    Ok(scene)
}

fn lightbox(shot: Shot) -> Result<Scene> {
    let key = LambertLighting3d::artistic([0.7, -0.55, -0.8], [0.81, 0.95, 1.0], 2.3, [0.0; 3])?;
    let mut scene = Scene::new(
        [1.85, 2.15, 6.9],
        [0.0, 1.7, 0.0],
        37.0,
        key,
        [0.17, 0.22, 0.3],
    )?;
    let steel = scene.block([0.21, 0.29, 0.36])?;
    let ink = scene.block([0.042, 0.068, 0.105])?;
    let rim = scene.block([0.4, 0.51, 0.58])?;
    scene.place(ink, [0.0, 2.0, -0.92], [16.0, 6.0, 0.34]);
    scene.place(steel, [0.0, -0.08, 0.0], [16.0, 0.16, 10.0]);
    for x in [-3.02, 3.02] {
        scene.place(steel, [x, 1.7, 0.0], [0.16, 3.4, 1.35]);
    }
    for y in [0.14, 3.26] {
        scene.place(steel, [0.0, y, 0.0], [6.0, 0.28, 1.3]);
        scene.place(rim, [0.0, y, 0.67], [6.0, 0.035, 0.06]);
    }
    let lit = |rgb| {
        finish([0.1; 3], 0.0, 0.55).with_emissive_factor(if shot == Shot::NoEmission {
            [0.0; 3]
        } else {
            rgb
        })
    };
    let tube = scene.model(geometry::ring(1.04, 0.15)?, lit([0.92, 0.42, 0.085]), None)?;
    scene.upright(tube, [0.0, 1.7, -0.3]);
    let strip = scene.model(MeshPrimitive::cube(0.5)?, lit([0.71, 0.86, 0.86]), None)?;
    for sign in [-1.0, 1.0] {
        for i in (0_i16..4).map(f32::from) {
            let x = sign * (1.6 + i * 0.32);
            scene.place(strip, [x, 1.7, -0.38], [0.12, 2.28 - 0.32 * i, 0.12]);
        }
    }
    let edge = 0.38;
    scene.place(rim, [edge, 1.7, 0.59], [0.055, 2.98, 0.095]);
    if shot != Shot::NoPane {
        let mut pixels = Vec::new();
        for row in 0..128 {
            let alpha = if row % 16 == 0 { 204 } else { 124 };
            pixels.extend([92, 212, 242, alpha]);
        }
        let glass = finish([1.0; 3], 0.0, 0.37).with_alpha_mode(AlphaMode::Blend);
        let pane = scene.model(
            geometry::pane()?,
            glass,
            Some(ModelTexture::decoded_rgba8(1, 128, pixels)?),
        )?;
        scene.place(
            pane,
            [(edge - 2.94) * 0.5, 1.7, 0.58],
            [edge + 2.94, 2.84, 1.0],
        );
    }
    Ok(scene)
}
