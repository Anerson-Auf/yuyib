use yuyib_assets::Assets;
use yuyib_ecs::{ViewMask, prelude::World};
use yuyib_game_3d::{Model3d, RenderFlags3d, Transform3d};
use yuyib_model::{
    Material, MaterialIndex, Mesh, MeshPrimitive, ModelTexture, ModelTextureIndex, TextureBinding,
};
use yuyib_model_assets::ModelTextureLoader;
use yuyib_render_3d::{
    DirectionalShadowPolicy, Game3dLighting, Game3dScene, Game3dSceneConfig, Game3dShading,
    LambertLighting3d, SceneSnapshot3d,
};

use super::{Model, ModelHandle, Result};

pub const WIDTHS: [u32; 2] = [224, 192];
pub const HEIGHT: u32 = 160;

pub struct Sample {
    pub models: Assets<Model>,
    pub panels: [ModelHandle; 2],
    pub shared: ModelHandle,
    pub warm: ModelHandle,
    pub overlay: ModelHandle,
    pub caster: ModelHandle,
    pub hidden: ModelHandle,
}

impl Sample {
    pub fn new() -> Result<Self> {
        let mut models = Assets::new();
        Ok(Self {
            panels: [
                models.insert(panel([235, 32, 12, 255])?),
                models.insert(panel([25, 82, 230, 255])?),
            ],
            shared: models.insert(cube([0.25, 0.50, 0.80])?),
            warm: models.insert(cube([0.83, 0.38, 0.08])?),
            overlay: models.insert(cube([0.03, 0.94, 0.07])?),
            caster: models.insert(cube([0.4; 3])?),
            hidden: models.insert(panel([255, 0, 255, 255])?),
            models,
        })
    }

    pub fn queue(&self, scene: &mut Game3dScene, model: ModelHandle) -> Result<()> {
        let loader = ModelTextureLoader::new(env!("CARGO_MANIFEST_DIR"))?;
        let decoded = loader.prepare(self.models.get(model).ok_or("missing fixture")?)?;
        scene.queue_prepared_model(model, decoded);
        Ok(())
    }

    pub fn views(
        &self,
        scene: &mut Game3dScene,
        with_caster: bool,
    ) -> Result<Vec<SceneSnapshot3d>> {
        let mut world = World::new();
        for (i, &panel) in self.panels.iter().enumerate() {
            world.spawn((
                Model3d::new(panel),
                Transform3d::default(),
                ViewMask::from_bits(1 << i),
            ));
        }
        let both = ViewMask::from_bits(3);
        for (order, model, x) in [
            (1, self.shared, -1.08),
            (2, self.warm, 0.0),
            (3, self.shared, 1.08),
        ] {
            world.spawn((
                Model3d::new(model).with_render_order(order),
                Transform3d::from_translation([x, 0.98, 0.0]),
                both,
            ));
        }
        world.spawn((
            Model3d::new(self.overlay).with_overlay(true),
            Transform3d::from_translation([0.0, -0.98, 0.0]),
            both,
        ));
        if with_caster {
            world.spawn((
                Model3d::new(self.caster),
                Transform3d::from_translation([2.4, 0.0, 1.7]),
                both,
            ));
        }
        let hidden = Model3d::new(self.hidden);
        world.spawn((hidden, Transform3d::default(), ViewMask::from_bits(4)));
        world.spawn((hidden.with_visible(false), Transform3d::default(), both));
        world.spawn((hidden, Transform3d::default(), both, RenderFlags3d::NODRAW));

        let mut views = Vec::new();
        for (i, x) in [0.0, -0.34].into_iter().enumerate() {
            scene.set_view_mask(ViewMask::from_bits(1 << i));
            scene.camera_mut().position = [x, x * 0.4, 3.0 - x];
            scene.camera_mut().target = [x * 0.5, 0.0, 0.0];
            let snapshot = scene.extract_snapshot(&mut world, &self.models, [WIDTHS[i], HEIGHT])?;
            assert_eq!(snapshot.models().model_count(), 4);
            assert_eq!(snapshot.overlays().model_count(), 1);
            views.push(snapshot);
        }
        Ok(views)
    }
}

pub fn new_scene(route: Game3dShading) -> Result<Game3dScene> {
    let light = LambertLighting3d::artistic([-1.4, 0.0, -1.0], [1.0; 3], 1.8, [0.11; 3])?;
    let config = Game3dSceneConfig::default()
        .with_shading(route)
        .with_lighting(Game3dLighting::Fixed(light));
    let mut scene = Game3dScene::new(env!("CARGO_MANIFEST_DIR"), config)?;
    if route == Game3dShading::Pbr {
        scene.set_directional_shadow(DirectionalShadowPolicy::new(
            512,
            [5.0, 5.0, 8.0],
            0.001,
            0.0,
        )?);
    }
    Ok(scene)
}

fn cube(rgb: [f32; 3]) -> Result<Model> {
    let mut model = Model::cube(0.23)?;
    model.replace_material(
        MaterialIndex::new(0),
        Material::new()
            .with_base_color_factor([rgb[0], rgb[1], rgb[2], 1.0])
            .with_metallic_roughness(0.0, 0.9),
    )?;
    Ok(model)
}

pub(super) fn panel(color: [u8; 4]) -> Result<Model> {
    let mut meshes = Vec::new();
    let mut materials = Vec::new();
    let image = ModelTexture::decoded_rgba8(1, 1, color)?;
    for (i, x) in [-1.12, 0.0].into_iter().enumerate() {
        let primitive = MeshPrimitive::new(
            vec![
                [x, -0.55, 0.0],
                [x + 1.12, -0.55, 0.0],
                [x + 1.12, 0.55, 0.0],
                [x, 0.55, 0.0],
            ],
            vec![0, 1, 2, 0, 2, 3],
        )?
        .with_normals(vec![[0.0, 0.0, 1.0]; 4])?
        .with_tangents(vec![[1.0, 0.0, 0.0, -1.0]; 4])?
        .with_tex_coords_0(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])?
        .with_material(MaterialIndex::new(i));
        meshes.push(Mesh::new(None, vec![primitive])?);
        materials.push(
            Material::new()
                .with_metallic_roughness(0.0, 0.85)
                .with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(i), 0)),
        );
    }
    // Разные слоты двух мешей указывают на одну и ту же текстуру.
    Ok(Model::new(meshes, materials, vec![image.clone(), image])?)
}
