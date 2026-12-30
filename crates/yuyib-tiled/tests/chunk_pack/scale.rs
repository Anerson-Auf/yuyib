use std::{cell::Cell, io::Cursor, time::Instant};

use yuyib_assets::ImportSource;
use yuyib_tiled::{
    TiledImportLimits, TiledRegion,
    cook::{
        MapCookError,
        chunks::{
            ChunkError, ChunkLimits, ChunkMap, MAX_CHUNKS, MAX_LAYER_BLOCKS, cook_chunk_atlas_pack,
            cook_chunk_pack,
        },
    },
};

use super::{Meter, PAGE};

const PNG: &[u8] = include_bytes!("../fixtures/cook/atlas.png");

fn build(layers: &str, embedded: bool) -> (usize, Result<Vec<u8>, ChunkError>) {
    let source = format!(
        r#"{{
        "type":"map","infinite":true,"orientation":"orthogonal","tilewidth":8,"tileheight":8,
        "width":0,"height":0,"tilesets":[{{"firstgid":1,"columns":2,"tilecount":2,
        "tilewidth":8,"tileheight":8,"image":"tiles.png","imagewidth":16,"imageheight":8}}],
        "layers":[{layers}]}}"#
    );
    let map = ImportSource::new("world.tmj", source.as_bytes());
    let inputs = [ImportSource::new("tiles.png", PNG)];
    let limits = TiledImportLimits::default();
    let bytes = if embedded {
        cook_chunk_atlas_pack(map, &inputs, limits)
    } else {
        cook_chunk_pack(map, &inputs, limits)
    };
    (source.len(), bytes)
}

#[test]
fn sparse_source_cannot_amplify_into_unbounded_pages_or_blocks() {
    for (layers, field) in [(1, "chunk count"), (2, "chunk layer blocks")] {
        let pages = if layers == 1 {
            MAX_CHUNKS
        } else {
            MAX_LAYER_BLOCKS / 2
        };
        let width = pages * 32 + 1;
        let cells = format!("{}1", format!("1,{}", "0,".repeat(31)).repeat(pages));
        let visual = (0..layers)
            .map(|id| {
                format!(
                    r#"{{"type":"tilelayer","name":"floor{id}",
            "chunks":[{{"x":0,"y":0,"width":{width},"height":1,"data":[{cells}]}}]}}"#
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        let (_, result) = build(&visual, false);
        assert!(
            matches!(result, Err(ChunkError::Map(MapCookError::Limit {field:observed, ..})) if observed == field)
        );
    }
}

#[test]
fn fixed_window_io_and_cache_are_independent_of_world_area() {
    for (side, embedded) in [(128_usize, false), (128, true), (1024, false), (1024, true)] {
        let cells = format!("{}1", "1,".repeat(side * side - 1));
        let half = side / 2;
        let layers = format!(
            r#"{{"type":"tilelayer","name":"ground","chunks":[
            {{"x":-{half},"y":-{half},"width":{side},"height":{side},"data":[{cells}]}},
            {{"x":1000000000,"y":-1000000000,"width":1,"height":1,"data":[1]}}]}}"#
        );
        let start = Instant::now();
        let (source, pack) = build(&layers, embedded);
        let pack = pack.unwrap();
        let cook = start.elapsed();
        let read = Cell::new(0);
        let fail_at = Cell::new(u64::MAX);
        let start = Instant::now();
        let mut reader = ChunkMap::open_with_limits(
            Meter {
                source: Cursor::new(pack.as_slice()),
                read: &read,
                fail_at: &fail_at,
            },
            ChunkLimits {
                cache_bytes: 4 * PAGE,
                ..Default::default()
            },
        )
        .unwrap();
        let open = start.elapsed();
        let metadata = read.replace(0);
        let image = reader.take_atlas();
        assert_eq!(
            image.as_ref().map(|atlas| atlas.png.as_slice()),
            embedded.then_some(PNG)
        );
        assert_eq!(reader.chunk_count(), (side / 32).pow(2) + 1);
        assert_eq!(metadata + reader.chunk_count() * PAGE, pack.len());
        let view = TiledRegion::new([-32, -32], [64; 2]);
        let start = Instant::now();
        let frame = reader.load(view).unwrap();
        let cold = start.elapsed();
        assert_eq!(frame.stats.read_bytes, 4 * PAGE);
        assert_eq!(read.replace(0), 4 * PAGE);
        assert!(frame.map.cells().iter().all(|tile| *tile == Some(0)));
        let start = Instant::now();
        for _ in 0..100 {
            let frame = std::hint::black_box(reader.load(view).unwrap());
            assert_eq!(frame.stats.cache_hits, 4);
        }
        let warm = start.elapsed() / 100;
        let start = Instant::now();
        for _ in 0..100 {
            let gap = std::hint::black_box(
                reader
                    .load(TiledRegion::new([900_000_000; 2], [64; 2]))
                    .unwrap(),
            );
            assert_eq!(gap.stats.active_chunks, 0);
        }
        let empty = start.elapsed() / 100;
        assert_eq!(read.replace(0), 0);
        let next = reader.load(TiledRegion::new([0, -32], [64; 2])).unwrap();
        assert_eq!((next.stats.cache_hits, next.stats.evictions), (2, 2));
        assert_eq!(read.replace(0), 2 * PAGE);
        let island = reader
            .load(TiledRegion::new([1_000_000_000, -1_000_000_000], [1; 2]))
            .unwrap();
        assert_eq!(island.map.cells(), [Some(0)]);
        assert_eq!(read.get(), PAGE);
        assert_eq!(reader.cache_bytes(), 4 * PAGE);
        println!(
            "side={side} embedded={embedded} source={source} pack={} chunks={} metadata={metadata} cook={cook:?} open={open:?} cold={cold:?} warm={warm:?} empty={empty:?} cache={}",
            pack.len(),
            reader.chunk_count(),
            reader.cache_bytes()
        );
    }
}
