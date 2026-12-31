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
fn cones_keep_culling_indices_and_full_shadow_budgets() {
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
    assert_eq!(snapshot.stats(), radial.stats());
    assert_eq!(snapshot.stats().shadow_pairs, 3);
    assert_eq!(snapshot.data.cells, [[7, 0, 0, 0]]);
    let scene = &snapshot.data.scene;
    assert_eq!(scene.cone_slots, 2);
    assert_eq!(scene.cones[0].map(f32::to_bits), [0; 4]);
    for (actual, expected) in scene.cones[1].into_iter().zip([0.0, 1.0, 0.5, 1.0]) {
        assert!((actual - expected).abs() < 1.0e-6);
    }
    assert_eq!(radial.data.scene.cone_slots, 0);
    input.budget.max_shadow_pairs = 2;
    assert!(matches!(
        input.prepare_with_cones(camera, view, &cones),
        Err(LightingError2d::BudgetExceeded {
            resource: "shadow pairs",
            ..
        })
    ));
    input.budget.max_shadow_pairs = 3;
    input.budget.max_pixel_tests = radial.stats().pixel_tests - 1;
    assert!(matches!(
        input.prepare_with_cones(camera, view, &cones),
        Err(LightingError2d::BudgetExceeded {
            resource: "pixel tests",
            ..
        })
    ));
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
            assert_eq!(stats.uploaded_bytes, 32 + 2 * 32 + 2 * 16 + 4 * 16 + 2 * 16);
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
            renderer
                .draw_with_cones(frame, camera, input, &[None, None, Some(hard)])
                .unwrap();
        })
        .unwrap();
    expect_pixel(&capture, 22, 17, [255, 0, 255, 255]);
    expect_pixel(&capture, 25, 21, [128, 0, 128, 255]);
    expect_pixel(&capture, 26, 20, [0, 0, 128, 255]);
    expect_pixel(&capture, 22, 12, [0, 0, 128, 255]);

    let capture = target
        .render_and_capture_rgba8(clear, |frame| {
            let stats = renderer.draw(frame, camera, input).unwrap();
            assert_eq!(stats.uploaded_bytes, 32 + 2 * 32 + 4 * 16 + 2 * 16);
        })
        .unwrap();
    expect_pixel(&capture, 22, 12, [128, 0, 128, 255]);
}
