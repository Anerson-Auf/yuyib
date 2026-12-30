use super::verify::{alpha_matches, delta, isolated};
use super::{
    BACKGROUND, BASE, FILTER, FULL, GpuTimingMode, OffscreenBackend, OffscreenRenderer, Pattern,
    RenderViewport, Result, Scene, capture, quarters, record, renderer, split, verify,
};
use std::time::Duration;
use yuyib_render::{
    BloomConfig, BloomThresholdMode, ClearColor, CookedColorLut, FrameRenderTarget, FxaaConfig,
    FxaaError, FxaaQuality, MAX_FXAA_VIEWS, RenderViewportError, wgpu,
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
fn diagonals_are_smoothed_and_neighbouring_sprite_colours_cannot_cross_the_seam() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, FULL)?;
        let scene = Scene::new(&gpu);
        verify::split_frame(&mut gpu, &scene)?;
        gpu.resize(1001, 641)?;
        verify::split_frame(&mut gpu, &scene)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn both_views_match_standalone_in_any_order_and_at_all_qualities() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, [516, 130])?;
        let scene = Scene::new(&gpu);
        for quality in [FxaaQuality::Low, FxaaQuality::Medium, FxaaQuality::High] {
            let config = BASE.with_fxaa(FxaaConfig::new(quality));
            for size @ [width, height] in [[516, 130], [515, 129], [17, 7], [3, 1], [2, 3]] {
                gpu.resize(width, height)?;
                let areas @ [left, right] = split(size)?;
                let plain = capture(&mut gpu, &scene, BASE, &[], Pattern::Normal)?;
                let pair = capture(&mut gpu, &scene, config, &areas, Pattern::Normal)?;
                let reverse = capture(&mut gpu, &scene, config, &[right, left], Pattern::Normal)?;
                assert!(pair == reverse);
                assert!(alpha_matches(&pair, &plain));
                for (area, geometry) in [(left, true), (right, false)] {
                    let single = isolated(&mut gpu, &scene, area, config, geometry, true)?;
                    assert_eq!(
                        delta(&pair, area, &single, [0, 0]),
                        0,
                        "{backend:?} {quality:?} {area:?}"
                    );
                    // Hardware interpolation in the legacy path can round
                    // differently from the clamped four-texel interpolation.
                    let legacy = isolated(&mut gpu, &scene, area, config, geometry, false)?;
                    let error = delta(&pair, area, &legacy, [0, 0]);
                    assert!(error <= 1, "{backend:?} {quality:?} {area:?} delta {error}");
                }
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn nested_views_clip_on_all_four_sides_including_single_pixel_strips() -> Result<()> {
    #[derive(Clone, Copy)]
    enum Registration {
        WholeFrame,
        Parent,
        Child,
    }
    use Registration::{Child, Parent, WholeFrame};

    for backend in BACKENDS {
        let mut gpu = native(backend, [127, 93])?;
        let scene = Scene::new(&gpu);
        let parent = RenderViewport::new(1, 1, 125, 91)?;
        let bright = ClearColor::linear(8.0, 0.0, 0.0, 1.0);
        let dark = ClearColor::linear(0.0, 0.0, 0.0, 0.0);
        for [x, y, w, h] in [
            [1, 1, 55, 37],
            [71, 55, 55, 37],
            [29, 13, 1, 57],
            [17, 71, 67, 1],
            [2, 2, 1, 1],
        ] {
            let area = RenderViewport::new(x, y, w, h)?;
            let mut draw = |policy, clear, registration| -> Result<_> {
                gpu.set_color_post_process(Some(policy));
                let image = gpu.render_and_capture_rgba8(clear, |frame| {
                    frame
                        .with_viewport(parent, |p| {
                            if matches!(registration, Parent) {
                                p.add_fxaa_region(area).unwrap();
                            }
                            p.with_viewport(area, |child| {
                                scene.sprites(child, false);
                                if matches!(registration, Child) {
                                    child.add_fxaa_view().unwrap();
                                }
                            })
                            .unwrap();
                        })
                        .unwrap();
                })?;
                Ok(image)
            };
            let baseline = draw(BASE, bright, WholeFrame)?;
            let first = draw(FILTER, bright, Child)?;
            assert!(first == draw(FILTER, bright, Parent)?);
            let second = draw(FILTER, dark, Parent)?;
            assert_eq!(
                delta(&first, area, &second, [x, y]),
                0,
                "{backend:?} {area:?}"
            );
            assert!(alpha_matches(&first, &baseline));
            for rect in [
                RenderViewport::new(0, 0, 127, y)?,
                RenderViewport::new(0, y + h, 127, 93 - y - h)?,
                RenderViewport::new(0, y, x, h)?,
                RenderViewport::new(x + w, y, 127 - x - w, h)?,
            ] {
                assert_eq!(delta(&first, rect, &baseline, [rect.x(), rect.y()]), 0);
            }
            if w > 1 && h > 1 {
                let global = draw(FILTER, bright, WholeFrame)?;
                let other = draw(FILTER, dark, WholeFrame)?;
                assert!(delta(&global, area, &other, [x, y]) > 0);
                assert!(delta(&first, area, &baseline, [x, y]) > 0);
            }
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn disabled_and_detached_targets_reject_regions() -> Result<()> {
    for backend in BACKENDS {
        let mut gpu = native(backend, [31, 17])?;
        for config in [
            None,
            Some(BASE),
            Some(BASE.with_bloom(BloomConfig::street_city())),
        ] {
            gpu.set_color_post_process(config);
            gpu.render_frame(BACKGROUND, |frame| {
                assert_eq!(frame.add_fxaa_view(), Err(FxaaError::Disabled));
            });
        }
        gpu.set_color_post_process(Some(FILTER));
        gpu.render_frame(BACKGROUND, |frame| {
            let color = frame
                .device()
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("detached FXAA test target"),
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
                    .with_render_target(target, |child| child.add_fxaa_view())
                    .unwrap(),
                Err(FxaaError::Disabled)
            );
            assert_eq!(frame.add_fxaa_view(), Ok(()));
        });
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn a_rejected_view_cannot_replace_the_four_valid_regions_or_leak_into_the_next_frame() -> Result<()>
{
    for backend in BACKENDS {
        let mut gpu = native(backend, [189, 71])?;
        let scene = Scene::new(&gpu);
        let areas = [0, 38, 76, 114].map(|x| RenderViewport::new(x, 0, 38, 71).unwrap());
        assert_eq!(areas.len(), MAX_FXAA_VIEWS);
        gpu.set_color_post_process(Some(FILTER));
        let mut draw = |invalid| {
            gpu.render_and_capture_rgba8(BACKGROUND, |frame| {
                scene.sprites(frame, false);
                for area in areas {
                    frame
                        .with_viewport(area, |child| child.add_fxaa_view().unwrap())
                        .unwrap();
                }
                if invalid {
                    let fifth = RenderViewport::new(152, 0, 37, 71).unwrap();
                    frame
                        .with_viewport(fifth, |view| {
                            assert_eq!(view.add_fxaa_view(), Err(FxaaError::TooManyViews));
                            assert!(matches!(
                                view.add_fxaa_region(areas[0]),
                                Err(FxaaError::InvalidViewport(
                                    RenderViewportError::OutsideParent { .. }
                                ))
                            ));
                        })
                        .unwrap();
                    let beyond = RenderViewport::new(188, 0, 2, 1).unwrap();
                    assert!(matches!(
                        frame.add_fxaa_region(beyond),
                        Err(FxaaError::InvalidViewport(
                            RenderViewportError::OutsideSurface { .. }
                        ))
                    ));
                    assert_eq!(frame.add_fxaa_view(), Err(FxaaError::OverlappingViews));
                }
            })
        };
        let filtered = draw(true)?;
        assert!(filtered == draw(false)?);
        let global =
            gpu.render_and_capture_rgba8(BACKGROUND, |frame| scene.sprites(frame, false))?;
        let gap = RenderViewport::new(152, 0, 37, 71)?;
        assert!(delta(&filtered, gap, &global, [152, 0]) > 0);
        gpu.set_color_post_process(Some(BASE));
        let plain =
            gpu.render_and_capture_rgba8(BACKGROUND, |frame| scene.sprites(frame, false))?;
        assert_eq!(delta(&filtered, gap, &plain, [152, 0]), 0);
        for rect in areas {
            assert!(delta(&filtered, rect, &plain, [rect.x(), rect.y()]) > 0);
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn fxaa_and_bloom_have_independent_regions_after_lut_and_keep_alpha() -> Result<()> {
    for backend in BACKENDS {
        let size = [367, 159];
        let mut gpu = native(backend, size)?;
        let scene = Scene::new(&gpu);
        let [left, right] = split(size)?;
        let stripe = RenderViewport::new(67, 16, 200, 125)?;
        let table = CookedColorLut::bake(17, |[r, g, b]| [b, 1.0 - g, r])?;
        let lut = gpu.upload_color_lut(&table)?;
        let bloom = BloomConfig::new(1.0, 0.1, 0.17)?.with_threshold_mode(
            BloomThresholdMode::Adaptive {
                multiplier: 3.0,
                maximum: 4.0,
            },
        )?;
        let mut draw = |enable_bloom, region: Option<RenderViewport>, preserve| {
            let mut policy = BASE.with_alpha_preservation(preserve);
            if enable_bloom {
                policy = policy.with_bloom(bloom);
            }
            if region.is_some() {
                policy = policy.with_fxaa(FxaaConfig::new(FxaaQuality::High));
            }
            gpu.set_color_post_process(Some(policy));
            gpu.render_and_capture_rgba8(BACKGROUND, |frame| {
                frame
                    .with_viewport(left, |v| {
                        scene.beams(v);
                        if enable_bloom {
                            v.add_bloom_view().unwrap();
                        }
                    })
                    .unwrap();
                frame
                    .with_viewport(right, |v| scene.sprites(v, false))
                    .unwrap();
                frame
                    .with_viewport(stripe, |v| v.set_view_color_lut(Some(&lut)).unwrap())
                    .unwrap();
                if let Some(area) = region {
                    frame
                        .with_viewport(area, |v| v.add_fxaa_view().unwrap())
                        .unwrap();
                }
            })
        };
        let plain = draw(false, None, true)?;
        let bloom_only = draw(true, None, true)?;
        let left_only = draw(true, Some(left), true)?;
        let right_only = draw(true, Some(right), true)?;
        let opaque = draw(true, Some(left), false)?;
        let start = [right.x(), 0];
        assert!(delta(&bloom_only, left, &plain, [0, 0]) > 5);
        assert_eq!(delta(&bloom_only, right, &plain, start), 0);
        assert!(delta(&left_only, left, &bloom_only, [0, 0]) > 1);
        assert_eq!(delta(&left_only, right, &plain, start), 0);
        assert!(delta(&right_only, right, &plain, start) > 1);
        assert_eq!(delta(&right_only, left, &bloom_only, [0, 0]), 0);
        assert!(alpha_matches(&left_only, &plain));
        assert!(alpha_matches(&right_only, &plain));
        assert!(plain.pixels().iter().skip(3).step_by(4).any(|&a| a == 0));
        for (src, dst) in left_only
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .zip(opaque.pixels().as_chunks::<4>().0)
        {
            assert_eq!(src[..3], dst[..3]);
            assert_eq!(dst[3], 255);
        }
    }
    Ok(())
}

fn expect_targets(gpu: &OffscreenRenderer, active: bool, draw_views: usize) -> Result<()> {
    gpu.with_raw_gpu(|device, _| {
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(5)),
        })?;
        let report = device
            .generate_allocator_report()
            .ok_or("Недоступен отчёт аллокатора")?;
        for (label, expected) in [
            ("yuyib FXAA tone-mapped colour", usize::from(active)),
            ("yuyib FXAA parameters", usize::from(active)),
            ("yuyib surface depth", 1 + draw_views),
        ] {
            let count = report
                .allocations
                .iter()
                .filter(|a| a.name == label)
                .count();
            assert_eq!(count, expected, "{label}");
        }
        Ok(())
    })
}

#[test]
#[ignore = "requires DX12 and Vulkan allocator reports"]
fn resizes_and_view_counts_reuse_one_target_and_release_it_on_disable() -> Result<()> {
    for backend in BACKENDS {
        let initial = [515, 129];
        let mut gpu = native(backend, initial)?;
        let scene = Scene::new(&gpu);
        let camera = [split(initial)?[0]];
        let original = capture(&mut gpu, &scene, FILTER, &camera, Pattern::Normal)?;
        expect_targets(&gpu, true, 2)?;
        for _ in 0..3 {
            for size @ [width, height] in [[1, 1], [3, 2], FULL, initial] {
                gpu.resize(width, height)?;
                if width == 1 {
                    gpu.render_frame(BACKGROUND, |frame| {
                        frame.add_fxaa_view().unwrap();
                        scene.sprites(frame, false);
                    });
                    expect_targets(&gpu, true, 0)?;
                    continue;
                }
                let views = split(size)?;
                let four = quarters(size)?;
                for regions in [&views[..], &four[..], &[], &views[..1]] {
                    record(&mut gpu, &scene, regions, Pattern::Normal)?;
                    expect_targets(&gpu, true, 2)?;
                }
            }
            assert!(gpu.resize(0, 1).is_err());
            assert_eq!(gpu.size(), initial);
            assert!(original == gpu.capture_rgba8()?);
        }
        for policy in [Some(BASE), None] {
            gpu.set_color_post_process(policy);
            gpu.render_frame(BACKGROUND, |_| {});
            expect_targets(&gpu, false, 2)?;
            assert!(original == capture(&mut gpu, &scene, FILTER, &camera, Pattern::Normal)?);
        }
    }
    Ok(())
}
