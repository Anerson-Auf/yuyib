//! Привязка слоёв без повторной загрузки текстуры или смены идентификаторов карты.

use std::{
    collections::HashMap,
    error::Error,
    fmt,
    pin::pin,
    sync::Arc,
    task::{Context, Poll, Waker},
};

use yuyib_2d::{TextureHandle, TextureSize};
use yuyib_render::wgpu;

use super::{GpuSpriteTexture, SpriteRenderError, SpriteRenderer};

#[cfg(test)]
mod tests;

/// Верхняя граница таблицы идентификаторов одного массива.
/// На устройстве с меньшим лимитом действует его `max_texture_array_layers`.
pub const MAX_SPRITE_ARRAY_LAYERS: u32 = 256;

/// Ошибка привязки готового массива к спрайтам.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum SpriteArrayError2d {
    /// Нет идентификаторов слоёв.
    Empty,
    /// Число идентификаторов превышает лимит таблицы или устройства.
    LayerLimit {
        /// Получено идентификаторов.
        actual: usize,
        /// Доступно слоёв.
        maximum: u32,
    },
    /// Требуется ровно один идентификатор на каждый слой.
    LayerCount {
        /// Получено идентификаторов.
        handles: usize,
        /// Слоёв в текстуре.
        layers: u32,
    },
    /// Один и тот же идентификатор назначен двум слоям.
    DuplicateHandle {
        /// Индекс первого вхождения.
        first: u32,
        /// Индекс повторного вхождения.
        repeated: u32,
    },
    /// Требуется непустая двумерная текстура с одним сэмплом на пиксель.
    InvalidDimensions,
    /// Формат не поддерживает выборку RGBA8 с нужным цветовым пространством.
    UnsupportedFormat(wgpu::TextureFormat),
    /// В текстуре отсутствует флаг `TEXTURE_BINDING`.
    MissingTextureBinding,
    /// WGPU отклонил привязку, например для sampler сравнения.
    Validation(String),
    /// Устройство требует асинхронной проверки ресурсов.
    ValidationPending,
}

impl fmt::Display for SpriteArrayError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("sprite array needs at least one handle"),
            Self::LayerLimit { actual, maximum } => {
                write!(f, "{actual} sprite array handles exceed limit {maximum}")
            }
            Self::LayerCount { handles, layers } => {
                write!(f, "{handles} sprite handles for {layers} texture layers")
            }
            Self::DuplicateHandle { first, repeated } => {
                write!(
                    f,
                    "sprite array layers {first} and {repeated} share a handle"
                )
            }
            Self::InvalidDimensions => f.write_str("expected a single-sampled 2D texture"),
            Self::UnsupportedFormat(format) => write!(f, "unsupported sprite format {format:?}"),
            Self::MissingTextureBinding => f.write_str("sprite array needs TEXTURE_BINDING usage"),
            Self::Validation(reason) => write!(f, "invalid sprite array binding: {reason}"),
            Self::ValidationPending => {
                f.write_str("sprite array binding needs synchronous WGPU validation")
            }
        }
    }
}

impl Error for SpriteArrayError2d {}

#[derive(Debug)]
pub(super) struct SpriteLayers {
    pub(super) handles: Box<[TextureHandle]>,
    indices: HashMap<TextureHandle, u32>,
}

impl SpriteLayers {
    fn new(
        handles: &[TextureHandle],
        layers: u32,
        device_limit: u32,
    ) -> Result<Self, SpriteArrayError2d> {
        let maximum = MAX_SPRITE_ARRAY_LAYERS.min(device_limit);
        if handles.is_empty() {
            return Err(SpriteArrayError2d::Empty);
        }
        if handles.len() > maximum as usize {
            return Err(SpriteArrayError2d::LayerLimit {
                actual: handles.len(),
                maximum,
            });
        }
        if handles.len() != layers as usize {
            return Err(SpriteArrayError2d::LayerCount {
                handles: handles.len(),
                layers,
            });
        }
        let mut indices = HashMap::with_capacity(handles.len());
        for (layer, &handle) in (0..layers).zip(handles) {
            if let Some(first) = indices.insert(handle, layer) {
                return Err(SpriteArrayError2d::DuplicateHandle {
                    first,
                    repeated: layer,
                });
            }
        }
        Ok(Self {
            handles: handles.into(),
            indices,
        })
    }

    pub(super) fn index(&self, handle: TextureHandle) -> Option<u32> {
        self.indices.get(&handle).copied()
    }

    // Батч может пережить перепривязку. Тот же нулевой слой и размер ещё
    // не гарантируют прежний порядок остальных слоёв.
    pub(super) fn check_binding(
        &self,
        texture: &GpuSpriteTexture,
    ) -> Result<(), SpriteRenderError> {
        if texture
            .layers
            .as_deref()
            .is_some_and(|layers| std::ptr::eq(self, layers))
        {
            return Ok(());
        }
        let assets = texture.assets();
        for (index, &batch) in self.handles.iter().enumerate() {
            let gpu = assets.get(index).copied().unwrap_or(texture.asset());
            if batch != gpu {
                return Err(SpriteRenderError::BatchTextureMismatch { batch, gpu });
            }
        }
        Ok(())
    }
}

impl SpriteRenderer {
    /// Привязывает все слои и все мипы готовой текстуры без копирования пикселей.
    ///
    /// Передайте `array.view().texture()` и `array.sampler()` из
    /// `yuyib_render_texture::GpuTextureArray` на том же устройстве. Идентификаторы
    /// идут в порядке загрузки. У каждого слоя могут быть свои регионы атласа.
    /// Для своих ресурсов используйте RGBA8 linear или sRGB, прямую или непрозрачную
    /// альфу и обычный sampler без сравнения. Не уничтожайте текстуру через
    /// `Texture::destroy`, пока она используется.
    ///
    /// [`GpuSpriteTexture::prepare`] выбирает слой по идентификатору региона.
    /// Поле [`crate::SpriteDraw::layer`] задаёт только порядок наложения.
    ///
    /// # Errors
    /// Проверяет число и уникальность идентификаторов, формат и параметры привязки.
    /// Требуется синхронная валидация ресурсов WGPU, как у нативных DX12 и Vulkan.
    pub fn bind_texture_array(
        &self,
        handles: &[TextureHandle],
        texture: &wgpu::Texture,
        sampler: &wgpu::Sampler,
    ) -> Result<GpuSpriteTexture, SpriteArrayError2d> {
        let device = &self.pipelines.device;
        if texture.dimension() != wgpu::TextureDimension::D2 || texture.sample_count() != 1 {
            return Err(SpriteArrayError2d::InvalidDimensions);
        }
        let size = TextureSize::new(texture.width(), texture.height())
            .map_err(|_| SpriteArrayError2d::InvalidDimensions)?;
        if !matches!(
            texture.format(),
            wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Rgba8UnormSrgb
        ) {
            return Err(SpriteArrayError2d::UnsupportedFormat(texture.format()));
        }
        if !texture
            .usage()
            .contains(wgpu::TextureUsages::TEXTURE_BINDING)
        {
            return Err(SpriteArrayError2d::MissingTextureBinding);
        }
        let layers = SpriteLayers::new(
            handles,
            texture.depth_or_array_layers(),
            device.limits().max_texture_array_layers,
        )?;
        let pipeline = self.pipelines.array();
        // WGPU не раскрывает тип sampler. На нативных бэкендах результат
        // проверки bind group готов сразу, ждать завершения кадра не требуется.
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("yuyib sprite array"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let bind_group = pipeline.bind(device, &view, sampler);
        match pin!(scope.pop()).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(None) => {}
            Poll::Ready(Some(error)) => {
                return Err(SpriteArrayError2d::Validation(error.to_string()));
            }
            Poll::Pending => return Err(SpriteArrayError2d::ValidationPending),
        }
        Ok(GpuSpriteTexture {
            asset: handles[0],
            layers: Some(Arc::new(layers)),
            size,
            bind_group,
            _texture: texture.clone(),
            view,
            sampler: sampler.clone(),
        })
    }
}
