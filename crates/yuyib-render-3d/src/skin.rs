//! Запись позы для проходов цвета и направленной тени.

mod gpu;
mod pipeline;
mod scene;

use super::{
    GpuSkinnedMesh, GpuTexture, GpuTexturedSkinnedMesh, MeshUniform, TexturedSkinnedUniform,
    model_matrix_reverses_winding, wgpu,
};

pub(super) use gpu::Gpu;
pub(super) use scene::{Plan, Rig};
pub use scene::{SkinnedSceneDraw3d, SkinnedSceneError3d, SkinnedSceneStats3d};

/// Бюджет записей палитр на один рендерер до отправки кадра.
pub const MAX_SKIN_PALETTES_PER_FRAME: usize = 256;
/// Бюджет примитивов на один рендерер до отправки кадра. Каскады используют те же записи.
pub const MAX_SKIN_DRAWS_PER_FRAME: usize = 4096;

type Matrix = [f32; 16];

/// Среднее по вершинам после деформации. Группируем взвешенные однородные
/// координаты по костям при загрузке, чтобы не обходить вершины на CPU в кадре.
#[derive(Default)]
pub(super) struct BlendCenter(Vec<(usize, [f32; 4])>);

impl BlendCenter {
    pub fn new(primitive: &crate::MeshPrimitive, skin: &crate::ImportedSkinnedPrimitive) -> Self {
        let mut sums = vec![[0.0; 4]; crate::MAX_SKIN_JOINTS];
        let n = primitive.positions().len() as f32;
        // Загрузка обоих форматов вершин уже проверила индексы и веса.
        for (&[x, y, z], vertex) in primitive.positions().iter().zip(skin.vertices()) {
            for (joint, weight) in vertex.joints().into_iter().zip(vertex.weights()) {
                let part = weight / n;
                let sum = &mut sums[usize::from(joint)];
                for (value, position) in sum.iter_mut().zip([x, y, z, 1.0]) {
                    *value += part * position;
                }
            }
        }
        Self(
            sums.into_iter()
                .enumerate()
                .filter(|(_, p)| p[3] > 0.0)
                .collect(),
        )
    }

    pub fn posed(&self, palette: &[Matrix]) -> Result<[f32; 3], crate::SkinnedMeshRenderError> {
        let mut center = [0.0; 3];
        for &(index, [x, y, z, w]) in &self.0 {
            let m = palette
                .get(index)
                .ok_or(crate::SkinnedMeshRenderError::PaletteTooShort {
                    available: palette.len(),
                    required: (index + 1) as u32,
                })?;
            for r in 0..3 {
                center[r] += m[r] * x + m[4 + r] * y + m[8 + r] * z + m[12 + r] * w;
            }
        }
        Ok(center)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Geometry<'a> {
    Factor(&'a GpuSkinnedMesh),
    Textured(&'a GpuTexturedSkinnedMesh, &'a GpuTexture),
}

impl<'a> Geometry<'a> {
    fn buffers(self) -> (&'a wgpu::Buffer, &'a wgpu::Buffer, u32) {
        match self {
            Self::Factor(mesh) => (&mesh.vertex_buffer, &mesh.index_buffer, mesh.index_count),
            Self::Textured(mesh, _) => (&mesh.vertex_buffer, &mesh.index_buffer, mesh.index_count),
        }
    }

    fn texture(self) -> Option<&'a GpuTexture> {
        match self {
            Self::Factor(_) => None,
            Self::Textured(_, image) => Some(image),
        }
    }
}

#[derive(Clone, Copy)]
enum Faces {
    Front,
    Mirrored,
    Both,
}

#[derive(Clone, Copy)]
pub(super) struct Item<'a> {
    geometry: Geometry<'a>,
    uniform: TexturedSkinnedUniform,
    palette: usize,
    faces: Faces,
    blend: bool,
    cast: bool,
    distance: f32,
}

impl<'a> Item<'a> {
    pub(super) fn new(
        geometry: Geometry<'a>,
        uniform: TexturedSkinnedUniform,
        double_sided: bool,
        blend: bool,
    ) -> Self {
        let faces = if double_sided {
            Faces::Both
        } else if model_matrix_reverses_winding(uniform.model) {
            Faces::Mirrored
        } else {
            Faces::Front
        };
        Self {
            geometry,
            uniform,
            palette: 0,
            faces,
            blend,
            cast: false,
            distance: 0.0,
        }
    }
}

impl From<MeshUniform> for TexturedSkinnedUniform {
    fn from(instance: MeshUniform) -> Self {
        use bytemuck::Zeroable;
        Self {
            model: instance.model,
            color: instance.color,
            alpha_cutoff: -1.0,
            ..Self::zeroed()
        }
    }
}
