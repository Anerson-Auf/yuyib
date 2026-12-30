//! Из корня репозитория запустите пример без аргументов.
//! Для сверки можно передать JSON от `mapcheck export`, затем оба отчёта
//! `mapcheck route --json` для пар `origin/target` и `survey_a/survey_b`.

use std::{env, error::Error, fs::File, io::Read, path::Path};

use serde::Deserialize;
use yuyib_2d::{Texture, TextureHandle, TextureSize};
use yuyib_assets::{Assets, ImportSource};
use yuyib_game_2d::{TileLevel2d, TileNavGrid2d};
use yuyib_tiled::{
    BoundTiledMap2d, ImportedTiledMap, ImportedTiledObjectLayer2d, TiledImportLimits,
    TiledMapImporter, TiledObjectShape2d,
    cook::{decode_map, encode_map},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SURVEY: &str = "tools/maps/examples/survey.tmx";

fn read(path: &Path, limit: usize) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err("input exceeds example budget".into());
    }
    Ok(bytes)
}

fn bind(mut map: ImportedTiledMap, handles: &[(&str, TextureHandle)]) -> Result<BoundTiledMap2d> {
    if map.solid().iter().any(|&cell| cell) {
        return Err("expected a neutral survey map without collision tiles".into());
    }
    let stats = map.apply_collision_layers("walls", Some("floor"))?;
    if stats.wall_cells != 144 || stats.missing_floor_cells != 0 || stats.added_solid_cells != 144 {
        return Err(format!("unexpected survey mask {stats:?}").into());
    }
    Ok(map.bind_textures_with_world_tile_size(handles, [1.; 2])?)
}

fn check_export(path: &Path, map: &BoundTiledMap2d) -> Result<()> {
    #[derive(Deserialize)]
    struct Export {
        width: u32,
        height: u32,
        floor: Vec<u8>,
        walls: Vec<u8>,
    }
    let data: Export = serde_json::from_slice(&read(path, 64 * 1024)?)?;
    let solid = map.collision().solid();
    if [data.width, data.height] != map.tile_map().grid()
        || data.walls.len() != solid.len()
        || data.floor.len() != solid.len()
    {
        return Err("mapcheck grid mismatch".into());
    }
    for (i, &blocked) in solid.iter().enumerate() {
        if data.floor[i] != 1 || !matches!(data.walls[i], 0 | 2) || blocked != (data.walls[i] == 2)
        {
            return Err(format!("mapcheck mismatch at cell {i}").into());
        }
    }
    println!("mapcheck export matched {} cells", solid.len());
    Ok(())
}

fn check_route(file: &Path, path: &[[u32; 2]]) -> Result<()> {
    #[derive(Deserialize, PartialEq)]
    struct Cell {
        x: u32,
        y: u32,
    }
    #[derive(Deserialize)]
    struct Route {
        start: Cell,
        goal: Cell,
        status: String,
        steps: usize,
        path: Vec<Cell>,
    }
    let report: Route = serde_json::from_slice(&read(file, 64 * 1024)?)?;
    if report.status != "found"
        || report.path.first() != Some(&report.start)
        || report.path.last() != Some(&report.goal)
        || report.steps != path.windows(2).count()
        || !report
            .path
            .iter()
            .map(|p| [p.x, p.y])
            .eq(path.iter().copied())
    {
        return Err(format!("mapcheck route mismatch in {}", file.display()).into());
    }
    println!("mapcheck route matched {} cells", path.len());
    Ok(())
}

fn marker(map: &BoundTiledMap2d, name: &str) -> Result<[f32; 2]> {
    let mut found = map
        .object_layers()
        .iter()
        .filter(|layer| layer.visible() && layer.name() == "logic")
        .flat_map(ImportedTiledObjectLayer2d::objects)
        .filter(|obj| obj.visible() && obj.name() == name);
    let point = found.next().ok_or("missing marker")?;
    if found.next().is_some() || !matches!(point.shape(), TiledObjectShape2d::Point) {
        return Err(format!("expected one point named {name}").into());
    }
    Ok(map.object_world_rect(point).0)
}

fn main() -> Result<()> {
    let source = read(
        Path::new(SURVEY),
        TiledImportLimits::default().max_manifest_bytes,
    )?;
    let raw = TiledMapImporter::default()
        .import_map(ImportSource::new(SURVEY, &source))?
        .asset;
    let bytes = encode_map(&raw)?;
    let restored = decode_map(&bytes)?;

    // Для проверки навигации достаточно размеров атласов без окна и GPU.
    let mut textures = Assets::new();
    let mut images = Vec::new();
    for atlas in raw.tilesets() {
        let [w, h] = atlas.image_pixel_size();
        let texture = textures.insert(Texture::new(TextureSize::new(w, h)?));
        images.push((atlas.image_uri().to_owned(), texture));
    }
    let handles: Vec<_> = images.iter().map(|(uri, id)| (uri.as_str(), *id)).collect();
    let map = bind(raw, &handles)?;
    if map != bind(restored, &handles)? {
        return Err("TMX and YMAP disagree after binding".into());
    }
    let reports: Vec<_> = env::args_os().skip(1).take(4).collect();
    if !matches!(reports.len(), 0 | 1 | 3) {
        return Err("usage: tiled_collision [export.json [origin.json survey.json]]".into());
    }
    if let Some(export) = reports.first() {
        check_export(Path::new(export), &map)?;
    }
    let pairs = [
        (
            marker(&map, "origin")?,
            marker(&map, "target")?,
            [3, 14],
            [22, 14],
            29,
        ),
        (
            marker(&map, "survey_a")?,
            marker(&map, "survey_b")?,
            [3, 3],
            [21, 3],
            28,
        ),
    ];
    let (layers, collision) = map.into_components();
    let level = TileLevel2d {
        id: "survey".into(),
        name: "Survey".into(),
        map: layers.into_iter().next().ok_or("missing grid")?,
        collision,
    };
    let nav = TileNavGrid2d::from_collision(level.map.grid(), &level.collision)?;
    for (i, (a, b, expected_a, expected_b, expected_steps)) in pairs.into_iter().enumerate() {
        let start = level.sample(a).ok_or("start outside map")?.cell;
        let end = level.sample(b).ok_or("end outside map")?.cell;
        let path = nav.find_path(start, end).ok_or("no path")?;
        let steps = path.windows(2).count();
        if (start, end, steps) != (expected_a, expected_b, expected_steps) {
            return Err("wrong survey route".into());
        }
        if let Some(report) = reports.get(i + 1) {
            check_route(Path::new(report), &path)?;
        }
        println!("TMX + YMAP {start:?} -> {end:?} steps={steps}");
    }
    Ok(())
}
