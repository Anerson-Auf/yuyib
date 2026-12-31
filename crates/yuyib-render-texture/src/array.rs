//! Подготовка массива однотипных тайлов без зависимости от устройства.

use std::{error::Error, fmt};

use yuyib_2d::{Texture, TextureAlphaMode, TextureSize};

#[cfg(test)]
mod tests;

use super::{
    GpuTexture, PreparedTextureUpload, TextureSampler, TextureSamplingDiagnostics,
    TextureUploadError, mip_count, rgba8_len, wgpu,
};

/// Лимиты на один массив. Проверяются до копирования тайлов и построения мипов.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureArrayLimits {
    /// Максимальная ширина и высота тайла. По умолчанию 8192.
    pub max_dimension: u32,
    /// Максимальное число слоёв. По умолчанию 256.
    pub max_layers: u32,
    /// Сумма полезных байтов RGBA8 всех уровней. По умолчанию `64 МиБ`.
    pub max_bytes: u64,
    /// Сумма размеров уровней с шагом строки, кратным 256. По умолчанию `128 МиБ`.
    /// Это оценка для планирования копирования, фактическое выделение памяти зависит от драйвера.
    pub max_aligned_bytes: u64,
}

impl Default for TextureArrayLimits {
    fn default() -> Self {
        Self {
            max_dimension: 8192,
            max_layers: 256,
            max_bytes: 64 << 20,
            max_aligned_bytes: 128 << 20,
        }
    }
}

/// Массив тайлов, подготовленный на CPU. Внутри каждого уровня слои идут в порядке входа.
///
/// ```
/// use yuyib_2d::{Texture, TextureSize};
/// use yuyib_render_texture::{PreparedTextureArrayUpload, TextureSamplingPreset};
///
/// let tile = Texture::new(TextureSize::new(2, 1)?);
/// let layers = [(&tile, &[255; 8][..]), (&tile, &[0; 8][..])];
/// let prepared = PreparedTextureArrayUpload::rgba8(
///     &layers, TextureSamplingPreset::Balanced.sampler(), Default::default(),
/// )?;
/// assert_eq!((prepared.layer_count(), prepared.mip_level_count()), (2, 2));
/// assert_eq!(prepared.resident_bytes(), 24);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct PreparedTextureArrayUpload {
    pub(super) prepared: PreparedTextureUpload,
    pub(super) layers: u32,
    aligned_bytes: u64,
}

impl PreparedTextureArrayUpload {
    /// Принимает плотно упакованные RGBA8 в порядке строк сверху вниз.
    /// Для [`yuyib_image::DecodedImage`] передайте `(image.texture(), image.pixels())`.
    /// У всех слоёв должны совпадать размер, цветовое пространство и представление альфы.
    /// Для `Opaque` альфа принудительно равна 255. Для `Straight` цвета усредняются
    /// в линейном пространстве с весом по альфе отдельно внутри каждого слоя.
    ///
    /// # Errors
    ///
    /// [`TextureArrayError`] указывает причину отказа и индекс некорректного слоя.
    /// Пустой массив и предварительно умноженная альфа не поддерживаются.
    pub fn rgba8(
        layers: &[(&Texture, &[u8])],
        sampler: TextureSampler,
        limits: TextureArrayLimits,
    ) -> Result<Self, TextureArrayError> {
        let &(metadata, _) = layers.first().ok_or(TextureArrayError::Empty)?;
        let count = u32::try_from(layers.len())
            .ok()
            .filter(|&n| n <= limits.max_layers)
            .ok_or(TextureArrayError::LayerLimit {
                layers: layers.len(),
                maximum: limits.max_layers,
            })?;
        let size = metadata.size();
        if size.width().max(size.height()) > limits.max_dimension {
            return Err(TextureArrayError::DimensionLimit {
                size,
                maximum: limits.max_dimension,
            });
        }
        if metadata.alpha_mode() == TextureAlphaMode::Premultiplied {
            return Err(TextureArrayError::PremultipliedAlpha);
        }
        let expected = rgba8_len(size).map_err(TextureArrayError::Layout)?;
        let (bytes, aligned_bytes) = footprint(size, count, mip_count(size, sampler))?;
        if bytes > limits.max_bytes {
            return Err(TextureArrayError::ByteLimit {
                required: bytes,
                maximum: limits.max_bytes,
            });
        }
        if aligned_bytes > limits.max_aligned_bytes {
            return Err(TextureArrayError::AlignedByteLimit {
                required: aligned_bytes,
                maximum: limits.max_aligned_bytes,
            });
        }
        for (layer, &(other, pixels)) in layers.iter().enumerate() {
            if other != metadata {
                return Err(TextureArrayError::MetadataMismatch {
                    layer,
                    expected: metadata.clone(),
                    actual: other.clone(),
                });
            }
            if pixels.len() != expected {
                return Err(TextureArrayError::LengthMismatch {
                    layer,
                    expected,
                    actual: pixels.len(),
                });
            }
        }

        let mut packed = Vec::with_capacity(expected * layers.len());
        for &(_, pixels) in layers {
            packed.extend_from_slice(pixels);
        }
        if metadata.alpha_mode() == TextureAlphaMode::Opaque {
            for pixel in packed.as_chunks_mut::<4>().0 {
                pixel[3] = 255;
            }
        }
        let prepared = PreparedTextureUpload::from_validated(metadata, packed, sampler);
        debug_assert_eq!(prepared.resident_bytes(), bytes);
        Ok(Self {
            prepared,
            layers: count,
            aligned_bytes,
        })
    }

    /// Общие метаданные одного тайла.
    #[must_use]
    pub const fn metadata(&self) -> &Texture {
        &self.prepared.metadata
    }

    /// Число слоёв, одинаковое на каждом уровне.
    #[must_use]
    pub const fn layer_count(&self) -> u32 {
        self.layers
    }

    /// Число мип-уровней, включая исходный.
    #[must_use]
    pub const fn mip_level_count(&self) -> u32 {
        self.prepared.mip_level_count()
    }

    /// Полезные байты RGBA8 всех слоёв и уровней без выравнивания.
    #[must_use]
    pub const fn resident_bytes(&self) -> u64 {
        self.prepared.resident_bytes()
    }

    /// Объём копирования при выравнивании каждой строки до 256 байт.
    #[must_use]
    pub const fn aligned_bytes(&self) -> u64 {
        self.aligned_bytes
    }
}

fn footprint(size: TextureSize, layers: u32, levels: u32) -> Result<(u64, u64), TextureArrayError> {
    let alignment = u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let mut width = u64::from(size.width());
    let mut height = u64::from(size.height());
    let (mut bytes, mut aligned) = (0_u64, 0_u64);
    for _ in 0..levels {
        let row = width * 4;
        let rows = height * u64::from(layers);
        let add = |total: u64, pitch: u64| {
            pitch
                .checked_mul(rows)
                .and_then(|n| total.checked_add(n))
                .filter(|&n| isize::try_from(n).is_ok())
                .ok_or(TextureArrayError::SizeOverflow)
        };
        bytes = add(bytes, row)?;
        aligned = add(aligned, row.next_multiple_of(alignment))?;
        width = (width / 2).max(1);
        height = (height / 2).max(1);
    }
    Ok((bytes, aligned))
}

/// Представление WGPU `D2Array` для WGSL `texture_2d_array<f32>`, даже для одного слоя.
/// Привязывайте его только на устройстве, которому принадлежит [`crate::TextureUploader`].
pub struct GpuTextureArray {
    pub(super) texture: GpuTexture,
    pub(super) layers: u32,
}

impl GpuTextureArray {
    /// Общие метаданные исходных тайлов.
    #[must_use]
    pub const fn metadata(&self) -> &Texture {
        self.texture.metadata()
    }

    /// Допустимы индексы слоя из `0..layer_count()`.
    #[must_use]
    pub const fn layer_count(&self) -> u32 {
        self.layers
    }

    /// Формат с учётом цветового пространства.
    #[must_use]
    pub const fn format(&self) -> wgpu::TextureFormat {
        self.texture.format()
    }

    /// Политика фильтрации до применения ограничений устройства.
    #[must_use]
    pub const fn sampler_settings(&self) -> TextureSampler {
        self.texture.sampler_settings()
    }

    /// Число уровней и фактическая анизотропия.
    #[must_use]
    pub const fn sampling_diagnostics(&self) -> TextureSamplingDiagnostics {
        self.texture.sampling_diagnostics()
    }

    /// Все слои и мипы для одной привязки материала.
    #[must_use]
    pub const fn view(&self) -> &wgpu::TextureView {
        self.texture.view()
    }

    /// Sampler с ограничением LOD по числу загруженных уровней.
    #[must_use]
    pub const fn sampler(&self) -> &wgpu::Sampler {
        self.texture.sampler()
    }
}

/// Ошибка подготовки массива на CPU. Индексы слоёв начинаются с нуля.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
pub enum TextureArrayError {
    /// Массив должен содержать хотя бы один тайл.
    Empty,
    /// Число слоёв превышает лимит.
    LayerLimit {
        /// Получено слоёв.
        layers: usize,
        /// Лимит подготовки.
        maximum: u32,
    },
    /// Ширина или высота слоя превышает лимит.
    DimensionLimit {
        /// Размер слоя.
        size: TextureSize,
        /// Лимит каждой стороны.
        maximum: u32,
    },
    /// Неподдерживаемое представление альфы.
    PremultipliedAlpha,
    /// Размер тайла или шаг строки невозможно представить.
    Layout(TextureUploadError),
    /// Размер массива с учётом мипов или выравнивания невозможно представить.
    SizeOverflow,
    /// Превышен бюджет полезных данных.
    ByteLimit {
        /// Требуемые байты RGBA8.
        required: u64,
        /// Бюджет в байтах.
        maximum: u64,
    },
    /// Превышен бюджет копирования с выравниванием.
    AlignedByteLimit {
        /// Требуемые байты с выравниванием.
        required: u64,
        /// Бюджет в байтах.
        maximum: u64,
    },
    /// Метаданные не совпали с первым слоем.
    MetadataMismatch {
        /// Индекс слоя.
        layer: usize,
        /// Метаданные первого слоя.
        expected: Texture,
        /// Метаданные этого слоя.
        actual: Texture,
    },
    /// Длина RGBA8 не соответствует размеру тайла.
    LengthMismatch {
        /// Индекс слоя.
        layer: usize,
        /// Размер по метаданным.
        expected: usize,
        /// Фактический размер в байтах.
        actual: usize,
    },
}

impl fmt::Display for TextureArrayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("texture array has no layers"),
            Self::LayerLimit { layers, maximum } => {
                write!(f, "{layers} layers exceed limit {maximum}")
            }
            Self::DimensionLimit { size, maximum } => write!(
                f,
                "{}x{} tile exceeds limit {maximum}",
                size.width(),
                size.height()
            ),
            Self::PremultipliedAlpha => {
                f.write_str("texture arrays require straight or opaque alpha")
            }
            Self::Layout(error) => error.fmt(f),
            Self::SizeOverflow => f.write_str("texture array byte size overflows"),
            Self::ByteLimit { required, maximum } => {
                write!(f, "texture array needs {required} bytes, limit {maximum}")
            }
            Self::AlignedByteLimit { required, maximum } => write!(
                f,
                "aligned texture array needs {required} bytes, limit {maximum}"
            ),
            Self::MetadataMismatch {
                layer,
                expected,
                actual,
            } => write!(f, "layer {layer} has {actual:?}, expected {expected:?}"),
            Self::LengthMismatch {
                layer,
                expected,
                actual,
            } => write!(f, "layer {layer} has {actual} bytes, expected {expected}"),
        }
    }
}

impl Error for TextureArrayError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        if let Self::Layout(error) = self {
            Some(error)
        } else {
            None
        }
    }
}
