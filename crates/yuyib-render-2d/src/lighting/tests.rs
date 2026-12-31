use super::*;
use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer};

mod cones;

fn pixel(frame: &CapturedFrameRgba8, x: u32, y: u32) -> [u8; 4] {
    let i = (y * frame.width() + x) as usize * 4;
    frame.pixels()[i..i + 4].try_into().unwrap()
}

fn expect_pixel(frame: &CapturedFrameRgba8, x: u32, y: u32, expected: [u8; 4]) {
    let actual = pixel(frame, x, y);
    assert!(
        actual
            .into_iter()
            .zip(expected)
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "pixel ({x}, {y}): got {actual:?}, expected {expected:?}"
    );
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_light_falloff_overlap_and_wall() {
    let mut target = OffscreenRenderer::new(64, 32).unwrap();
    let camera = Camera2d::new([32.0, 16.0], 1.0);
    let lights = [
        PointLight2d::new([16.5, 16.5], 16.0, [1.0, 0.0, 0.0]),
        PointLight2d::new([16.5, 8.5], 16.0, [0.0, 0.0, 1.0]),
    ];
    let walls = [ShadowRect2d::new([20.0, 15.0], [1.0, 3.0])];
    let capture = target
        .render_and_capture_rgba8(ClearColor::linear(1.0, 1.0, 1.0, 0.5), |frame| {
            let adapter = frame.device().adapter_info();
            println!(
                "{} {:?} {:?}",
                adapter.name, adapter.backend, adapter.device_type
            );
            let mut renderer = LightRenderer2d::new_for_frame(frame);
            let stats = renderer
                .draw(frame, camera, Lighting2d::new([0.125; 3], &lights, &walls))
                .unwrap();
            assert_eq!(stats.visible_lights, 2);
            assert_eq!(stats.shadow_pairs, 2);
            assert_eq!(stats.draw_calls, 1);
        })
        .unwrap();
    expect_pixel(&capture, 16, 16, [255, 32, 159, 128]);
    expect_pixel(&capture, 16, 24, [159, 32, 32, 128]);
    expect_pixel(&capture, 0, 16, [32, 32, 32, 128]);
    expect_pixel(&capture, 24, 16, [32, 32, 85, 128]);
    expect_pixel(&capture, 63, 31, [32, 32, 32, 128]);
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_world_light_and_hud_keep_separate_camera_and_sprite_data() {
    use crate::{SpriteDraw, SpriteRenderer};
    use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
    use yuyib_assets::Assets;

    let mut target = OffscreenRenderer::new(20, 20).unwrap();
    let mut assets = Assets::new();
    let size = TextureSize::new(1, 1).unwrap();
    let texture = Texture::new(size);
    let handle = assets.insert(texture.clone());
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size).unwrap();
    let mut state = None;
    for (camera_x, lit_x) in [(10.0, 10), (12.0, 8)] {
        let capture = target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 0.0), |frame| {
                let (sprites, gpu, renderer) = state.get_or_insert_with(|| {
                    let sprites = SpriteRenderer::new_for_frame(frame);
                    let gpu = sprites
                        .upload_rgba8_with(
                            frame.device(),
                            frame.queue(),
                            handle,
                            &texture,
                            &[255; 4],
                        )
                        .unwrap();
                    (sprites, gpu, LightRenderer2d::new_for_frame(frame))
                });
                let world = sprites
                    .prepare(
                        handle,
                        size,
                        [SpriteDraw::new(region)
                            .with_position([10.0, 10.0])
                            .with_size([30.0; 2])
                            .with_tint([1.0, 0.5, 0.25, 0.5])],
                    )
                    .unwrap();
                let hud = sprites
                    .prepare(
                        handle,
                        size,
                        [SpriteDraw::new(region)
                            .with_position([6.0, -6.0])
                            .with_size([4.0; 2])
                            .with_tint([0.0, 1.0, 0.0, 1.0])],
                    )
                    .unwrap();
                let camera = Camera2d::new([camera_x, 10.0], 1.0);
                let lights = [PointLight2d::new([10.5, 10.5], 4.0, [0.5, 0.5, 0.0])];
                sprites.draw(frame, camera, gpu, &world).unwrap();
                renderer
                    .draw(
                        frame,
                        camera,
                        Lighting2d::new([0.25, 0.5, 1.0], &lights, &[]),
                    )
                    .unwrap();
                sprites.draw(frame, Camera2d::default(), gpu, &hud).unwrap();
                // A third pass uses transient buffers. It must not move either cached pass.
                sprites
                    .draw(frame, Camera2d::new([12.0, -12.0], 1.0), gpu, &hud)
                    .unwrap();
            })
            .unwrap();
        expect_pixel(&capture, 2, 2, [32, 32, 32, 128]);
        expect_pixel(&capture, lit_x, 10, [96, 64, 32, 128]);
        expect_pixel(&capture, 16, 4, [0, 255, 0, 255]);
        expect_pixel(&capture, 4, 16, [0, 255, 0, 255]);
    }
}

#[test]
fn invalid_inputs_are_reported_before_clipping_or_culling() {
    let mut prepared = PreparedLights::new();
    let viewport = RenderViewport::new(0, 0, 96, 64).unwrap();
    let camera = Camera2d::default();
    let empty = Lighting2d::new([0.0; 3], &[], &[]);
    assert!(matches!(
        prepared.prepare(Camera2d::new([0.0; 2], 0.0), viewport, empty, None),
        Err(LightingError2d::Camera(_))
    ));
    for value in [f32::NAN, f32::INFINITY, -0.1, 1.1] {
        let scene = Lighting2d {
            ambient: [0.0, value, 0.0],
            ..empty
        };
        assert_eq!(
            prepared.prepare(camera, viewport, scene, None),
            Err(LightingError2d::InvalidAmbient)
        );
    }
    let valid = PointLight2d::new([0.0; 2], 8.0, [1.0; 3]);
    for light in [
        PointLight2d {
            position: [f32::NAN, 0.0],
            ..valid
        },
        PointLight2d {
            color: [f32::INFINITY; 3],
            ..valid
        },
        PointLight2d {
            color: [-1.0; 3],
            ..valid
        },
        PointLight2d {
            radius: 0.0,
            ..valid
        },
        PointLight2d {
            radius: f32::INFINITY,
            ..valid
        },
    ] {
        let lights = [valid, light];
        let mut scene = Lighting2d::new([1.0; 3], &lights, &[]);
        scene.clip = Some(SpriteClipRect2d::new(10, 10, 0, 0));
        assert_eq!(
            prepared.prepare(camera, viewport, scene, None),
            Err(LightingError2d::InvalidLight(1))
        );
    }
    for wall in [
        ShadowRect2d::new([0.0; 2], [1.0, -1.0]),
        ShadowRect2d::new([0.0; 2], [f32::NAN, 1.0]),
        ShadowRect2d::new([f32::MAX; 2], [f32::MAX; 2]),
        ShadowRect2d::new([1.0e12; 2], [1.0; 2]),
    ] {
        let walls = [wall];
        let scene = Lighting2d::new([0.0; 3], &[], &walls);
        assert_eq!(
            prepared.prepare(camera, viewport, scene, None),
            Err(LightingError2d::InvalidOccluder(0))
        );
    }
    let lights = [PointLight2d {
        radius: f32::MAX,
        ..valid
    }];
    assert_eq!(
        prepared.prepare(
            Camera2d::new([0.0; 2], 2.0),
            viewport,
            Lighting2d::new([0.0; 3], &lights, &[]),
            None
        ),
        Err(LightingError2d::InvalidLight(0))
    );
}

#[test]
fn budgets_reject_whole_pass_and_next_call_starts_clean() {
    let mut data = PreparedLights::new();
    let view = RenderViewport::new(0, 0, 32, 32).unwrap();
    let camera = Camera2d::default();
    let lights = [PointLight2d::new([0.0; 2], 8.0, [1.0; 3]); 2];
    let walls = [ShadowRect2d::new([2.0; 2], [1.0; 2]); 2];
    let mut scene = Lighting2d::new([0.1; 3], &lights, &walls);
    let exact = LightingBudget2d {
        max_lights: 2,
        max_occluders: 2,
        max_shadow_pairs: 4,
        max_pixel_tests: 7168,
    };
    for (budget, name) in [
        (
            LightingBudget2d {
                max_lights: 1,
                ..exact
            },
            "lights",
        ),
        (
            LightingBudget2d {
                max_occluders: 1,
                ..exact
            },
            "occluders",
        ),
        (
            LightingBudget2d {
                max_shadow_pairs: 3,
                ..exact
            },
            "shadow pairs",
        ),
        (
            LightingBudget2d {
                max_pixel_tests: 7167,
                ..exact
            },
            "pixel tests",
        ),
    ] {
        scene.budget = budget;
        assert!(matches!(data.prepare(camera, view, scene, None),
            Err(LightingError2d::BudgetExceeded {resource, ..}) if resource == name));
    }
    scene.budget = exact;
    let (_, stats) = data.prepare(camera, view, scene, None).unwrap().unwrap();
    assert_eq!((stats.shadow_pairs, stats.pixel_tests), (4, 7168));
    assert_eq!(data.cells, [[3, 0, 0, 0]]);
    scene.clip = Some(SpriteClipRect2d::new(32, 0, 24, 32));
    assert!(data.prepare(camera, view, scene, None).unwrap().is_none());
    let excess = [lights[0]; MAX_LIGHTS + 1];
    let mut excess_scene = Lighting2d::new([0.0; 3], &excess, &[]);
    excess_scene.budget.max_lights = usize::MAX;
    assert!(matches!(
        data.prepare(camera, view, excess_scene, None),
        Err(LightingError2d::BudgetExceeded {
            resource: "lights",
            limit: 128,
            ..
        })
    ));
}

#[test]
fn moving_clip_preserves_the_projected_light_at_fractional_zoom() {
    let mut data = PreparedLights::new();
    let view = RenderViewport::new(4, 6, 127, 99).unwrap();
    let camera = Camera2d::new([-2.1234, 3.456], 1.3348);
    let lights = [PointLight2d::new([14.25, -14.5], 61.3, [0.07, 0.42, 0.8])];
    let mut scene = Lighting2d::new([0.11, 0.05, 0.09], &lights, &[]);
    let _ = data.prepare(camera, view, scene, None).unwrap().unwrap();
    let full = data.scene.lights[0].center.map(f32::to_bits);
    scene.clip = Some(SpriteClipRect2d::new(16, 13, 119, 94));
    let (_, stats) = data.prepare(camera, view, scene, None).unwrap().unwrap();
    assert_eq!(stats.visible_lights, 1);
    assert_eq!(data.scene.lights[0].center.map(f32::to_bits), full);
    assert_eq!(data.scene.origin, [16, 13]);
}

#[test]
fn only_reachable_lights_and_walls_enter_the_grid() {
    let mut data = PreparedLights::new();
    let view = RenderViewport::new(10, 20, 96, 32).unwrap();
    let camera = Camera2d::new([48.0, 16.0], 1.0);
    let point = |x| PointLight2d::new([x, 16.0], 8.0, [1.0; 3]);
    let lights = [
        point(-8.0),
        point(-3.0),
        point(32.0),
        point(68.0),
        point(97.0),
    ];
    let walls = [
        ShadowRect2d::new([-2.0, 12.0], [1.0, 8.0]),
        ShadowRect2d::new([68.0, 12.0], [2.0, 8.0]),
        ShadowRect2d::new([512.0; 2], [8.0; 2]),
    ];
    let (_, stats) = data
        .prepare(
            camera,
            view,
            Lighting2d::new([0.1; 3], &lights, &walls),
            None,
        )
        .unwrap()
        .unwrap();
    assert_eq!((stats.visible_lights, stats.shadow_pairs), (3, 1));
    assert_eq!(data.cells, [[3, 0, 0, 0], [2, 0, 0, 0], [4, 0, 0, 0]]);
    for (actual, expected) in data.walls[0].into_iter().zip([0.125, -0.5, 0.25, 0.5]) {
        assert!((actual - expected).abs() < 1.0e-6);
    }
}

// Independent slab intersection in world space, including rays parallel to walls.
fn crosses_wall(from: [f64; 2], to: [f64; 2], wall: ShadowRect2d) -> bool {
    let (mut enter, mut exit) = (0.0_f64, 1.0_f64);
    for i in 0..2 {
        let start = f64::from(wall.origin[i]) - from[i];
        let end = start + f64::from(wall.size[i]);
        let d = to[i] - from[i];
        if d == 0.0 {
            if start > 0.0 || end < 0.0 {
                return false;
            }
        } else {
            enter = enter.max((start / d).min(end / d));
            exit = exit.min((start / d).max(end / d));
        }
    }
    enter <= exit
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // Rounded UNORM8 output.
fn reference_rgb(point: [f64; 2], scene: Lighting2d<'_>) -> [u8; 4] {
    let mut rgb = scene.ambient.map(f64::from);
    for light in scene.lights {
        let from = light.position.map(f64::from);
        let t = (point[0] - from[0]).hypot(point[1] - from[1]) / f64::from(light.radius);
        if t >= 1.0
            || scene
                .occluders
                .iter()
                .any(|&wall| crosses_wall(from, point, wall))
        {
            continue;
        }
        let falloff = (1.0 - t).powi(2) * (1.0 + 2.0 * t);
        for (value, color) in rgb.iter_mut().zip(light.color) {
            *value += f64::from(color) * falloff;
        }
    }
    let [r, g, b] = rgb.map(|c| (c.min(1.0) * 255.0).round() as u8);
    [r, g, b, 255]
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_nested_clips_match_reference_for_every_pixel() {
    let mut target = OffscreenRenderer::new(97, 63).unwrap();
    let view = RenderViewport::new(9, 5, 73, 53).unwrap();
    let lights = [
        PointLight2d::new([78.0, -45.0], 32.0, [0.83, 0.12, 0.0]),
        PointLight2d::new([103.0, -46.0], 18.0, [0.05, 0.7, 0.91]),
        PointLight2d::new([102.5, -35.0], 13.0, [0.6, 0.25, 0.35]),
    ];
    let walls = [
        ShadowRect2d::new([82.0, -47.0], [3.0, 5.0]),
        ShadowRect2d::new([98.0, -49.0], [2.0, 3.0]),
        ShadowRect2d::new([98.0, -46.0], [2.0, 3.0]),
    ];
    let mut left = Lighting2d::new([0.125, 0.05, 0.2], &lights, &walls);
    left.clip = Some(SpriteClipRect2d::new(17, -4, 43, 48));
    let mut right = Lighting2d::new([0.0, 0.75, 0.25], &[], &[]);
    right.clip = Some(SpriteClipRect2d::new(60, 12, 72, 80));
    let mut state = None;
    for camera in [
        Camera2d::new([100.0, -45.0], 2.0),
        Camera2d::new([97.5, -44.0], 1.25),
    ] {
        let capture = target
            .render_and_capture_rgba8(ClearColor::linear(1.0, 1.0, 1.0, 1.0), |frame| {
                frame
                    .with_viewport(view, |frame| {
                        let renderer =
                            state.get_or_insert_with(|| LightRenderer2d::new_for_frame(frame));
                        renderer.draw(frame, camera, left).unwrap();
                        renderer.draw(frame, camera, right).unwrap();
                    })
                    .unwrap();
            })
            .unwrap();
        for y in 0..63 {
            for x in 0..97 {
                let expected = match (x, y) {
                    (17..60, 5..44) => {
                        let point = [
                            (f64::from(x) - 45.0) / f64::from(camera.pixels_per_unit)
                                + f64::from(camera.position[0]),
                            (f64::from(y) - 31.0) / f64::from(camera.pixels_per_unit)
                                + f64::from(camera.position[1]),
                        ];
                        reference_rgb(point, left)
                    }
                    (60..82, 12..58) => [0, 191, 64, 255],
                    _ => [255; 4],
                };
                expect_pixel(&capture, x, y, expected);
            }
        }
    }
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_high_mask_bits_and_limits_do_not_leak_between_calls() {
    let mut target = OffscreenRenderer::new(64, 32).unwrap();
    let mut renderer = None;
    let camera = Camera2d::new([32.0, 16.0], 1.0);
    let mut lights = [PointLight2d::new([16.5, 16.5], 8.0, [1.0 / 256.0, 0.0, 0.0]); 128];
    lights[127].color = [0.0, 0.0, 1.0];
    let mut all = Lighting2d::new([0.0; 3], &lights, &[]);
    all.budget = LightingBudget2d::MAX;
    let clear = ClearColor::linear(1.0, 1.0, 1.0, 1.0);
    let capture = target
        .render_and_capture_rgba8(clear, |frame| {
            let r = renderer.get_or_insert_with(|| LightRenderer2d::new_for_frame(frame));
            let mut rejected = all;
            rejected.budget.max_pixel_tests = 1;
            assert!(matches!(
                r.draw(frame, camera, rejected),
                Err(LightingError2d::BudgetExceeded { .. })
            ));
            let identity = Lighting2d::new([1.0; 3], &[], &[]);
            assert_eq!(
                r.draw(frame, camera, identity).unwrap(),
                LightingStats2d::default()
            );
            assert!(r.passes.buffers.is_empty());
            let stats = r.draw(frame, camera, all).unwrap();
            assert_eq!(stats.visible_lights, 128);
            assert_eq!(stats.uploaded_bytes, 32 + 128 * 32 + 2 * 16);
            let mut corner = Lighting2d::new([0.0; 3], &[], &[]);
            corner.clip = Some(SpriteClipRect2d::new(0, 0, 1, 1));
            for _ in 1..MAX_PASSES {
                r.draw(frame, camera, corner).unwrap();
            }
            assert!(matches!(
                r.draw(frame, camera, all),
                Err(LightingError2d::BudgetExceeded {
                    resource: "passes per frame",
                    ..
                })
            ));
        })
        .unwrap();
    expect_pixel(&capture, 16, 16, [127, 0, 255, 255]);
    expect_pixel(&capture, 48, 16, [0, 0, 0, 255]);
    let capture = target
        .render_and_capture_rgba8(clear, |frame| {
            let stats = renderer
                .as_mut()
                .unwrap()
                .draw(frame, camera, Lighting2d::new([0.25; 3], &[], &[]))
                .unwrap();
            assert_eq!(stats.uploaded_bytes, 32);
        })
        .unwrap();
    expect_pixel(&capture, 16, 16, [64, 64, 64, 255]);
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_closed_tile_edges_stop_parallel_and_corner_rays() {
    let mut target = OffscreenRenderer::new(101, 101).unwrap();
    let walls = [
        ShadowRect2d::new([5.0, 3.0], [2.0, 2.0]),
        ShadowRect2d::new([-8.0, 0.0], [1.0, 3.0]),
        ShadowRect2d::new([0.0, -11.0], [2.0, 2.0]),
    ];
    let mut state = None;
    for radius in [60.0, 73.0, 96.0] {
        let lights = [PointLight2d::new([0.0; 2], radius, [1.0; 3])];
        let scene = Lighting2d::new([0.0; 3], &lights, &walls);
        let capture = target
            .render_and_capture_rgba8(ClearColor::linear(1.0, 1.0, 1.0, 1.0), |frame| {
                state
                    .get_or_insert_with(|| LightRenderer2d::new_for_frame(frame))
                    .draw(frame, Camera2d::default(), scene)
                    .unwrap();
            })
            .unwrap();
        for y in 0..101 {
            for x in 0..101 {
                let p = [f64::from(x) - 50.0, f64::from(y) - 50.0];
                expect_pixel(&capture, x, y, reference_rgb(p, scene));
            }
        }
    }
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_independent_devices_reject_foreign_lighting_before_uploads() {
    let mut first = Box::new(OffscreenRenderer::new(4, 4).unwrap());
    let mut second = OffscreenRenderer::new(4, 4).unwrap();
    let clear = ClearColor::linear(1.0, 1.0, 1.0, 1.0);
    let mut state = None;
    first.render_frame(clear, |frame| {
        state = Some(LightRenderer2d::new_for_frame(frame));
    });
    let mut renderer = state.unwrap();
    let unchanged = second
        .render_and_capture_rgba8(clear, |frame| {
            for ambient in [[1.0; 3], [0.25; 3]] {
                assert_eq!(
                    renderer.draw(
                        frame,
                        Camera2d::default(),
                        Lighting2d::new(ambient, &[], &[])
                    ),
                    Err(LightingError2d::IncompatibleFrame)
                );
            }
        })
        .unwrap();
    assert_eq!(unchanged.pixels(), &[255; 4 * 4 * 4]);
    let mut moved = first;
    let capture = moved
        .render_and_capture_rgba8(clear, |frame| {
            renderer
                .draw(
                    frame,
                    Camera2d::default(),
                    Lighting2d::new([0.5; 3], &[], &[]),
                )
                .unwrap();
        })
        .unwrap();
    expect_pixel(&capture, 2, 2, [128, 128, 128, 255]);
}

#[test]
fn shadow_queries_use_the_same_absolute_clip_and_projection_as_the_pass() {
    let camera = Camera2d::new([-20.0, -30.0], 2.0);
    let viewport = RenderViewport::new(120, 60, 64, 64).unwrap();
    // Левый верхний угол клипа точно совпадает с центром камеры.
    let lights = [
        PointLight2d::new([-25.0, -30.0], 5.0, [1.0; 3]),
        PointLight2d::new([-20.0, -30.0], 8.0, [0.0; 3]),
        PointLight2d::new([-25.0, -30.0], 20.0, [1.0; 3]),
        PointLight2d::new([-19.0, -28.0], 8.0, [1.0; 3]),
    ];
    let walls = [ShadowRect2d::new([-19.0, -28.0], [1.0; 2])];
    let mut input = Lighting2d::new([0.0; 3], &lights, &walls);
    input.clip = Some(SpriteClipRect2d::new(152, 92, 16, 16));
    let queries = input.shadow_queries(camera, viewport).unwrap();
    let snapshot = input.prepare(camera, viewport).unwrap().unwrap();
    assert_eq!(queries.len(), 1);
    assert_eq!(snapshot.stats().visible_lights, 1);
    assert_eq!(snapshot.stats().shadow_pairs, 1);
    let q = queries[0];
    let (near, far) = q.bounds();
    assert_eq!(near, [-25.0, -30.0]);
    assert!((-12.0..-11.99).contains(&far[0]) && (-22.0..-21.99).contains(&far[1]));
    assert!(q.intersects(ShadowRect2d::new([-24.0, -31.0], [1.0; 2])));
    assert!(!q.intersects(ShadowRect2d::new([-25.0, -24.0], [1.0; 2])));
    assert!(!q.intersects_bounds([f32::NAN; 2], [0.0; 2]));
    assert!(!q.intersects_bounds([-15.0, -26.0], [-16.0, -24.0]));

    input.budget.max_pixel_tests = 255;
    assert!(matches!(
        input.shadow_queries(camera, viewport),
        Err(LightingError2d::BudgetExceeded {
            resource: "pixel tests",
            required: 256,
            limit: 255
        })
    ));
    input.clip = Some(SpriteClipRect2d::new(0, 0, 32, 32));
    assert!(input.shadow_queries(camera, viewport).unwrap().is_empty());
    assert!(input.prepare(camera, viewport).unwrap().is_none());
}
