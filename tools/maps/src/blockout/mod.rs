//! Self-contained glTF 2.0 scene for the bounded two-tile map profile.
mod geometry;

use crate::{Map, Result, TILE, encode_rgba};
use geometry::Surface;
use serde_json::{Value, json};

const MAX_PROPERTIES: usize = 2 * 1024 * 1024;
const MAX_FILE: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct Scene {
    binary: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
    images: Vec<Value>,
    textures: Vec<Value>,
    materials: Vec<Value>,
    meshes: Vec<Value>,
    nodes: Vec<Value>,
}

fn pad(bytes: &mut Vec<u8>, fill: u8) {
    bytes.resize(bytes.len().next_multiple_of(4), fill);
}

impl Scene {
    fn view(&mut self, start: usize) -> usize {
        let index = self.views.len();
        self.views.push(json!({
            "buffer": 0, "byteOffset": start, "byteLength": self.binary.len() - start
        }));
        pad(&mut self.binary, 0);
        index
    }

    fn material(&mut self, map: &Map, tile: usize, name: &str) -> Result<usize> {
        // Separate repeatable textures prevent sampling the neighbouring atlas tile.
        let row = TILE as usize * 4;
        let mut pixels = Vec::with_capacity(row * TILE as usize);
        for pair in map.atlas.pixels().chunks_exact(2 * row) {
            pixels.extend_from_slice(&pair[tile * row..(tile + 1) * row]);
        }
        let start = self.binary.len();
        self.binary.extend(encode_rgba(TILE, TILE, &pixels)?);
        let view = self.view(start);
        let id = self.materials.len();
        self.images
            .push(json!({"name":name, "mimeType":"image/png","bufferView":view}));
        self.textures.push(json!({"source":id,"sampler":0}));
        let mut material = json!({
            "name": name,
            "pbrMetallicRoughness": {
                "metallicFactor": 0, "roughnessFactor": 0.9,
                "baseColorTexture": {"index":id}
            }
        });
        if pixels.as_chunks::<4>().0.iter().any(|rgba| rgba[3] < 255) {
            material["alphaMode"] = json!("MASK");
            material["alphaCutoff"] = json!(0.5);
        }
        self.materials.push(material);
        Ok(id)
    }

    fn mesh(&mut self, map: &Map, tile: usize, name: &str, surface: Surface) -> Result<()> {
        let count = surface.vertices.len();
        if count == 0 {
            return Ok(());
        }
        let material = self.material(map, tile, name)?;
        let start = self.binary.len();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for vertex in surface.vertices {
            for axis in 0..3 {
                min[axis] = min[axis].min(vertex[axis]);
                max[axis] = max[axis].max(vertex[axis]);
            }
            for value in vertex {
                self.binary.extend_from_slice(&value.to_le_bytes());
            }
        }
        let stream = self.view(start);
        self.views[stream]["byteStride"] = json!(32);
        self.views[stream]["target"] = json!(34962);
        let position = self.accessors.len();
        for (offset, kind) in [(0, "VEC3"), (12, "VEC3"), (24, "VEC2")] {
            self.accessors.push(json!({
                "bufferView":stream, "byteOffset":offset, "componentType":5126,
                "count":count, "type":kind
            }));
        }
        self.accessors[position]["min"] = json!(min);
        self.accessors[position]["max"] = json!(max);

        let start = self.binary.len();
        for base in (0..count as u32).step_by(4) {
            for i in [0, 1, 2, 0, 2, 3] {
                self.binary.extend_from_slice(&(base + i).to_le_bytes());
            }
        }
        let elements = self.view(start);
        self.views[elements]["target"] = json!(34963);
        let indices = self.accessors.len();
        self.accessors.push(json!({
            "bufferView":elements,"componentType":5125, "count":count/4*6, "type":"SCALAR"
        }));
        self.nodes
            .push(json!({"name":name,"mesh":self.meshes.len()}));
        self.meshes.push(json!({"name":name, "primitives":[{
            "attributes":{"POSITION":position,"NORMAL":position+1,"TEXCOORD_0":position+2},
            "indices": indices, "material":material
        }]}));
        Ok(())
    }

    fn finish(self, map: &Map) -> Result<Vec<u8>> {
        let scene = json!({
            "asset": {"version":"2.0"},
            "scene":0, "scenes":[{
                "nodes": (0..self.nodes.len()).collect::<Vec<_>>(),
                "extras":{"width":map.width,"height":map.height,"tileSize":TILE,"wallHeight":geometry::HEIGHT}
            }],
            "nodes": self.nodes, "meshes": self.meshes,
            "materials":self.materials, "textures":self.textures, "images":self.images,
            "samplers":[{"magFilter":9728,"minFilter":9728,"wrapS":10497,"wrapT":10497}],
            "accessors":self.accessors, "bufferViews": self.views,
            "buffers":[{"byteLength":self.binary.len()}]
        });
        let mut metadata = serde_json::to_vec(&scene).map_err(|e| e.to_string())?;
        pad(&mut metadata, b' ');
        let length = 28 + metadata.len() + self.binary.len();
        if length > MAX_FILE {
            return Err("Размер сцены превысил 16 МиБ".into());
        }
        let mut file = Vec::with_capacity(length);
        file.extend_from_slice(b"glTF");
        file.extend_from_slice(&2_u32.to_le_bytes());
        file.extend_from_slice(&(length as u32).to_le_bytes());
        for (bytes, tag) in [(&metadata, b"JSON"), (&self.binary, b"BIN\0")] {
            file.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            file.extend_from_slice(tag);
            file.extend_from_slice(bytes);
        }
        Ok(file)
    }
}

pub(super) fn encode(map: &Map) -> Result<Vec<u8>> {
    let mut scene = Scene::default();
    let mut remaining = MAX_PROPERTIES;
    for marker in &map.markers {
        for (key, value) in &marker.fields {
            remaining = remaining
                .checked_sub(key.len() + value.len())
                .ok_or("Свойства точек для GLB превышают 2 МиБ")?;
        }
    }
    scene.mesh(map, 0, "floor", Surface::floor(map))?;
    scene.mesh(map, 1, "walls", Surface::walls(map))?;
    for marker in &map.markers {
        let p = marker.cell;
        scene.nodes.push(json!({
            "name": format!("logic/{}", marker.name),
            "translation": [p.x as f32 + 0.5, 0., p.y as f32 + 0.5],
            "extras":marker
        }));
    }
    scene.finish(map)
}
