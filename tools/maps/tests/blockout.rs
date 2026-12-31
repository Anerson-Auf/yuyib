use mapkit::{Cell, Document, Layer, Map, Output, Result};
use std::io::Cursor;
use std::process::Command;
use yuyib_gltf::{ImportOptions, LocalTransform, import_scene_bytes_embedded};
use yuyib_model::ModelTextureSource;

fn glb(map: &Map) -> Vec<u8> {
    let bytes = map.to_bytes(Output::Glb).unwrap();
    assert_eq!(&bytes[..4], b"glTF");
    assert_eq!(
        u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize,
        bytes.len()
    );
    assert_eq!(bytes.len() % 4, 0);
    bytes
}

#[test]
fn export_is_a_self_contained_scene_with_the_authored_tiles_and_marks() {
    let map = Map::demo();
    let bytes = glb(&map);
    assert_eq!(bytes, glb(&map));
    let asset = import_scene_bytes_embedded(&bytes, ImportOptions::default()).unwrap();
    assert!(asset.report.is_complete());
    assert_eq!(asset.model.meshes().len(), 2);
    assert_eq!(asset.model.textures().len(), 2);
    assert_eq!(asset.model.materials()[0].name(), Some("floor"));
    assert_eq!(asset.model.materials()[1].name(), Some("walls"));
    let plane = &asset.model.meshes()[0].primitives()[0];
    assert_eq!(plane.positions()[2], [26., 0., 18.]);
    assert_eq!(plane.tex_coords_0().unwrap()[2], [26., 18.]);
    for (tile, image) in asset.model.textures().iter().enumerate() {
        let ModelTextureSource::Encoded { mime_type, bytes } = image.source() else {
            panic!("unexpected external texture");
        };
        assert_eq!(mime_type, "image/png");
        let mut reader = png::Decoder::new(Cursor::new(&**bytes))
            .read_info()
            .unwrap();
        let mut pixels = vec![0; 32 * 32 * 4];
        let frame = reader.next_frame(&mut pixels).unwrap();
        assert_eq!((frame.width, frame.height), (32, 32));
        for (row, atlas) in pixels
            .as_chunks::<128>()
            .0
            .iter()
            .zip(map.atlas().pixels().as_chunks::<256>().0)
        {
            assert_eq!(row, &atlas[tile * 128..tile * 128 + 128]);
        }
    }
    let n = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let metadata: serde_json::Value = serde_json::from_slice(&bytes[20..20 + n]).unwrap();
    assert_eq!(asset.scene.nodes().len(), 2 + map.markers().len());
    for (i, marker) in map.markers().iter().enumerate() {
        let node = &asset.scene.nodes()[2 + i];
        assert_eq!(node.name().unwrap(), format!("logic/{}", marker.name));
        assert_eq!(node.mesh(), None);
        let LocalTransform::Trs { translation, .. } = node.local_transform() else {
            panic!("expected translation")
        };
        assert_eq!(
            translation,
            [marker.cell.x as f32 + 0.5, 0., marker.cell.y as f32 + 0.5]
        );
        assert_eq!(
            metadata["nodes"][2 + i]["extras"],
            serde_json::to_value(marker).unwrap()
        );
    }
}

#[test]
fn merged_strips_have_outward_winding_and_no_hidden_faces() {
    let mut map = Map::new(4, 3).unwrap();
    let empty = import_scene_bytes_embedded(&glb(&map), ImportOptions::default()).unwrap();
    assert_eq!(empty.model.meshes().len(), 1);
    assert_eq!(empty.model.textures().len(), 1);
    for x in 0..3 {
        map.paint(Layer::Walls, Cell::new(x, 0), true);
    }
    let asset = import_scene_bytes_embedded(&glb(&map), ImportOptions::default()).unwrap();
    let wall = &asset.model.meshes()[1].primitives()[0];
    assert_eq!(wall.indices().len(), 5 * 6);
    let normals = wall.normals().unwrap();
    let mut areas = [0.; 3];
    for &[a, b, c] in wall.indices().as_chunks::<3>().0 {
        let [p, q, r] = [a, b, c].map(|i| wall.positions()[i as usize]);
        let normal = normals[a as usize];
        for i in 0..3 {
            let j = (i + 1) % 3;
            let k = (i + 2) % 3;
            let cross = (q[j] - p[j]) * (r[k] - p[k]) - (r[j] - p[j]) * (q[k] - p[k]);
            assert_eq!(normal[i] == 0., cross == 0.);
            assert!(cross == 0. || cross * normal[i] > 0.);
            areas[i] += 0.5 * cross.abs();
        }
    }
    for (actual, expected) in areas.into_iter().zip([2. * 1.44, 3., 6. * 1.44]) {
        assert!((actual - expected).abs() < 0.0001);
    }
}

#[test]
fn worst_case_checkerboard_imports_with_32_bit_indices() {
    let mut map = Map::new(128, 128).unwrap();
    for z in 0..128 {
        for x in 0..128 {
            map.paint(Layer::Walls, Cell::new(x, z), (x + z) % 2 == 0);
        }
    }
    let bytes = glb(&map);
    assert!(bytes.len() < 7 * 1024 * 1024);
    let asset = import_scene_bytes_embedded(&bytes, ImportOptions::default()).unwrap();
    let wall = &asset.model.meshes()[1].primitives()[0];
    assert_eq!(wall.positions().len(), 8192 * 5 * 4);
    assert_eq!(wall.indices().iter().copied().max(), Some(8192 * 5 * 4 - 1));
}

#[test]
fn command_preserves_input_and_refuses_existing_or_invalid_output() -> Result<()> {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("план.tmx");
    let dest = dir.path().join("план.glb");
    let map = Map::demo();
    Document::new(map.clone()).save_as(&src)?;
    let input = std::fs::read(&src).unwrap();
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_mapcheck"))
            .arg("export")
            .arg(&src)
            .arg(&dest)
            .output()
            .unwrap()
    };
    let first = run();
    assert!(first.status.success(), "{:?}", first.stderr);
    assert_eq!(run().status.code(), Some(2));
    assert_eq!(std::fs::read(&src).unwrap(), input);
    assert_eq!(std::fs::read(&dest).unwrap(), glb(&map));
    let mut invalid = map.clone();
    invalid.paint(Layer::Floor, Cell::new(0, 0), false);
    let out = dir.path().join("bad.glb");
    assert!(invalid.export(Output::Glb, &out).is_err());
    assert!(!out.exists());
    Ok(())
}
