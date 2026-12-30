use std::{fs::File, io::Write, path::Path};

use gltf::binary::{Glb, Header};

// Первый меш целиком пропускается. Во втором два треугольника окружают
// четыре пропуска. Исходные индексы отличаются от индексов в модели.
const JSON: &str = r#"{
    "asset":{"version":"2.0"},
    "buffers":[{"byteLength":44$uri}],
    "bufferViews":[
        {"buffer":0,"byteLength":6},
        {"buffer":0,"byteOffset":8,"byteLength":36}
    ],
    "accessors":[
        {"bufferView":0,"componentType":5123,"count":3,"type":"SCALAR"},
        {"bufferView":1,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]},
        {"bufferView":0,"componentType":5123,"count":2,"type":"SCALAR"}
    ],
    "meshes":[
        {"primitives":[
            $extra
            {"attributes":{"POSITION":1},"indices":0,"mode":0},
            {"attributes":{"POSITION":1},"indices":2,"mode":1}
        ]},
        {"primitives":[
            {"attributes":{"POSITION":1},"indices":0},
            {"attributes":{"POSITION":1},"indices":0,"mode":2},
            {"attributes":{"POSITION":1},"indices":0,"mode":3},
            {"attributes":{"POSITION":1},"indices":0,"mode":5},
            {"attributes":{"POSITION":1},"indices":0,"mode":6},
            {"attributes":{"POSITION":1},"indices":0,"mode":4}
        ]}
    ],
    "nodes":[{"mesh":0},{"mesh":1}],
    "scenes":[{"nodes":[0,1]}],"scene":0
}"#;

fn geometry() -> Vec<u8> {
    let mut bytes = Vec::with_capacity(44);
    bytes.extend([0_u16, 1, 2, 0].into_iter().flat_map(u16::to_le_bytes));
    for position in [[0_f32, 0., 0.], [1., 0., 0.], [0., 1., 0.]] {
        bytes.extend(position.into_iter().flat_map(f32::to_le_bytes));
    }
    bytes
}

pub(super) fn write_buffer(root: &Path) -> std::io::Result<()> {
    File::create_new(root.join("geometry.bin"))?.write_all(&geometry())
}

pub(super) fn external() -> Vec<u8> {
    JSON.replace("$uri", r#","uri":"geometry.bin""#)
        .replace("$extra", "")
        .into_bytes()
}

pub(super) fn glb(extra_points: usize) -> Result<Vec<u8>, gltf::Error> {
    let extra = r#"{"attributes":{"POSITION":1},"indices":0,"mode":0},"#.repeat(extra_points);
    let json = JSON.replace("$uri", "").replace("$extra", &extra);
    Glb {
        header: Header {
            magic: *b"glTF",
            version: 2,
            length: 0,
        },
        json: json.as_bytes().into(),
        bin: Some(geometry().into()),
    }
    .to_vec()
}
