//! Screen-space lighting of an already composited 2D world.

use std::{error::Error, fmt, mem::size_of};

use bytemuck::{Pod, Zeroable};
use yuyib_render::{RenderFrame, RenderViewport, wgpu};

use crate::{Camera2d, FrameDevice2d, SpriteClipRect2d, SpriteRenderError};

mod cone;
pub use cone::LightCone2d;
mod query;
pub use query::ShadowQuery2d;

#[cfg(test)]
mod tests;

// Match the mask width, uniform array length and grid spacing in lighting.wgsl.
const MAX_LIGHTS: usize = 128;
const CELL: u32 = 32;
const MAX_CELLS: u64 = 65_536;
const MAX_PASSES: usize = 16;

/// A radial light. At half radius its contribution is half the centre colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointLight2d {
    /// World-space centre.
    pub position: [f32; 2],
    /// Positive reach in world units.
    pub radius: f32,
    /// Linear RGB contribution at the centre, each channel in `0..=1`.
    pub color: [f32; 3],
}

impl PointLight2d {
    /// Creates a light. The renderer validates all inputs together before drawing.
    #[must_use]
    pub const fn new(position: [f32; 2], radius: f32, color: [f32; 3]) -> Self {
        Self {
            position,
            radius,
            color,
        }
    }
}

/// A closed, opaque world-space obstacle. A light on or inside it is blocked.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShadowRect2d {
    /// World-space top-left corner, as in a tile collision rectangle.
    pub origin: [f32; 2],
    /// Positive width and height in world units.
    pub size: [f32; 2],
}

impl ShadowRect2d {
    /// Creates a wall from a solid tile or a rectangular run of tiles.
    #[must_use]
    pub const fn new(origin: [f32; 2], size: [f32; 2]) -> Self {
        Self { origin, size }
    }
}

/// Per-call work limits. Values above [`Self::MAX`] do not raise the hard limits.
/// Exceeding any budget rejects the whole pass before GPU uploads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct LightingBudget2d {
    /// Submitted lights, including invisible ones.
    pub max_lights: usize,
    /// Submitted rectangles, including distant ones.
    pub max_occluders: usize,
    /// Total rectangle references across visible lights.
    pub max_shadow_pairs: usize,
    /// Clip pixels plus one test per light and potential blocker per covered cell pixel.
    pub max_pixel_tests: u64,
}

impl LightingBudget2d {
    /// Hard ceilings on CPU traversal, shadow data and fragment work.
    pub const MAX: Self = Self {
        max_lights: MAX_LIGHTS,
        max_occluders: 4096,
        max_shadow_pairs: 16_384,
        max_pixel_tests: 512 * 1024 * 1024,
    };
}

impl Default for LightingBudget2d {
    fn default() -> Self {
        Self {
            max_lights: 64,
            max_occluders: 2048,
            max_shadow_pairs: 4096,
            max_pixel_tests: 128 * 1024 * 1024,
        }
    }
}

/// Borrowed inputs for [`LightRenderer2d::draw`]. Coordinates use the sprite camera.
#[derive(Clone, Copy, Debug)]
pub struct Lighting2d<'a> {
    /// Linear RGB illumination independent of walls, each channel in `0..=1`.
    pub ambient: [f32; 3],
    /// Point lights in world space. Keep offscreen lights that can reach the view.
    pub lights: &'a [PointLight2d],
    /// Solid walls. Include walls between the view and offscreen lights.
    pub occluders: &'a [ShadowRect2d],
    /// Absolute physical pixels on the target, intersected with the active viewport.
    pub clip: Option<SpriteClipRect2d>,
    /// Limits applied before recording any GPU work.
    pub budget: LightingBudget2d,
}

impl<'a> Lighting2d<'a> {
    /// Lights the active viewport using the default work limits.
    #[must_use]
    pub fn new(
        ambient: [f32; 3],
        lights: &'a [PointLight2d],
        occluders: &'a [ShadowRect2d],
    ) -> Self {
        Self {
            ambient,
            lights,
            occluders,
            clip: None,
            budget: LightingBudget2d::default(),
        }
    }

    /// Готовит независимый снимок на CPU для [`LightRenderer2d::draw_snapshot`].
    /// Белый фон и пустой клип возвращают `None` без светового прохода.
    ///
    /// # Errors
    /// Проверяет проекцию, входные данные и все бюджеты прохода до загрузки на GPU.
    pub fn prepare(
        self,
        camera: Camera2d,
        viewport: RenderViewport,
    ) -> Result<Option<LightingSnapshot2d>, LightingError2d> {
        self.snapshot(camera, viewport, None)
    }

    /// Restricts selected lights to world-space cones. Supply one entry per
    /// original light, including culled lights. `None` keeps a radial light.
    /// Shadow queries and cell masks still cover the full radius. Narrow
    /// cones can exclude walls wholly outside the beam before charging pairs.
    ///
    /// # Errors
    /// As for [`Self::prepare`]. An invalid cone or a slice length mismatch
    /// returns [`LightingError2d::InvalidLight`] at the first invalid or
    /// unmatched index, even for an empty clip or white ambient light.
    pub fn prepare_with_cones(
        self,
        camera: Camera2d,
        viewport: RenderViewport,
        cones: &[Option<LightCone2d>],
    ) -> Result<Option<LightingSnapshot2d>, LightingError2d> {
        self.snapshot(camera, viewport, Some(cones))
    }

    fn snapshot(
        self,
        camera: Camera2d,
        viewport: RenderViewport,
        cones: Option<&[Option<LightCone2d>]>,
    ) -> Result<Option<LightingSnapshot2d>, LightingError2d> {
        let mut data = PreparedLights::new();
        let Some((clip, stats)) = data.prepare(camera, viewport, self, cones)? else {
            return Ok(None);
        };
        Ok(Some(LightingSnapshot2d {
            viewport,
            clip,
            stats,
            data: Box::new(data),
        }))
    }

    fn validate(&self) -> Result<(), LightingError2d> {
        let limits = LightingBudget2d::MAX;
        check(
            "lights",
            self.lights.len() as u64,
            self.budget.max_lights.min(limits.max_lights) as u64,
        )?;
        check(
            "occluders",
            self.occluders.len() as u64,
            self.budget.max_occluders.min(limits.max_occluders) as u64,
        )?;
        let valid_color = |rgb: [f32; 3]| rgb.into_iter().all(|c| (0.0..=1.0).contains(&c));
        if !valid_color(self.ambient) {
            return Err(LightingError2d::InvalidAmbient);
        }
        for (i, light) in self.lights.iter().enumerate() {
            if !light.position.into_iter().all(f32::is_finite)
                || !light.radius.is_finite()
                || light.radius <= 0.0
                || !valid_color(light.color)
            {
                return Err(LightingError2d::InvalidLight(i));
            }
        }
        for (i, wall) in self.occluders.iter().enumerate() {
            for axis in 0..2 {
                let far = wall.origin[axis] + wall.size[axis];
                if !wall.origin[axis].is_finite() || !far.is_finite() || far <= wall.origin[axis] {
                    return Err(LightingError2d::InvalidOccluder(i));
                }
            }
        }
        Ok(())
    }
}

/// Actual submission counts and conservative work estimate for one lighting call.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LightingStats2d {
    /// Lights with non-zero colour and a visible footprint outside solid walls.
    pub visible_lights: u32,
    /// Light and occluder pairs retained after filtering.
    pub shadow_pairs: u32,
    /// Conservative pixel test count charged to the budget.
    pub pixel_tests: u64,
    /// Bytes written to the GPU queue. Always zero in [`LightingSnapshot2d::stats`].
    pub uploaded_bytes: u64,
    /// One draw for the combined lighting, zero for an empty clip or identity ambient.
    pub draw_calls: u32,
}

/// A rejected lighting submission. Input indices refer to the original slices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightingError2d {
    /// Invalid zoom, camera coordinates or projection.
    Camera(SpriteRenderError),
    /// A channel is outside the finite linear RGB range.
    InvalidAmbient,
    /// Invalid position, colour, radius, projected geometry or cone.
    /// For mismatched light and cone slices, the first unmatched index.
    InvalidLight(usize),
    /// The rectangle is empty, inverted or has non-finite bounds.
    InvalidOccluder(usize),
    /// The device, target format or snapshot viewport does not match.
    IncompatibleFrame,
    /// A per-call or per-frame work limit would be exceeded.
    BudgetExceeded {
        /// Resource or work category.
        resource: &'static str,
        /// Amount needed when the limit was reached.
        required: u64,
        /// Effective maximum.
        limit: u64,
    },
}

impl fmt::Display for LightingError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Camera(e) => e.fmt(f),
            Self::InvalidAmbient => f.write_str("ambient RGB must be finite and in 0..=1"),
            Self::InvalidLight(i) => write!(f, "invalid 2D point light at index {i}"),
            Self::InvalidOccluder(i) => write!(f, "invalid 2D shadow rectangle at index {i}"),
            Self::IncompatibleFrame => {
                f.write_str("incompatible 2D lighting device, colour target or viewport")
            }
            Self::BudgetExceeded {
                resource,
                required,
                limit,
            } => write!(
                f,
                "2D lighting needs {required} {resource}, limit is {limit}"
            ),
        }
    }
}

impl Error for LightingError2d {}

fn check(resource: &'static str, required: u64, limit: u64) -> Result<(), LightingError2d> {
    if required > limit {
        return Err(LightingError2d::BudgetExceeded {
            resource,
            required,
            limit,
        });
    }
    Ok(())
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLight {
    center: [f32; 2],
    first: u32,
    end: u32,
    color: [f32; 3],
    radius: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Scene {
    ambient: [f32; 3],
    // Visible slots through the last cone, including intervening radial lights.
    cone_slots: u32,
    origin: [u32; 2],
    columns: u32,
    words: u32,
    lights: [GpuLight; MAX_LIGHTS],
    // Keep the old prefix intact. Radial passes never upload this array.
    cones: [[f32; 4]; MAX_LIGHTS],
}

const _: () = assert!(size_of::<Scene>() <= 16 * 1024);

/// Снимок для фиксированной области цели. Не хранит ссылок на мир, свет или устройство.
pub struct LightingSnapshot2d {
    viewport: RenderViewport,
    clip: RenderViewport,
    stats: LightingStats2d,
    data: Box<PreparedLights>,
}

impl LightingSnapshot2d {
    /// Число источников, пар и тестов. В самом снимке счётчики вызовов и байтов всегда нулевые.
    #[must_use]
    pub const fn stats(&self) -> LightingStats2d {
        self.stats
    }

    /// Сколько байтов запишет в очередь один успешный [`LightRenderer2d::draw_snapshot`].
    /// Учитывает только передаваемые части буферов. Фактический объём возвращает
    /// сам вызов отрисовки в [`LightingStats2d::uploaded_bytes`].
    #[must_use]
    pub fn upload_bytes(&self) -> u64 {
        self.data
            .upload_slices(self.stats.visible_lights)
            .byte_len()
    }
}

struct UploadSlices<'a> {
    scene: &'a [u8],
    cones: &'a [u8],
    cells: &'a [u8],
    walls: &'a [u8],
}

impl UploadSlices<'_> {
    fn byte_len(&self) -> u64 {
        (self.scene.len() + self.cones.len() + self.cells.len() + self.walls.len()) as u64
    }
}

struct PreparedLights {
    scene: Scene,
    cells: Vec<u32>,
    walls: Vec<[f32; 4]>,
}

impl PreparedLights {
    fn new() -> Self {
        Self {
            scene: Scene::zeroed(),
            cells: Vec::new(),
            walls: Vec::new(),
        }
    }

    fn upload_slices(&self, visible_lights: u32) -> UploadSlices<'_> {
        let prefix =
            std::mem::offset_of!(Scene, lights) + visible_lights as usize * size_of::<GpuLight>();
        UploadSlices {
            scene: &bytemuck::bytes_of(&self.scene)[..prefix],
            cones: bytemuck::cast_slice(&self.scene.cones[..self.scene.cone_slots as usize]),
            cells: bytemuck::cast_slice(&self.cells),
            walls: bytemuck::cast_slice(&self.walls),
        }
    }

    // The mask and pair counts have hard limits.
    #[allow(clippy::cast_possible_truncation)]
    fn prepare(
        &mut self,
        camera: Camera2d,
        viewport: RenderViewport,
        input: Lighting2d<'_>,
        cones: Option<&[Option<LightCone2d>]>,
    ) -> Result<Option<(RenderViewport, LightingStats2d)>, LightingError2d> {
        let view = query::Projection::new(camera, viewport, input)?;
        if let Some(cones) = cones {
            LightCone2d::validate(cones, input.lights.len())?;
        }
        let Some(view) = view else {
            return Ok(None);
        };
        let clip = view.clip;
        let mut stats = LightingStats2d {
            pixel_tests: view.pixels,
            ..Default::default()
        };
        let pair_limit = input
            .budget
            .max_shadow_pairs
            .min(LightingBudget2d::MAX.max_shadow_pairs);
        self.cells.clear();
        self.walls.clear();
        self.scene.ambient = input.ambient;
        self.scene.cone_slots = 0;
        self.scene.origin = [clip.x(), clip.y()];
        self.scene.columns = view.columns;

        // The stride is known only after culling. Keep the projected bounds
        // on the stack so we never have to repack a partially filled grid.
        let mut footprints = [[0; 4]; MAX_LIGHTS];
        for (index, &light) in input.lights.iter().enumerate() {
            let Some(projected) = view.project(index, light, input.occluders)? else {
                continue;
            };
            let query = projected.query(light, clip);
            let query::Projected {
                center,
                radius,
                cells: [x0, y0, x1, y1],
            } = projected;

            let slot = stats.visible_lights as usize;
            let sector = cones.and_then(|entries| {
                let Some(cone) = entries[index] else {
                    self.scene.cones[slot] = [0.0; 4];
                    return None;
                };
                let packed = cone.packed();
                self.scene.cones[slot] = packed;
                self.scene.cone_slots = stats.visible_lights + 1;
                cone::ShadowSector::new(packed)
            });
            let first = self.walls.len() as u32;
            for wall in input.occluders {
                // Общий список может содержать стену, нужную только другой лампе.
                if let Some(bounds) = light.relative_bounds(wall.origin, wall.far())
                    && query.intersects_projected(bounds)
                    && sector.as_ref().is_none_or(|s| s.intersects(bounds))
                {
                    check(
                        "shadow pairs",
                        self.walls.len() as u64 + 1,
                        pair_limit as u64,
                    )?;
                    self.walls.push(bounds);
                }
            }
            let end = self.walls.len() as u32;
            let pixels = u64::from((x1 - x0) * (y1 - y0)) * u64::from(CELL * CELL);
            stats.pixel_tests += pixels * u64::from(1 + end - first);
            check("pixel tests", stats.pixel_tests, view.work_limit)?;

            self.scene.lights[slot] = GpuLight {
                center,
                first,
                end,
                color: light.color,
                radius,
            };
            footprints[slot] = [x0, y0, x1, y1];
            stats.visible_lights += 1;
        }
        self.scene.words = stats.visible_lights.div_ceil(32);
        let visible = &footprints[..stats.visible_lights as usize];
        match self.scene.words {
            0 => {}
            1 => self.fill_masks::<1>(view.cells, visible),
            2 => self.fill_masks::<2>(view.cells, visible),
            3 => self.fill_masks::<3>(view.cells, visible),
            4 => self.fill_masks::<4>(view.cells, visible),
            _ => unreachable!("at most 128 visible lights"),
        }
        stats.shadow_pairs = self.walls.len() as u32;
        Ok(Some((clip, stats)))
    }

    // Specialize the inner row loop for each stride. The common single-word
    // case writes contiguous u32s, with no stride calculation per cell.
    fn fill_masks<const WORDS: usize>(&mut self, count: usize, footprints: &[[u32; 4]]) {
        self.cells.resize(count * WORDS, 0);
        let (cells, _) = self.cells.as_chunks_mut::<WORDS>();
        for (slot, &[x0, y0, x1, y1]) in footprints.iter().enumerate() {
            let word = slot / 32;
            let bit = 1_u32 << (slot % 32);
            for y in y0..y1 {
                let row = y * self.scene.columns;
                for mask in &mut cells[(row + x0) as usize..(row + x1) as usize] {
                    mask[word] |= bit;
                }
            }
        }
    }
}

// Round outwards after clipping to non-negative physical pixel coordinates.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn covered_cells(center: [f32; 2], radius: f32, clip: RenderViewport) -> Option<[u32; 4]> {
    let x = f64::from(center[0]) - f64::from(clip.x());
    let y = f64::from(center[1]) - f64::from(clip.y());
    let radius = f64::from(radius);
    let (width, height) = (f64::from(clip.width()), f64::from(clip.height()));
    let dx = x - x.clamp(0.0, width);
    let dy = y - y.clamp(0.0, height);
    if dx * dx + dy * dy >= radius * radius {
        return None;
    }
    Some([
        (x - radius).max(0.0) as u32 / CELL,
        (y - radius).max(0.0) as u32 / CELL,
        ((x + radius).min(width).ceil() as u32).div_ceil(CELL),
        ((y + radius).min(height).ceil() as u32).div_ceil(CELL),
    ])
}

impl ShadowRect2d {
    fn far(self) -> [f32; 2] {
        std::array::from_fn(|i| self.origin[i] + self.size[i])
    }

    fn contains(self, point: [f32; 2]) -> bool {
        (0..2).all(|axis| {
            (self.origin[axis]..=self.origin[axis] + self.size[axis]).contains(&point[axis])
        })
    }
}

impl PointLight2d {
    #[allow(clippy::cast_possible_truncation)] // Only normalized bounds in [-1, 1] enter the GPU buffer.
    fn relative_bounds(self, min: [f32; 2], max: [f32; 2]) -> Option<[f32; 4]> {
        // Light-local coordinates keep the segment test well conditioned far from the origin.
        let axis = |i: usize| {
            let near = f64::from(min[i]) - f64::from(self.position[i]);
            let far = f64::from(max[i]) - f64::from(self.position[i]);
            let r = f64::from(self.radius);
            [(near / r).max(-1.0), (far / r).min(1.0)]
        };
        let [left, right] = axis(0);
        let [top, bottom] = axis(1);
        let dx = left.max(-right).max(0.0);
        let dy = top.max(-bottom).max(0.0);
        if dx * dx + dy * dy >= 1.0 {
            return None;
        }
        // A ray touching a tile corner must stay blocked after independent
        // rounding of the normalized bounds, direction and shader dot products.
        // Scale the tolerance with each edge's distance from the source.
        let mut bounds = [left as f32, top as f32, right as f32, bottom as f32];
        for axis in 0..2 {
            bounds[axis] -= bounds[axis].abs() * (8.0 * f32::EPSILON);
            bounds[axis + 2] += bounds[axis + 2].abs() * (8.0 * f32::EPSILON);
        }
        Some(bounds)
    }
}

// Queue writes run before all passes in a submission. Each view recorded in
// one frame therefore needs distinct storage until the next frame serial.
struct Buffers {
    scene: wgpu::Buffer,
    cells: wgpu::Buffer,
    walls: wgpu::Buffer,
    bindings: wgpu::BindGroup,
}

impl Buffers {
    fn new(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        cell_bytes: u64,
        wall_bytes: u64,
    ) -> Self {
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let scene = buffer(
            "2D lights",
            size_of::<Scene>() as u64,
            wgpu::BufferUsages::UNIFORM,
        );
        let cells = buffer(
            "2D light masks",
            // Ambient-only passes still bind a valid array<u32> without writing it.
            cell_bytes.max(size_of::<u32>() as u64).next_power_of_two(),
            wgpu::BufferUsages::STORAGE,
        );
        let walls = buffer(
            "2D shadow bounds",
            wall_bytes.max(16).next_power_of_two(),
            wgpu::BufferUsages::STORAGE,
        );
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("2D lighting"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: cells.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: walls.as_entire_binding(),
                },
            ],
        });
        Self {
            scene,
            cells,
            walls,
            bindings,
        }
    }

    fn upload(&self, queue: &wgpu::Queue, slices: &UploadSlices<'_>) -> u64 {
        queue.write_buffer(&self.scene, 0, slices.scene);
        if !slices.cones.is_empty() {
            queue.write_buffer(
                &self.scene,
                std::mem::offset_of!(Scene, cones) as u64,
                slices.cones,
            );
        }
        if !slices.cells.is_empty() {
            queue.write_buffer(&self.cells, 0, slices.cells);
        }
        if !slices.walls.is_empty() {
            queue.write_buffer(&self.walls, 0, slices.walls);
        }
        slices.byte_len()
    }
}

/// A reusable lighting pass for an already drawn 2D world.
///
/// One full-screen triangle multiplies the target RGB by the clamped sum of
/// ambient and unoccluded point contributions. Destination alpha is untouched.
/// Submit unlit UI after this pass. Disjoint viewports can share a renderer.
pub struct LightRenderer2d {
    owner: FrameDevice2d,
    format: wgpu::TextureFormat,
    data: PreparedLights,
    passes: Passes,
}

struct Passes {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    buffers: Vec<Buffers>,
    serial: Option<u64>,
    next: usize,
}

impl LightRenderer2d {
    /// Compiles the pipeline for this frame's device and colour format. Retain across frames.
    /// При перемещении владельца устройства пересоздайте рендерер или заранее
    /// поместите хост в `Box`, чтобы его адрес оставался стабильным.
    #[must_use]
    pub fn new_for_frame(frame: &RenderFrame<'_>) -> Self {
        let device = frame.device();
        let format = frame.surface_format();
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("2D lighting"),
            source: wgpu::ShaderSource::Wgsl(include_str!("lighting.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("2D lighting"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::Zero,
                            dst_factor: wgpu::BlendFactor::Src,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let layout = pipeline.get_bind_group_layout(0);
        Self {
            owner: FrameDevice2d::new(frame),
            format,
            data: PreparedLights::new(),
            passes: Passes {
                pipeline,
                layout,
                buffers: Vec::new(),
                serial: None,
                next: 0,
            },
        }
    }

    /// Applies lighting in the camera and viewport used to draw the world.
    ///
    /// All sources for one region belong in the same call. Overlapping calls
    /// multiply the result again. Empty clips and white ambient are no-ops.
    /// Up to 16 non-empty passes per frame can reuse this renderer. Each clip
    /// may span up to 65,536 cells of 32 by 32 physical pixels.
    ///
    /// # Errors
    ///
    /// Returns [`LightingError2d`] on invalid inputs, an incompatible target,
    /// or exhausted work limits. No partial pass is recorded.
    pub fn draw(
        &mut self,
        frame: &mut RenderFrame<'_>,
        camera: Camera2d,
        lighting: Lighting2d<'_>,
    ) -> Result<LightingStats2d, LightingError2d> {
        self.draw_pass(frame, camera, lighting, None)
    }

    /// Applies [`Lighting2d::prepare_with_cones`] directly, reusing CPU and
    /// GPU buffers. Each entry corresponds to the original light at that index.
    ///
    /// # Errors
    /// As for [`Self::draw`] and [`Lighting2d::prepare_with_cones`].
    pub fn draw_with_cones(
        &mut self,
        frame: &mut RenderFrame<'_>,
        camera: Camera2d,
        lighting: Lighting2d<'_>,
        cones: &[Option<LightCone2d>],
    ) -> Result<LightingStats2d, LightingError2d> {
        self.draw_pass(frame, camera, lighting, Some(cones))
    }

    fn draw_pass(
        &mut self,
        frame: &mut RenderFrame<'_>,
        camera: Camera2d,
        lighting: Lighting2d<'_>,
        cones: Option<&[Option<LightCone2d>]>,
    ) -> Result<LightingStats2d, LightingError2d> {
        if !self.owner.accepts(frame) || frame.surface_format() != self.format {
            return Err(LightingError2d::IncompatibleFrame);
        }
        let Some((clip, stats)) = self
            .data
            .prepare(camera, frame.viewport(), lighting, cones)?
        else {
            return Ok(LightingStats2d::default());
        };
        self.passes.check_slot(frame)?;
        Ok(self.passes.record(frame, clip, stats, &self.data))
    }

    /// Проверяет возможность отрисовки перед записью спрайтов в тот же кадр.
    ///
    /// # Errors
    /// Отклоняет другое устройство, формат, смещение или размер вида и 17-й проход.
    pub fn check_snapshot(
        &self,
        frame: &RenderFrame<'_>,
        snapshot: &LightingSnapshot2d,
    ) -> Result<(), LightingError2d> {
        if !self.owner.accepts(frame)
            || frame.surface_format() != self.format
            || snapshot.viewport != frame.viewport()
        {
            return Err(LightingError2d::IncompatibleFrame);
        }
        self.passes.check_slot(frame)
    }

    /// Освещает уже нарисованный мир по подготовленному снимку.
    ///
    /// # Errors
    /// Возвращает ошибку [`Self::check_snapshot`] до записи команд.
    pub fn draw_snapshot(
        &mut self,
        frame: &mut RenderFrame<'_>,
        snapshot: &LightingSnapshot2d,
    ) -> Result<LightingStats2d, LightingError2d> {
        self.check_snapshot(frame, snapshot)?;
        Ok(self
            .passes
            .record(frame, snapshot.clip, snapshot.stats, &snapshot.data))
    }
}

impl Passes {
    fn check_slot(&self, frame: &RenderFrame<'_>) -> Result<(), LightingError2d> {
        if self.serial == Some(frame.frame_serial()) {
            check("passes per frame", self.next as u64 + 1, MAX_PASSES as u64)?;
        }
        Ok(())
    }

    fn record(
        &mut self,
        frame: &mut RenderFrame<'_>,
        clip: RenderViewport,
        mut stats: LightingStats2d,
        data: &PreparedLights,
    ) -> LightingStats2d {
        if self.serial != Some(frame.frame_serial()) {
            self.serial = Some(frame.frame_serial());
            self.next = 0;
        }
        let slices = data.upload_slices(stats.visible_lights);
        let cells = slices.cells.len() as u64;
        let walls = slices.walls.len() as u64;
        if self.next == self.buffers.len() {
            self.buffers
                .push(Buffers::new(frame.device(), &self.layout, cells, walls));
        }
        let buffers = &mut self.buffers[self.next];
        if cells > buffers.cells.size() || walls > buffers.walls.size() {
            *buffers = Buffers::new(
                frame.device(),
                &self.layout,
                cells.max(buffers.cells.size()),
                walls.max(buffers.walls.size()),
            );
        }
        self.next += 1;
        stats.uploaded_bytes = buffers.upload(frame.queue(), &slices);
        frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
            pass.set_scissor_rect(clip.x(), clip.y(), clip.width(), clip.height());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &buffers.bindings, &[]);
            pass.draw(0..3, 0..1);
        });
        stats.draw_calls = 1;
        stats
    }
}
