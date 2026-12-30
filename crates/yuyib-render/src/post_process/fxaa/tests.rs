use super::*;

#[test]
fn reservations_reject_intersections_without_replacing_prior_views() {
    let area = |x, y, w, h| RenderViewport::new(x, y, w, h).unwrap();
    let mut views = Vec::new();
    register(&mut views, area(2, 1, 7, 3)).unwrap();
    for invalid in [area(2, 1, 7, 3), area(8, 3, 1, 5), area(0, 0, 10, 10)] {
        assert_eq!(
            register(&mut views, invalid),
            Err(FxaaError::OverlappingViews)
        );
        assert_eq!(views, [area(2, 1, 7, 3)]);
    }
    for adjacent in [area(9, 1, 1, 3), area(2, 4, 8, 1), area(0, 0, 2, 1)] {
        register(&mut views, adjacent).unwrap();
    }
    assert_eq!(views.len(), MAX_FXAA_VIEWS);
    let original = views.clone();
    assert_eq!(
        register(&mut views, area(0, 5, 1, 1)),
        Err(FxaaError::TooManyViews)
    );
    assert_eq!(views, original);
}

#[test]
fn uniform_keeps_quality_and_counts_only_active_inclusive_bounds() {
    let mut params = [0xAA; PARAM_BYTES];
    let mut views = Vec::new();
    for (x, y, w, h) in [
        (7, 3, 1, 1),
        (12, 8, 5, 7),
        (0, 0, 2, 3),
        (u32::MAX - 1, 1, 1, 1),
    ] {
        register(&mut views, RenderViewport::new(x, y, w, h).unwrap()).unwrap();
    }
    let bytes = pack_views(&mut params, &views);
    assert_eq!(bytes.len(), 80);
    assert_eq!(bytes[..12], [0xAA; 12]);
    let words: Vec<_> = bytes[12..]
        .as_chunks::<4>()
        .0
        .iter()
        .copied()
        .map(u32::from_ne_bytes)
        .collect();
    assert_eq!(
        words,
        [
            4,
            7,
            3,
            7,
            3,
            12,
            8,
            16,
            14,
            0,
            0,
            1,
            2,
            u32::MAX - 1,
            1,
            u32::MAX - 1,
            1
        ]
    );
    let reset = pack_views(&mut params, &[]);
    assert_eq!(reset.len(), 16);
    assert_eq!(reset[12..], [0; 4]);
}

// Fill R and G with all 256 display codes before the presentation resolve.
// Include transparent RGB to catch accidental premultiplication or alpha filtering.
fn gradient(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("FXAA display ramp"),
        source: wgpu::ShaderSource::Wgsl(
            r"
@vertex
fn vertex(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let pos = array<vec2f, 3>(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return vec4f(pos[i], 0, 1);
}
@fragment
fn ramp(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    let value = f32(u32(pos.x) % 256u) / 255.0;
    let c = vec3f(value, 1.0 - value, f32(u32(pos.x) % 2u));
    let linear = select(c / 12.92, pow((c + 0.055) / 1.055, vec3f(2.4)), c > vec3f(0.04045));
    return vec4f(select(c, linear, pos.y > 1.0), value);
}
"
            .into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("FXAA display ramp"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vertex"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("ramp"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[Some(crate::HDR_SCENE_FORMAT.into())],
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    })
}

#[test]
#[ignore = "requires DX12 and Vulkan"]
fn outside_pixels_round_trip_all_display_codes_on_linear_and_srgb_targets()
-> Result<(), Box<dyn Error>> {
    use crate::{
        ColorPostProcess, FxaaConfig, GpuTimingMode, OffscreenBackend, OffscreenRenderer,
        TextureReadbackFormat, ToneMapping, post_process::PostProcessState, read_texture_rgba8,
    };
    use wgpu::TextureFormat::{Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb};
    let policy =
        ColorPostProcess::new(0.0, ToneMapping::LinearClamp)?.with_alpha_preservation(true);
    for backend in [OffscreenBackend::Dx12, OffscreenBackend::Vulkan] {
        let gpu = pollster::block_on(OffscreenRenderer::new_async_with_backend(
            257,
            2,
            GpuTimingMode::Disabled,
            backend,
        ))?;
        let (device, queue) = gpu.with_raw_gpu(|d, q| (d.clone(), q.clone()));
        let pipeline = gradient(&device);
        for format in [Bgra8Unorm, Bgra8UnormSrgb, Rgba8Unorm, Rgba8UnormSrgb] {
            let target = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("FXAA test surface"),
                size: wgpu::Extent3d {
                    width: 257,
                    height: 2,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            });
            let output = target.create_view(&wgpu::TextureViewDescriptor::default());
            let mut state = PostProcessState::default();
            let mut draw = |config| -> Result<Vec<u8>, Box<dyn Error>> {
                state.configure(Some(config));
                let mut encoder =
                    device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                let (scene, masks) = state.prepare(&device, [257, 2], format, &output);
                if config.fxaa().is_some() {
                    register(
                        &mut masks.unwrap().fxaa_views,
                        RenderViewport::new(256, 0, 1, 2)?,
                    )?;
                }
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("display ramp source"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: scene,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        ..Default::default()
                    });
                    pass.set_pipeline(&pipeline);
                    pass.draw(0..3, 0..1);
                }
                state.resolve(&mut encoder, &device, &queue, &output);
                queue.submit([encoder.finish()]);
                Ok(read_texture_rgba8(
                    &device,
                    &queue,
                    &target,
                    257,
                    2,
                    TextureReadbackFormat::from_texture_format(format).unwrap(),
                )?)
            };
            let reference = draw(policy)?;
            let scoped = draw(policy.with_fxaa(FxaaConfig::street_city()))?;
            for y in 0..2 {
                for code in 0_u8..=255 {
                    let i = y * 257 + usize::from(code);
                    let expected = reference.as_chunks::<4>().0[i];
                    let actual = scoped.as_chunks::<4>().0[i];
                    assert_eq!(actual, expected, "{backend:?} {format:?} {i}");
                    assert_eq!(actual[3], code);
                    if (y == 1) == format.is_srgb() {
                        assert_eq!(actual[..2], [code, 255 - code]);
                    }
                }
            }
        }
    }
    Ok(())
}
