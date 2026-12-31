//! Независимая деформация на CPU. Результат поступает в обычный статический PBR.

use super::{Fixture, Result};
use yuyib_model::{Mesh, MeshPrimitive, Model};

fn apply(matrix: &[f32; 16], position: [f32; 3]) -> [f32; 3] {
    std::array::from_fn(|r| {
        matrix[r] * position[0]
            + matrix[4 + r] * position[1]
            + matrix[8 + r] * position[2]
            + matrix[12 + r]
    })
}

pub(super) fn baked(f: &Fixture, index: usize, root: &[f32; 16]) -> Result<Model> {
    let pose = &f.poses[index];
    let palette = &pose.skin_palettes()[0];
    let node = &pose.world_matrices()[palette.mesh_node().get()];
    let mut parts = Vec::new();
    for stream in f.asset.scene.skinned_primitives() {
        let p = &f.asset.model.meshes()[stream.mesh()].primitives()[stream.primitive()];
        let positions = p
            .positions()
            .iter()
            .zip(stream.vertices())
            .map(|(&position, skin)| {
                let mut result = [0.0; 3];
                for (joint, weight) in skin.joints().into_iter().zip(skin.weights()) {
                    let transformed = apply(&palette.matrices()[usize::from(joint)], position);
                    for i in 0..3 {
                        result[i] += transformed[i] * weight;
                    }
                }
                apply(root, apply(node, result))
            })
            .collect();
        let mut indices = p.indices().to_vec();
        // После запекания отражение корня уже не видно рендереру.
        let det = root[0] * (root[5] * root[10] - root[6] * root[9])
            - root[4] * (root[1] * root[10] - root[2] * root[9])
            + root[8] * (root[1] * root[6] - root[2] * root[5]);
        if det < 0.0 {
            for triangle in indices.as_chunks_mut::<3>().0 {
                triangle.swap(1, 2);
            }
        }
        let primitive = MeshPrimitive::new(positions, indices)?
            .with_normals(p.normals().unwrap().to_vec())?
            .with_tangents(vec![[1.0, 0.0, 0.0, 1.0]; p.positions().len()])?
            .with_tex_coords_0(p.tex_coords_0().unwrap().to_vec())?
            .with_material(p.material().unwrap());
        parts.push(primitive);
    }
    Ok(Model::new(
        vec![Mesh::new(None, parts)?],
        f.asset.model.materials().to_vec(),
        f.asset.model.textures().to_vec(),
    )?)
}

pub(super) fn silhouette_delta(a: &[u8], b: &[u8]) -> usize {
    let tinted = |p: &[u8; 4]| p[0].abs_diff(p[2]) > 2;
    a.as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(l, r)| tinted(l) != tinted(r))
        .count()
}
