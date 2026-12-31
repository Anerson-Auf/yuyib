use super::{CLEAR, FULL, ODD, Result, Scene, capture, policies, quality, renderer};
use yuyib_render::{
    CapturedFrameRgba8, GpuTimingMode, OffscreenBackend, OffscreenRenderer, RenderViewport, wgpu,
};
use yuyib_render_3d::{Game3dSceneError, MeshRenderError};

fn quality_and_controls(gpu: &mut OffscreenRenderer) -> Result<()> {
    let mut scene = Scene::new()?;
    let [off, linear, bilateral] = policies()?;
    for [w, h] in [FULL, ODD] {
        gpu.resize(w, h)?;
        scene.renderer.set_ssao(off);
        let base = capture(gpu, &mut scene)?;
        scene.renderer.set_ssao(linear);
        let raw = capture(gpu, &mut scene)?;
        scene.renderer.set_ssao(bilateral);
        let filtered = capture(gpu, &mut scene)?;
        quality::compare(&base, &raw, &filtered)?;
        assert!(quality::compare(&base, &raw, &raw).is_err());
        assert!(quality::compare(&base, &raw, &base).is_err());

        // The rails are 0.15 units closer. A permissive cutoff should visibly
        // spread contact shadows onto them, despite the identical hardware z range.
        scene
            .renderer
            .set_ssao(Some(linear.unwrap().with_bilateral(0.8)?));
        let wide = capture(gpu, &mut scene)?;
        assert!(quality::compare(&base, &raw, &wide).is_err());
        scene
            .renderer
            .set_ssao(bilateral.map(|p| p.without_bilateral()));
        assert!(capture(gpu, &mut scene)? == raw);
    }
    Ok(())
}

fn compare_region(
    image: &CapturedFrameRgba8,
    view: RenderViewport,
    reference: &CapturedFrameRgba8,
) {
    assert_eq!(
        [view.width(), view.height()],
        [reference.width(), reference.height()]
    );
    for y in 0..view.height() {
        for x in 0..view.width() {
            let from = (y * view.width() + x) as usize * 4;
            let at = ((view.y() + y) * image.width() + view.x() + x) as usize * 4;
            let a = &image.pixels()[at..at + 4];
            let b = &reference.pixels()[from..from + 4];
            assert!(
                a.iter().zip(b).all(|(&p, &q)| p.abs_diff(q) <= 1),
                "Область {view:?}, пиксель {x}, {y}  {a:?} вместо {b:?}"
            );
        }
    }
}

fn scoped_views(gpu: &mut OffscreenRenderer) -> Result<()> {
    let mut scene = Scene::new()?;
    let [_, linear, bilateral] = policies()?;
    scene.renderer.set_ssao(bilateral);
    let [w, h] = [401, 245];
    gpu.resize(w, h)?;
    let first = *scene.renderer.camera_mut();
    let mut second = first;
    second.vertical_fov_radians = 1.48;
    second.near = 0.35;
    second.far = 12.0;
    let left = capture(gpu, &mut scene)?;
    *scene.renderer.camera_mut() = second;
    let right = capture(gpu, &mut scene)?;
    assert!(left != right);

    gpu.resize(845, 275)?;
    let parent = RenderViewport::new(4, 5, 830, 268)?;
    let a = RenderViewport::new(9, 11, w, h)?;
    let b = RenderViewport::new(423, 19, w, h)?;
    let clear = gpu.render_and_capture_rgba8(CLEAR, |_| {})?;
    for order in [[(a, first), (b, second)], [(b, second), (a, first)]] {
        let both = gpu.render_and_capture_rgba8(CLEAR, |frame| {
            frame
                .with_viewport(parent, |nested| {
                    for (view, camera) in order {
                        *scene.renderer.camera_mut() = camera;
                        nested
                            .with_viewport(view, |f| scene.draw(f))
                            .unwrap()
                            .unwrap();
                    }
                })
                .unwrap();
        })?;
        compare_region(&both, a, &left);
        compare_region(&both, b, &right);
        for y in 0..both.height() {
            for x in 0..both.width() {
                if [a, b]
                    .iter()
                    .any(|r| (r.x()..r.x() + w).contains(&x) && (r.y()..r.y() + h).contains(&y))
                {
                    continue;
                }
                let i = (y * both.width() + x) as usize * 4;
                assert_eq!(&both.pixels()[i..i + 4], &clear.pixels()[i..i + 4]);
            }
        }
    }

    // Reusing the depth attachment after all geometry disappears must not leave a ghost.
    scene.world = yuyib_ecs::prelude::World::new();
    let empty = gpu.render_and_capture_rgba8(CLEAR, |frame| {
        frame
            .with_viewport(a, |f| {
                scene.renderer.render(f, &mut scene.world, &scene.models)
            })
            .unwrap()
            .unwrap();
    })?;
    assert!(empty == clear);
    scene.renderer.set_ssao(linear);
    gpu.render_frame(CLEAR, |frame| {
        let err = frame
            .with_viewport(a, |f| {
                scene.renderer.render(f, &mut scene.world, &scene.models)
            })
            .unwrap();
        assert!(matches!(err, Err(Game3dSceneError::SsaoNeedsFullTarget)));
    });
    Ok(())
}

// Two full targets in one submission can have equal sizes but different clip planes.
// A shared queue write at offset zero would replace the first inverse projection.
fn shared_submission(gpu: &mut OffscreenRenderer) -> Result<()> {
    use wgpu::TextureUsages as Usage;
    use yuyib_render::{FrameRenderTarget, TextureReadbackFormat, read_texture_rgba8};

    let mut scene = Scene::new()?;
    let first = *scene.renderer.camera_mut();
    let mut second = first;
    second.near = 0.4;
    second.far = 10.0;
    let [width, height] = [512, 288];
    gpu.resize(width, height)?;
    let color_format = gpu.color_format();
    let depth_format = gpu.depth_format();
    let texture = |format, extra| {
        gpu.with_raw_gpu(|device, _| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("SSAO test target"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: Usage::RENDER_ATTACHMENT | extra,
                view_formats: &[],
            })
        })
    };
    let color = texture(color_format, Usage::COPY_SRC);
    let view = color.create_view(&wgpu::TextureViewDescriptor::default());
    let depth = texture(depth_format, Usage::TEXTURE_BINDING)
        .create_view(&wgpu::TextureViewDescriptor::default());
    let invalid =
        texture(depth_format, Usage::empty()).create_view(&wgpu::TextureViewDescriptor::default());
    let target =
        FrameRenderTarget::new(&view, &depth, [width, height], color_format, depth_format)?;
    let unbound =
        FrameRenderTarget::new(&view, &invalid, [width, height], color_format, depth_format)?;

    for policy in policies()?.into_iter().skip(1) {
        scene.renderer.set_ssao(policy);
        *scene.renderer.camera_mut() = first;
        let reference = capture(gpu, &mut scene)?;
        *scene.renderer.camera_mut() = second;
        let other = capture(gpu, &mut scene)?;
        let parent = gpu.render_and_capture_rgba8(CLEAR, |frame| {
            let failed = frame
                .with_render_target(unbound, |nested| {
                    scene
                        .renderer
                        .render(nested, &mut scene.world, &scene.models)
                })
                .unwrap();
            assert!(matches!(
                failed,
                Err(Game3dSceneError::SsaoNeedsSampleableDepth)
            ));
            *scene.renderer.camera_mut() = first;
            frame
                .with_render_target(target, |nested| {
                    nested.with_surface_pass(wgpu::LoadOp::Clear(CLEAR.into()), |_| {});
                    scene.draw(nested)
                })
                .unwrap()
                .unwrap();
            *scene.renderer.camera_mut() = second;
            scene.draw(frame).unwrap();
        })?;
        let pixels = gpu.with_raw_gpu(|device, queue| {
            read_texture_rgba8(
                device,
                queue,
                &color,
                width,
                height,
                TextureReadbackFormat::Rgba8,
            )
        })?;
        assert!(pixels == reference.pixels(), "Перезаписана первая проекция");
        assert!(parent == other, "Изменился внешний кадр");
    }
    Ok(())
}

fn view_limit(gpu: &mut OffscreenRenderer) -> Result<()> {
    let mut scene = Scene::new()?;
    scene.renderer.set_ssao(policies()?[2]);
    gpu.resize(160, 90)?;
    for _ in 0..2 {
        gpu.render_frame(CLEAR, |frame| {
            for x in [0, 0, 1, 2, 3, 4, 5, 6, 7, 0, 8] {
                let viewport = RenderViewport::new(x, 0, 144, 90).unwrap();
                let result = frame
                    .with_viewport(viewport, |f| {
                        scene.renderer.render(f, &mut scene.world, &scene.models)
                    })
                    .unwrap();
                if x < 8 {
                    result.unwrap();
                } else {
                    assert!(matches!(
                        result,
                        Err(Game3dSceneError::Camera(MeshRenderError::UniformRingFull {
                            uniform: "SSAO view",
                            capacity: 8,
                        }))
                    ));
                }
            }
        });
    }
    Ok(())
}

fn live(device: &wgpu::Device, expected: [usize; 3]) -> Result<u64> {
    device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: Some(std::time::Duration::from_secs(5)),
    })?;
    let report = device
        .generate_allocator_report()
        .ok_or("Недоступен отчёт аллокатора")?;
    let labels = ["yuyib SSAO ao", "yuyib SSAO scratch", "yuyib SSAO params"];
    let actual = labels.map(|label| {
        report
            .allocations
            .iter()
            .filter(|a| a.name == label)
            .count()
    });
    assert_eq!(actual, expected);
    Ok(report.total_allocated_bytes)
}

fn resize_and_release(gpu: &mut OffscreenRenderer) -> Result<()> {
    let device = gpu.with_raw_gpu(|device, _| device.clone());
    let mut scene = Scene::new()?;
    let [_, linear, bilateral] = policies()?;
    gpu.resize(FULL[0], FULL[1])?;
    scene.renderer.set_ssao(bilateral);
    let original = capture(gpu, &mut scene)?;
    let initial = live(&device, [1; 3])?;
    assert!(gpu.resize(0, 1).is_err());
    assert_eq!(gpu.size(), FULL);
    assert!(gpu.capture_rgba8()? == original);
    let mut peak = initial;
    for _ in 0..12 {
        for [w, h] in [[1, 1], [3, 2], ODD, FULL] {
            gpu.resize(w, h)?;
            let frame = capture(gpu, &mut scene)?;
            let bytes = live(&device, [1; 3])?;
            if [w, h] == FULL {
                assert!(frame == original);
                peak = peak.max(bytes);
                assert!(bytes <= initial + 65_536, "Рост {initial} -> {bytes}");
            }
        }
    }
    println!("12 циклов resize  исходно {initial} байт  пик при возврате {peak}");
    scene.renderer.set_ssao(linear);
    capture(gpu, &mut scene)?;
    live(&device, [1, 0, 1])?;
    scene.renderer.set_ssao(None);
    live(&device, [0; 3])?;
    scene.renderer.set_ssao(bilateral);
    capture(gpu, &mut scene)?;
    live(&device, [1; 3])?;
    drop(scene);
    live(&device, [0; 3])?;
    Ok(())
}

fn exercise(backend: OffscreenBackend) -> Result<()> {
    let mut gpu = renderer(backend, GpuTimingMode::Disabled)?;
    quality_and_controls(&mut gpu)?;
    scoped_views(&mut gpu)?;
    shared_submission(&mut gpu)?;
    view_limit(&mut gpu)?;
    resize_and_release(&mut gpu)
}

fn on_native_backends(check: fn(&mut OffscreenRenderer) -> Result<()>) -> Result<()> {
    for backend in [
        #[cfg(target_os = "windows")]
        OffscreenBackend::Dx12,
        OffscreenBackend::Vulkan,
    ] {
        let mut gpu = renderer(backend, GpuTimingMode::Disabled)?;
        check(&mut gpu)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires Vulkan and, on Windows, DX12"]
fn two_cameras_preserve_each_others_depth_and_colour() -> Result<()> {
    on_native_backends(super::views::check)
}

#[test]
#[ignore = "requires Vulkan and, on Windows, DX12"]
fn empty_pbr_preserves_2d_after_the_last_camera() -> Result<()> {
    on_native_backends(super::transition::check)
}

#[test]
#[ignore = "requires a Vulkan adapter with allocator reports"]
fn vulkan() -> Result<()> {
    exercise(OffscreenBackend::Vulkan)
}

#[cfg(target_os = "windows")]
#[test]
#[ignore = "requires a DX12 adapter with allocator reports"]
fn dx12() -> Result<()> {
    exercise(OffscreenBackend::Dx12)
}
