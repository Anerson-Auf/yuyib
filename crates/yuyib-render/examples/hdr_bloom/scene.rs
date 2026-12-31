//! Sharp, constant radiance rectangles with no filtering or blending.

use yuyib_render::{OffscreenRenderer, RenderFrame, wgpu};

pub(super) fn pipeline(gpu: &OffscreenRenderer) -> wgpu::RenderPipeline {
    gpu.with_raw_gpu(|device, _| {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("emissive test rectangles"),
            source: wgpu::ShaderSource::Wgsl(
                r"
struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) radiance: f32,
}
@vertex
fn vertex(@builtin(vertex_index) i: u32, @builtin(instance_index) code: u32) -> Vertex {
    let v = array<vec2f, 3>(vec2f(-1,-1), vec2f(3,-1), vec2f(-1,3));
    return Vertex(vec4f(v[i], 0, 1), f32(code) / 256.0);
}
@fragment
fn fragment(v: Vertex) -> @location(0) vec4f {
    return vec4f(vec3f(v.radiance), 0.5);
}
"
                .into(),
            ),
        });
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("emissive rectangles"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(gpu.color_target_format().into())],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        })
    })
}

pub(super) fn paint(
    frame: &mut RenderFrame<'_>,
    pipeline: &wgpu::RenderPipeline,
    [x, y, width, height]: [u32; 4],
    radiance_256: u32,
) {
    let region = frame.viewport();
    assert!(x + width <= region.width() && y + height <= region.height());
    frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
        pass.set_pipeline(pipeline);
        pass.set_scissor_rect(region.x() + x, region.y() + y, width, height);
        pass.draw(0..3, radiance_256..radiance_256 + 1);
    });
}

// Square in the centre or touching the right edge. All radiances are
// multiples of 1/256 and exactly representable in the tested range.
#[derive(Clone, Copy)]
pub(super) struct Patch {
    pub background: u32,
    pub source: u32,
    pub edge: bool,
}

impl Patch {
    pub const fn center(background: u32, source: u32) -> Self {
        Self {
            background,
            source,
            edge: false,
        }
    }

    pub const fn rect(self, width: u32, height: u32) -> [u32; 4] {
        let w = if width < 16 { width } else { 16 };
        let h = if height < 16 { height } else { 16 };
        let x = if self.edge {
            width - w
        } else {
            (width - w) / 2
        };
        [x, (height - h) / 2, w, h]
    }

    pub fn draw(self, frame: &mut RenderFrame<'_>, pipeline: &wgpu::RenderPipeline) {
        let [w, h] = frame.draw_size();
        paint(frame, pipeline, [0, 0, w, h], self.background);
        paint(frame, pipeline, self.rect(w, h), self.source);
    }
}
