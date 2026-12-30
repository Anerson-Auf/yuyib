use std::f32::consts::TAU;

use yuyib::model::MeshPrimitive;

use super::Result;

const SIDES: usize = 96;

// Revolve a closed, counterclockwise (radius, height) section around Y.
// Wrap both seams by index so the normals are continuous at the join.
fn turned(profile: &[[f32; 2]]) -> Result<MeshPrimitive> {
    let n = profile.len();
    let mut positions = Vec::with_capacity(n * SIDES);
    let mut normals = Vec::with_capacity(n * SIDES);
    let mut indices = Vec::with_capacity(n * SIDES * 6);
    for (row, &[radius, height]) in profile.iter().enumerate() {
        let next = (row + 1) % n;
        let [r0, h0] = profile[(row + n - 1) % n];
        let [r1, h1] = profile[next];
        let length = (h1 - h0).hypot(r1 - r0);
        let radial = (h1 - h0) / length;
        let vertical = (r0 - r1) / length;
        for side in 0..SIDES {
            let (sin, cos) = (TAU * side as f32 / SIDES as f32).sin_cos();
            positions.push([radius * cos, height, radius * sin]);
            normals.push([radial * cos, vertical, radial * sin]);
            let adjacent = (side + 1) % SIDES;
            let a = u32::try_from(row * SIDES + side)?;
            let b = u32::try_from(next * SIDES + side)?;
            let c = u32::try_from(row * SIDES + adjacent)?;
            let d = u32::try_from(next * SIDES + adjacent)?;
            indices.extend([a, b, c, c, b, d]);
        }
    }
    Ok(MeshPrimitive::new(positions, indices)?.with_normals(normals)?)
}

pub(super) fn ring(radius: f32, tube: f32) -> Result<MeshPrimitive> {
    let section: [_; 32] = std::array::from_fn(|i| {
        let (sin, cos) = (TAU * i as f32 / 32.0).sin_cos();
        [radius + tube * cos, tube * sin]
    });
    turned(&section)
}

pub(super) fn vessel() -> Result<MeshPrimitive> {
    turned(&[
        [0.26, 0.0],
        [0.28, 0.03],
        [0.29, 0.12],
        [0.43, 0.28],
        [0.51, 0.46],
        [0.52, 0.62],
        [0.48, 0.78],
        [0.36, 0.94],
        [0.22, 1.06],
        [0.17, 1.16],
        [0.17, 1.28],
        [0.20, 1.32],
        [0.19, 1.34],
        [0.14, 1.34],
        [0.13, 1.29],
        [0.13, 1.14],
        [0.18, 1.03],
        [0.42, 0.77],
        [0.46, 0.52],
        [0.34, 0.29],
        [0.20, 0.16],
        [0.01, 0.15],
        [0.01, 0.0],
    ])
}

pub(super) fn pane() -> Result<MeshPrimitive> {
    Ok(MeshPrimitive::new(
        vec![
            [-0.5, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ],
        vec![0, 1, 2, 0, 2, 3],
    )?
    .with_normals(vec![[0.0, 0.0, 1.0]; 4])?
    .with_tex_coords_0(vec![[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]])?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn procedural_meshes_have_finite_unit_normals_and_consistent_winding() -> Result<()> {
        for mesh in [ring(1.0, 0.22)?, vessel()?, pane()?] {
            let positions = mesh.positions();
            let normals = mesh.normals().unwrap();
            assert_eq!(positions.len(), normals.len());
            for [x, y, z] in normals {
                assert!((x * x + y * y + z * z - 1.0).abs() < 1e-5);
            }
            let (triangles, remainder) = mesh.indices().as_chunks::<3>();
            assert!(remainder.is_empty());
            for triangle in triangles {
                let [a, b, c] = triangle.map(|index| index as usize);
                let edge = |i: usize| std::array::from_fn(|j| positions[i][j] - positions[a][j]);
                let [u, v, w] = edge(b);
                let [p, q, r] = edge(c);
                let [x, y, z] = normals[a];
                assert!(
                    (v * r - w * q) * x + (w * p - u * r) * y + (u * q - v * p) * z > 0.0,
                    "{triangle:?}"
                );
            }
        }
        Ok(())
    }
}
