use super::*;
use yuyib_assets::ImportSource;
use yuyib_tiled::{TiledImportLimits, cook::chunks::cook_chunk_atlases_pack};

fn layers() -> Vec<u8> {
    let source = include_bytes!("../../fixtures/chunk-atlases/window.tmj");
    let mut doc: serde_json::Value = serde_json::from_slice(source).unwrap();
    let layers = doc["layers"][0]["layers"].as_array_mut().unwrap();
    layers.push(serde_json::json!({
        "type":"tilelayer", "name":"upper", "parallaxy":0.5,
        "chunks":[{"x":-1, "y":0, "width":2, "height":1, "data":[2_147_483_666_u32, 1]}]
    }));
    let bytes = serde_json::to_vec(&doc).unwrap();
    macro_rules! source {
        ($name:literal) => {
            ImportSource::new(
                $name,
                include_bytes!(concat!("../../fixtures/chunk-atlases/", $name)),
            )
        };
    }
    cook_chunk_atlases_pack(
        ImportSource::new("layers.tmj", &bytes),
        &[
            source!("horizontal.tsx"),
            source!("vertical.tsj"),
            source!("wide.png"),
            source!("tall.png"),
        ],
        TiledImportLimits::default(),
    )
    .unwrap()
}

#[test]
fn same_world_cell_on_two_visual_layers_has_independent_overrides() {
    let pack = layers();
    let mut reader = ChunkMap::open(Cursor::new(pack.as_slice())).unwrap();
    let mut view = reader.load_editable(VIEW).unwrap();
    let original = view.frame().map.clone();
    assert_eq!(original.visual_layers().len(), 2);
    assert_eq!(original.visual_layers()[1].name(), "upper");
    assert_eq!(original.visual_layers()[1].flips()[0], H);
    let mut edits = reader.edits(Limits::default()).unwrap();
    edits.apply_batch(&[ERASE]).unwrap();
    view.apply(&edits).unwrap();
    assert_eq!(
        view.frame().map.visual_layers()[1],
        original.visual_layers()[1]
    );
    edits
        .apply_batch(&[
            PAINT,
            Erase {
                layer: 1,
                cell: CELL,
            },
            Solid {
                cell: CELL,
                solid: true,
            },
        ])
        .unwrap();
    let mut other = ChunkMap::open(Cursor::new(pack.as_slice())).unwrap();
    let mut restored = other.edits(Limits::default()).unwrap();
    restored.restore(&edits.encode().unwrap()).unwrap();
    let mut both = other.load_editable(VIEW).unwrap();
    assert_eq!(both.apply(&restored).unwrap(), 3);
    let changed = &both.frame().map;
    assert_eq!(changed.cells()[0], Some(1));
    assert_eq!(changed.visual_layers()[1].cells()[0], None);
    assert_eq!(changed.visual_layers()[1].flips()[0], TileFlip2d::NONE);
    assert!(changed.solid()[0]);
    assert_eq!(changed.tilesets(), original.tilesets());
    restored
        .apply_batch(&[ResetTile {
            layer: 1,
            cell: CELL,
        }])
        .unwrap();
    assert_eq!(both.apply(&restored).unwrap(), 2);
    assert_eq!(
        both.frame().map.visual_layers()[1],
        original.visual_layers()[1]
    );
    assert_eq!(both.frame().map.cells()[0], Some(1));
    assert!(both.frame().map.solid()[0]);
    assert_eq!(reader.load(VIEW).unwrap().map, original);
}
