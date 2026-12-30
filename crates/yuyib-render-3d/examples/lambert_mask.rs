//! Проверка масок Lambert в `Game3dScene` без окна. Команды в `lambert_mask/README.md`.

use std::{
    error::Error,
    sync::Arc,
    task::{Context, Poll, Wake, Waker},
    thread,
    time::{Duration, Instant},
};

use yuyib_assets::Assets;
use yuyib_ecs::prelude::World;
use yuyib_game_3d::{Model3d, Transform3d};
use yuyib_model::{
    AlphaMode, Material, MaterialIndex, Mesh, MeshPrimitive, Model, ModelHandle, ModelTexture,
    ModelTextureIndex, ModelTextureMagFilter, ModelTextureMinFilter, ModelTextureSampler,
    TextureBinding,
};
use yuyib_model_assets::ModelTextureLoader;
use yuyib_render::{
    ClearColor, GpuTimingMode, OffscreenBackend, OffscreenRenderer, RenderFrame, wgpu,
};
use yuyib_render_3d::{
    Camera3d, Game3dLighting, Game3dScene, Game3dSceneConfig, Game3dSceneStats, Game3dShading,
    LambertLighting3d, ModelUploadBudget3d,
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const CLEAR: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 0.0);
const TIMEOUT: Duration = Duration::from_secs(30);
const RAMP: [u8; 8] = [0, 1, 64, 127, 128, 191, 254, 255];
const COLUMNS: u16 = 27;
const ROWS: u16 = 19;
const COPIES: u16 = COLUMNS * ROWS;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Face {
    Front,
    Culled,
    Back,
}

#[derive(Clone, Copy)]
struct Band {
    textured: bool,
    alpha: f32,
    mode: AlphaMode,
    face: Face,
}

const fn mask(textured: bool, alpha: f32, cutoff: f32) -> Band {
    Band {
        textured,
        alpha,
        mode: AlphaMode::Mask { cutoff },
        face: Face::Front,
    }
}

// Each primitive shares a texture or uses a solid factor. The solid bands
// include the adjacent f32 values on both sides of the cutoff.
const BANDS: [Band; 16] = [
    mask(true, 1.0, 0.5),
    mask(true, 0.5, 0.5),
    mask(true, 0.5, 0.25),
    mask(true, 1.0, 1.0),
    mask(true, 0.0, 0.0),
    Band {
        face: Face::Culled,
        ..mask(true, 0.5, 0.25)
    },
    Band {
        face: Face::Back,
        ..mask(true, 0.5, 0.25)
    },
    Band {
        mode: AlphaMode::Opaque,
        ..mask(true, 0.25, 0.5)
    },
    mask(false, 0.5_f32.next_down(), 0.5),
    mask(false, 0.5, 0.5),
    mask(false, 0.5_f32.next_up(), 0.5),
    mask(false, 0.0, 0.0),
    mask(false, 1.0, 1.0),
    mask(false, 1.0_f32.next_down(), 1.0),
    Band {
        face: Face::Back,
        ..mask(false, 0.75, 0.5)
    },
    Band {
        mode: AlphaMode::Opaque,
        ..mask(false, 0.0, 0.5)
    },
];

fn model(bands: &[Band]) -> Result<Model> {
    let mut materials = Vec::new();
    let mut faces = Vec::new();
    let step = 1.0 / f32::from(u16::try_from(bands.len())?);
    for (index, band) in bands.iter().enumerate() {
        let y = 0.5 - f32::from(u16::try_from(index)?) * step;
        let points = vec![
            [-1., y - step, -1.],
            [1., y - step, -1.],
            [1., y, -1.],
            [-1., y, -1.],
        ];
        let mut indices = vec![0, 1, 2, 0, 2, 3];
        if band.face != Face::Front {
            indices.reverse();
        }
        let mut primitive = MeshPrimitive::new(points, indices)?
            .with_normals(vec![[0.0, 0.0, 1.0]; 4])?
            .with_material(MaterialIndex::new(index));
        let mut material = Material::new()
            .with_base_color_factor([1.0, 0.5, 0.25, band.alpha])
            .with_metallic_roughness(0.0, 0.8)
            .with_alpha_mode(band.mode)
            .with_double_sided(band.face == Face::Back);
        if band.textured {
            primitive =
                primitive.with_tex_coords_0(vec![[0., 1.], [1., 1.], [1., 0.], [0., 0.]])?;
            material =
                material.with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
        }
        materials.push(material);
        faces.push(primitive);
    }
    let pixels = RAMP
        .iter()
        .enumerate()
        .flat_map(|(i, &a)| {
            if i % 2 == 0 {
                [255, 0, 255, a]
            } else {
                [0, 255, 255, a]
            }
        })
        .collect::<Vec<_>>();
    let texture = ModelTexture::decoded_rgba8(8, 1, pixels)?.with_sampler(ModelTextureSampler {
        mag_filter: ModelTextureMagFilter::Nearest,
        min_filter: ModelTextureMinFilter::Nearest,
        ..Default::default()
    });
    Ok(Model::new(
        vec![Mesh::new(None, faces)?],
        materials,
        vec![texture],
    )?)
}

fn camera(x: f32) -> Camera3d {
    Camera3d::new(
        [x, 0., 0.],
        [x, 0., -1.],
        [0., 1., 0.],
        std::f32::consts::FRAC_PI_2,
        0.5,
        2.0,
    )
}

struct Scene {
    renderer: Game3dScene,
    world: World,
    models: Assets<Model>,
    handle: ModelHandle,
}

impl Scene {
    fn new(shading: Game3dShading, bands: &[Band]) -> Result<Self> {
        let mut scene = Self::empty(shading, bands, true)?;
        for sign in [1.0, -1.0] {
            let transform =
                Transform3d::from_translation([0.0, sign * 0.5, 0.0]).with_scale([sign, 1.0, 1.0]);
            scene.world.spawn((Model3d::new(scene.handle), transform));
        }
        Ok(scene)
    }

    fn empty(shading: Game3dShading, bands: &[Band], instanced: bool) -> Result<Self> {
        let lighting = LambertLighting3d::artistic([0., 0., -1.], [1.; 3], 0.75, [0.25; 3])?;
        let config = Game3dSceneConfig::new(usize::from(COPIES))?
            .with_instancing(instanced)
            .with_camera(camera(0.0))
            .with_shading(shading)
            .with_lighting(Game3dLighting::Fixed(lighting));
        let mut models = Assets::new();
        let handle = models.insert(model(bands)?);
        Ok(Self {
            renderer: Game3dScene::new(".", config)?,
            world: World::new(),
            models,
            handle,
        })
    }

    fn fill_grid(
        &mut self,
        [columns, rows]: [u16; 2],
        aspect: f32,
        handles: &[ModelHandle],
        mirrored: bool,
    ) {
        let height = 2.0 / f32::from(rows);
        let half_width = aspect / f32::from(columns);
        let scale_x = if mirrored { -half_width } else { half_width };
        for row in 0..rows {
            for column in 0..columns {
                let i = usize::from(row) * usize::from(columns) + usize::from(column);
                let x = (2.0 * f32::from(column) + 1.0) * half_width - aspect;
                let y = 1.0 - (f32::from(row) + 0.5) * height;
                let transform =
                    Transform3d::from_translation([x, y, 0.0]).with_scale([scale_x, height, 1.0]);
                self.world
                    .spawn((Model3d::new(handles[i % handles.len()]), transform));
            }
        }
    }

    fn prepare(&mut self, gpu: &mut OffscreenRenderer) -> Result<()> {
        let source = self.models.get(self.handle).ok_or("Нет модели")?;
        let count = source.meshes()[0].primitives().len();
        let textures = ModelTextureLoader::new(".")?
            .preserve_imported_sampling()
            .prepare(source)?;
        self.renderer.queue_prepared_model(self.handle, textures);
        let budget = ModelUploadBudget3d {
            maximum_texture_slots: 1,
            maximum_primitives: 3,
            ..Default::default()
        };
        let mut bytes = 0;
        for i in 1..=count.div_ceil(budget.maximum_primitives) {
            let mut result = None;
            gpu.render_frame(CLEAR, |frame| {
                result = Some(self.renderer.prepare_model_for_frame_with_budget(
                    frame,
                    &self.models,
                    self.handle,
                    budget,
                ));
            });
            let progress = result.ok_or("Подготовка пропущена")??;
            bytes += progress.uploaded_texture_bytes;
            let expected = count.min(i * budget.maximum_primitives);
            if progress.completed_primitives != expected
                || progress.total_primitives != count
                || progress.ready != (expected == count)
                || progress.completed_texture_slots != 1
            {
                return Err(format!("Неверный ход загрузки {progress:?}").into());
            }
        }
        if bytes != 32 {
            return Err(format!("Ожидалась одна текстура в 32 байта, получено {bytes}").into());
        }
        println!("Загрузка  примитивов {count}  текстура {bytes} Б");
        Ok(())
    }

    fn draw(&mut self, frame: &mut RenderFrame<'_>, x: f32) -> Result<Game3dSceneStats> {
        *self.renderer.camera_mut() = camera(x);
        Ok(self.renderer.render(frame, &mut self.world, &self.models)?)
    }
}

struct WakeThread(thread::Thread);
impl Wake for WakeThread {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

fn renderer(backend: OffscreenBackend) -> Result<OffscreenRenderer> {
    let mut init = std::pin::pin!(OffscreenRenderer::new_async_with_backend(
        256,
        256,
        GpuTimingMode::Frame,
        backend,
    ));
    let waker = Waker::from(Arc::new(WakeThread(thread::current())));
    let mut ctx = Context::from_waker(&waker);
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Poll::Ready(result) = init.as_mut().poll(&mut ctx) {
            let gpu = result?;
            let info = gpu.with_raw_gpu(|device, _| device.adapter_info());
            if !matches!(
                (backend, info.backend),
                (OffscreenBackend::Dx12, wgpu::Backend::Dx12)
                    | (OffscreenBackend::Vulkan, wgpu::Backend::Vulkan)
            ) {
                return Err(format!("Неожиданный бэкенд {:?}", info.backend).into());
            }
            println!(
                "GPU  {}  {:?}  {:?}",
                info.name,
                info.backend,
                gpu.gpu_timing_stats().status
            );
            return Ok(gpu);
        }
        let wait = deadline.saturating_duration_since(Instant::now());
        if wait.is_zero() {
            return Err("Истекло время инициализации GPU".into());
        }
        thread::park_timeout(wait);
    }
}

// One primitive per entity. Solid models share vertex/index bytes even when
// their factors and cutoffs differ. Textured copies reuse the same GPU mesh.
fn copies(bands: &[Band], aspect: f32, instanced: bool) -> Result<Scene> {
    let mut scene = Scene::empty(Game3dShading::Lambert, &bands[..1], instanced)?;
    let mut handles = vec![scene.handle];
    for band in &bands[1..] {
        handles.push(scene.models.insert(model(&[*band])?));
    }
    scene.fill_grid(
        [COLUMNS, ROWS],
        aspect,
        &handles,
        bands[0].face == Face::Back,
    );
    Ok(scene)
}

fn measure(gpu: &mut OffscreenRenderer, mode: AlphaMode, instanced: bool) -> Result<()> {
    use yuyib_render::{FrameTimePercentiles, GpuTimingStatus};

    const WARMUP: usize = 24;
    const SAMPLES: usize = 120;
    gpu.resize(1920, 1080)?;
    let band = Band { mode, ..BANDS[2] };
    let mut scene = copies(&[band], 16.0 / 9.0, instanced)?;
    let calls = if instanced { 2 } else { u64::from(COPIES) };
    scene.prepare(gpu)?;
    gpu.reset_gpu_timings();
    gpu.with_raw_gpu(|device, _| {
        device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(TIMEOUT),
        })
    })?;
    while gpu.poll_gpu_timing()?.is_some() {}
    let active = matches!(
        gpu.gpu_timing_stats().status,
        GpuTimingStatus::Active { .. }
    );
    let mut cpu = Vec::with_capacity(SAMPLES);
    let mut hardware = Vec::with_capacity(SAMPLES);
    let deadline = Instant::now() + TIMEOUT;
    for i in 0..WARMUP + SAMPLES {
        let start = Instant::now();
        let mut result = None;
        gpu.render_frame(CLEAR, |frame| {
            result = Some((frame.frame_serial(), scene.draw(frame, 0.0)));
        });
        let elapsed = start.elapsed();
        let (serial, stats) = result.ok_or("Кадр пропущен")?;
        let stats = stats?;
        if stats.draw.draw_calls != calls
            || stats.draw.primitive_draws != u64::from(COPIES)
            || stats.draw.instanced_draw_calls != u64::from(instanced)
            || stats.draw.instanced_instances != if instanced { 512 } else { 0 }
            || stats.draw.instance_page_writes != u64::from(instanced)
            || stats.draw.instance_buffer_allocations != u64::from(instanced && i == 0)
            || stats.draw.instance_fallback_draws != 0
            || stats.draw.render_passes != 2
            || stats.draw.cache_misses != 0
            || stats.draw.material_bind_group_creations != 0
        {
            return Err(stats.summary_line().into());
        }
        if i >= WARMUP {
            cpu.push(elapsed);
        }
        if active {
            // Poll after submission. No pixel or depth copies in this series.
            let sample = loop {
                if let Some(sample) = gpu.poll_gpu_timing()? {
                    break sample;
                }
                if Instant::now() >= deadline {
                    return Err("Истекло время ожидания меток GPU".into());
                }
                thread::yield_now();
            };
            if sample.frame_serial != serial
                || sample.size != [1920, 1080]
                || sample.gpu_duration.is_zero()
            {
                return Err(format!("Неверная метка GPU {sample:?}").into());
            }
            if i >= WARMUP {
                hardware.push(sample.gpu_duration);
            }
        }
    }
    let stats = gpu.gpu_timing_stats();
    if stats.invalid_frames != 0 || stats.skipped_frames != 0 || stats.pending_frames != 0 {
        return Err(format!("Неполная серия {stats:?}").into());
    }
    let surface = if mode == AlphaMode::Opaque {
        "Opaque"
    } else {
        "Mask"
    };
    println!(
        "{surface}  1920 × 1080  экземпляров {COPIES}  команд {calls}  проходов 2  прогрев {WARMUP}  кадров {SAMPLES}"
    );
    for (name, values) in [("CPU", &mut cpu), ("GPU", &mut hardware)] {
        if let Some(p) = FrameTimePercentiles::from_samples(values) {
            println!(
                "{name}  p50 {:.4} мс  p95 {:.4} мс",
                p.p50.as_secs_f64() * 1000.0,
                p.p95.as_secs_f64() * 1000.0
            );
        } else {
            println!(
                "{name}  метки недоступны {:?}",
                gpu.gpu_timing_stats().status
            );
        }
    }
    Ok(())
}

#[path = "lambert_mask/verify.rs"]
mod verify;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let backend = match (args.next().as_deref(), args.next()) {
        (Some("--dx12"), None) => OffscreenBackend::Dx12,
        (Some("--vulkan"), None) => OffscreenBackend::Vulkan,
        _ => return Err("Укажите --dx12 или --vulkan".into()),
    };
    let mut gpu = renderer(backend)?;
    verify::cameras(&mut gpu)?;
    verify::batches(&mut gpu)?;
    verify::instances(&mut gpu)?;
    for mode in [AlphaMode::Opaque, BANDS[2].mode] {
        measure(&mut gpu, mode, false)?;
        measure(&mut gpu, mode, true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preparation_errors(gpu: &mut OffscreenRenderer) -> Result<()> {
        use yuyib_render_3d::{Game3dSceneError, LitSceneRenderError, StandardMaterialError};

        for (invalid, expected) in [
            (
                mask(true, 1.0, f32::NAN),
                StandardMaterialError::InvalidAlphaCutoff,
            ),
            (
                mask(false, -0.5, 0.5),
                StandardMaterialError::InvalidBaseColorFactor,
            ),
            (
                Band {
                    mode: AlphaMode::Blend,
                    ..BANDS[0]
                },
                StandardMaterialError::AlphaModeUnsupported,
            ),
        ] {
            let mut scene = Scene::new(
                Game3dShading::Lambert,
                &[BANDS[0], BANDS[1], BANDS[2], invalid],
            )?;
            let error = scene.prepare(gpu).expect_err("invalid fourth primitive");
            assert!(
                matches!(
                    error.downcast_ref::<Game3dSceneError>(),
                    Some(Game3dSceneError::Lambert(LitSceneRenderError::Material {
                        model, mesh_index: 0, primitive_index: 3, source,
                    })) if *model == scene.handle && *source == expected
                ),
                "{error:?}"
            );
            gpu.render_frame(CLEAR, |frame| {
                assert!(matches!(
                    scene.renderer.render(frame, &mut scene.world, &scene.models),
                    Err(Game3dSceneError::Lambert(
                        LitSceneRenderError::ModelPreparationInProgress { model }
                    )) if model == scene.handle
                ));
            });
            *scene.models.get_mut(scene.handle).ok_or("Нет модели")? = model(&BANDS[..4])?;
            scene.prepare(gpu)?;
            gpu.render_frame(CLEAR, |frame| {
                let draw = scene.draw(frame, 0.0).unwrap().draw;
                assert_eq!(
                    (draw.draw_calls, draw.render_passes, draw.cache_misses),
                    (8, 1, 0)
                );
            });
        }
        Ok(())
    }

    fn single_texture(gpu: &mut OffscreenRenderer) -> Result<()> {
        use yuyib_render_3d::{
            LitMeshInstance3d, StandardDraw3d, StandardMaterial3d, StandardRenderError,
            StandardRenderer3d, StandardTextureResources,
        };
        use yuyib_render_texture::TextureCache;

        let source = model(&BANDS[1..2])?;
        let mut prepared = ModelTextureLoader::new(".")?
            .preserve_imported_sampling()
            .prepare(&source)?;
        gpu.resize(192, 64)?;
        let mut recorded: Result<()> = Err("Нет кадра".into());
        gpu.render_frame(ClearColor::linear(0.0, 0.0, 1.0, 1.0), |frame| {
            recorded = (|| {
                let mut textures = TextureCache::new();
                let mut assets = Assets::new();
                prepared.upload_some_for_frame(frame, &mut assets, &mut textures, 1)?;
                let bindings = prepared.finish()?;
                let resources = StandardTextureResources {
                    bindings: &bindings,
                    textures: &textures,
                };
                let renderer = StandardRenderer3d::new_for_frame(frame);
                let mesh =
                    renderer.upload_mesh_for_frame(frame, &source.meshes()[0].primitives()[0])?;
                let cutoffs = [0.5_f32.next_down(), 0.5, 0.5_f32.next_up()];
                for (column, cutoff) in cutoffs.into_iter().enumerate() {
                    let source = source.materials()[0]
                        .clone()
                        .with_alpha_mode(AlphaMode::Mask { cutoff });
                    let material = StandardMaterial3d::from_model_material_for_lambert(&source)?;
                    let mut draw = StandardDraw3d::new(
                        LitMeshInstance3d::default().model_matrix,
                        material,
                        None,
                    );
                    assert!(matches!(
                        renderer.draw(frame, camera(0.0), &mesh, draw, resources),
                        Err(StandardRenderError::AlphaMaskRequiresLighting)
                    ));
                    draw.lighting = Some(LambertLighting3d::default());
                    let area =
                        yuyib_render::RenderViewport::new(u32::try_from(column)? * 64, 0, 64, 64)?;
                    let stats = frame.with_viewport(area, |f| {
                        renderer.draw(f, camera(0.0), &mesh, draw, resources)
                    })??;
                    assert_eq!(stats.draw_calls, 1);
                }
                Ok(())
            })();
        });
        recorded?;
        // Only the last texel reaches 0.5. The third cutoff is one f32 value higher.
        let frame = gpu.capture_rgba8()?;
        for (i, pixel) in frame.pixels().as_chunks::<4>().0.iter().enumerate() {
            let x = i % 192;
            if x < 128 && x % 64 >= 56 && (16..48).contains(&(i / 192)) {
                assert!((127..=128).contains(&pixel[3]));
            } else {
                assert_eq!(*pixel, [0, 0, 255, 255]);
            }
        }
        Ok(())
    }

    fn check(backend: OffscreenBackend) -> Result<()> {
        let mut gpu = renderer(backend)?;
        verify::cameras(&mut gpu)?;
        verify::batches(&mut gpu)?;
        verify::instances(&mut gpu)?;
        preparation_errors(&mut gpu)?;
        single_texture(&mut gpu)
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn vulkan() -> Result<()> {
        check(OffscreenBackend::Vulkan)
    }

    #[cfg(target_os = "windows")]
    #[test]
    #[ignore = "requires a DX12 device"]
    fn dx12() -> Result<()> {
        check(OffscreenBackend::Dx12)
    }
}
