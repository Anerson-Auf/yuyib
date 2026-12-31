//! Один завершённый кадр на правку. Снимок для проверки читаем после остановки таймера.

use std::time::{Duration, Instant};

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_ecs::prelude::{Entity, ViewMask, World};
use yuyib_game_2d::{
    Game2dScene, Game2dSceneConfig, Game2dSceneStats, SceneSnapshot2d, Sprite2d, TileLevels2d,
    TileNavGrid2d, TileNavLimits2d, TileNavOutcome2d, TileQueryCache2d, TileStamp2d,
};
use yuyib_image::{DecodePolicy, decode_bytes, encode_png_rgba8};
use yuyib_render::{ClearColor, OffscreenRenderer, wgpu};
use yuyib_render_2d::Camera2d;

use super::{
    Action, FLOOR, GATE, GRID, Result, SERIES, START, STRIP, Update, WALL, levels_from_regions,
};

const SIZE: [u32; 2] = [GRID[0] * 4, GRID[1] * 4];
const CLEAR: ClearColor = ClearColor::linear(5.0 / 255.0, 9.0 / 255.0, 18.0 / 255.0, 1.0);
const SAMPLES: usize = 7;

fn scene_with_atlas(textures: &mut Assets<Texture>) -> Result<(Game2dScene, [TextureRegion; 3])> {
    // Три одноцветных текселя sRGB для пола, стены и точек пути.
    let png = encode_png_rgba8(
        3,
        1,
        &[80, 135, 180, 255, 224, 112, 96, 255, 108, 255, 190, 255],
    )?;
    let image = decode_bytes(&png, DecodePolicy::default())?;
    let size = image.texture().size();
    let handle = textures.insert(image.texture().clone());
    let texel = TextureSize::new(1, 1)?;
    let region = |x| TextureRegion::new(handle, size, PixelPoint { x, y: 0 }, texel);
    let mut scene = Game2dScene::new(Game2dSceneConfig {
        camera: Camera2d::new([512.0, 256.0], 0.5),
        ..Game2dSceneConfig::default()
    });
    scene.queue_texture(handle, image)?;
    Ok((scene, [region(0)?, region(1)?, region(2)?]))
}

struct Map {
    world: World,
    id: Entity,
    nav: TileNavGrid2d,
}

impl Map {
    fn new([floor, wall, point]: [TextureRegion; 3]) -> Result<Self> {
        let levels = levels_from_regions(vec![floor, wall])?;
        let nav = TileNavGrid2d::from_active(&levels, TileNavLimits2d::default())?;
        let mut cache = TileQueryCache2d::default();
        cache.sync_active(&levels)?;
        let mut world = World::new();
        let id = world.spawn((levels, cache)).id();
        // Самый длинный путь занимает 113 клеток вместе с обоими концами.
        let marker = Sprite2d::new(point).with_size([4.0; 2]).with_layer(1);
        for _ in 0..113 {
            world.spawn((marker, ViewMask::NONE));
        }
        Ok(Self { world, id, nav })
    }

    fn prepare(
        &mut self,
        scene: &Game2dScene,
        action: Action,
    ) -> Result<(Update, SceneSnapshot2d)> {
        let update = {
            let mut levels = self
                .world
                .get_mut::<TileLevels2d>(self.id)
                .ok_or("нет карты")?;
            Update::apply(action, &mut levels, &mut self.nav)?
        };
        let mut cells = path_cells(&update.route.outcome)?.iter();
        let mut markers = self.world.query::<(&mut Sprite2d, &mut ViewMask)>();
        for (mut marker, mut mask) in markers.iter_mut(&mut self.world) {
            if let Some(&[x, y]) = cells.next() {
                let center = |n: u16| f32::from(n) * 8.0 + 4.0;
                marker.position = [center(x.try_into()?), center(y.try_into()?)];
                *mask = ViewMask::BASE;
            } else {
                *mask = ViewMask::NONE;
            }
        }
        if cells.next().is_some() {
            return Err("недостаточно меток для пути".into());
        }
        let snapshot = scene.extract_snapshot(&mut self.world, SIZE)?;
        Ok((update, snapshot))
    }
}

fn path_cells(outcome: &TileNavOutcome2d) -> Result<&[[u32; 2]]> {
    match outcome {
        TileNavOutcome2d::Found(path) => Ok(path),
        TileNavOutcome2d::Unreachable => Ok(&[]),
        TileNavOutcome2d::BudgetExhausted => Err("исчерпан бюджет A*".into()),
    }
}

// Геометрия после каждой правки задаётся независимо от ECS, кэша и списка отрисовки.
fn expected_tile(name: &str, [x, y]: [u32; 2]) -> TileStamp2d {
    if x == GATE[0] && y != GATE[1] + 8 && !(name == "open_gate" && y == GATE[1]) {
        return WALL;
    }
    if !(STRIP[0]..STRIP[0] + STRIP[2]).contains(&x) {
        return TileStamp2d::empty();
    }
    match name {
        "close_gate" => TileStamp2d::empty(),
        "paint_floor" | "undo_wall" => FLOOR,
        "cut_passage" | "open_gate" if y == START[1] => FLOOR,
        _ => WALL,
    }
}

// Ожидаемые байты линейной цели Rgba8Unorm после декодирования sRGB в сэмплере.
const BACKGROUND: [u8; 4] = [5, 9, 18, 255];
const FLOOR_COLOR: [u8; 4] = [20, 62, 116, 255];
const WALL_COLOR: [u8; 4] = [190, 41, 30, 255];
const PATH_COLOR: [u8; 4] = [38, 255, 131, 255];

fn check_pixels(
    name: &str,
    levels: &TileLevels2d,
    path: &[[u32; 2]],
    pixels: &[u8],
) -> Result<usize> {
    let level = levels.active().ok_or("нет активной карты")?;
    assert_eq!(pixels.len(), (SIZE[0] * SIZE[1] * 4) as usize);
    let mut marked = [[false; GRID[0] as usize]; GRID[1] as usize];
    for &[x, y] in path {
        assert_ne!(expected_tile(name, [x, y]), WALL, "{name} ({x}, {y})");
        marked[y as usize][x as usize] = true;
    }
    let mut tiles = 0;
    for y in 0..GRID[1] {
        for x in 0..GRID[0] {
            let tile = expected_tile(name, [x, y]);
            assert_eq!(level.cell([x, y]), Some(tile), "{name} ({x}, {y})");
            tiles += usize::from(tile.tile.is_some());
            let base = match tile {
                FLOOR => FLOOR_COLOR,
                WALL => WALL_COLOR,
                _ => BACKGROUND,
            };
            let on_path = marked[y as usize][x as usize];
            for v in 0..4 {
                for u in 0..4 {
                    let dot = on_path && matches!(u, 1 | 2) && matches!(v, 1 | 2);
                    let expected = if dot { PATH_COLOR } else { base };
                    let (px, py) = (4 * x + u, 4 * y + v);
                    let offset = ((py * SIZE[0] + px) * 4) as usize;
                    let actual = &pixels[offset..offset + 4];
                    // Разные GPU могут округлить канал после sRGB на единицу иначе.
                    if actual.iter().zip(expected).any(|(&a, b)| a.abs_diff(b) > 1) {
                        return Err(format!(
                            "{name} ({px}, {py}) ожидалось {expected:?}, получено {actual:?}"
                        )
                        .into());
                    }
                }
            }
        }
    }
    Ok(tiles)
}

struct FrameSample {
    elapsed: Duration,
    stats: Game2dSceneStats,
}

fn series(
    target: &mut OffscreenRenderer,
    scene: &mut Game2dScene,
    regions: [TextureRegion; 3],
) -> Result<Vec<FrameSample>> {
    let mut map = Map::new(regions)?;
    let mut samples = Vec::with_capacity(SERIES.len());
    let mut patched = 0;
    for (name, action, expected) in SERIES {
        let start = Instant::now();
        let (update, snapshot) = map.prepare(scene, action)?;
        let mut draw = None;
        target.render_frame(CLEAR, |frame| {
            draw = Some(scene.draw_snapshot(frame, &snapshot));
        });
        let stats = draw.ok_or("кадр не записан")??;
        target.with_raw_gpu(|device, _| {
            device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(10)),
            })
        })?;
        let elapsed = start.elapsed();

        let levels = map.world.get::<TileLevels2d>(map.id).ok_or("нет карты")?;
        let work = update.check(name, expected, levels, &mut map.nav)?;
        patched += u64::try_from(work.examined)?;
        let cache = map
            .world
            .get::<TileQueryCache2d>(map.id)
            .ok_or("нет индекса")?
            .stats();
        assert_eq!(
            (cache.rebuilds, cache.patched_cells),
            (1, patched),
            "{name}"
        );
        let path = path_cells(&update.route.outcome)?;
        let image = target.capture_rgba8()?;
        let tiles = check_pixels(name, levels, path, image.pixels())?;
        assert_eq!(
            (stats.visible_tiles, stats.visible_sprites),
            (tiles, path.len()),
            "{name}"
        );
        assert_eq!(
            (stats.draw_calls, stats.drawn_sprites),
            (1, tiles + path.len()),
            "{name}"
        );
        samples.push(FrameSample { elapsed, stats });
    }
    Ok(samples)
}

pub(super) fn run() -> Result<()> {
    let mut target = OffscreenRenderer::new(SIZE[0], SIZE[1])?;
    let mut textures = Assets::new();
    let (mut scene, regions) = scene_with_atlas(&mut textures)?;
    target.with_raw_gpu(|device, _| {
        let info = device.adapter_info();
        println!("adapter={} backend={:?}", info.name, info.backend);
    });
    // Прогрев включает загрузку атласа и создание графического конвейера.
    series(&mut target, &mut scene, regions)?;
    let mut runs = Vec::with_capacity(SAMPLES);
    for _ in 0..SAMPLES {
        runs.push(series(&mut target, &mut scene, regions)?);
    }
    println!(
        "offscreen=512x256 warmups=1 samples={SAMPLES} gpu_wait=included readback=excluded pixels=verified"
    );
    for (i, (name, _, _)) in SERIES.iter().enumerate() {
        let stats = runs[0][i].stats;
        let mut times: Vec<_> = runs.iter().map(|run| run[i].elapsed.as_nanos()).collect();
        times.sort_unstable();
        println!(
            "{name} stage=frame_wall tiles={} markers={} draws={} p50_ns={} max_ns={}",
            stats.visible_tiles,
            stats.visible_sprites,
            stats.draw_calls,
            times[SAMPLES / 2],
            times[SAMPLES - 1]
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        Assets, BACKGROUND, Map, OffscreenRenderer, PATH_COLOR, Result, SERIES, SIZE, TileLevels2d,
        WALL_COLOR, check_pixels, scene_with_atlas, series,
    };

    #[test]
    fn snapshots_track_floor_wall_and_route_instances() -> Result<()> {
        let mut textures = Assets::new();
        let (scene, regions) = scene_with_atlas(&mut textures)?;
        let mut map = Map::new(regions)?;
        // Пол, стены и метки, включая начало и конец пути.
        let counts: [[usize; 3]; SERIES.len()] = [
            [0, 63, 113],
            [2048, 63, 113],
            [0, 2111, 0],
            [2048, 63, 113],
            [0, 2111, 0],
            [32, 2079, 113],
            [32, 2078, 97],
        ];
        for ((name, action, steps), expected) in SERIES.into_iter().zip(counts) {
            let (update, snapshot) = map.prepare(&scene, action)?;
            let levels = map.world.get::<TileLevels2d>(map.id).unwrap();
            update.check(name, steps, levels, &mut map.nav)?;
            let draws = snapshot.draws();
            let actual = regions.map(|region| draws.iter().filter(|d| d.region == region).count());
            assert_eq!(actual, expected, "{name}");
            assert_eq!(draws.len(), expected.iter().sum::<usize>());
            assert!(draws.iter().is_sorted_by_key(|d| d.layer));
        }
        Ok(())
    }

    #[test]
    fn blocked_frame_rejects_a_stale_route_pixel() -> Result<()> {
        let mut textures = Assets::new();
        let (scene, regions) = scene_with_atlas(&mut textures)?;
        let mut map = Map::new(regions)?;
        for (_, action, _) in SERIES.into_iter().take(3) {
            map.prepare(&scene, action)?;
        }
        let levels = map.world.get::<TileLevels2d>(map.id).unwrap();
        let mut pixels = BACKGROUND.repeat((SIZE[0] * SIZE[1]) as usize);
        for (y, row) in pixels.chunks_exact_mut(SIZE[0] as usize * 4).enumerate() {
            let mut fill = |cols: std::ops::Range<usize>| {
                for pixel in row[cols.start * 16..cols.end * 16].chunks_exact_mut(4) {
                    pixel.copy_from_slice(&WALL_COLOR);
                }
            };
            if y / 4 != 40 {
                fill(48..49);
            }
            fill(64..96);
        }
        assert_eq!(check_pixels("build_wall", levels, &[], &pixels)?, 2111);
        let start = (129 * SIZE[0] as usize + 65) * 4;
        pixels[start..start + 4].copy_from_slice(&PATH_COLOR);
        assert!(check_pixels("build_wall", levels, &[], &pixels).is_err());
        Ok(())
    }

    #[test]
    #[ignore = "requires a DX12 or Vulkan adapter"]
    fn offscreen_pixels_match_all_seven_edits() -> Result<()> {
        let mut target = OffscreenRenderer::new(SIZE[0], SIZE[1])?;
        let mut textures = Assets::new();
        let (mut scene, regions) = scene_with_atlas(&mut textures)?;
        series(&mut target, &mut scene, regions)?;
        Ok(())
    }
}
