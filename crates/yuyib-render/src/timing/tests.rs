use std::{error::Error, time::Instant};

use crate::{
    ClearColor, GraphPassDescriptor, OffscreenRenderer, OffscreenRendererInitError, RenderGraph,
    RenderViewport,
};

use super::*;

#[test]
fn encoder_queries_require_both_features_and_a_valid_period() {
    let hw = DeviceType::DiscreteGpu;
    let both = timestamp_features();
    let mode = GpuTimingMode::Frame;
    assert_eq!(
        unsupported(DeviceType::Cpu, both),
        Some(GpuTimingUnavailable::SoftwareAdapter)
    );
    assert_eq!(
        unsupported(hw, Features::empty()),
        Some(GpuTimingUnavailable::MissingTimestampQuery)
    );
    assert_eq!(
        unsupported(hw, Features::TIMESTAMP_QUERY_INSIDE_ENCODERS),
        Some(GpuTimingUnavailable::MissingTimestampQuery)
    );
    assert_eq!(
        unsupported(hw, Features::TIMESTAMP_QUERY),
        Some(GpuTimingUnavailable::MissingEncoderTimestamps)
    );
    assert_eq!(unsupported(hw, both), None);
    assert_eq!(
        timing_status(GpuTimingMode::Disabled, None, both, 1.0),
        GpuTimingStatus::Disabled
    );
    assert_eq!(
        timing_status(mode, None, Features::TIMESTAMP_QUERY, 1.0),
        GpuTimingStatus::Unavailable(GpuTimingUnavailable::DeviceFeaturesMissing),
    );
    for period in [0.0, -1.0, f32::NAN, f32::INFINITY] {
        assert_eq!(
            timing_status(mode, None, both, period),
            GpuTimingStatus::Unavailable(GpuTimingUnavailable::InvalidTimestampPeriod),
        );
    }
    let rejected = GpuTimingUnavailable::DeviceRequestRejected;
    assert_eq!(
        timing_status(mode, Some(rejected), Features::empty(), 0.0),
        GpuTimingStatus::Unavailable(rejected),
    );
    assert_eq!(
        timing_status(mode, None, both, 2.5),
        GpuTimingStatus::Active {
            mode,
            period_ns: 2.5
        }
    );
}

fn words(values: &[u64]) -> Vec<u8> {
    values.iter().flat_map(|w| w.to_le_bytes()).collect()
}

#[test]
fn subtracts_integer_ticks_before_conversion_and_rejects_bad_pairs() {
    let id = RenderDeviceId::allocate();
    let mut frame = Frame {
        serial: 7,
        size: [1920, 1080],
        passes: Vec::new(),
        omitted: 0,
    };
    let bytes = words(&[u64::MAX - 4, u64::MAX]);
    let sample = frame.decode(&bytes, 2.5, id).expect("high absolute clock");
    assert_eq!(sample.elapsed_ticks, 4);
    assert_eq!(sample.gpu_duration, Duration::from_nanos(10));
    assert_eq!(
        frame.decode(&bytes[..15], 2.5, id),
        Err(GpuTimingError::TruncatedReadback(7))
    );
    for (ticks, period, issue) in [
        ([u64::MAX, 1], 1.0, GpuTimestampError::Reversed),
        ([1, 1], 1.0, GpuTimestampError::BelowResolution),
        ([0, 1], 0.1, GpuTimestampError::BelowResolution),
        ([0, u64::MAX], f32::MAX, GpuTimestampError::Overflow),
    ] {
        assert_eq!(
            frame.decode(&words(&ticks), period, id),
            Err(GpuTimingError::InvalidTimestamps(7, issue))
        );
    }
    let pass = RenderGraph::new()
        .add_infallible_pass(
            GraphPassDescriptor::new("zero", RenderPhase::World2d),
            |_| {},
        )
        .expect("graph pass");
    frame.passes.push(Pass {
        graph_index: 0,
        id: pass,
        phase: RenderPhase::World2d,
        succeeded: true,
    });
    assert_eq!(
        frame.decode(&bytes, 1.0, id),
        Err(GpuTimingError::TruncatedReadback(7))
    );
    let sample = frame
        .decode(&words(&[10, 14, 12, 12]), 1.0, id)
        .expect("valid outer pair");
    assert_eq!(sample.gpu_duration, Duration::from_nanos(4));
    assert_eq!(
        sample.passes[0].gpu_duration,
        Err(GpuTimestampError::BelowResolution)
    );
}

fn timed(mode: GpuTimingMode) -> Result<OffscreenRenderer, Box<dyn Error>> {
    let gpu = OffscreenRenderer::new_with_gpu_timings(512, 288, mode)?;
    let status = gpu.gpu_timing_stats().status;
    let GpuTimingStatus::Active {
        mode: actual,
        period_ns,
    } = status
    else {
        return Err(format!("hardware timestamp support required, got {status:?}").into());
    };
    assert_eq!(actual, mode);
    gpu.with_raw_gpu(|device, queue| {
        assert!(device.features().contains(timestamp_features()));
        assert_eq!(period_ns, queue.get_timestamp_period());
    });
    Ok(gpu)
}

// Fast clears alone can fit in one hardware tick. A shared buffer keeps these
// lifecycle tests independent of the adapter's clear optimizations.
fn transfer(gpu: &OffscreenRenderer) -> impl Fn(&mut RenderFrame<'_>) + use<> {
    let scratch = gpu.with_raw_gpu(|device, _| {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("timing test transfer"),
            size: 8 * 1024 * 1024,
            usage: BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    });
    move |frame| frame.encoder.clear_buffer(&scratch, 0, None)
}

fn next_sample(gpu: &mut OffscreenRenderer) -> Result<GpuFrameTiming, Box<dyn Error>> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(sample) = gpu.poll_gpu_timing()? {
            assert!(sample.elapsed_ticks > 0);
            assert!(!sample.gpu_duration.is_zero());
            return Ok(sample);
        }
        if Instant::now() >= deadline {
            return Err(format!("timed out draining {:?}", gpu.gpu_timing_stats()).into());
        }
        std::thread::yield_now();
    }
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn disabled_and_unsupported_paths_render_without_query_buffers() -> Result<(), Box<dyn Error>> {
    let mut gpu = OffscreenRenderer::new(8, 8)?;
    assert_eq!(gpu.gpu_timing_stats().status, GpuTimingStatus::Disabled);
    gpu.with_raw_gpu(|device, _| {
        assert!(!device.features().intersects(timestamp_features()));
        let status = timing_status(
            GpuTimingMode::Frame,
            Some(GpuTimingUnavailable::MissingEncoderTimestamps),
            device.features(),
            0.0,
        );
        let mut timer = GpuTimer::new(device, status);
        assert!(timer.slots.is_empty());
        assert_eq!(timer.poll(device, RenderDeviceId::allocate()), Ok(None));
    });
    let capture = gpu.render_and_capture_rgba8(ClearColor::linear(0.0, 1.0, 0.0, 1.0), |_| {})?;
    assert_eq!(&capture.pixels()[..4], &[0, 255, 0, 255]);
    assert!(gpu.poll_gpu_timing()?.is_none());
    assert_eq!(gpu.gpu_timing_stats().pending_frames, 0);
    Ok(())
}

#[test]
#[ignore = "requires Vulkan or DX12 hardware encoder timestamps"]
fn query_storage_is_fixed_and_abandoned_encoders_do_not_reserve_slots() -> Result<(), Box<dyn Error>>
{
    let gpu = timed(GpuTimingMode::Frame)?;
    gpu.with_raw_gpu(|device, queue| {
        for (mode, count, total) in [
            (GpuTimingMode::Frame, 2, 128),
            (GpuTimingMode::FrameAndGraph, 34, 2176),
        ] {
            let status = timing_status(mode, None, device.features(), queue.get_timestamp_period());
            let mut timer = GpuTimer::new(device, status);
            assert_eq!(timer.slots.len(), GPU_TIMING_SLOTS);
            let first = timer.slots[0].readback.clone();
            for serial in 1..=16 {
                let mut encoder = device.create_command_encoder(&Default::default());
                let _ = timer.begin(&mut encoder, serial, [512, 288]);
                timer.reset();
                assert_eq!(timer.stats().pending_frames, 0);
                assert_eq!(timer.slots[0].readback, first);
            }
            let mut bytes = 0;
            for slot in &timer.slots {
                assert_eq!(slot.queries.count(), count);
                assert!(matches!(slot.queries.ty(), wgpu::QueryType::Timestamp));
                bytes += slot.readback.size() + slot.resolve.size();
            }
            assert_eq!(bytes, total);
        }
    });
    Ok(())
}

#[test]
#[ignore = "requires Vulkan or DX12 hardware encoder timestamps"]
fn nested_graph_ids_stay_distinct_during_real_hdr_resolve() -> Result<(), Box<dyn Error>> {
    let mut gpu = timed(GpuTimingMode::FrameAndGraph)?;
    let config = crate::ColorPostProcess::filmic();
    let mut post = gpu.with_raw_gpu(|device, _| {
        crate::post_process::PostProcessResources::new(
            device,
            512,
            288,
            gpu.color_format(),
            config.bloom(),
            config.fxaa(),
        )
    });
    let mut inner = RenderGraph::new();
    let inner_id = inner.add_infallible_pass(
        GraphPassDescriptor::new("HDR resolve", RenderPhase::PostProcess),
        move |frame| {
            frame.with_color_only_pass(
                post.hdr_view(),
                wgpu::LoadOp::Clear(wgpu::Color::RED),
                |_| {},
            );
            post.resolve(
                frame.encoder,
                frame.device,
                frame.queue,
                frame.surface_view,
                config,
                &crate::post_process::FrameEffects::default(),
            );
        },
    )?;
    let mut outer = RenderGraph::new();
    let outer_id = outer.add_infallible_pass(
        GraphPassDescriptor::new("target", RenderPhase::PostProcess),
        move |frame| {
            let color = frame.surface_view.clone();
            let depth = frame.depth_view.clone();
            let target = crate::FrameRenderTarget::new(
                &color,
                &depth,
                frame.surface_size(),
                frame.surface_format(),
                frame.depth_format(),
            )
            .expect("matching attachments");
            frame
                .with_render_target(target, |child| inner.execute(child))
                .expect("valid target")
                .expect("nested graph");
        },
    )?;
    assert_eq!(outer_id, inner_id);
    let capture = gpu.render_and_capture_rgba8(ClearColor::default(), |frame| {
        outer.execute(frame).expect("first graph");
        outer.execute(frame).expect("second graph");
    })?;
    let sample = next_sample(&mut gpu)?;
    assert_eq!(sample.passes.len(), 4);
    for (index, pass) in sample.passes.iter().enumerate() {
        assert_eq!(pass.graph_index, index as u64);
        assert_eq!(pass.pass, outer_id);
        assert_eq!(pass.phase, RenderPhase::PostProcess);
        assert!(pass.succeeded);
    }
    let pixel = &capture.pixels()[..4];
    assert!(
        pixel[0] > 170 && pixel[1] < 5 && pixel[2] < 5 && pixel[3] == 255,
        "{pixel:?}"
    );
    Ok(())
}

#[cfg(target_os = "windows")]
#[test]
#[ignore = "requires a Windows DX12 adapter with encoder timestamps"]
fn windows_dx12_queries_and_pixels_come_from_the_same_device() -> Result<(), Box<dyn Error>> {
    let mut gpu = pollster::block_on(OffscreenRenderer::new_async_with_backend(
        512,
        288,
        GpuTimingMode::FrameAndGraph,
        crate::OffscreenBackend::Dx12,
    ))?;
    let info = gpu.with_raw_gpu(|device, _| device.adapter_info());
    assert_eq!(info.backend, wgpu::Backend::Dx12);
    let status = gpu.gpu_timing_stats().status;
    assert!(
        matches!(status, GpuTimingStatus::Active { .. }),
        "{status:?}"
    );
    let mut graph = RenderGraph::new();
    let pass = graph.add_infallible_pass(
        GraphPassDescriptor::new("transfer", RenderPhase::AssetUpload),
        transfer(&gpu),
    )?;
    let mut captured_device = None;
    let capture =
        gpu.render_and_capture_rgba8(ClearColor::linear(0.0, 1.0, 0.0, 1.0), |frame| {
            captured_device = Some(frame.device_id());
            graph.execute(frame).expect("DX12 graph");
        })?;
    let sample = next_sample(&mut gpu)?;
    assert_eq!(captured_device, Some(sample.device_id));
    assert_eq!(sample.passes.len(), 1);
    assert_eq!(sample.passes[0].pass, pass);
    assert!(sample.passes[0].gpu_duration.is_ok());
    assert_eq!(&capture.pixels()[..4], &[0, 255, 0, 255]);
    println!(
        "{} {:?} {status:?} ticks={}",
        info.name, info.backend, sample.elapsed_ticks
    );
    Ok(())
}

#[test]
#[ignore = "requires Vulkan or DX12 hardware encoder timestamps"]
fn invalid_pair_releases_its_slot_and_cancelled_map_disables_only_measurement()
-> Result<(), Box<dyn Error>> {
    let mut gpu = timed(GpuTimingMode::Frame)?;
    let status = gpu.gpu_timing_stats().status;
    gpu.with_raw_gpu(|device, queue| {
        let id = RenderDeviceId::allocate();
        let mut timer = GpuTimer::new(device, status);
        // Inject known words through a real WGPU mapping. This makes the
        // zero-tick case reproducible even on a high-resolution counter.
        for (serial, pair) in [(1, [9, 9]), (2, [10, 100_010]), (3, [0, 0])] {
            let slot = &mut timer.slots[timer.oldest];
            slot.frame.serial = serial;
            queue.write_buffer(&slot.readback, 0, &words(&pair));
            queue.submit([]);
            slot.map_readback(16);
            timer.stats.pending_frames = 1;
            if serial == 3 {
                slot.readback.unmap();
            }
            let deadline = Instant::now() + Duration::from_secs(10);
            let result = loop {
                match timer.poll(device, id) {
                    Ok(None) => {
                        assert!(Instant::now() < deadline);
                        std::thread::yield_now();
                    }
                    value => break value,
                }
            };
            assert_eq!(timer.stats().pending_frames, 0);
            match serial {
                1 => assert_eq!(
                    result,
                    Err(GpuTimingError::InvalidTimestamps(
                        1,
                        GpuTimestampError::BelowResolution
                    ))
                ),
                2 => assert_eq!(
                    result
                        .expect("valid interval")
                        .expect("sample")
                        .elapsed_ticks,
                    100_000
                ),
                _ => assert_eq!(result, Err(GpuTimingError::MapFailed(3))),
            }
        }
        assert_eq!(timer.stats().invalid_frames, 1);
        assert!(timer.slots.is_empty());
        assert_eq!(
            timer.stats().status,
            GpuTimingStatus::Failed(GpuTimingError::MapFailed(3))
        );
        timer.reset();
        assert_eq!(timer.poll(device, id), Ok(None));
        let mut encoder = device.create_command_encoder(&Default::default());
        let recording = timer.begin(&mut encoder, 4, [512, 288]);
        assert!(recording.slot.is_none());
        recording.submit(encoder, queue);
    });
    let capture = gpu.render_and_capture_rgba8(ClearColor::linear(1.0, 0.0, 0.0, 1.0), |_| {})?;
    assert_eq!(&capture.pixels()[..4], &[255, 0, 0, 255]);
    Ok(())
}

#[test]
#[ignore = "requires Vulkan or DX12 hardware encoder timestamps"]
fn resize_and_reset_retire_old_mappings_and_keep_device_identity() -> Result<(), Box<dyn Error>> {
    let mut gpu = timed(GpuTimingMode::Frame)?;
    let work = transfer(&gpu);
    let mut device = None;
    gpu.render_frame(ClearColor::default(), |frame| {
        device = Some(frame.device_id());
        work(frame);
    });
    gpu.resize(512, 288)?;
    assert!(matches!(
        gpu.resize(0, 100),
        Err(OffscreenRendererInitError::EmptyDimensions { .. })
    ));
    assert_eq!(gpu.size(), [512, 288]);
    assert_eq!(next_sample(&mut gpu)?.frame_serial, 1);

    gpu.render_frame(ClearColor::default(), |_| {});
    gpu.resize(256, 96)?;
    gpu.render_frame(ClearColor::default(), |_| {});
    gpu.reset_gpu_timings();
    gpu.reset_gpu_timings();
    gpu.render_frame(ClearColor::default(), |_| {});
    gpu.resize(320, 180)?;
    let capture = gpu.render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 1.0, 1.0), &work)?;
    assert_eq!((capture.width(), capture.height()), (320, 180));
    assert_eq!(&capture.pixels()[..4], &[0, 0, 255, 255]);
    assert_eq!(gpu.gpu_timing_stats().pending_frames, GPU_TIMING_SLOTS);
    let sample = next_sample(&mut gpu)?;
    assert_eq!(Some(sample.device_id), device);
    assert_eq!(sample.size, [320, 180]);
    assert_eq!(sample.frame_serial, 5);
    assert!(gpu.poll_gpu_timing()?.is_none());

    for _ in 0..=GPU_TIMING_SLOTS {
        gpu.render_frame(ClearColor::default(), |_| {});
    }
    assert_eq!(gpu.gpu_timing_stats().skipped_frames, 1);
    gpu.reset_gpu_timings();
    assert_eq!(gpu.gpu_timing_stats().skipped_frames, 0);
    let deadline = Instant::now() + Duration::from_secs(10);
    while gpu.gpu_timing_stats().pending_frames != 0 {
        assert!(gpu.poll_gpu_timing()?.is_none());
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    gpu.render_frame(ClearColor::default(), work);
    assert_eq!(
        next_sample(&mut gpu)?.frame_serial,
        7 + GPU_TIMING_SLOTS as u64
    );
    Ok(())
}

#[test]
#[ignore = "requires Vulkan or DX12 hardware encoder timestamps"]
fn graph_phase_order_nested_viewport_and_query_overflow_preserve_rendering()
-> Result<(), Box<dyn Error>> {
    let mut gpu = timed(GpuTimingMode::FrameAndGraph)?;
    let mut graph = RenderGraph::new();
    let world = graph.add_infallible_pass(
        GraphPassDescriptor::new("world", RenderPhase::World2d),
        |frame| {
            frame.with_surface_pass(wgpu::LoadOp::Load, |_| {});
        },
    )?;
    let opaque = graph.add_infallible_pass(
        GraphPassDescriptor::new("opaque", RenderPhase::Opaque3d),
        |frame| {
            frame.with_surface_pass_with_depth(
                wgpu::LoadOp::Load,
                wgpu::LoadOp::Clear(1.0),
                |_| {},
            );
        },
    )?;
    for index in 0..MAX_GPU_TIMED_PASSES {
        graph.add_infallible_pass(
            GraphPassDescriptor::new(format!("tail-{index}"), RenderPhase::NativeUi),
            move |frame| {
                let color = if index + 1 == MAX_GPU_TIMED_PASSES {
                    wgpu::Color::GREEN
                } else {
                    wgpu::Color::BLACK
                };
                frame.with_surface_pass(wgpu::LoadOp::Clear(color), |_| {});
            },
        )?;
    }
    let viewport = RenderViewport::new(0, 0, 100, 80)?;
    let work = transfer(&gpu);
    let capture = gpu.render_and_capture_rgba8(ClearColor::default(), |frame| {
        work(frame);
        let cpu = frame
            .with_viewport(viewport, |sub| graph.execute(sub))
            .expect("nested viewport")
            .expect("graph recording");
        assert_eq!(cpu.timings.len(), MAX_GPU_TIMED_PASSES + 2);
        assert_eq!(cpu.timings[0].pass, opaque);
        assert_eq!(cpu.timings[1].pass, world);
    })?;
    assert_eq!(&capture.pixels()[..4], &[0, 255, 0, 255]);
    let sample = next_sample(&mut gpu)?;
    assert_eq!(sample.size, [512, 288]);
    assert_eq!(sample.passes.len(), MAX_GPU_TIMED_PASSES);
    assert_eq!(sample.omitted_passes, 2);
    assert_eq!(sample.passes[0].pass, opaque);
    assert_eq!(sample.passes[0].phase, RenderPhase::Opaque3d);
    assert_eq!(sample.passes[1].pass, world);
    assert!(sample.passes.iter().all(|pass| pass.succeeded));
    Ok(())
}

#[test]
#[ignore = "requires Vulkan or DX12 hardware encoder timestamps"]
fn failed_graph_pass_closes_its_gpu_interval_and_preserves_cpu_error() -> Result<(), Box<dyn Error>>
{
    let mut gpu = timed(GpuTimingMode::FrameAndGraph)?;
    let mut graph = RenderGraph::new();
    let id = graph.add_pass(
        GraphPassDescriptor::new("reject", RenderPhase::World2d),
        |frame| {
            frame.with_surface_pass(wgpu::LoadOp::Clear(wgpu::Color::RED), |_| {});
            Err(std::io::Error::other("rejected pass"))
        },
    )?;
    graph.add_infallible_pass(
        GraphPassDescriptor::new("later", RenderPhase::PostProcess),
        |_| {
            panic!("later callback must not run");
        },
    )?;
    let work = transfer(&gpu);
    gpu.render_frame(ClearColor::default(), |frame| {
        work(frame);
        let error = graph.execute(frame).expect_err("failing callback");
        assert_eq!(error.pass, id);
        assert_eq!(error.label, "reject");
    });
    let sample = next_sample(&mut gpu)?;
    assert_eq!(sample.passes.len(), 1);
    assert_eq!(sample.passes[0].pass, id);
    assert!(!sample.passes[0].succeeded);
    Ok(())
}

#[test]
#[ignore = "requires Vulkan or DX12 hardware encoder timestamps"]
fn readback_ring_skips_only_measurements_and_reuses_slots_in_order() -> Result<(), Box<dyn Error>> {
    let mut gpu = timed(GpuTimingMode::Frame)?;
    let work = transfer(&gpu);
    assert!(gpu.poll_gpu_timing()?.is_none());
    let mut identities = Vec::new();
    for _ in 0..GPU_TIMING_SLOTS {
        gpu.render_frame(ClearColor::default(), |frame| {
            identities.push((frame.device_id(), frame.frame_serial()));
            work(frame);
        });
    }
    let capture = gpu.render_and_capture_rgba8(ClearColor::linear(1.0, 0.0, 0.0, 1.0), |_| {})?;
    assert_eq!(&capture.pixels()[..4], &[255, 0, 0, 255]);
    assert_eq!(gpu.gpu_timing_stats().pending_frames, GPU_TIMING_SLOTS);
    assert_eq!(gpu.gpu_timing_stats().skipped_frames, 1);
    for (device_id, serial) in identities {
        let timing = next_sample(&mut gpu)?;
        assert_eq!((timing.device_id, timing.frame_serial), (device_id, serial));
        assert_eq!(timing.size, [512, 288]);
        assert!(timing.passes.is_empty());
        gpu.render_frame(ClearColor::default(), &work);
    }
    for i in 0..GPU_TIMING_SLOTS {
        let sample = next_sample(&mut gpu)?;
        assert_eq!(sample.frame_serial, (GPU_TIMING_SLOTS + 2 + i) as u64);
    }
    assert!(gpu.poll_gpu_timing()?.is_none());
    assert_eq!(gpu.gpu_timing_stats().pending_frames, 0);
    Ok(())
}
