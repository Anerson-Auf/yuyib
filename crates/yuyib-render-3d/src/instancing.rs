//! Пакеты непрозрачных примитивов и масок Lambert в исходном порядке сцены.

use std::{
    cell::{OnceCell, RefCell},
    mem::{size_of, size_of_val},
    sync::Arc,
};

use super::{
    Camera3d, DepthLoad, ExtractedModels, GpuLitMesh, GpuTexturedLitMaterial, GpuTexturedLitMesh,
    LIT_VERTEX_LAYOUT, LambertLighting3d, LambertRasterization, LitMeshInstance3d,
    LitMeshRenderError, LitMeshRenderer3d, LitMeshUniform, LitSceneGpuPrimitive,
    LitSceneRenderError, LitSceneRenderer3d, LitVertex, MeshRenderError, MeshRenderer3d,
    RenderFrame, SceneDrawStats, StandardRenderError, TEXTURED_LIT_VERTEX_LAYOUT,
    TexturedLitBatchDraw, lambert_rasterization, textured_material_layout, wgpu,
};

pub(super) const PAGE: usize = super::TexturedLitMeshRenderer3d::DEFAULT_BATCH_CAPACITY;
const MAX_PAGES: usize = 128;
const STRIDE: u64 = size_of::<LitMeshUniform>() as u64;
const SHADER: &str = include_str!("instancing.wgsl");

#[cfg(test)]
mod tests;

const INSTANCE_LAYOUT: wgpu::VertexBufferLayout<'static> = wgpu::VertexBufferLayout {
    array_stride: STRIDE,
    step_mode: wgpu::VertexStepMode::Instance,
    attributes: &wgpu::vertex_attr_array![
        3 => Float32x4, 4 => Float32x4, 5 => Float32x4, 6 => Float32x4,
        7 => Float32x4, 8 => Float32x4, 9 => Float32x4,
        10 => Float32x4, 11 => Float32x4, 12 => Float32x4, 13 => Float32x4
    ],
};

// Блокаут часто создаёт один куб на каждый цвет. Сравнение точных байтов
// позволяет объединить соседние кубы без хеш-коллизий и копий больших мешей.
pub(super) fn small_geometry(vertices: &[LitVertex], indices: &[u32]) -> Option<Box<[u8]>> {
    if size_of_val(vertices).saturating_add(size_of_val(indices)) > 1024 {
        return None;
    }
    let bytes: Vec<u8> = [
        bytemuck::cast_slice(vertices),
        bytemuck::cast_slice(indices),
    ]
    .concat();
    Some(bytes.into_boxed_slice())
}

#[derive(Clone, Copy)]
enum Geometry<'a> {
    Solid(&'a GpuLitMesh),
    Textured(&'a GpuTexturedLitMesh, &'a GpuTexturedLitMaterial),
}

impl<'a> Geometry<'a> {
    fn compatible(self, other: Self) -> bool {
        match (self, other) {
            (Self::Solid(a), Self::Solid(b)) => {
                std::ptr::eq(a, b)
                    || (a.index_count == b.index_count
                        && a.small_geometry.is_some()
                        && a.small_geometry == b.small_geometry)
            }
            (Self::Textured(a, left), Self::Textured(b, right)) => {
                std::ptr::eq(a, b) && Arc::ptr_eq(&left.bind_group, &right.bind_group)
            }
            _ => false,
        }
    }

    fn textured(self) -> bool {
        matches!(self, Self::Textured(..))
    }

    fn buffers(self) -> (&'a wgpu::Buffer, &'a wgpu::Buffer, u32) {
        match self {
            Self::Solid(mesh) => (&mesh.vertex_buffer, &mesh.index_buffer, mesh.index_count),
            Self::Textured(mesh, _) => (&mesh.vertex_buffer, &mesh.index_buffer, mesh.index_count),
        }
    }
}

#[derive(Clone, Copy)]
struct Item<'a> {
    geometry: Geometry<'a>,
    instance: LitMeshInstance3d,
    raster: LambertRasterization,
    order: i32,
}

impl Item<'_> {
    fn double_sided(&self) -> bool {
        matches!(
            self.raster,
            LambertRasterization::DoubleSided | LambertRasterization::MirroredDoubleSided
        )
    }

    fn compatible(a: &Self, b: &Self) -> bool {
        a.order == b.order && a.raster == b.raster && a.geometry.compatible(b.geometry)
    }
}

impl LitSceneGpuPrimitive {
    fn instance_geometry(&self) -> Result<Geometry<'_>, StandardRenderError> {
        if self.material.base_color_texture.is_some() {
            if let (Some(mesh), Some(material)) =
                (&self.mesh.textured_lit, &self.textured_lit_material)
            {
                return Ok(Geometry::Textured(mesh, material));
            }
            return Err(if self.mesh.textured.is_none() {
                StandardRenderError::MissingTexCoords0
            } else {
                StandardRenderError::MissingNormals
            });
        }
        self.mesh
            .lit
            .as_ref()
            .map(Geometry::Solid)
            .ok_or(StandardRenderError::MissingNormals)
    }
}

type Pages = InstancePages<LitMeshUniform>;

pub(super) struct InstancePages<T> {
    buffers: Vec<wgpu::Buffer>,
    serial: Option<u64>,
    next: usize,
    item: std::marker::PhantomData<fn() -> T>,
}

impl<T> Default for InstancePages<T> {
    fn default() -> Self {
        Self {
            buffers: Vec::new(),
            serial: None,
            next: 0,
            item: std::marker::PhantomData,
        }
    }
}

impl<T: bytemuck::Pod> InstancePages<T> {
    pub(super) fn supported(limits: &wgpu::Limits, attributes: u32) -> bool {
        limits.max_vertex_buffers >= 2
            && limits.max_vertex_attributes >= attributes
            && limits.max_vertex_buffer_array_stride as usize >= size_of::<T>()
            && limits.max_buffer_size >= (PAGE * size_of::<T>()) as u64
    }

    // Все queue.write_buffer могут выполниться до первой команды. Даже две
    // камеры с одной матрицей должны получить разные диапазоны до submit.
    fn reserve(&mut self, serial: u64, count: usize) -> Option<(usize, usize)> {
        if self.serial != Some(serial) {
            self.serial = Some(serial);
            self.next = 0;
        }
        if count == 0 || count > PAGE {
            return None;
        }
        let start = if self.next % PAGE + count > PAGE {
            self.next.next_multiple_of(PAGE)
        } else {
            self.next
        };
        if start + count > MAX_PAGES * PAGE {
            return None;
        }
        self.next = start + count;
        Some((start / PAGE, start % PAGE))
    }

    pub(super) fn upload(
        &mut self,
        frame: &RenderFrame<'_>,
        items: &[T],
        stats: &mut SceneDrawStats,
    ) -> Option<(wgpu::Buffer, u64)> {
        let stride = size_of::<T>() as u64;
        let (page, offset) = self.reserve(frame.frame_serial(), items.len())?;
        if page == self.buffers.len() {
            self.buffers
                .push(frame.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some("yuyib mesh instances"),
                    size: PAGE as u64 * stride,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }));
            stats.instance_buffer_allocations += 1;
        }
        let buffer = &self.buffers[page];
        let offset = offset as u64 * stride;
        frame
            .queue()
            .write_buffer(buffer, offset, bytemuck::cast_slice(items));
        stats.instance_page_writes += 1;
        Some((buffer.clone(), offset))
    }
}

pub(super) struct LambertInstances {
    pages: RefCell<Pages>,
    camera_layout: wgpu::BindGroupLayout,
    shader: OnceCell<wgpu::ShaderModule>,
    pipelines: [OnceCell<wgpu::RenderPipeline>; 16],
}

impl LambertInstances {
    pub(super) fn new(camera_layout: &wgpu::BindGroupLayout) -> Self {
        Self {
            pages: RefCell::default(),
            camera_layout: camera_layout.clone(),
            shader: OnceCell::new(),
            pipelines: std::array::from_fn(|_| OnceCell::new()),
        }
    }

    fn supported(limits: &wgpu::Limits) -> bool {
        Pages::supported(limits, 14)
    }

    fn pipeline(&self, frame: &RenderFrame<'_>, run: &[Item<'_>]) -> &wgpu::RenderPipeline {
        let item = run[0];
        // A solid run may start with an opaque instance and contain different
        // cutoffs. Only entirely opaque runs use a discard-free entry point.
        let masked = run
            .iter()
            .any(|draw| draw.instance.material.alpha_cutoff.is_some());
        let textured = item.geometry.textured();
        let mirrored = matches!(
            item.raster,
            LambertRasterization::Mirrored | LambertRasterization::MirroredDoubleSided
        );
        let variant = usize::from(masked) * 8
            + usize::from(textured) * 4
            + usize::from(mirrored) * 2
            + usize::from(item.double_sided());
        self.pipelines[variant].get_or_init(|| {
            let device = frame.device();
            let shader = self.shader.get_or_init(|| {
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("yuyib Lambert instances"),
                    source: wgpu::ShaderSource::Wgsl(SHADER.into()),
                })
            });
            let texture =
                textured.then(|| textured_material_layout(device, "yuyib instance material"));
            let groups = [Some(&self.camera_layout), texture.as_ref()];
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("yuyib Lambert instances"),
                bind_group_layouts: &groups[..1 + usize::from(textured)],
                immediate_size: 0,
            });
            let vertices = if textured {
                TEXTURED_LIT_VERTEX_LAYOUT
            } else {
                LIT_VERTEX_LAYOUT
            };
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("yuyib Lambert instances"),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: shader,
                    entry_point: Some(if textured { "vs_textured" } else { "vs_solid" }),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(vertices), Some(INSTANCE_LAYOUT)],
                },
                primitive: wgpu::PrimitiveState {
                    front_face: if mirrored {
                        wgpu::FrontFace::Cw
                    } else {
                        wgpu::FrontFace::Ccw
                    },
                    cull_mode: (!item.double_sided()).then_some(wgpu::Face::Back),
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: frame.depth_format(),
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: shader,
                    entry_point: Some(match (textured, masked) {
                        (false, false) => "fs_solid",
                        (true, false) => "fs_textured",
                        (false, true) => "fs_solid_mask",
                        (true, true) => "fs_textured_mask",
                    }),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: frame.surface_format(),
                        blend: Some(wgpu::BlendState::REPLACE),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}

impl LitMeshRenderer3d {
    /// Максимум экземпляров в одной странице вершинных данных.
    pub const INSTANCE_PAGE_CAPACITY: usize = PAGE;
    /// Предел страниц одного рендерера до отправки кадра.
    pub const MAX_INSTANCE_PAGES: usize = MAX_PAGES;

    /// Рисует один меш с разными матрицами, цветами, светом и порогами маски.
    /// Для маски используйте [`crate::StandardMaterial3d::lit_material`].
    /// Порядок сохраняется. Смена ориентации граней разделяет команды.
    /// Пустой срез не трогает глубину. Одиночные элементы и страницы сверх
    /// бюджета используют обычный путь Lambert.
    ///
    /// Пример для двух кубов. В приложении рендерер и меш можно хранить
    /// между кадрами одного устройства.
    ///
    /// ```no_run
    /// use yuyib_model::MeshPrimitive;
    /// use yuyib_render::{ClearColor, OffscreenRenderer};
    /// use yuyib_render_3d::{Camera3d, DepthLoad, LitMeshInstance3d, LitMeshRenderer3d};
    ///
    /// let mut target = OffscreenRenderer::new(192, 96).unwrap();
    /// let cube = MeshPrimitive::cube(0.35).unwrap();
    /// let mut pair = [LitMeshInstance3d::default(); 2];
    /// pair[0].model_matrix[12] = -0.75;
    /// pair[1].model_matrix[12] = 0.75;
    /// let clear = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
    /// let image = target.render_and_capture_rgba8(clear, |frame| {
    ///     let renderer = LitMeshRenderer3d::new_for_frame(frame);
    ///     let mesh = renderer.upload_mesh_for_frame(frame, &cube).unwrap();
    ///     let stats = renderer.draw_instances_with_depth_load(
    ///         frame, Camera3d::default(), &mesh, &pair, DepthLoad::Clear, false,
    ///     ).unwrap();
    ///     assert_eq!(stats.primitive_draws, 2);
    ///     println!("{}", stats.summary_line());
    /// }).unwrap();
    /// assert_eq!(image.pixels().len(), 192 * 96 * 4);
    /// ```
    ///
    /// # Errors
    ///
    /// Отклоняет более 65 536 элементов за вызов, некорректные данные камеры,
    /// материала и матрицы, а также переполнение кольца одиночных команд.
    pub fn draw_instances_with_depth_load(
        &self,
        frame: &mut RenderFrame<'_>,
        camera: Camera3d,
        mesh: &GpuLitMesh,
        instances: &[LitMeshInstance3d],
        depth_load: DepthLoad,
        double_sided: bool,
    ) -> Result<SceneDrawStats, LitMeshRenderError> {
        if instances.len() > PAGE * MAX_PAGES {
            return Err(LitMeshRenderError::Mesh(MeshRenderError::BatchTooLarge {
                requested: instances.len(),
                capacity: PAGE * MAX_PAGES,
            }));
        }
        // Не записываем ранние страницы, если последняя матрица вырождена.
        for item in instances {
            LitMeshUniform::new(item.model_matrix, item.material, item.lighting)?;
        }
        let mut stats = SceneDrawStats {
            model_instances: instances.len() as u64,
            primitive_draws: instances.len() as u64,
            ..Default::default()
        };
        let mut items = Vec::with_capacity(instances.len().min(PAGE));
        for chunk in instances.chunks(PAGE) {
            items.clear();
            items.extend(chunk.iter().copied().map(|instance| Item {
                geometry: Geometry::Solid(mesh),
                instance,
                raster: lambert_rasterization(instance.model_matrix, double_sided),
                order: 0,
            }));
            let load = initial_depth(&stats, depth_load);
            if !self.try_instanced(frame, camera, &items, load, &mut stats)? {
                for &instance in chunk {
                    let result = self.draw_with_depth_load_rasterization(
                        frame,
                        camera,
                        mesh,
                        instance,
                        initial_depth(&stats, depth_load),
                        double_sided,
                    )?;
                    account_pass(&mut stats, result);
                }
            }
        }
        Ok(stats)
    }

    fn try_instanced(
        &self,
        frame: &mut RenderFrame<'_>,
        camera: Camera3d,
        items: &[Item<'_>],
        depth: DepthLoad,
        stats: &mut SceneDrawStats,
    ) -> Result<bool, LitMeshRenderError> {
        if !items
            .windows(2)
            .any(|pair| Item::compatible(&pair[0], &pair[1]))
        {
            return Ok(false);
        }
        if !LambertInstances::supported(&frame.device().limits()) {
            stats.instance_fallback_draws += items.len() as u64;
            return Ok(false);
        }
        let projection = camera
            .view_projection(frame.draw_size())
            .map_err(LitMeshRenderError::Mesh)?;
        let uniforms = items
            .iter()
            .map(|draw| {
                let item = draw.instance;
                LitMeshUniform::new(item.model_matrix, item.material, item.lighting)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let camera_offset = self
            .camera_uniforms
            .write_for_frame(frame, projection)
            .map_err(LitMeshRenderError::Mesh)?;
        let Some((buffer, offset)) = self
            .instances
            .pages
            .borrow_mut()
            .upload(frame, &uniforms, stats)
        else {
            stats.instance_fallback_draws += items.len() as u64;
            return Ok(false);
        };
        let runs = items
            .chunk_by(Item::compatible)
            .map(|run| {
                (
                    self.instances.pipeline(frame, run),
                    run[0].geometry,
                    run.len() as u32,
                )
            })
            .collect::<Vec<_>>();
        frame.with_surface_pass_with_depth(wgpu::LoadOp::Load, depth.operation(), |pass| {
            pass.set_vertex_buffer(
                1,
                buffer.slice(offset..offset + items.len() as u64 * STRIDE),
            );
            let mut first = 0;
            for (pipeline, geometry, count) in runs {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, self.camera_uniforms.bind_group(), &[camera_offset]);
                if let Geometry::Textured(_, material) = geometry {
                    pass.set_bind_group(1, material.bind_group.as_ref(), &[]);
                }
                let (vertices, indices, index_count) = geometry.buffers();
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..index_count, 0, first..first + count);
                first += count;
                stats.triangles += u64::from(index_count / 3) * u64::from(count);
                stats.draw_calls += 1;
                if count > 1 {
                    stats.instanced_draw_calls += 1;
                    stats.instanced_instances += u64::from(count);
                }
            }
        });
        stats.render_passes += 1;
        Ok(true)
    }
}

fn initial_depth(stats: &SceneDrawStats, first: DepthLoad) -> DepthLoad {
    if stats.render_passes == 0 {
        first
    } else {
        DepthLoad::Load
    }
}

fn account_pass(stats: &mut SceneDrawStats, pass: super::MeshDrawStats) {
    stats.draw_calls += u64::from(pass.draw_calls);
    stats.triangles += u64::from(pass.triangles);
    stats.transient_uniform_buffer_allocations +=
        u64::from(pass.transient_uniform_buffer_allocations);
    stats.render_passes += 1;
}

impl LitSceneRenderer3d {
    pub(super) fn draw_resident(
        &self,
        frame: &mut RenderFrame<'_>,
        camera: Camera3d,
        lighting: LambertLighting3d,
        scene: &ExtractedModels,
        stats: &mut SceneDrawStats,
    ) -> Result<(), LitSceneRenderError> {
        let mut items = Vec::with_capacity(scene.model_count().min(PAGE));
        for batch in scene.batches() {
            let cached = self.cached_models.get(&batch.model()).ok_or(
                LitSceneRenderError::MissingModel {
                    model: batch.model(),
                },
            )?;
            for draw in batch.draws() {
                let meshes = match draw.mesh {
                    None => &cached.meshes[..],
                    Some(index) => std::slice::from_ref(cached.meshes.get(index).ok_or(
                        LitSceneRenderError::MissingMesh {
                            model: batch.model(),
                            mesh: index,
                        },
                    )?),
                };
                stats.model_instances += 1;
                for primitive in meshes.iter().flatten() {
                    let geometry = primitive
                        .instance_geometry()
                        .map_err(LitSceneRenderError::StandardRender)?;
                    items.push(Item {
                        geometry,
                        order: draw.render_order,
                        raster: lambert_rasterization(
                            draw.model_matrix,
                            primitive.material.double_sided,
                        ),
                        instance: LitMeshInstance3d::new(
                            draw.model_matrix,
                            primitive.material.lit_material(),
                            lighting,
                        ),
                    });
                    stats.primitive_draws += 1;
                    if items.len() == PAGE {
                        self.draw_page(frame, camera, &items, stats)
                            .map_err(LitSceneRenderError::StandardRender)?;
                        items.clear();
                    }
                }
            }
        }
        if !items.is_empty() {
            self.draw_page(frame, camera, &items, stats)
                .map_err(LitSceneRenderError::StandardRender)?;
        }
        if stats.render_passes == 0 {
            MeshRenderer3d::begin_depth_phase(frame);
            stats.render_passes = 1;
        }
        Ok(())
    }

    fn draw_page(
        &self,
        frame: &mut RenderFrame<'_>,
        camera: Camera3d,
        items: &[Item<'_>],
        stats: &mut SceneDrawStats,
    ) -> Result<(), StandardRenderError> {
        if self.instancing
            && self
                .standard
                .lit
                .try_instanced(
                    frame,
                    camera,
                    items,
                    initial_depth(stats, DepthLoad::Clear),
                    stats,
                )
                .map_err(StandardRenderError::Lit)?
        {
            return Ok(());
        }
        // Даже на одиночном пути соседние текстурированные примитивы
        // используют общий проход с разными динамическими смещениями.
        for group in items.chunk_by(|a, b| a.geometry.textured() == b.geometry.textured()) {
            if group[0].geometry.textured() {
                let batch = group
                    .iter()
                    .map(|item| {
                        let Geometry::Textured(mesh, material) = item.geometry else {
                            unreachable!()
                        };
                        TexturedLitBatchDraw::new(
                            mesh,
                            item.instance,
                            material,
                            item.double_sided(),
                        )
                    })
                    .collect::<Vec<_>>();
                let result = self
                    .standard
                    .textured_lit
                    .draw_batch_with_depth_load(
                        frame,
                        camera,
                        &batch,
                        initial_depth(stats, DepthLoad::Clear),
                    )
                    .map_err(StandardRenderError::TexturedLit)?;
                account_pass(stats, result);
            } else {
                for item in group {
                    let Geometry::Solid(mesh) = item.geometry else {
                        unreachable!()
                    };
                    let result = self
                        .standard
                        .lit
                        .draw_with_depth_load_rasterization(
                            frame,
                            camera,
                            mesh,
                            item.instance,
                            initial_depth(stats, DepthLoad::Clear),
                            item.double_sided(),
                        )
                        .map_err(StandardRenderError::Lit)?;
                    account_pass(stats, result);
                }
            }
        }
        Ok(())
    }
}
