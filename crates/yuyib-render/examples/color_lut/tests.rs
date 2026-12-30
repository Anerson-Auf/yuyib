use super::{Result, draw, look, ramp};
use std::time::Duration;
use yuyib_render::{
    BloomConfig, CapturedFrameRgba8, ClearColor, ColorGradeConfig, ColorLutError, ColorPostProcess,
    CookedColorLut, FrameRenderTarget, FxaaConfig, GpuTimingMode, HDR_SCENE_FORMAT,
    MAX_COLOR_LUT_VIEWS, OFFSCREEN_COLOR_FORMAT, OffscreenBackend, OffscreenRenderer,
    RenderViewport, ToneMapping, wgpu,
};

const INPUT: ClearColor = ClearColor::linear(0.25, 0.5, 0.75, 0.25);
const ORIGINAL: [u8; 4] = [64, 128, 191, 64];
const LOOK: [u8; 4] = [24, 143, 128, 64];
const BACKENDS: [OffscreenBackend; 2] = [OffscreenBackend::Dx12, OffscreenBackend::Vulkan];

fn native(backend: OffscreenBackend) -> Result<OffscreenRenderer> {
    let gpu = pollster::block_on(OffscreenRenderer::new_async_with_backend(
        17,
        11,
        GpuTimingMode::Disabled,
        backend,
    ))?;
    let info = gpu.with_raw_gpu(|device, _| device.adapter_info());
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    assert!(matches!(
        (backend, info.backend),
        (OffscreenBackend::Dx12, wgpu::Backend::Dx12)
            | (OffscreenBackend::Vulkan, wgpu::Backend::Vulkan)
    ));
    Ok(gpu)
}

fn linear() -> ColorPostProcess {
    ColorPostProcess::new(0.0, ToneMapping::LinearClamp)
        .unwrap()
        .with_alpha_preservation(true)
}

fn pixel(actual: &[u8; 4], expected: [u8; 4]) {
    assert!(
        actual
            .iter()
            .zip(expected)
            .all(|(&a, b)| a.abs_diff(b) <= 1),
        "expected {expected:?}, got {actual:?}"
    );
}

fn solid(
    gpu: &mut OffscreenRenderer,
    input: ClearColor,
    expected: [u8; 4],
) -> Result<CapturedFrameRgba8> {
    let frame = gpu.render_and_capture_rgba8(input, |_| {})?;
    assert_eq!([frame.width(), frame.height()], gpu.size());
    assert_eq!(
        frame.pixels().len(),
        frame.width() as usize * frame.height() as usize * 4
    );
    for p in frame.pixels().as_chunks::<4>().0 {
        pixel(p, expected);
    }
    Ok(frame)
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn endpoints_interior_identity_and_restoration() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend)?;
        let identity = gpu.upload_color_lut(&CookedColorLut::identity(17)?)?;
        let lut = gpu.upload_color_lut(&CookedColorLut::bake(2, look)?)?;
        assert_eq!(lut.edge(), 2);
        assert_eq!(lut.texture_bytes(), 64);
        assert_eq!(gpu.color_target_format(), OFFSCREEN_COLOR_FORMAT);
        assert_eq!(
            gpu.set_color_lut(Some(&lut)),
            Err(ColorLutError::PostProcessDisabled)
        );
        gpu.render_frame(INPUT, |frame| {
            assert_eq!(
                frame.set_view_color_lut(Some(&lut)),
                Err(ColorLutError::PostProcessDisabled)
            );
        });
        let direct = solid(&mut gpu, INPUT, ORIGINAL)?;
        gpu.set_color_post_process(Some(linear()));
        assert_eq!(gpu.color_target_format(), HDR_SCENE_FORMAT);
        assert_eq!(gpu.color_format(), OFFSCREEN_COLOR_FORMAT);
        let reference = solid(&mut gpu, INPUT, ORIGINAL)?;
        gpu.set_color_lut(Some(&identity))?;
        solid(&mut gpu, INPUT, ORIGINAL)?;
        gpu.set_color_lut(Some(&lut))?;
        // Off-grid in all three axes. Nearest or a reversed axis cannot pass.
        solid(&mut gpu, INPUT, LOOK)?;
        solid(
            &mut gpu,
            ClearColor::linear(-0.5, 1.25, 0.75, 0.0),
            [0, 191, 255, 0],
        )?;
        solid(
            &mut gpu,
            ClearColor::linear(3.0, 1.0, 1.0, 1.0),
            [255, 0, 255, 255],
        )?;
        gpu.set_color_lut(None)?;
        assert_eq!(reference, solid(&mut gpu, INPUT, ORIGINAL)?);
        gpu.set_color_lut(Some(&lut))?;
        gpu.set_color_post_process(None);
        assert_eq!(direct, solid(&mut gpu, INPUT, ORIGINAL)?);
        gpu.set_color_post_process(Some(linear()));
        assert_eq!(reference, solid(&mut gpu, INPUT, ORIGINAL)?);
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn single_interior_texel_contributes_only_to_neighbouring_cells() -> Result<()> {
    // A single asymmetric knot at (1, 2, 3) in a 5³ cube. A transform
    // reconstructed from the eight extreme corners would be black everywhere.
    let cooked = CookedColorLut::bake(5, |rgb| {
        if rgb.map(f32::to_bits) == [0.25_f32, 0.5, 0.75].map(f32::to_bits) {
            [1.0, 0.5, 0.25]
        } else {
            [0.0; 3]
        }
    })?;
    let decoded = CookedColorLut::from_bytes(cooked.as_bytes())?;
    for backend in BACKENDS {
        let mut gpu = native(backend)?;
        gpu.set_color_post_process(Some(linear()));
        let lut = gpu.upload_color_lut(&decoded)?;
        gpu.set_color_lut(Some(&lut))?;
        solid(&mut gpu, INPUT, [255, 128, 64, 64])?;
        // Half a lattice step on each axis gives 1/8 of the knot.
        solid(
            &mut gpu,
            ClearColor::linear(0.125, 0.375, 0.625, 0.25),
            [32, 16, 8, 64],
        )?;
        solid(
            &mut gpu,
            ClearColor::linear(0.375, 0.625, 0.875, 0.25),
            [32, 16, 8, 64],
        )?;
        solid(
            &mut gpu,
            ClearColor::linear(0.75, 0.5, 0.25, 0.25),
            [0, 0, 0, 64],
        )?;
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn aces_then_parametric_grade_then_lut_preserves_straight_alpha() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend)?;
        let lut = gpu.upload_color_lut(&CookedColorLut::bake(2, look)?)?;
        let aces = ColorPostProcess::filmic().with_exposure_ev(1.0)?;
        gpu.set_color_post_process(Some(aces));
        solid(&mut gpu, INPUT, [157, 205, 224, 255])?;
        let grade = ColorGradeConfig::new(1.25, 0.75, 0.5, -0.5)?;
        let policy = aces.with_color_grade(grade).with_alpha_preservation(true);
        gpu.set_color_post_process(Some(policy));
        solid(&mut gpu, INPUT, [208, 194, 197, 64])?;
        gpu.set_color_lut(Some(&lut))?;
        // Analytical RGB for LUT after grading. Before grading gives [121,70,158].
        solid(&mut gpu, INPUT, [122, 37, 194, 64])?;
        solid(
            &mut gpu,
            ClearColor::linear(0.0625, 0.25, 1.5, 0.5),
            [26, 150, 139, 128],
        )?;
        let fxaa = policy.with_fxaa(FxaaConfig::street_city());
        gpu.set_color_post_process(Some(fxaa));
        solid(&mut gpu, INPUT, [122, 37, 194, 64])?;
        gpu.resize(263, 57)?;
        let pipeline = ramp(&gpu);
        gpu.set_color_post_process(Some(policy));
        draw(&mut gpu, &pipeline);
        let plain = gpu.capture_rgba8()?;
        gpu.set_color_post_process(Some(fxaa));
        draw(&mut gpu, &pipeline);
        let filtered = gpu.capture_rgba8()?;
        assert_ne!(plain, filtered);
        for (i, p) in filtered.pixels().as_chunks::<4>().0.iter().enumerate() {
            let original = plain.pixels()[i * 4 + 3];
            assert_eq!(p[3], original, "alpha changed at pixel {i} on {backend:?}");
            // Exactly half way (127.5) can quantize to 127 or 128. Require
            // the same stored byte before and after FXAA, including ties.
            let quarters = (i % 263) % 5;
            assert!((usize::from(original) * 4).abs_diff(quarters * 255) <= 2);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn views_clip_overlap_obey_budget_and_expire() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend)?;
        gpu.set_color_post_process(Some(linear()));
        let global = gpu.upload_color_lut(&CookedColorLut::bake(2, look)?)?;
        let swap = gpu.upload_color_lut(&CookedColorLut::bake(5, |[r, g, b]| [b, r, g])?)?;
        gpu.set_color_lut(Some(&global))?;
        let left = RenderViewport::new(2, 1, 10, 7)?;
        let child = RenderViewport::new(5, 3, 3, 2)?;
        let right = RenderViewport::new(9, 6, 6, 3)?;
        let first = RenderViewport::new(0, 0, 1, 1)?;
        assert_eq!(MAX_COLOR_LUT_VIEWS, 4);
        let image = gpu.render_and_capture_rgba8(INPUT, |frame| {
            frame
                .with_viewport(left, |view| {
                    view.set_view_color_lut(None).unwrap();
                    view.with_viewport(child, |v| v.set_view_color_lut(Some(&swap)))
                        .unwrap()
                        .unwrap();
                })
                .unwrap();
            frame
                .with_viewport(right, |v| v.set_view_color_lut(Some(&swap)))
                .unwrap()
                .unwrap();
            frame
                .with_viewport(first, |v| v.set_view_color_lut(None))
                .unwrap()
                .unwrap();
            assert_eq!(
                frame.set_view_color_lut(None),
                Err(ColorLutError::TooManyViews)
            );
        })?;
        for (i, p) in image.pixels().as_chunks::<4>().0.iter().enumerate() {
            let expected = match (i % 17, i / 17) {
                (5..=7, 3..=4) | (9..=14, 6..=8) => [191, 64, 128, 64],
                (0, 0) | (2..=11, 1..=7) => ORIGINAL,
                _ => LOOK,
            };
            pixel(p, expected);
        }
        solid(&mut gpu, INPUT, LOOK)?;
        gpu.set_color_lut(None)?;
        let image = gpu.render_and_capture_rgba8(INPUT, |frame| {
            frame
                .with_viewport(left, |v| v.set_view_color_lut(Some(&global)))
                .unwrap()
                .unwrap();
        })?;
        pixel(&image.pixels().as_chunks::<4>().0[19], LOOK);
        pixel(&image.pixels().as_chunks::<4>().0[18], ORIGINAL);
        solid(&mut gpu, INPUT, ORIGINAL)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn foreign_device_and_detached_target_cannot_change_active_look() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend)?;
        let other = native(backend)?;
        gpu.set_color_post_process(Some(linear()));
        let lut = gpu.upload_color_lut(&CookedColorLut::bake(2, look)?)?;
        let foreign = other.upload_color_lut(&CookedColorLut::identity(2)?)?;
        gpu.set_color_lut(Some(&lut))?;
        assert_ne!(lut.device_id(), foreign.device_id());
        assert_eq!(
            gpu.set_color_lut(Some(&foreign)),
            Err(ColorLutError::WrongDevice)
        );
        let image = gpu.render_and_capture_rgba8(INPUT, |frame| {
            assert_eq!(
                frame.set_view_color_lut(Some(&foreign)),
                Err(ColorLutError::WrongDevice)
            );
            let color = frame
                .device()
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("detached HDR target"),
                    size: wgpu::Extent3d {
                        width: 17,
                        height: 11,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: frame.surface_format(),
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default());
            let depth = frame.camera_depth_view().clone();
            let target = FrameRenderTarget::new(
                &color,
                &depth,
                frame.surface_size(),
                frame.surface_format(),
                frame.depth_format(),
            )
            .unwrap();
            assert_eq!(
                frame
                    .with_render_target(target, |v| v.set_view_color_lut(None))
                    .unwrap(),
                Err(ColorLutError::PostProcessDisabled)
            );
        })?;
        assert_eq!(image, solid(&mut gpu, INPUT, LOOK)?);
    }
    Ok(())
}

fn live(gpu: &OffscreenRenderer, expected: [usize; 2]) -> Result<()> {
    gpu.with_raw_gpu(|device, _| {
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(5)),
        })?;
        let report = device
            .generate_allocator_report()
            .ok_or("Недоступен отчёт аллокатора")?;
        let actual = ["yuyib colour LUT 3D", "yuyib HDR scene colour"]
            .map(|name| report.allocations.iter().filter(|a| a.name == name).count());
        assert_eq!(actual, expected);
        Ok(())
    })
}

#[test]
#[ignore = "requires DX12 and Vulkan allocator reports"]
fn resize_and_effect_changes_retain_one_cube_until_last_owner_drops() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend)?;
        solid(&mut gpu, INPUT, ORIGINAL)?;
        live(&gpu, [0, 0])?;
        gpu.set_color_post_process(Some(linear()));
        solid(&mut gpu, INPUT, ORIGINAL)?;
        live(&gpu, [0, 1])?;
        let lut = gpu.upload_color_lut(&CookedColorLut::bake(33, look)?)?;
        gpu.set_color_lut(Some(&lut))?;
        drop(lut);
        let original = solid(&mut gpu, INPUT, LOOK)?;
        live(&gpu, [1, 1])?;
        let bloom = BloomConfig::new(3.0, 0.0, 0.0)?;
        for _ in 0..4 {
            gpu.set_color_post_process(Some(
                linear()
                    .with_bloom(bloom)
                    .with_fxaa(FxaaConfig::street_city()),
            ));
            for [w, h] in [[1, 1], [233, 137], [512, 288]] {
                gpu.resize(w, h)?;
                solid(&mut gpu, INPUT, LOOK)?;
                live(&gpu, [1, 1])?;
            }
            gpu.set_color_post_process(Some(linear()));
            gpu.resize(17, 11)?;
            assert_eq!(original, solid(&mut gpu, INPUT, LOOK)?);
            live(&gpu, [1, 1])?;
        }
        gpu.set_color_lut(None)?;
        solid(&mut gpu, INPUT, ORIGINAL)?;
        live(&gpu, [0, 1])?;
        gpu.set_color_post_process(None);
        solid(&mut gpu, INPUT, ORIGINAL)?;
        live(&gpu, [0, 0])?;
    }
    Ok(())
}
