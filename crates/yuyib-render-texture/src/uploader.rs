//! Публикация на одном устройстве с явным ограничением числа sampler.

use std::collections::HashMap;

use super::{
    GpuTexture, GpuTextureArray, PreparedTextureArrayUpload, PreparedTextureUpload, RenderFrame,
    Renderer, TextureMipmapPolicy, TextureSampler, TextureSamplingDiagnostics, TextureUploadError,
    create_prepared_gpu_texture, wgpu,
};

/// Загрузчик хранит пару device и queue одного рендерера и собственный кэш sampler.
///
/// Сохраните его между кадрами. При смене устройства создайте новый загрузчик
/// и новые GPU-ресурсы. Перемещение хоста не меняет привязку. Текстуры в кэше
/// не хранятся. Нулевая ёмкость отключает кэш. После заполнения новые политики
/// работают без сохранения, существующие записи продолжают использоваться.
///
/// ```no_run
/// # use yuyib_render::RenderFrame;
/// # use yuyib_render_texture::*;
/// # fn publish(frame: &RenderFrame<'_>, tiles: &PreparedTextureArrayUpload)
/// #     -> Result<GpuTextureArray, TextureUploadError> {
/// let mut uploader = TextureUploader::for_frame(frame, 8);
/// let array = uploader.upload_array(tiles)?;
/// assert_eq!(uploader.cached_sampler_count(), 1);
/// # Ok(array)
/// # }
/// ```
pub struct TextureUploader {
    device: wgpu::Device,
    queue: wgpu::Queue,
    anisotropy_supported: bool,
    samplers: SamplerCache,
}

impl TextureUploader {
    /// Привязывает загрузчик к рендереру. `sampler_capacity` ограничивает число записей.
    #[must_use]
    pub fn new(renderer: &Renderer, sampler_capacity: usize) -> Self {
        renderer.with_raw_gpu(|device, queue, _| {
            Self::with_gpu(
                device,
                queue,
                renderer.supports_anisotropic_filtering(),
                sampler_capacity,
            )
        })
    }

    /// Привязывает загрузчик к устройству кадра, включая внеэкранный рендер.
    #[must_use]
    pub fn for_frame(frame: &RenderFrame<'_>, sampler_capacity: usize) -> Self {
        Self::with_gpu(
            frame.device(),
            frame.queue(),
            frame.supports_anisotropic_filtering(),
            sampler_capacity,
        )
    }

    fn with_gpu(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        anisotropy_supported: bool,
        capacity: usize,
    ) -> Self {
        Self {
            device: device.clone(),
            queue: queue.clone(),
            anisotropy_supported,
            samplers: SamplerCache {
                entries: HashMap::new(),
                capacity,
            },
        }
    }

    /// Загружает массив без генерации мипов на потоке рендера.
    /// На каждый уровень приходится одна запись в очередь для всех слоёв.
    ///
    /// # Errors
    ///
    /// [`TextureUploadError`] при превышении лимитов устройства или
    /// неподдерживаемом режиме адресации. Отказ происходит до записи в очередь.
    pub fn upload_array(
        &mut self,
        prepared: &PreparedTextureArrayUpload,
    ) -> Result<GpuTextureArray, TextureUploadError> {
        let texture = self.publish(&prepared.prepared, Some(prepared.layers))?;
        Ok(GpuTextureArray {
            texture,
            layers: prepared.layers,
        })
    }

    /// Загружает обычную текстуру D2 с тем же кэшем sampler.
    ///
    /// # Errors
    ///
    /// [`TextureUploadError`] при превышении лимита размера или
    /// неподдерживаемом режиме адресации.
    pub fn upload(
        &mut self,
        prepared: &PreparedTextureUpload,
    ) -> Result<GpuTexture, TextureUploadError> {
        self.publish(prepared, None)
    }

    fn publish(
        &mut self,
        prepared: &PreparedTextureUpload,
        layers: Option<u32>,
    ) -> Result<GpuTexture, TextureUploadError> {
        create_prepared_gpu_texture(
            &self.device,
            &self.queue,
            prepared,
            self.anisotropy_supported,
            layers,
            Some(&mut self.samplers),
        )
    }

    /// Число сохранённых sampler, без учёта ссылок загруженных текстур.
    #[must_use]
    pub fn cached_sampler_count(&self) -> usize {
        self.samplers.entries.len()
    }

    /// Освобождает записи кэша. Уже выданные текстуры сохраняют свои sampler.
    pub fn clear_samplers(&mut self) {
        self.samplers.entries.clear();
    }
}

pub(super) struct SamplerCache {
    entries: HashMap<(TextureSampler, u32), wgpu::Sampler>,
    capacity: usize,
}

pub(super) fn sampler_for(
    device: &wgpu::Device,
    requested: TextureSampler,
    diagnostics: TextureSamplingDiagnostics,
    cache: Option<&mut SamplerCache>,
) -> Result<wgpu::Sampler, TextureUploadError> {
    let levels = diagnostics.mip_level_count();
    // В ключ входят только свойства дескриптора. У 1×1 режимы Generate и Disabled
    // дают одинаковый LOD. Текстура сохраняет исходные настройки отдельно.
    let effective = TextureSampler {
        anisotropy_clamp: diagnostics.effective_anisotropy(),
        mipmaps: if levels == 1 {
            TextureMipmapPolicy::Disabled
        } else {
            TextureMipmapPolicy::Generate
        },
        ..requested
    };
    let key = (effective, levels);
    if let Some(sampler) = cache.as_ref().and_then(|c| c.entries.get(&key)) {
        return Ok(sampler.clone());
    }
    if [
        effective.address_mode_u,
        effective.address_mode_v,
        effective.address_mode_w,
    ]
    .contains(&wgpu::AddressMode::ClampToBorder)
        && !device
            .features()
            .contains(wgpu::Features::ADDRESS_MODE_CLAMP_TO_BORDER)
    {
        return Err(TextureUploadError::ClampToBorderUnsupported);
    }
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("yuyib sampled texture sampler"),
        address_mode_u: effective.address_mode_u,
        address_mode_v: effective.address_mode_v,
        address_mode_w: effective.address_mode_w,
        mag_filter: effective.mag_filter,
        min_filter: effective.min_filter,
        mipmap_filter: effective.mipmap_filter,
        lod_max_clamp: f32::from(u16::try_from(levels - 1).expect("RGBA8 mip count fits u16")),
        anisotropy_clamp: effective.anisotropy_clamp,
        ..Default::default()
    });
    if let Some(cache) = cache
        && cache.entries.len() < cache.capacity
    {
        cache.entries.insert(key, sampler.clone());
    }
    Ok(sampler)
}
