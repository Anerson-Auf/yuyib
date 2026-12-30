//! Чтение обоих слоёв Depth32Float через публичное представление карты теней.

use super::Result;
use yuyib_render::{OffscreenRenderer, wgpu};
use yuyib_render_3d::Game3dScene;

const COPY: &str = r"
@group(0) @binding(0) var shadow: texture_depth_2d_array;
@group(0) @binding(1) var<storage, read_write> values: array<f32>;

@compute @workgroup_size(8,8,1)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(shadow);
    if id.x >= size.x || id.y >= size.y { return; }
    let i = (id.z * size.y + id.y) * size.x + id.x;
    values[i] = textureLoad(shadow, vec2<i32>(id.xy), i32(id.z), 0);
}
";

pub(super) fn read(target: &OffscreenRenderer, scene: &Game3dScene) -> Result<Vec<f32>> {
    let shadow = scene.directional_shadow().ok_or("missing shadow map")?;
    let width = shadow.resolution();
    let layers = shadow.cascade_count();
    target.with_raw_gpu(|device, queue| {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("read each shadow layer"),
            source: wgpu::ShaderSource::Wgsl(COPY.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: None,
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let bytes = u64::from(width).pow(2) * u64::from(layers) * 4;
        let buffer = |usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: bytes,
                usage,
                mapped_at_creation: false,
            })
        };
        let data = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let output = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(shadow.depth_view()),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: data.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(width.div_ceil(8), width.div_ceil(8), layers);
        }
        encoder.copy_buffer_to_buffer(&data, 0, &output, 0, bytes);
        queue.submit(Some(encoder.finish()));
        let slice = output.slice(..);
        let (sender, receiver) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |result| {
            sender.send(result).unwrap()
        });
        device.poll(wgpu::PollType::wait_indefinitely())?;
        receiver.recv()??;
        let mapped = slice.get_mapped_range()?;
        let depths = mapped
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(f32::from_le_bytes)
            .collect::<Vec<_>>();
        assert!(depths.iter().all(|v| (0.0..=1.0).contains(v)));
        Ok(depths)
    })
}
