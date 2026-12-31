use std::io;

const JSON: &str = r#"{
    "asset":{"version":"2.0"},
    "buffers":[{"byteLength":$bytes}],
    "bufferViews":[
        {"buffer":0,"byteLength":$vbytes,"byteStride":56,"target":34962},
        {"buffer":0,"byteOffset":$vbytes,"byteLength":$ibytes,"target":34963}$image_view
    ],
    "accessors":[
        {"bufferView":0,"componentType":5126,"count":$vertices,"type":"VEC3","min":[0,0,0],"max":[$cells,0,$cells]},
        {"bufferView":0,"byteOffset":12,"componentType":5126,"count":$vertices,"type":"VEC3"},
        {"bufferView":0,"byteOffset":24,"componentType":5126,"count":$vertices,"type":"VEC4"},
        {"bufferView":0,"byteOffset":40,"componentType":5126,"count":$vertices,"type":"VEC2"},
        {"bufferView":0,"byteOffset":48,"componentType":5126,"count":$vertices,"type":"VEC2"},
        {"bufferView":1,"componentType":5125,"count":$indices,"type":"SCALAR"}
    ],
    $texture
    "materials":[{"name":"surface","pbrMetallicRoughness":{"metallicFactor":0}}$paint],
    "meshes":[{"name":"grid","primitives":[{"attributes":{
        "POSITION":0,"NORMAL":1,"TANGENT":2,"TEXCOORD_0":3,"TEXCOORD_7":4
    },"indices":5,"material":0}]}],
    "nodes":[{"translation":[-5,0,4],"children":[1,2]},
        {"mesh":0},{"mesh":0,"scale":[-1,1,1]}],
    "scenes":[{"nodes":[0]}],"scene":0
}"#;

// Два узла используют одну сетку. Второй меняет знак координаты X.
pub(super) fn glb(cells: u16) -> io::Result<Vec<u8>> {
    glb_with_texture(cells, &[])
}

// Пример профиля назначает второй материал правилом загрузчика.
pub(super) fn glb_with_texture(cells: u16, png: &[u8]) -> io::Result<Vec<u8>> {
    if !(1..=1024).contains(&cells) || png.len() > 1024 * 1024 {
        return Err(io::Error::other(
            "grid must have 1..=1024 cells per side and at most 1 MiB of PNG data",
        ));
    }
    let edge = u32::from(cells) + 1;
    let vertices = edge * edge;
    let indices = 6 * u32::from(cells).pow(2);
    let geometry = (vertices * 56 + indices * 4) as usize;
    let mut buffer = Vec::with_capacity(geometry + png.len().next_multiple_of(4));
    for z in 0..=cells {
        for x in 0..=cells {
            let u = f32::from(x) / f32::from(cells);
            let v = f32::from(z) / f32::from(cells);
            let vertex = [
                f32::from(x),
                0.,
                f32::from(z),
                0.,
                1.,
                0.,
                1.,
                0.,
                0.,
                -1.,
                u,
                v,
                1. - u,
                v,
            ];
            buffer.extend(vertex.into_iter().flat_map(f32::to_le_bytes));
        }
    }
    for row in 0..edge - 1 {
        for col in 0..edge - 1 {
            let a = row * edge + col;
            let b = a + edge;
            buffer.extend(
                [a, b, a + 1, a + 1, b, b + 1]
                    .into_iter()
                    .flat_map(u32::to_le_bytes),
            );
        }
    }
    let (view, texture, paint) = if png.is_empty() {
        (String::new(), "", "")
    } else {
        let view = format!(
            r#",{{"buffer":0,"byteOffset":{},"byteLength":{}}}"#,
            buffer.len(),
            png.len()
        );
        buffer.extend_from_slice(png);
        (
            view,
            r#""images":[{"bufferView":2,"mimeType":"image/png"}],"textures":[{"source":0}],"#,
            r#",{"name":"paint","alphaMode":"MASK","pbrMetallicRoughness":{"metallicFactor":0,"baseColorTexture":{"index":0}}}"#,
        )
    };
    let mut json = JSON
        .replace("$image_view", &view)
        .replace("$texture", texture)
        .replace("$paint", paint)
        .replace("$bytes", &buffer.len().to_string())
        .replace("$vbytes", &(vertices * 56).to_string())
        .replace("$ibytes", &(indices * 4).to_string())
        .replace("$cells", &cells.to_string())
        .replace("$vertices", &vertices.to_string())
        .replace("$indices", &indices.to_string())
        .into_bytes();
    json.resize(json.len().next_multiple_of(4), b' ');
    buffer.resize(buffer.len().next_multiple_of(4), 0);

    // GLB 2.0, два выровненных чанка. Оба примера используют один генератор.
    let total = 12 + 8 + json.len() + 8 + buffer.len();
    let mut bytes = Vec::with_capacity(total);
    bytes.extend(b"glTF");
    bytes.extend(2_u32.to_le_bytes());
    bytes.extend((total as u32).to_le_bytes());
    for (tag, chunk) in [(b"JSON", json), (b"BIN\0", buffer)] {
        bytes.extend((chunk.len() as u32).to_le_bytes());
        bytes.extend(tag);
        bytes.extend(chunk);
    }
    Ok(bytes)
}
