use super::{
    BloomConfig, CapturedFrameRgba8, ClearColor, FULL, GpuTimingMode, LIGHT, OffscreenBackend,
    OffscreenRenderer, Patch, RenderViewport, Result, SPLIT, capture, check_seam, check_signals,
    max_delta, pair, pipeline, policies, record, renderer, scene, wgpu,
};
use std::time::Duration;
use yuyib_render::{
    BloomError, BloomThresholdMode, CookedColorLut, FrameRenderTarget, MAX_EXPOSURE_EV,
    MIN_EXPOSURE_EV, OFFSCREEN_COLOR_FORMAT, ToneMapping,
};

const BACKENDS: [OffscreenBackend; 2] = [OffscreenBackend::Dx12, OffscreenBackend::Vulkan];

fn native(backend: OffscreenBackend, size: [u32; 2]) -> Result<OffscreenRenderer> {
    let gpu = renderer(backend, size, GpuTimingMode::Disabled)?;
    let adapter = gpu.with_raw_gpu(|device, _| device.adapter_info());
    assert_ne!(adapter.device_type, wgpu::DeviceType::Cpu);
    assert!(matches!(
        (backend, adapter.backend),
        (OffscreenBackend::Dx12, wgpu::Backend::Dx12)
            | (OffscreenBackend::Vulkan, wgpu::Backend::Vulkan)
    ));
    Ok(gpu)
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn weak_light_is_silent_and_a_bright_patch_spreads_beyond_its_edge() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, [257, 129])?;
        let pipeline = pipeline(&gpu);
        check_signals(&mut gpu, &pipeline)?;
        let [off, _, adaptive] = policies()?;
        let plain = capture(&mut gpu, &pipeline, off, LIGHT)?;
        let bright = capture(&mut gpu, &pipeline, adaptive, LIGHT)?;
        let pixels = |image: &CapturedFrameRgba8, x, y| {
            let offset = ((y * image.width() + x) * 4_u32) as usize;
            image.pixels()[offset]
        };
        let [x, y, _, _] = LIGHT.rect(257, 129);
        for distance in [1, 4, 8] {
            assert!(pixels(&bright, x - distance, y + 8) > pixels(&plain, x - distance, y + 8));
        }
        assert_eq!(max_delta(&plain, &bright, [0, 0, 32, 32]), 0);
        assert!(
            plain
                .pixels()
                .iter()
                .skip(3)
                .step_by(4)
                .eq(bright.pixels().iter().skip(3).step_by(4))
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn analytic_threshold_matches_the_current_exposure_and_clipped_mean() -> Result<()> {
    // At 64x64 exactly 64 of the 1024 meter cells land on the 16x16 patch.
    // The other 15/16 have radiance 1/4. The patch clips to 4 after exposure.
    for backend in BACKENDS {
        let mut gpu = native(backend, [64, 64])?;
        let pipeline = pipeline(&gpu);
        let [base, fixed, adaptive] = policies()?;
        let source = Patch::center(64, 8 * 256);
        for (ev, expected_scene_threshold) in
            [(-1.0, 2.203_125), (0.0, 1.453_125), (1.0, 1.078_125)]
        {
            let expected = base.with_exposure_ev(ev)?.with_bloom(BloomConfig::new(
                expected_scene_threshold,
                0.0,
                0.15,
            )?);
            let actual = capture(&mut gpu, &pipeline, adaptive.with_exposure_ev(ev)?, source)?;
            let reference = capture(&mut gpu, &pipeline, expected, source)?;
            let constant = capture(&mut gpu, &pipeline, fixed.with_exposure_ev(ev)?, source)?;
            assert!(max_delta(&actual, &reference, [0, 0, 64, 64]) <= 1);
            assert!(
                max_delta(&actual, &constant, [0, 0, 64, 64]) > 1,
                "{backend:?} EV {ev}"
            );
        }
        // The same exposed scene must give the same output in adaptive mode.
        let original = capture(&mut gpu, &pipeline, adaptive, source)?;
        let scaled = capture(
            &mut gpu,
            &pipeline,
            adaptive.with_exposure_ev(1.0)?,
            Patch::center(32, 4 * 256),
        )?;
        assert_eq!(original, scaled);
        let capped = base
            .with_bloom(BloomConfig::new(4.0, 0.0, 0.15)?)
            .with_tone_mapping(ToneMapping::Reinhard);
        let high = Patch::center(2 * 256, 8 * 256);
        let film = adaptive.with_tone_mapping(ToneMapping::Reinhard);
        assert_eq!(
            capture(&mut gpu, &pipeline, capped, high)?,
            capture(&mut gpu, &pipeline, film, high)?
        );
        assert_eq!(original, capture(&mut gpu, &pipeline, adaptive, source)?);
        // A below-floor patch crosses the floor when EV changes.
        let low = Patch::center(4, 192);
        assert_eq!(
            capture(&mut gpu, &pipeline, adaptive, low)?,
            capture(&mut gpu, &pipeline, base, low)?
        );
        assert_ne!(
            capture(&mut gpu, &pipeline, adaptive.with_exposure_ev(1.0)?, low)?,
            capture(&mut gpu, &pipeline, base.with_exposure_ev(1.0)?, low)?
        );
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn meter_uses_linear_rec709_and_keeps_extreme_hdr_finite() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, [64, 64])?;
        let pipeline = pipeline(&gpu);
        let [off, _, adaptive] = policies()?;
        let base = off.with_tone_mapping(ToneMapping::Reinhard);
        let film = adaptive.with_tone_mapping(ToneMapping::Reinhard);
        for (background, weight) in [
            (ClearColor::linear(0.75, 0.0, 0.0, 0.0), 0.2126_f32),
            (ClearColor::linear(0.0, 0.75, 0.0, 0.0), 0.7152),
            (ClearColor::linear(0.0, 0.0, 0.75, 0.0), 0.0722),
        ] {
            let threshold = (3.0 * (15.0 * 0.75 * weight + 4.0) / 16.0).max(1.0);
            let mut draw = |policy| {
                gpu.set_color_post_process(Some(policy));
                gpu.render_and_capture_rgba8(background, |frame| {
                    scene::paint(frame, &pipeline, [24, 24, 16, 16], 8 * 256);
                })
            };
            let measured = draw(film)?;
            let expected = draw(base.with_bloom(BloomConfig::new(threshold, 0.0, 0.15)?))?;
            assert!(max_delta(&expected, &measured, [0, 0, 64, 64]) <= 1);
        }

        // All four additive levels receive the maximum finite half-float.
        // With the extraction cap, glow is 4 * 16376 and the scene is 65504.
        let hot = Patch::center(65_504 * 256, 65_504 * 256);
        let bright = |intensity| {
            BloomConfig::new(1.0 / 256.0, 0.0, intensity)
                .unwrap()
                .with_threshold_mode(BloomThresholdMode::Adaptive {
                    multiplier: 16.0,
                    maximum: 2.0 / 256.0,
                })
                .unwrap()
        };
        for ev in [MIN_EXPOSURE_EV, -12.0, MAX_EXPOSURE_EV] {
            let policy = base.with_exposure_ev(ev)?;
            let plain = capture(&mut gpu, &pipeline, policy, hot)?;
            let muted = capture(&mut gpu, &pipeline, policy.with_bloom(bright(0.0)), hot)?;
            assert_eq!(max_delta(&plain, &muted, [0, 0, 64, 64]), 0);
            for intensity in [1.0, 16.0] {
                let effect = policy.with_bloom(bright(intensity));
                let image = capture(&mut gpu, &pipeline, effect, hot)?;
                let radiance = (1.0 + intensity) * 65_504.0 * ev.exp2();
                let code = (255.0 * radiance / (1.0 + radiance)).round();
                assert!(
                    image
                        .pixels()
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .all(|p| { p[..3].iter().all(|&v| (f32::from(v) - code).abs() <= 1.0) }),
                    "{backend:?} EV {ev} intensity {intensity}, expected {code}, got {:?}",
                    &image.pixels()[..4]
                );
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn split_views_do_not_share_samples_or_thresholds() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, [515, 129])?;
        let pipeline = pipeline(&gpu);
        check_seam(&mut gpu, &pipeline)?;
        let [_, fixed, adaptive] = policies()?;
        for policy in [fixed, adaptive] {
            gpu.set_color_post_process(Some(policy));
            for [w, h] in [[516, 130], [515, 129], [3, 1], [2, 3]] {
                gpu.resize(w, h)?;
                pair(&mut gpu, &pipeline, SPLIT, true, false)?;
                let joined = gpu.capture_rgba8()?;
                pair(&mut gpu, &pipeline, SPLIT, true, true)?;
                assert_eq!(joined, gpu.capture_rgba8()?);
                for (offset, width, patch) in [(0, w / 2, SPLIT[0]), (w / 2, w - w / 2, SPLIT[1])] {
                    gpu.resize(width, h)?;
                    let single = capture(&mut gpu, &pipeline, policy, patch)?;
                    for row in 0..h as usize {
                        let start = (w as usize * row + offset as usize) * 4;
                        let len = width as usize * 4;
                        let region = &joined.pixels()[start..start + len];
                        let standalone = &single.pixels()[row * len..(row + 1) * len];
                        assert!(
                            region
                                .iter()
                                .zip(standalone)
                                .all(|(&a, &b)| a.abs_diff(b) <= 1),
                            "{backend:?} {w}x{h} x={offset} y={row}"
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn moving_a_nested_view_reuses_only_pixels_inside_its_current_bounds() -> Result<()> {
    let subject = Patch::center(4, 352);
    for backend in BACKENDS {
        let mut gpu = native(backend, [95, 65])?;
        let pipeline = pipeline(&gpu);
        let [off, _, adaptive] = policies()?;
        let plain = capture(&mut gpu, &pipeline, off, subject)?;
        let single = capture(&mut gpu, &pipeline, adaptive, subject)?;
        assert!(max_delta(&plain, &single, [0, 0, 95, 65]) > 2);
        gpu.resize(267, 171)?;
        let parent = RenderViewport::new(1, 1, 265, 169)?;
        for (x, y) in [(3_u32, 5_u32), (169, 101), (3, 5)] {
            let area = RenderViewport::new(x, y, 95, 65)?;
            let frame =
                gpu.render_and_capture_rgba8(ClearColor::linear(8.0, 8.0, 8.0, 0.125), |f| {
                    f.with_viewport(parent, |p| {
                        p.with_viewport(area, |v| {
                            subject.draw(v, &pipeline);
                            v.add_bloom_view().unwrap();
                        })
                        .unwrap();
                    })
                    .unwrap();
                })?;
            for (i, pixel) in frame.pixels().as_chunks::<4>().0.iter().enumerate() {
                let col = i % 267;
                let row = i / 267;
                let left = x as usize;
                let top = y as usize;
                if (left..left + 95).contains(&col) && (top..top + 65).contains(&row) {
                    let local = (row - top) * 95 + col - left;
                    let expected = single.pixels().as_chunks::<4>().0[local];
                    assert!(
                        pixel.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 1),
                        "{backend:?} at {col},{row} in {area:?}"
                    );
                } else {
                    assert_eq!(*pixel, [255, 255, 255, 32]);
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn partial_bloom_and_a_crossing_lut_leave_the_rest_untouched() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, [160, 96])?;
        let pipeline = pipeline(&gpu);
        let [off, _, adaptive] = policies()?;
        let red = gpu.upload_color_lut(&CookedColorLut::bake(2, |[r, _, _]| [r, 0.0, 0.0])?)?;
        let a = RenderViewport::new(0, 0, 80, 96)?;
        let b = RenderViewport::new(80, 0, 80, 96)?;
        let stripe = RenderViewport::new(24, 16, 112, 64)?;
        let mut render = |glow, lut, global: bool| -> Result<_> {
            gpu.set_color_post_process(Some(if glow { adaptive } else { off }));
            gpu.set_color_lut(global.then_some(&red))?;
            let image = gpu.render_and_capture_rgba8(ClearColor::default(), |frame| {
                frame
                    .with_viewport(a, |v| {
                        if glow {
                            v.add_bloom_view().unwrap();
                        }
                        LIGHT.draw(v, &pipeline);
                    })
                    .unwrap();
                frame
                    .with_viewport(b, |v| LIGHT.draw(v, &pipeline))
                    .unwrap();
                if lut {
                    frame
                        .with_viewport(stripe, |v| v.set_view_color_lut(Some(&red)))
                        .unwrap()
                        .unwrap();
                }
            })?;
            Ok(image)
        };
        let plain = render(false, false, false)?;
        let bloom = render(true, false, false)?;
        let combined = render(true, true, false)?;
        let full_lut = render(true, false, true)?;
        assert!(max_delta(&plain, &bloom, [26, 40, 6, 16]) > 16);
        assert_eq!(max_delta(&plain, &bloom, [80, 0, 80, 96]), 0);
        for (i, p) in combined.pixels().as_chunks::<4>().0.iter().enumerate() {
            let original = &bloom.pixels().as_chunks::<4>().0[i];
            let graded = &full_lut.pixels().as_chunks::<4>().0[i];
            assert_eq!(graded[1..], [0, 0, original[3]]);
            assert!(graded[0].abs_diff(original[0]) <= 1);
            let inside = (24..136).contains(&(i % 160)) && (16..80).contains(&(i / 160));
            assert_eq!(
                p,
                if inside { graded } else { original },
                "pixel {i} on {backend:?}"
            );
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn view_errors_are_local_and_direct_pixel_edges_stay_sharp() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, [31, 17])?;
        let [off, _, adaptive] = policies()?;
        gpu.set_color_post_process(None);
        assert_eq!(gpu.color_target_format(), OFFSCREEN_COLOR_FORMAT);
        let sprite = pipeline(&gpu);
        let direct = |gpu: &mut OffscreenRenderer| {
            gpu.render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                assert_eq!(frame.add_bloom_view(), Err(BloomError::Disabled));
                scene::paint(frame, &sprite, [7, 3, 1, 11], 256);
                scene::paint(frame, &sprite, [28, 15, 3, 2], 256);
            })
        };
        let initial = direct(&mut gpu)?;
        for (i, p) in initial.pixels().as_chunks::<4>().0.iter().enumerate() {
            let x = i % 31;
            let y = i / 31;
            let white = (x == 7 && (3..14).contains(&y)) || (x >= 28 && y >= 15);
            assert_eq!(p[..3], [if white { 255 } else { 0 }; 3]);
        }
        gpu.set_color_post_process(Some(off));
        gpu.render_frame(ClearColor::default(), |frame| {
            assert_eq!(frame.add_bloom_view(), Err(BloomError::Disabled));
        });
        gpu.set_color_post_process(Some(adaptive));
        let pipeline = pipeline(&gpu);
        gpu.render_frame(ClearColor::default(), |frame| {
            let color = frame
                .device()
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("detached bloom test target"),
                    size: wgpu::Extent3d {
                        width: 31,
                        height: 17,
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
                    .with_render_target(target, |child| child.add_bloom_view())
                    .unwrap(),
                Err(BloomError::Disabled)
            );
            assert_eq!(frame.add_bloom_view(), Ok(()));
        });
        let mut render = |errors| -> Result<_> {
            let image = gpu.render_and_capture_rgba8(ClearColor::default(), |frame| {
                LIGHT.draw(frame, &pipeline);
                for x in [0, 6, 12, 18] {
                    let v = RenderViewport::new(x, 0, 6, 17).unwrap();
                    frame
                        .with_viewport(v, |f| f.add_bloom_view())
                        .unwrap()
                        .unwrap();
                }
                if errors {
                    let extra = RenderViewport::new(24, 0, 7, 17).unwrap();
                    assert_eq!(
                        frame.with_viewport(extra, |f| f.add_bloom_view()).unwrap(),
                        Err(BloomError::TooManyViews)
                    );
                    assert_eq!(frame.add_bloom_view(), Err(BloomError::OverlappingViews));
                }
            })?;
            Ok(image)
        };
        assert_eq!(render(true)?, render(false)?);
        gpu.set_color_post_process(None);
        assert_eq!(initial, direct(&mut gpu)?);
    }
    Ok(())
}

fn live(gpu: &OffscreenRenderer, views: usize, hdr: usize) -> Result<()> {
    gpu.with_raw_gpu(|device, _| {
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(5)),
        })?;
        let report = device
            .generate_allocator_report()
            .ok_or("Недоступен отчёт аллокатора")?;
        for (label, expected) in [
            ("yuyib bloom level", views * yuyib_render::BLOOM_LEVELS),
            ("yuyib bloom extract params", views),
            ("yuyib colour post-process parameters", views + hdr),
            ("yuyib HDR scene colour", hdr),
        ] {
            let actual = report
                .allocations
                .iter()
                .filter(|a| a.name == label)
                .count();
            assert_eq!(actual, expected, "{label}");
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires DX12 and Vulkan allocator reports"]
fn resizes_release_old_pyramids_and_restore_the_exact_image() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, [1001, 641])?;
        let pipeline = pipeline(&gpu);
        let [off, fixed, adaptive] = policies()?;
        let original = capture(&mut gpu, &pipeline, adaptive, LIGHT)?;
        live(&gpu, 1, 1)?;
        for _ in 0..4 {
            for [w, h] in [[1, 1], [3, 2], FULL, [1001, 641]] {
                gpu.resize(w, h)?;
                for mode in [fixed, adaptive] {
                    gpu.set_color_post_process(Some(mode));
                    if w > 1 {
                        pair(&mut gpu, &pipeline, SPLIT, true, false)?;
                        live(&gpu, 2, 1)?;
                    }
                    record(&mut gpu, &pipeline, LIGHT);
                    live(&gpu, 1, 1)?;
                }
            }
            assert!(original == gpu.capture_rgba8()?);
        }
        assert!(gpu.resize(0, 1).is_err());
        assert_eq!(gpu.size(), [1001, 641]);
        gpu.set_color_post_process(Some(off));
        record(&mut gpu, &pipeline, LIGHT);
        live(&gpu, 0, 1)?;
        gpu.set_color_post_process(None);
        gpu.render_frame(ClearColor::default(), |_| {});
        live(&gpu, 0, 0)?;
    }
    Ok(())
}
