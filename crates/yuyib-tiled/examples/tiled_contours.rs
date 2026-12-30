//! Извлечение стен для физических форм из одного пакета без текстур.

#[cfg(feature = "source-import")]
#[path = "../tests/support/publish.rs"]
mod publish;

use std::{env, fs::File, path::Path};
use yuyib_tiled::{TiledRegion, contours::Contour2d, cook::chunks::ChunkMap};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const VIEW: TiledRegion = TiledRegion::new([-4, -3], [8, 6]);
const TILE: [f32; 2] = [2., 4.];

#[cfg(feature = "source-import")]
fn build(directory: &Path) -> Result<()> {
    use std::io::Cursor;
    use yuyib_assets::ImportSource;
    use yuyib_tiled::{TiledImportLimits, TiledMapImporter, cook::chunks::cook_chunk_pack};

    let [tmx, json] = [
        ImportSource::new(
            "walls.tmx",
            include_bytes!("../tests/fixtures/contours/walls.tmx"),
        ),
        ImportSource::new(
            "walls.tmj",
            include_bytes!("../tests/fixtures/contours/walls.tmj"),
        ),
    ];
    // Сборщику чанков нужен только отпечаток изображения.
    let inputs = [ImportSource::new("atlas.png", &[0; 16 * 8 * 4])];
    let cook = |source| -> Result<_> {
        let map = TiledMapImporter::default()
            .import_region(source, VIEW)?
            .asset;
        let shapes = map.physics_contours("barriers", TILE)?;
        let bytes = cook_chunk_pack(source, &inputs, TiledImportLimits::default())?;
        let mut reader = ChunkMap::open(Cursor::new(&bytes))?;
        let stored = reader.load(VIEW)?.map.physics_contours("barriers", TILE)?;
        if shapes != stored {
            return Err("source and package contours disagree".into());
        }
        Ok((stored, bytes))
    };
    let (from_tmx, _) = cook(tmx)?;
    let (from_json, pack) = cook(json)?;
    if from_tmx != from_json {
        return Err("TMX and Tiled JSON contours disagree".into());
    }
    inspect(&from_json)?;
    publish::publish(directory, "contours.ypack", &pack)
}

fn inspect(shapes: &[Contour2d]) -> Result<()> {
    let [wall, divider, post] = shapes else {
        return Err("expected the corner, divider and post".into());
    };
    let covered = |[x, y]: [f32; 2]| {
        wall.triangles().any(|[a, b, c]| {
            [(a, b), (b, c), (c, a)]
                .into_iter()
                .all(|(p, q)| (q[0] - p[0]) * (y - p[1]) >= (q[1] - p[1]) * (x - p[0]))
        })
    };
    let empty_corner = !covered([0., 1.]);
    if !empty_corner
        || !covered([-3., 1.])
        || !covered([0., -2.])
        || (wall.area() - 20.).abs() > f64::EPSILON
        || wall.triangles().len() != 4
        || divider.segments().len() != 2
        || divider.triangles().len() != 0
        || (post.area() - 4.).abs() > f64::EPSILON
    {
        return Err("unexpected area, open path or corner coverage".into());
    }
    println!(
        "wall={:?} area={} empty_corner={empty_corner}",
        wall.vertices(),
        wall.area()
    );
    for triangle in wall.triangles() {
        println!("triangle={triangle:?}");
    }
    for segment in divider.segments() {
        println!("segment={segment:?}");
    }
    println!("post={:?} area={}", post.vertices(), post.area());
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let path = args.next();
    if args.next().is_some() {
        return Err("usage: tiled_contours [build directory | load contours.ypack]".into());
    }
    let file = match (command.as_deref(), path.as_deref()) {
        (None, None) => Path::new("crates/yuyib-tiled/tests/fixtures/cooked-v1/contours.ypack"),
        (Some(mode), Some(file)) if mode == "load" => Path::new(file),
        #[cfg(feature = "source-import")]
        (Some(mode), Some(dir)) if mode == "build" => return build(Path::new(dir)),
        _ => return Err("expected load <file> or build <directory> with source-import".into()),
    };
    let mut reader = ChunkMap::open(File::open(file)?)?;
    let frame = reader.load(VIEW)?;
    println!("origin={:?} tile={TILE:?}", frame.map.tile_origin());
    inspect(&frame.map.physics_contours("barriers", TILE)?)
}
