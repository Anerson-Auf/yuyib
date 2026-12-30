//! Две секции шарнирной стойки. Внутренние кольца делят вес между двумя костями.

use yuyib_gltf::{ImportOptions, ImportedAsset, import_scene_bytes_embedded};
use yuyib_model::{AlphaMode, Material, Model, ModelTexture, ModelTextureIndex, TextureBinding};

use super::Result;

#[derive(Default)]
struct Glb {
    data: Vec<u8>,
    views: Vec<String>,
    accessors: Vec<String>,
}

impl Glb {
    fn stream(
        &mut self,
        data: &[u8],
        count: usize,
        ty: &str,
        component: u32,
        bounds: &str,
    ) -> usize {
        let index = self.views.len();
        self.views.push(format!(
            r#"{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            self.data.len(),
            data.len()
        ));
        self.accessors.push(format!(
            r#"{{"bufferView":{index},"componentType":{component},"count":{count},"type":"{ty}"{bounds}}}"#
        ));
        self.data.extend_from_slice(data);
        self.data.resize(self.data.len().next_multiple_of(4), 0);
        index
    }

    fn floats<const N: usize>(&mut self, rows: &[[f32; N]], ty: &str, bounds: &str) -> usize {
        let bytes = rows
            .iter()
            .flatten()
            .copied()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        self.stream(&bytes, rows.len(), ty, 5126, bounds)
    }

    fn section(&mut self, rings: &[[f32; 3]], morph: bool) -> String {
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut uv = Vec::new();
        let mut weights = Vec::new();
        let mut indices = Vec::new();
        let corners = [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]];
        let corner = |[y, width, depth]: [f32; 3], i: usize| {
            let [x, z] = corners[i % 4];
            [width * x, y, depth * z]
        };
        let mut face = |vertices: [[f32; 3]; 4]| {
            let [a, b, c, _] = vertices;
            let [x, y, z] = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
            let [u, v, w] = std::array::from_fn::<_, 3, _>(|i| c[i] - a[i]);
            let n = [y * w - z * v, z * u - x * w, x * v - y * u];
            let length = n.iter().map(|x| x * x).sum::<f32>().sqrt();
            let first = u16::try_from(positions.len()).unwrap();
            indices.extend([0, 1, 2, 0, 2, 3].map(|i| first + i));
            for (index, position) in vertices.into_iter().enumerate() {
                positions.push(position);
                normals.push(n.map(|x| x / length));
                uv.push([[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]][index]);
                let upper = ((position[1] - 1.1) / 0.4).clamp(0.0, 1.0);
                weights.push([1.0 - upper, upper, 0.0, 0.0]);
            }
        };
        for pair in rings.windows(2) {
            for i in 0..4 {
                face([
                    corner(pair[0], i),
                    corner(pair[0], i + 1),
                    corner(pair[1], i + 1),
                    corner(pair[1], i),
                ]);
            }
        }
        let bottom = rings[0];
        let top = rings[rings.len() - 1];
        face([3, 2, 1, 0].map(|i| corner(bottom, i)));
        face([0, 1, 2, 3].map(|i| corner(top, i)));
        let extrema = |init: f32, op: fn(f32, f32) -> f32| {
            std::array::from_fn::<_, 3, _>(|i| positions.iter().map(|v| v[i]).fold(init, op))
        };
        let bounds = format!(
            r#","min":{:?},"max":{:?}"#,
            extrema(f32::INFINITY, f32::min),
            extrema(f32::NEG_INFINITY, f32::max)
        );
        let p = self.floats(&positions, "VEC3", &bounds);
        let n = self.floats(&normals, "VEC3", "");
        let t = self.floats(&uv, "VEC2", "");
        let j = self.stream(
            &[0, 1, 0, 0].repeat(positions.len()),
            positions.len(),
            "VEC4",
            5121,
            "",
        );
        let w = self.floats(&weights, "VEC4", "");
        let bytes = indices
            .iter()
            .copied()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let indices = self.stream(&bytes, indices.len(), "SCALAR", 5123, "");
        let target = if morph {
            format!(r#","targets":[{{"POSITION":{p}}}]"#)
        } else {
            String::new()
        };
        format!(
            r#"{{"indices":{indices},"attributes":{{"POSITION":{p},"NORMAL":{n},"TEXCOORD_0":{t},"JOINTS_0":{j},"WEIGHTS_0":{w}}}{target}}}"#
        )
    }

    fn bytes(mut self, copies: usize, joints: usize, morph: bool) -> Vec<u8> {
        let lower = self.section(
            &[
                [0.04, 0.33, 0.27],
                [0.22, 0.33, 0.27],
                [0.32, 0.15, 0.12],
                [1.10, 0.15, 0.12],
                [1.30, 0.18, 0.13],
            ],
            morph,
        );
        let upper = self.section(
            &[
                [1.30, 0.18, 0.13],
                [1.50, 0.40, 0.08],
                [2.45, 0.40, 0.08],
                [2.55, 0.30, 0.06],
            ],
            morph,
        );
        let matrices = (0..joints)
            .map(|i| {
                let h = if i == 1 { 1.3 } else { 0.0 };
                [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, -h, 0.0, 1.0,
                ]
            })
            .collect::<Vec<_>>();
        let inverse = self.floats(&matrices, "MAT4", "");
        let primitives = vec![format!("{lower},{upper}"); copies].join(",");
        let extra = ",{}".repeat(joints - 2);
        let children = (2..=joints).collect::<Vec<_>>();
        let bones = (1..=joints).collect::<Vec<_>>();
        let weights = if morph { r#","weights":[0.5]"# } else { "" };
        let times = self.floats(&[[0.0], [0.5], [1.0]], "SCALAR", r#","min":[0],"max":[1]"#);
        let rotations = self.floats(
            &[-0.48_f32, 0.0, 0.48].map(|angle| [0.0, 0.0, angle.sin(), angle.cos()]),
            "VEC4",
            "",
        );
        let mut json = format!(
            r#"{{
            "asset":{{"version":"2.0"}},
            "buffers":[{{"byteLength":{}}}],
            "bufferViews":[{}],"accessors":[{}],
            "meshes":[{{"primitives":[{primitives}]}}],
            "nodes":[{{"mesh":0,"skin":0,"translation":[0.19,0.07,-1.6]{weights}}},{{"children":{children:?}}},{{"translation":[0,1.3,0]}}{extra}],
            "skins":[{{"joints":{bones:?},"skeleton":1,"inverseBindMatrices":{inverse}}}],
            "animations":[{{"samplers":[{{"input":{times},"output":{rotations}}}],
                "channels":[{{"sampler":0,"target":{{"node":2,"path":"rotation"}}}}]}}],
            "scenes":[{{"nodes":[0,1]}}],"scene":0
        }}"#,
            self.data.len(),
            self.views.join(","),
            self.accessors.join(",")
        )
        .into_bytes();
        json.resize(json.len().next_multiple_of(4), b' ');
        let mut glb = b"glTF".to_vec();
        glb.extend(2_u32.to_le_bytes());
        glb.extend(
            u32::try_from(28 + json.len() + self.data.len())
                .unwrap()
                .to_le_bytes(),
        );
        for (tag, chunk) in [(b"JSON", json), (b"BIN\0", self.data)] {
            glb.extend(u32::try_from(chunk.len()).unwrap().to_le_bytes());
            glb.extend(tag);
            glb.extend(chunk);
        }
        glb
    }
}

pub(super) fn rig(mode: AlphaMode) -> Result<ImportedAsset> {
    variant(mode, 1, 2, false)
}

pub(super) fn variant(
    mode: AlphaMode,
    copies: usize,
    joints: usize,
    morph: bool,
) -> Result<ImportedAsset> {
    let mut asset = import_scene_bytes_embedded(
        &Glb::default().bytes(copies, joints, morph),
        ImportOptions::skeletal_preview(),
    )?;
    let mesh = &asset.model.meshes()[0];
    let parts = mesh
        .primitives()
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, p)| p.with_material(yuyib_model::MaterialIndex::new(i % 2)))
        .collect();
    let mut pixels = Vec::new();
    for y in 0..16 {
        for x in 0..16 {
            let hole = (4..12).contains(&x) && (3..13).contains(&y);
            pixels.extend([247, 32, 12, if hole { 0 } else { 255 }]);
        }
    }
    asset.model = Model::new(
        vec![yuyib_model::Mesh::new(None, parts)?],
        vec![
            Material::new()
                .with_metallic_roughness(0.0, 0.82)
                .with_base_color_factor([0.025, 0.1, 0.95, 1.0]),
            Material::new()
                .with_metallic_roughness(0.0, 0.82)
                .with_alpha_mode(mode)
                .with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0)),
        ],
        vec![ModelTexture::decoded_rgba8(16, 16, pixels)?],
    )?;
    Ok(asset)
}
