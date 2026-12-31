use super::*;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_3, FRAC_PI_4, PI};

#[test]
fn cones_validate_original_indices_even_when_the_pass_is_skipped() {
    let view = RenderViewport::new(0, 0, 32, 32).unwrap();
    let camera = Camera2d::default();
    let lights = [
        PointLight2d::new([0.0; 2], 8.0, [1.0; 3]),
        PointLight2d::new([100.0; 2], 8.0, [1.0; 3]),
    ];
    let input = Lighting2d::new([0.0; 3], &lights, &[]);
    let prepare = |cones: &[Option<LightCone2d>]| input.prepare_with_cones(camera, view, cones);
    assert!(matches!(
        prepare(&[]),
        Err(LightingError2d::InvalidLight(0))
    ));
    assert!(matches!(
        prepare(&[None]),
        Err(LightingError2d::InvalidLight(1))
    ));
    assert!(matches!(
        prepare(&[None; 3]),
        Err(LightingError2d::InvalidLight(2))
    ));
    let mut clipped = input;
    clipped.clip = Some(SpriteClipRect2d::new(40, 40, 8, 8));
    let white = Lighting2d {
        ambient: [1.0; 3],
        ..input
    };
    for cone in [
        LightCone2d::new(f32::NAN, 0.1, 0.5),
        LightCone2d::new(f32::INFINITY, 0.1, 0.5),
        LightCone2d::new(0.0, f32::NAN, 0.5),
        LightCone2d::new(0.0, -0.1, 0.5),
        LightCone2d::new(0.0, 0.6, 0.5),
        LightCone2d::new(0.0, 0.0, PI + 0.1),
        LightCone2d::new(0.0, 0.0, f32::NAN),
    ] {
        for scene in [input, clipped, white] {
            assert!(matches!(
                scene.prepare_with_cones(camera, view, &[None, Some(cone)]),
                Err(LightingError2d::InvalidLight(1))
            ));
        }
    }
    let valid = [Some(LightCone2d::new(-PI, 0.0, PI)), None];
    assert!(prepare(&valid).unwrap().is_some());
    for scene in [clipped, white] {
        assert!(
            scene
                .prepare_with_cones(camera, view, &valid)
                .unwrap()
                .is_none()
        );
    }
}

#[test]
fn cones_keep_culling_indices_and_filter_only_the_directional_slot() {
    let view = RenderViewport::new(4, 6, 32, 32).unwrap();
    let camera = Camera2d::default();
    let point = |x| PointLight2d::new([x, 0.0], 12.0, [1.0; 3]);
    let lights = [
        point(100.0),
        point(-6.0),
        PointLight2d::new([0.0; 2], 8.0, [0.0; 3]),
        point(0.0),
        point(-2.5),
        point(6.0),
    ];
    let walls = [ShadowRect2d::new([-3.0, -0.5], [1.0; 2])];
    let mut input = Lighting2d::new([0.0; 3], &lights, &walls);
    let cone = Some(LightCone2d::new(FRAC_PI_2, 0.0, FRAC_PI_3));
    let cones = [cone, None, None, cone, cone, None];
    let radial = input.prepare(camera, view).unwrap().unwrap();
    let snapshot = input
        .prepare_with_cones(camera, view, &cones)
        .unwrap()
        .unwrap();
    assert_eq!(radial.stats().shadow_pairs, 3);
    assert_eq!(snapshot.stats().shadow_pairs, 2);
    assert_eq!(snapshot.stats().visible_lights, 3);
    assert_eq!(snapshot.data.cells, [7]);
    let scene = &snapshot.data.scene;
    // Both radial lights see the wall. The downward cone between them does not.
    assert_eq!(
        [0, 1, 2].map(|i| scene.lights[i].end - scene.lights[i].first),
        [1, 0, 1]
    );
    assert_eq!(scene.cone_slots, 2);
    assert_eq!(scene.cones[0].map(f32::to_bits), [0; 4]);
    for (actual, expected) in scene.cones[1].into_iter().zip([0.0, 1.0, 0.5, 1.0]) {
        assert!((actual - expected).abs() < 1.0e-6);
    }
    assert_eq!(radial.data.scene.cone_slots, 0);
    // Both have a 32-byte header, three visible lights and a one-word mask.
    // The mixed pass drops one wall and writes through the second cone slot.
    assert_eq!(radial.upload_bytes(), 180);
    assert_eq!(snapshot.upload_bytes(), 196);
    assert_eq!(snapshot.stats().uploaded_bytes, 0);
    input.budget.max_shadow_pairs = 1;
    assert!(matches!(
        input.prepare_with_cones(camera, view, &cones),
        Err(LightingError2d::BudgetExceeded {
            resource: "shadow pairs",
            ..
        })
    ));
    input.budget.max_shadow_pairs = 2;
    input.budget.max_pixel_tests = snapshot.stats().pixel_tests - 1;
    assert!(matches!(
        input.prepare_with_cones(camera, view, &cones),
        Err(LightingError2d::BudgetExceeded {
            resource: "pixel tests",
            ..
        })
    ));
}

#[test]
fn cones_reduce_shadow_work_before_budget_checks_and_match_full_ray_tests() {
    let view = RenderViewport::new(0, 0, 32, 32).unwrap();
    let camera = Camera2d::default();
    let lights = [PointLight2d::new([0.0; 2], 16.0, [1.0; 3])];
    let walls = [
        // The beam crosses the first wall even though all four corners
        // are outside it. The third wall touches just the ray y = x.
        ShadowRect2d::new([7.0, -10.0], [1.0, 20.0]),
        ShadowRect2d::new([3.0, 1.0], [1.0; 2]),
        ShadowRect2d::new([3.0, 4.0], [1.0; 2]),
        ShadowRect2d::new([-8.0, -1.0], [1.0, 2.0]),
        ShadowRect2d::new([-3.0, 4.0], [1.0; 2]),
        ShadowRect2d::new([1.0, 8.0], [1.0; 2]),
        ShadowRect2d::new([2.0, -9.0], [2.0, 1.0]),
    ];
    let mut input = Lighting2d::new([0.0; 3], &lights, &walls);
    let radial = input.prepare(camera, view).unwrap().unwrap();
    let baseline = radial.stats();
    assert_eq!((baseline.shadow_pairs, baseline.pixel_tests), (7, 9216));
    assert_eq!(
        input
            .prepare_with_cones(camera, view, &[None])
            .unwrap()
            .unwrap()
            .stats(),
        baseline
    );
    input.budget.max_shadow_pairs = 3;
    input.budget.max_pixel_tests = 5120;
    assert!(matches!(
        input.prepare(camera, view),
        Err(LightingError2d::BudgetExceeded {
            resource: "shadow pairs",
            ..
        })
    ));
    let cone = LightCone2d::new(0.0, FRAC_PI_4, FRAC_PI_4);
    let snapshot = input
        .prepare_with_cones(camera, view, &[Some(cone)])
        .unwrap()
        .unwrap();
    let stats = snapshot.stats();
    assert_eq!((stats.shadow_pairs, stats.pixel_tests), (3, 5120));
    assert_eq!(stats.visible_lights, baseline.visible_lights);
    assert_eq!(snapshot.data.cells, radial.data.cells);

    // Recover the submitted walls and independently compare closed segment
    // intersections in world coordinates at every illuminated pixel centre.
    let retained: Vec<_> = walls
        .into_iter()
        .filter(|wall| {
            let bounds = lights[0].relative_bounds(wall.origin, wall.far()).unwrap();
            snapshot.data.walls.contains(&bounds)
        })
        .collect();
    assert_eq!(retained, walls[..3]);
    for y in -16..16 {
        for x in 0..16 {
            let p = [f64::from(x) + 0.5, f64::from(y) + 0.5];
            if p[1].abs() <= p[0] && p[0].hypot(p[1]) < 16.0 {
                let blocked = |list: &[ShadowRect2d]| {
                    list.iter().any(|&wall| crosses_wall([0.0; 2], p, wall))
                };
                assert_eq!(blocked(&retained), blocked(&walls), "ray to {p:?}");
            }
        }
    }
}

#[test]
fn cones_keep_parallel_contacts_rounded_edges_and_wide_sectors() {
    let view = RenderViewport::new(0, 0, 32, 32).unwrap();
    let lights = [PointLight2d::new([0.0; 2], 16.0, [1.0; 3])];
    let stats = |direction, angle, wall| {
        let cone = LightCone2d::new(direction, 0.0, angle);
        Lighting2d::new([0.0; 3], &lights, &[wall])
            .prepare_with_cones(Camera2d::default(), view, &[Some(cone)])
            .unwrap()
            .unwrap()
            .stats()
    };
    let parallel = ShadowRect2d::new([4.0, 0.0], [8.0, 0.01]);
    assert_eq!(stats(0.0, 0.0, parallel).shadow_pairs, 1);
    assert_eq!(stats(FRAC_PI_4, FRAC_PI_4, parallel).shadow_pairs, 1);
    assert_eq!(stats(FRAC_PI_2, 0.0, parallel).shadow_pairs, 0);
    // A very small angular offset can round to a cosine of exactly one.
    let grazing = ShadowRect2d::new([4.0, 0.0001], [1.0, 0.01]);
    assert_eq!(stats(-0.00001, 0.0, grazing).shadow_pairs, 1);
    // At this distance length(p) can underflow to zero in the shader.
    let near = ShadowRect2d::new([-2.0e-22, 0.0], [1.0e-22; 2]);
    assert_eq!(stats(0.0, 0.0, near).shadow_pairs, 1);
    let behind = ShadowRect2d::new([-2.0, 4.0], [1.0; 2]);
    assert_eq!(stats(0.0, FRAC_PI_4, behind).shadow_pairs, 0);
    assert_eq!(stats(0.0, 2.0 * FRAC_PI_3, behind).shadow_pairs, 1);
    assert_eq!(stats(0.0, PI, behind).shadow_pairs, 1);
    let side = ShadowRect2d::new([-1.0, 3.0], [1.0; 2]);
    assert_eq!(stats(0.0, FRAC_PI_2, side).shadow_pairs, 1);
    // A closed wall with the emitter on its edge still suppresses the light.
    let touching = ShadowRect2d::new([-1.0, -0.5], [1.0; 2]);
    assert_eq!(stats(0.0, FRAC_PI_4, touching).visible_lights, 0);
}

#[test]
fn hard_edges_use_a_bounded_angular_guard_even_when_cosines_coincide() {
    let tiny = 1.5 / 8192.0_f32;
    for angle in [
        0.0,
        tiny,
        FRAC_PI_4,
        FRAC_PI_2,
        PI - tiny,
        PI.next_down(),
        PI,
    ] {
        let packed = LightCone2d::new(0.0, angle, angle).packed();
        let [_, _, c, s] = packed;
        assert!(c.abs().max(s.abs()) > 1.0);
        let edge = f64::from(s).atan2(f64::from(c));
        let exact = f64::from(angle).min(std::f64::consts::PI);
        assert!((exact..=exact + 5.0 * f64::from(f32::EPSILON)).contains(&edge));
        if angle < PI {
            assert!(edge < std::f64::consts::PI);
        }
        // A blocker touching either guarded boundary must survive CPU culling.
        if angle < FRAC_PI_2 {
            let sector = cone::ShadowSector::new(packed).unwrap();
            let x = c * 0.25;
            for y in [s * 0.25, -s * 0.25] {
                assert!(sector.intersects([x, y, x.next_up(), y.next_up()]));
            }
        }
    }

    // Soft edges retain their original two cosines, even for equal f32 values.
    for (inner, outer) in [(0.0, tiny), (PI - tiny, PI)] {
        let [_, _, z, w] = LightCone2d::new(0.0, inner, outer).packed();
        assert_eq!(
            [z, w].map(f32::to_bits),
            [outer.cos(), inner.cos()].map(f32::to_bits)
        );
    }
}

#[test]
fn cones_fit_the_uniform_and_clear_the_last_slot_on_reuse() {
    assert_eq!(std::mem::offset_of!(Scene, lights), 32);
    assert_eq!(std::mem::offset_of!(Scene, cones), 32 + 128 * 32);
    assert_eq!(size_of::<Scene>(), 32 + 128 * 48);
    let lights = [PointLight2d::new([0.0; 2], 4.0, [1.0; 3]); MAX_LIGHTS];
    let mut input = Lighting2d::new([0.0; 3], &lights, &[]);
    input.budget = LightingBudget2d::MAX;
    let mut cones = [None; MAX_LIGHTS];
    cones[MAX_LIGHTS - 1] = Some(LightCone2d::new(0.0, PI, PI));
    let view = RenderViewport::new(0, 0, 8, 8).unwrap();
    let mut data = PreparedLights::new();
    for (entries, slots) in [
        (Some(cones.as_slice()), 128),
        (Some([None; MAX_LIGHTS].as_slice()), 0),
        (None, 0),
    ] {
        let (_, stats) = data
            .prepare(Camera2d::default(), view, input, entries)
            .unwrap()
            .unwrap();
        assert_eq!(stats.visible_lights, 128);
        assert_eq!(data.scene.cone_slots, slots);
    }
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_light_cones_include_hard_edges_without_widening_thin_beams() {
    let mut target = OffscreenRenderer::new(64, 64).unwrap();
    let camera = Camera2d::new([32.0; 2], 1.0);
    let mut state = None;
    let mut draw = |lights: &[PointLight2d], cones: &[Option<LightCone2d>]| {
        let input = Lighting2d::new([0.0; 3], lights, &[]);
        target
            .render_and_capture_rgba8(ClearColor::linear(1.0, 1.0, 1.0, 1.0), |frame| {
                let renderer = state.get_or_insert_with(|| LightRenderer2d::new_for_frame(frame));
                renderer
                    .draw_with_cones(frame, camera, input, cones)
                    .unwrap();
            })
            .unwrap()
    };
    let hard = |angle| Some(LightCone2d::new(0.0, angle, angle));
    let lights = [PointLight2d::new([32.0; 2], 39.0, [1.0; 3])];
    let capture = draw(&lights, &[hard(FRAC_PI_4)]);
    let radial = Lighting2d::new([0.0; 3], &lights, &[]);
    // At (47, 47) dividing by length(p) could round one ulp below cos(π/4).
    // Check both closed edges against the independent radial reference and
    // the adjacent outside pixels against black, to within one UNORM8 step.
    for n in [0, 3, 7, 15, 20] {
        let x = 32 + n;
        for (y, outside) in [(32 + n, 33 + n), (31 - n, 30 - n)] {
            let point = [x, y].map(|v| f64::from(v) + 0.5);
            expect_pixel(&capture, x, y, reference_rgb(point, radial));
            expect_pixel(&capture, x, outside, [0, 0, 0, 255]);
        }
    }

    // At 8192 px, one row is inside the narrow green beam and two rows
    // are outside. The blue light has the matching gap behind it. Their
    // boundary cosines round to +1 and -1, respectively.
    let tiny = 1.5 / 8192.0;
    let left = [32.5 - 8192.0, 32.5];
    let right = [32.5 + 8192.0, 32.5];
    let lights = [
        PointLight2d::new(left, 16_384.0, [1.0, 0.0, 0.0]),
        PointLight2d::new(left, 16_384.0, [0.0, 1.0, 0.0]),
        PointLight2d::new(right, 16_384.0, [0.0, 0.0, 1.0]),
    ];
    let capture = draw(&lights, &[hard(0.0), hard(tiny), hard(PI - tiny)]);
    expect_pixel(&capture, 32, 32, [128, 128, 0, 255]);
    for y in [31, 33] {
        expect_pixel(&capture, 32, y, [0, 128, 0, 255]);
    }
    for y in [30, 34] {
        expect_pixel(&capture, 32, y, [0, 0, 128, 255]);
    }

    // A huge radius makes length(p) underflow. Only the exact apex should
    // bypass the direction test, and only a full π includes the rear axis.
    let lights = lights.map(|light| PointLight2d::new([32.5; 2], 1.0e30, light.color));
    let capture = draw(&lights, &[hard(0.0), hard(PI.next_down()), hard(PI)]);
    expect_pixel(&capture, 32, 32, [255; 4]);
    expect_pixel(&capture, 33, 32, [255; 4]);
    expect_pixel(&capture, 31, 32, [0, 0, 255, 255]);
    expect_pixel(&capture, 32, 33, [0, 255, 255, 255]);
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn offscreen_light_cones_preserve_falloff_shadows_and_radial_lights() {
    let mut target = OffscreenRenderer::new(41, 41).unwrap();
    let clear = ClearColor::linear(1.0, 1.0, 1.0, 1.0);
    let camera = Camera2d::new([2.0, -3.0], 2.0);
    let lights = [
        PointLight2d::new([100.0; 2], 10.0, [0.0, 1.0, 0.0]),
        PointLight2d::new(camera.position, 10.0, [0.0, 0.0, 1.0]),
        PointLight2d::new(camera.position, 10.0, [1.0, 0.0, 0.0]),
    ];
    let walls = [ShadowRect2d::new([5.0, -3.5], [0.5, 1.0])];
    let input = Lighting2d::new([0.0; 3], &lights, &walls);
    let soft = LightCone2d::new(0.0, 0.8_f32.acos(), FRAC_PI_2);
    let view = RenderViewport::new(0, 0, 41, 41).unwrap();
    let snapshot = input
        .prepare_with_cones(camera, view, &[None, None, Some(soft)])
        .unwrap()
        .unwrap();
    let mut state = None;
    let capture = target
        .render_and_capture_rgba8(clear, |frame| {
            let renderer = state.insert(LightRenderer2d::new_for_frame(frame));
            let stats = renderer.draw_snapshot(frame, &snapshot).unwrap();
            assert_eq!((stats.visible_lights, stats.shadow_pairs), (2, 2));
            assert_eq!(stats.uploaded_bytes, 32 + 2 * 32 + 2 * 16 + 4 * 4 + 2 * 16);
            assert_eq!(stats.uploaded_bytes, snapshot.upload_bytes());
            assert_eq!(snapshot.stats().uploaded_bytes, 0);
        })
        .unwrap();
    expect_pixel(&capture, 20, 20, [255, 0, 255, 255]);
    expect_pixel(&capture, 24, 20, [228, 0, 228, 255]);
    expect_pixel(&capture, 10, 20, [0, 0, 128, 255]);
    expect_pixel(&capture, 30, 20, [0, 0, 0, 255]);
    // At (6, 8) the radial weight is 1/2, angular weight is smoothstep(0.75).
    expect_pixel(&capture, 26, 28, [108, 0, 128, 255]);

    // Pan and zoom out, then turn the beam clockwise towards +Y.
    let mut renderer = state.unwrap();
    let camera = Camera2d::default();
    let hard = LightCone2d::new(FRAC_PI_2, FRAC_PI_4, FRAC_PI_4);
    let capture = target
        .render_and_capture_rgba8(clear, |frame| {
            assert_eq!(
                renderer.draw_with_cones(frame, camera, input, &[None, None]),
                Err(LightingError2d::InvalidLight(2))
            );
            let stats = renderer
                .draw_with_cones(frame, camera, input, &[None, None, Some(hard)])
                .unwrap();
            assert_eq!((stats.visible_lights, stats.shadow_pairs), (2, 1));
        })
        .unwrap();
    expect_pixel(&capture, 22, 17, [255, 0, 255, 255]);
    expect_pixel(&capture, 25, 21, [128, 0, 128, 255]);
    expect_pixel(&capture, 26, 20, [0, 0, 128, 255]);
    expect_pixel(&capture, 22, 12, [0, 0, 128, 255]);

    let capture = target
        .render_and_capture_rgba8(clear, |frame| {
            let stats = renderer.draw(frame, camera, input).unwrap();
            assert_eq!(stats.uploaded_bytes, 32 + 2 * 32 + 4 * 4 + 2 * 16);
        })
        .unwrap();
    expect_pixel(&capture, 22, 12, [128, 0, 128, 255]);
}
