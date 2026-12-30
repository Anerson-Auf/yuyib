use std::{collections::HashMap, error::Error, fmt};

use yuyib_ecs::ViewMask;
use yuyib_gltf::{AnimationSnapshot, ImportedScene, NodeIndex, SkinIndex};

use super::{Geometry, Item, MAX_SKIN_DRAWS_PER_FRAME, MAX_SKIN_PALETTES_PER_FRAME, Matrix};
use crate::{
    AlphaMode, Camera3d, Game3dShading, LambertLighting3d, MeshRenderError, MeshUniform,
    SkeletalPrimitive3d, SkeletalTextureResources, SkeletalVisibilityMask3d,
    SkinnedMeshRenderError, TexturedSkeletalGpuMesh, TexturedSkeletalGpuPrimitive,
    TexturedSkeletalSceneRenderError, TexturedSkeletalSceneRenderer3d, TexturedSkinnedMaterial3d,
    TexturedSkinnedUniform, multiply_matrix4, squared_distance, transform_point,
    validate_skin_palette,
};

/// Меши одной позы. Данные заимствуются только на время записи кадра.
///
#[doc = include_str!("guide.md")]
#[derive(Clone, Copy)]
pub struct SkinnedSceneDraw3d<'a> {
    renderer: &'a TexturedSkeletalSceneRenderer3d,
    pose: &'a AnimationSnapshot,
    textures: SkeletalTextureResources<'a>,
    root: Matrix,
    membership: ViewMask,
    visibility: Option<&'a SkeletalVisibilityMask3d>,
    casts: bool,
}

impl<'a> SkinnedSceneDraw3d<'a> {
    /// Берёт позу из той же импортированной сцены, что и меши. Матрица корня
    /// переводит координаты glTF в мир. По умолчанию выбран слой [`ViewMask::BASE`].
    #[must_use]
    pub const fn new(
        renderer: &'a TexturedSkeletalSceneRenderer3d,
        pose: &'a AnimationSnapshot,
        textures: SkeletalTextureResources<'a>,
        root_transform: Matrix,
    ) -> Self {
        Self {
            renderer,
            pose,
            textures,
            root: root_transform,
            membership: ViewMask::BASE,
            visibility: None,
            casts: true,
        }
    }

    /// Ограничивает цвет и тени по маске камеры, сохранённой при извлечении снимка.
    #[must_use]
    pub const fn with_view_mask(mut self, mask: ViewMask) -> Self {
        self.membership = mask;
        self
    }

    /// Скрывает отдельные узлы и примитивы в цвете и обоих каскадах.
    #[must_use]
    pub const fn with_visibility(mut self, visibility: &'a SkeletalVisibilityMask3d) -> Self {
        self.visibility = Some(visibility);
        self
    }

    /// Отключает или включает отбрасывание тени без изменения видимости меша.
    #[must_use]
    pub const fn with_cast_shadows(mut self, enabled: bool) -> Self {
        self.casts = enabled;
        self
    }
}

/// Работа со скелетными мешами на одном виде. Счётчики команд уже включены в общие итоги сцены.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SkinnedSceneStats3d {
    /// Число экземпляров с хотя бы одним видимым примитивом.
    pub instances: usize,
    /// Записи палитр в GPU. Каскады и проход цвета используют одну запись на узел.
    pub palette_writes: usize,
    /// Число записанных матриц по 64 байта.
    pub joint_matrices: usize,
    /// Новые буферы палитр. При повторном кадре обычно равен нулю.
    pub palette_allocations: usize,
    /// Команды отрисовки цвета с учётом полупрозрачных материалов.
    pub draw_calls: usize,
    /// Команды глубины, суммарно по всем каскадам.
    pub shadow_draw_calls: usize,
}

/// Ошибка до начала отрисовки скелетных мешей.
#[derive(Debug)]
pub enum SkinnedSceneError3d {
    /// Совместная запись позы и теней требует прохода PBR.
    UnsupportedShading(Game3dShading),
    /// В модели нет мешей с костями.
    NoSkins {
        /// Номер переданного экземпляра.
        instance: usize,
    },
    /// Число узлов, порядок палитр, индексы или число костей не совпали с загруженной моделью.
    IncompatiblePose {
        /// Номер переданного экземпляра.
        instance: usize,
    },
    /// Активная деформация вершин перед скиннингом пока не поддерживается.
    MorphWeights {
        /// Номер переданного экземпляра.
        instance: usize,
        /// Узел меша.
        node: NodeIndex,
    },
    /// Размеры буферов, матрица корня, параметры материала или порог вне допустимых значений.
    Data(MeshRenderError),
    /// Ошибка данных костей.
    Palette(SkinnedMeshRenderError),
    /// В кэше нет текстуры, необходимой материалу.
    Texture(TexturedSkeletalSceneRenderError),
}

impl fmt::Display for SkinnedSceneError3d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedShading(shading) => {
                write!(f, "skin pass requires PBR, got {shading:?}")
            }
            Self::NoSkins { instance } => write!(f, "instance {instance} has no skinned meshes"),
            Self::IncompatiblePose { instance } => {
                write!(f, "pose does not match the skeleton of instance {instance}")
            }
            Self::MorphWeights { instance, node } => write!(
                f,
                "active morph on skinned node {node:?} of instance {instance}"
            ),
            Self::Data(err) => err.fmt(f),
            Self::Palette(err) => err.fmt(f),
            Self::Texture(err) => err.fmt(f),
        }
    }
}

impl Error for SkinnedSceneError3d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Data(err) => Some(err),
            Self::Palette(err) => Some(err),
            Self::Texture(err) => Some(err),
            _ => None,
        }
    }
}

struct Binding {
    node: NodeIndex,
    mesh: usize,
    skin: SkinIndex,
    joints: usize,
}

pub(crate) struct Rig {
    nodes: usize,
    bindings: Vec<Binding>,
    primitives: HashMap<usize, Vec<usize>>,
}

impl Rig {
    pub fn new(scene: &ImportedScene, primitives: &[TexturedSkeletalGpuPrimitive]) -> Self {
        let bindings = scene
            .nodes()
            .iter()
            .enumerate()
            .filter_map(|(i, node)| {
                let skin = node.skin()?;
                Some(Binding {
                    node: NodeIndex::new(i),
                    mesh: node.mesh()?,
                    skin,
                    joints: scene.skins().get(skin.get())?.joints().len(),
                })
            })
            .collect();
        let mut by_mesh = HashMap::<_, Vec<_>>::new();
        for (i, p) in primitives.iter().enumerate() {
            by_mesh.entry(p.mesh).or_default().push(i);
        }
        Self {
            nodes: scene.nodes().len(),
            bindings,
            primitives: by_mesh,
        }
    }
}

#[derive(Default)]
pub(crate) struct Plan<'a> {
    pub(super) draws: Vec<Item<'a>>,
    pub(super) palettes: Vec<&'a [Matrix]>,
    pub instances: usize,
}

impl<'a> Plan<'a> {
    pub fn collect(
        inputs: &[SkinnedSceneDraw3d<'a>],
        mask: ViewMask,
        camera: Camera3d,
        lighting: LambertLighting3d,
        shadows: bool,
    ) -> Result<Self, SkinnedSceneError3d> {
        let mut plan = Self::default();
        if inputs.len() > MAX_SKIN_PALETTES_PER_FRAME {
            return Err(limit("skin inputs", MAX_SKIN_PALETTES_PER_FRAME));
        }
        for (instance, input) in inputs.iter().enumerate() {
            if !mask.sees(Some(&input.membership)) {
                continue;
            }
            let rig = &input.renderer.rig;
            let pose = input.pose;
            if rig.bindings.is_empty() || rig.primitives.is_empty() {
                return Err(SkinnedSceneError3d::NoSkins { instance });
            }
            if pose.world_matrices().len() != rig.nodes
                || pose.skin_palettes().len() != rig.bindings.len()
            {
                return Err(SkinnedSceneError3d::IncompatiblePose { instance });
            }
            let start = plan.draws.len();
            for (binding, palette) in rig.bindings.iter().zip(pose.skin_palettes()) {
                let node = binding.node;
                if palette.mesh_node() != node
                    || palette.skin() != binding.skin
                    || palette.matrices().len() != binding.joints
                {
                    return Err(SkinnedSceneError3d::IncompatiblePose { instance });
                }
                let indices = rig
                    .primitives
                    .get(&binding.mesh)
                    .ok_or(SkinnedSceneError3d::IncompatiblePose { instance })?;
                let matrix = multiply_matrix4(input.root, pose.world_matrices()[node.get()]);
                let before = plan.draws.len();
                let mut required = 0;
                for &index in indices {
                    let primitive = &input.renderer.primitives[index];
                    let id = SkeletalPrimitive3d::new(node, binding.mesh, primitive.primitive);
                    if input.visibility.is_some_and(|mask| !mask.is_visible(id)) {
                        continue;
                    }
                    let Some(mut item) = input.item(primitive, matrix, lighting)? else {
                        continue;
                    };
                    if plan.draws.len() == MAX_SKIN_DRAWS_PER_FRAME {
                        return Err(limit("skin draws", MAX_SKIN_DRAWS_PER_FRAME));
                    }
                    if plan.palettes.len() == MAX_SKIN_PALETTES_PER_FRAME {
                        return Err(limit("skin palettes", MAX_SKIN_PALETTES_PER_FRAME));
                    }
                    required = required.max(match item.geometry {
                        Geometry::Factor(mesh) => mesh.required_joint_count,
                        Geometry::Textured(mesh, _) => mesh.required_joint_count,
                    });
                    item.palette = plan.palettes.len();
                    item.cast = shadows && input.casts && !item.blend;
                    if item.blend {
                        let center = primitive
                            .blend_center
                            .posed(palette.matrices())
                            .map_err(SkinnedSceneError3d::Palette)?;
                        item.distance =
                            squared_distance(camera.position, transform_point(matrix, center));
                    }
                    plan.draws.push(item);
                }
                if plan.draws.len() != before {
                    if pose
                        .morph_weights(node)
                        .is_some_and(|weights| weights.iter().any(|w| *w != 0.0))
                    {
                        return Err(SkinnedSceneError3d::MorphWeights { instance, node });
                    }
                    validate_skin_palette(palette.matrices(), required)
                        .map_err(SkinnedSceneError3d::Palette)?;
                    plan.palettes.push(palette.matrices());
                }
            }
            if plan.draws.len() != start {
                plan.instances += 1;
            }
        }
        // Непрозрачные примитивы сохраняют порядок. Для равной глубины сортировка стабильна.
        plan.draws.sort_by(|a, b| {
            a.blend
                .cmp(&b.blend)
                .then_with(|| b.distance.total_cmp(&a.distance))
        });
        Ok(plan)
    }
}

fn limit(uniform: &'static str, capacity: usize) -> SkinnedSceneError3d {
    SkinnedSceneError3d::Data(MeshRenderError::UniformRingFull { uniform, capacity })
}

impl<'a> SkinnedSceneDraw3d<'a> {
    fn item(
        &self,
        p: &'a TexturedSkeletalGpuPrimitive,
        matrix: Matrix,
        lighting: LambertLighting3d,
    ) -> Result<Option<Item<'a>>, SkinnedSceneError3d> {
        if !crate::all_finite(&p.color) {
            return Err(SkinnedSceneError3d::Data(
                MeshRenderError::InvalidInstanceColor,
            ));
        }
        let cutoff = match p.alpha_mode {
            AlphaMode::Mask { cutoff } if !(0.0..=1.0).contains(&cutoff) => {
                return Err(SkinnedSceneError3d::Data(
                    MeshRenderError::InvalidAlphaCutoff,
                ));
            }
            AlphaMode::Mask { cutoff } if p.color[3] < cutoff => return Ok(None),
            AlphaMode::Mask { cutoff } => cutoff,
            AlphaMode::Opaque | AlphaMode::Blend => -1.0,
        };
        let (geometry, uniform) = match &p.gpu {
            TexturedSkeletalGpuMesh::Factor(mesh) => {
                let factor = TexturedSkeletalSceneRenderer3d::lit_factor(lighting, p.color);
                let color =
                    MeshUniform::from_matrix(matrix, factor).map_err(SkinnedSceneError3d::Data)?;
                (Geometry::Factor(mesh), color.into())
            }
            TexturedSkeletalGpuMesh::Textured { mesh, texture } => {
                let image = self
                    .textures
                    .resolve(*texture)
                    .map_err(SkinnedSceneError3d::Texture)?;
                let material =
                    TexturedSkinnedMaterial3d::new(image, p.color).with_lighting(lighting);
                let uniform = TexturedSkinnedUniform::from_parts(
                    matrix,
                    p.color,
                    cutoff,
                    material.light_direction,
                    material.light_radiance,
                    material.ambient,
                    self.renderer.cel_shading,
                )
                .map_err(SkinnedSceneError3d::Data)?;
                (Geometry::Textured(mesh, image), uniform)
            }
        };
        Ok(Some(Item::new(
            geometry,
            uniform,
            p.double_sided,
            p.alpha_mode == AlphaMode::Blend,
        )))
    }
}
