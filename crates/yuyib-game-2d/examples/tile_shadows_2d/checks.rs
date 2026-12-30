//! Пиксельный эталон на малой карте и проверки независимых видов.

use std::{fs::File, io::Write, path::Path};

use yuyib_game_2d::{
    Game2dSceneError, LitSceneError2d, TileCollisionLimits, extract_tile_collisions_2d,
};
use yuyib_render_2d::{LightRenderer2d, LightingBudget2d, LightingError2d, ShadowRect2d};

use super::*;

pub(super) fn save(output: Option<&Path>, name: &str, pixels: &[u8]) -> Result<()> {
    if let Some(dir) = output {
        File::create_new(dir.join(format!("{name}.png")))?
            .write_all(&encode_png_rgba8(128, 72, pixels)?)?;
    }
    Ok(())
}

pub(super) fn same(step: &str, actual: &[u8], reference: &[u8]) {
    assert_eq!(actual.len(), 128 * 72 * 4);
    assert_eq!(actual.len(), reference.len());
    let mismatches = actual
        .as_chunks::<4>()
        .0
        .iter()
        .zip(reference.as_chunks::<4>().0)
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(mismatches, 0, "{step}, different pixels");
}

pub(super) fn probe(pixels: &[u8], step: &str) -> u8 {
    let red = |x, y| pixels[(y * 128 + x) * 4];
    let center = red(16usize, 36usize);
    if matches!(step, "closed" | "undo") {
        assert!(center.abs_diff(32) <= 1);
    } else {
        assert!(center > 190);
    }
    if step != "floor_b" {
        assert!(red(5, 65).abs_diff(32) <= 1);
    }
    for y in 0..72 {
        for x in 0..128 {
            if !(4..124).contains(&x) || !(4..68).contains(&y) {
                assert_eq!(red(x, y), 255);
            }
        }
    }
    center
}

pub(super) fn full_walls(
    target: &mut OffscreenRenderer,
    scene: &mut Game2dScene,
    world: &mut World,
    id: Entity,
) -> Result<Vec<u8>> {
    // Отдельный мир без индекса. В световой проход идёт каждая клетка, даже за камерой.
    let level = world.get::<TileLevels2d>(id).unwrap().active().unwrap();
    let mut plain = World::new();
    plain.spawn((level.map.clone(), level.collision.clone()));
    let walls: Vec<_> = extract_tile_collisions_2d(&mut plain, TileCollisionLimits::default())?
        .into_iter()
        .map(|r| ShadowRect2d::new(r.origin, r.size))
        .collect();
    let light = Lighting2d {
        occluders: &walls,
        budget: LightingBudget2d::default(),
        ..lighting()
    };
    let frame =
        target.render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            scene.render(frame, world).unwrap();
            LightRenderer2d::new_for_frame(frame)
                .draw(frame, CAMERA, light)
                .unwrap();
        })?;
    Ok(frame.pixels().to_vec())
}

pub(super) fn full_hd(
    world: &mut World,
    id: Entity,
    region: TextureRegion,
    image: &yuyib_image::DecodedImage,
    reference: &[Vec<u8>],
    output: Option<&Path>,
) -> Result<()> {
    let mut target = OffscreenRenderer::new(1920, 1080)?;
    target.with_raw_gpu(|device, _| {
        let adapter = device.adapter_info();
        println!("1920x1080 {} {:?}", adapter.name, adapter.backend);
    });
    let mut scene = Game2dScene::default();
    scene.queue_texture(region.texture(), image.clone())?;
    *scene.camera_mut() = Camera2d::new([480.0, 0.0], 2.0);
    scene.set_tile_shadow_limits(TileShadowLimits2d {
        max_chunk_queries: 12,
        max_rectangle_tests: 12,
    });
    let mut light = lighting();
    light.budget.max_pixel_tests = 3_000_000;
    light.clip = Some(SpriteClipRect2d::new(4, 4, 1912, 1072));
    #[cfg(feature = "rapier2d")]
    let mut frames = Vec::new();
    for (i, name) in ["closed_1080p", "open_1080p"].into_iter().enumerate() {
        {
            let mut levels = world.get_mut::<TileLevels2d>(id).unwrap();
            let delta = if i == 0 {
                levels.undo()?
            } else {
                levels.redo()?
            };
            assert_eq!(delta.unwrap().cells().len(), 2);
        }
        let frame =
            target.render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                let stats = scene.render_lit(frame, world, light).unwrap();
                assert_eq!(
                    (stats.scene.visible_tiles, stats.scene.drawn_sprites),
                    (43_200, 43_201)
                );
                assert_eq!((stats.scene.draw_calls, stats.lighting.draw_calls), (1, 1));
                assert_eq!(
                    (stats.shadows.visited_chunks, stats.shadows.rebuilt_chunks),
                    (4, 2)
                );
                println!(
                    "{name} 43200 tiles, 1 sprite, 2 draws, {} pixel tests",
                    stats.lighting.pixel_tests
                );
            })?;
        // Левый край вида остался в x = 0 мира, а середина по Y сместилась на 504 пикселя.
        for y in 4..68 {
            let start = ((y + 504) * 1920 + 4) * 4;
            let small = (y * 128 + 4) * 4;
            assert_eq!(
                &frame.pixels()[start..start + 480],
                &reference[i][small..small + 480]
            );
        }
        #[cfg(feature = "rapier2d")]
        frames.push(frame.pixels().to_vec());
        if let Some(dir) = output {
            File::create_new(dir.join(format!("{name}.png")))?.write_all(&encode_png_rgba8(
                1920,
                1080,
                frame.pixels(),
            )?)?;
        }
    }
    #[cfg(feature = "rapier2d")]
    floors::compare(&mut target, &mut scene, world, id, light, &frames)?;
    Ok(())
}

pub(super) fn views(
    target: &mut OffscreenRenderer,
    scene: &mut Game2dScene,
    world: &mut World,
    id: Entity,
    output: Option<&Path>,
) -> Result<()> {
    let black = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
    let unlit = target.render_and_capture_rgba8(black, |frame| {
        scene.render(frame, world).unwrap();
    })?;
    let white = target.render_and_capture_rgba8(black, |frame| {
        let light = Lighting2d {
            ambient: [1.0; 3],
            ..lighting()
        };
        let stats = scene.render_lit(frame, world, light).unwrap();
        assert_eq!(
            (stats.lighting.draw_calls, stats.shadows.chunk_queries),
            (0, 0)
        );
    })?;
    same("white ambient", unlit.pixels(), white.pixels());
    save(output, "unlit", unlit.pixels())?;

    let rejected = target.render_and_capture_rgba8(black, |frame| {
        let mut light = lighting();
        light.budget.max_occluders = 1;
        assert!(matches!(
            scene.render_lit(frame, world, light),
            Err(LitSceneError2d::Lighting(LightingError2d::BudgetExceeded {
                resource: "occluders",
                required: 2,
                limit: 1
            }))
        ));
    })?;
    assert!(
        rejected
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 0, 255])
    );

    let left = RenderViewport::new(0, 0, 64, 72)?;
    let right = RenderViewport::new(64, 0, 64, 72)?;
    let light = Lighting2d {
        clip: None,
        ..lighting()
    };
    world.get_mut::<TileLevels2d>(id).unwrap().undo()?.unwrap();
    *scene.camera_mut() = Camera2d::new([16.0, 0.0], 2.0);
    let closed = scene.extract_lit_snapshot(world, left, light)?;
    world.get_mut::<TileLevels2d>(id).unwrap().activate("B")?;
    *scene.camera_mut() = Camera2d::new([20.0, 0.0], 2.0);
    let free = scene.extract_lit_snapshot(world, right, light)?;
    world.get_mut::<TileLevels2d>(id).unwrap().activate("A")?;
    world.get_mut::<TileLevels2d>(id).unwrap().redo()?.unwrap();
    *scene.camera_mut() = CAMERA;

    let image = target.render_and_capture_rgba8(black, |frame| {
        frame
            .with_viewport(right, |frame| {
                assert!(matches!(
                    scene.draw_lit_snapshot(frame, &closed),
                    Err(LitSceneError2d::Scene(
                        Game2dSceneError::IncompatibleSnapshot
                    ))
                ));
                scene.draw_lit_snapshot(frame, &free).unwrap();
            })
            .unwrap();
        frame
            .with_viewport(left, |frame| {
                scene.draw_lit_snapshot(frame, &closed).unwrap();
            })
            .unwrap();
    })?;
    let red = |x: usize| image.pixels()[(36 * 128 + x) * 4];
    assert!(red(16).abs_diff(32) <= 1 && red(72) > 190);
    save(output, "views", image.pixels())?;
    println!(
        "6 frames match every reference pixel, unlit exact, two views {} / {}",
        red(16),
        red(72)
    );
    Ok(())
}
