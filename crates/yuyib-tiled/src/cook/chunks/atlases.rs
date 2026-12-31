//! Shared images for a seekable map. The YMAP template owns the tileset order.
//! Keys name host inputs. They are never interpreted as paths.

mod table;

use super::{ChunkAtlas, Result, limit};
use crate::{TiledBindError, cook::MAX_TILESETS};
use yuyib_2d::TextureHandle;

pub(in crate::cook) use table::Layout;

/// Версия каталога с таблицей ссылок на несколько PNG.
pub const MULTI_ATLAS_DIRECTORY_SCHEMA: u32 = 3;
/// Верхняя граница числа уникальных изображений в пакете.
pub const MAX_ATLAS_IMAGES: usize = MAX_TILESETS;
/// Общий предел сжатых PNG в байтах. Сохраняется и предел на каждый PNG.
pub const MAX_TOTAL_PNG_BYTES: usize = 32 * 1024 * 1024;
/// Суммарная площадь уникальных изображений. Для `RGBA8` это `64 МиБ` пикселей.
pub const MAX_ATLAS_PIXELS: usize = 16_777_216;
/// Максимальная ширина или высота изображения в наборе PNG.
pub const MAX_ATLAS_SIDE: usize = 8192;

/// Дополнительные бюджеты читателя. Повторные ссылки не расходуют их дважды.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkAtlasLimits {
    /// Число записей PNG во всём пакете.
    pub max_images: usize,
    /// Общая длина сжатых PNG в байтах.
    pub max_png_bytes: usize,
    /// Сумма произведений ширины на высоту до декодирования.
    pub max_pixels: usize,
}

impl Default for ChunkAtlasLimits {
    fn default() -> Self {
        Self {
            max_images: MAX_ATLAS_IMAGES,
            max_png_bytes: MAX_TOTAL_PNG_BYTES,
            max_pixels: MAX_ATLAS_PIXELS,
        }
    }
}

impl ChunkAtlasLimits {
    pub(in crate::cook) fn check_lengths(
        self,
        lengths: impl ExactSizeIterator<Item = usize>,
    ) -> crate::cook::Result<()> {
        limit(
            "PNG count",
            lengths.len(),
            self.max_images.min(MAX_ATLAS_IMAGES),
        )?;
        let mut total = 0usize;
        for len in lengths {
            limit("PNG bytes", len, crate::cook::atlas::MAX_PNG_BYTES)?;
            total = total.saturating_add(len);
        }
        limit(
            "total PNG bytes",
            total,
            self.max_png_bytes.min(MAX_TOTAL_PNG_BYTES),
        )?;
        Ok(())
    }
}

/// Изображения в порядке URI. Для одной карты ссылки следуют порядку тайлсетов,
/// для мира строки таблицы соответствуют уникальным URI в порядке сортировки.
/// Для каждого уникального содержимого хранится только один сжатый PNG.
#[derive(Debug, Eq, PartialEq)]
pub struct ChunkAtlasSet {
    images: Vec<ChunkAtlas>,
    bindings: Vec<(String, usize)>,
}

impl ChunkAtlasSet {
    pub(super) fn single(image: ChunkAtlas) -> Self {
        Self {
            bindings: vec![(image.image_uri.clone(), 0)],
            images: vec![image],
        }
    }

    pub(super) fn as_single(&self) -> Option<&ChunkAtlas> {
        (self.bindings.len() == 1).then(|| &self.images[0])
    }

    pub(super) fn take_single(set: &mut Option<Self>) -> Option<ChunkAtlas> {
        set.as_ref()?.as_single()?;
        set.take()?.images.pop()
    }

    /// Уникальные PNG в порядке первой ссылки из отсортированных URI.
    /// При совпадении байтов `image_uri` содержит первый URI группы.
    #[must_use]
    pub fn images(&self) -> &[ChunkAtlas] {
        &self.images
    }

    /// Индекс в [`Self::images`] по строке привязки. Для одной карты это номер
    /// тайлсета в YMAP, для мира номер уникального URI в порядке сортировки.
    /// Повторные ссылки дают один индекс. За пределами таблицы вернётся `None`.
    #[must_use]
    pub fn image_index(&self, tileset: usize) -> Option<usize> {
        self.bindings.get(tileset).map(|&(_, index)| index)
    }

    /// Ищет изображение по точному URI, включая имена с общим содержимым.
    #[must_use]
    pub fn get(&self, uri: &str) -> Option<&ChunkAtlas> {
        self.bindings
            .iter()
            .find(|(name, _)| name == uri)
            .map(|&(_, index)| &self.images[index])
    }

    /// Принимает один дескриптор на элемент [`Self::images`]. Возвращает пары
    /// в порядке тайлсетов одной карты либо по одному разу на URI для мира.
    /// Если изображение используется несколько раз, повторяется только дескриптор.
    ///
    /// # Errors
    /// [`TiledBindError::TextureCount`], если число дескрипторов не совпадает с числом PNG.
    pub fn texture_bindings(
        &self,
        handles: &[TextureHandle],
    ) -> std::result::Result<Vec<(&str, TextureHandle)>, TiledBindError> {
        if handles.len() != self.images.len() {
            return Err(TiledBindError::TextureCount {
                expected: self.images.len(),
                actual: handles.len(),
            });
        }
        Ok(self
            .bindings
            .iter()
            .map(|(uri, index)| (uri.as_str(), handles[*index]))
            .collect())
    }
}
