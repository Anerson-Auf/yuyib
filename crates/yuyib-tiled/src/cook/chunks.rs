#![doc = include_str!("chunks/README.md")]

mod atlases;
#[cfg(feature = "source-import")]
mod build;
pub mod edits;
pub(super) mod embedded;
mod index;
mod page;
pub mod stream;
mod window;

pub use atlases::{
    ChunkAtlasLimits, ChunkAtlasSet, MAX_ATLAS_IMAGES, MAX_ATLAS_PIXELS, MAX_ATLAS_SIDE,
    MAX_TOTAL_PNG_BYTES, MULTI_ATLAS_DIRECTORY_SCHEMA,
};
#[cfg(feature = "source-import")]
pub use build::{cook_chunk_atlas_pack, cook_chunk_atlases_pack, cook_chunk_pack};
pub use embedded::ChunkAtlas;

use std::{
    error::Error,
    fmt,
    io::{self, Read, Seek},
};

use super::{MapCookError, cell_bytes, limit};
use crate::{ImportedTiledMap, TiledRegion, chunk_cache::ChunkCache, objects::ObjectIndex};
pub(super) use atlases::Layout;
use index::{Catalog, Record};
use window::{Window, WindowLimits};
use yuyib_assets::CookManifest;
use yuyib_game_2d::TileFlip2d;

/// Версия записей каталога и чанков. Контейнер и YMAP версионируются отдельно.
pub const CHUNK_SCHEMA: u32 = 1;
/// Версия каталога YDIR со ссылкой на встроенный PNG. У самих чанков версия 1.
pub const ATLAS_DIRECTORY_SCHEMA: u32 = 2;
/// Сторона готового чанка в тайлах. Начала кратны этому числу и на отрицательных осях.
pub const CHUNK_SIDE: i32 = 32;
/// Максимальный размер всего пакета в байтах.
pub const MAX_PACK_BYTES: usize = 96 * 1024 * 1024;
/// Предел индекса контейнера в байтах.
pub const MAX_INDEX_BYTES: usize = 12 * 1024 * 1024;
/// Предел непустых чанков. Пустоты не занимают записей.
pub const MAX_CHUNKS: usize = 16_384;
/// Предел общего количества пар (чанк, непустой визуальный слой).
pub const MAX_LAYER_BLOCKS: usize = 16_384;
/// Предел ширины и высоты одного окна в тайлах.
pub const MAX_WINDOW_SIDE: u32 = 1024;
/// Предел ячеек во всех визуальных слоях одного окна.
pub const MAX_WINDOW_CELLS: usize = 1_048_576;
/// Предел байтов проверенных данных чанков в кэше.
pub const MAX_CACHE_BYTES: usize = 32 * 1024 * 1024;

const MAX_TEMPLATE: usize = 8 * 1024 * 1024;
const MAX_DIRECTORY: usize = 2 * 1024 * 1024;
const DIRECTORY_ID: &str = "yuyib.tiled.directory";
const PAGE_ID: &str = "yuyib.tiled.chunk";
const CELLS: usize = CHUNK_SIDE as usize * CHUNK_SIDE as usize;
const MASK: usize = CELLS / 8;
const HEADER: usize = 12;

type Result<T> = std::result::Result<T, ChunkError>;

/// Ограничения одного читателя. Хост может уменьшить пределы формата.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChunkLimits {
    /// Размер файла вместе с индексом и всеми записями.
    pub max_pack_bytes: usize,
    /// Длина JSON-индекса контейнера.
    pub max_index_bytes: usize,
    /// Количество непустых чанков во всём файле.
    pub max_chunks: usize,
    /// Сумма ячеек визуальных слоёв в окне.
    pub max_window_cells: usize,
    /// Бюджет данных LRU в байтах. Ноль отключает кэш.
    pub cache_bytes: usize,
}

impl Default for ChunkLimits {
    fn default() -> Self {
        Self {
            max_pack_bytes: MAX_PACK_BYTES,
            max_index_bytes: MAX_INDEX_BYTES,
            max_chunks: MAX_CHUNKS,
            max_window_cells: MAX_WINDOW_CELLS,
            cache_bytes: 8 * 1024 * 1024,
        }
    }
}

/// Ошибка чтения либо сборки. Частичное окно не возвращается.
#[derive(Debug)]
pub enum ChunkError {
    /// Ошибка диапазона, схемы, импорта, манифеста или лимита.
    Map(MapCookError),
    /// Ошибка чтения или позиционирования источника.
    Io(io::Error),
    /// Повреждён заголовок, каталог или описание окна.
    Invalid(&'static str),
    /// Ошибка содержимого одного чанка.
    Chunk {
        /// Левый верхний тайл чанка в мировых координатах.
        origin: [i32; 2],
        /// Причина отказа.
        reason: &'static str,
    },
}

impl From<MapCookError> for ChunkError {
    fn from(error: MapCookError) -> Self {
        Self::Map(error)
    }
}

impl From<io::Error> for ChunkError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl fmt::Display for ChunkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Map(error) => error.fmt(f),
            Self::Io(error) => error.fmt(f),
            Self::Invalid(reason) => write!(f, "invalid tiled chunk pack or window: {reason}"),
            Self::Chunk { origin, reason } => write!(f, "chunk at {origin:?}: {reason}"),
        }
    }
}

impl Error for ChunkError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Map(error) => Some(error),
            Self::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// Счётчики одного успешно собранного окна. Чтение индекса сюда не входит.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChunkStats {
    /// Непустые чанки, пересекающие окно.
    pub active_chunks: usize,
    /// Повторно использованные чанки без обращения к источнику.
    pub cache_hits: usize,
    /// Чанки, прочитанные и проверенные в текущем запросе.
    pub read_chunks: usize,
    /// Байт прочитано из записей чанков.
    pub read_bytes: usize,
    /// Вытеснения из кэша при сборке окна.
    pub evictions: usize,
    /// Число чанков в кэше после запроса.
    pub cached_chunks: usize,
    /// Сумма размеров записей в кэше после запроса.
    pub cache_bytes: usize,
}

/// Полное окно карты для обычной привязки текстур и навигации.
#[derive(Debug)]
pub struct ChunkFrame {
    /// Локальная сетка с исходным `tile_origin`.
    pub map: ImportedTiledMap,
    /// Фактический объём чтения и повторного использования.
    pub stats: ChunkStats,
}

/// Синхронный читатель неизменяемого пакета. Для чтения в пуле приложения
/// используйте [`Self::into_stream`].
pub struct ChunkMap<R> {
    reader: R,
    catalog: Catalog,
    objects: ObjectIndex,
    cache: ChunkCache<u8>,
    max_window_cells: usize,
}

impl<R: Read + Seek> ChunkMap<R> {
    /// Читает индекс и общие данные с ограничениями по умолчанию.
    ///
    /// # Errors
    /// Возвращает [`ChunkError`] при сбое ввода, нарушении формата или лимита.
    pub fn open(reader: R) -> Result<Self> {
        Self::open_with_limits(reader, ChunkLimits::default())
    }

    /// Проверяет все диапазоны при открытии. Данные чанков читаются по запросу.
    ///
    /// # Errors
    /// Некорректный индекс, превышение бюджета, ошибка манифеста или ввода.
    pub fn open_with_limits(reader: R, limits: ChunkLimits) -> Result<Self> {
        Self::open_with_png_limit(reader, limits, MAX_TOTAL_PNG_BYTES)
    }

    /// Ограничивает суммарную длину PNG до выделения их буферов.
    /// Ноль разрешает только пакеты без PNG. Общий предел файла включает PNG.
    ///
    /// # Errors
    /// Как [`Self::open_with_limits`]. Каждый PNG по-прежнему ограничен
    /// [`MAX_PNG_BYTES`](super::atlas::MAX_PNG_BYTES).
    pub fn open_with_png_limit(
        reader: R,
        limits: ChunkLimits,
        max_png_bytes: usize,
    ) -> Result<Self> {
        Self::open_with_atlas_limits(
            reader,
            limits,
            ChunkAtlasLimits {
                max_png_bytes,
                // The original single-image API delegated the pixel budget to the host.
                max_pixels: usize::MAX,
                ..ChunkAtlasLimits::default()
            },
        )
    }

    /// Ограничивает также число, сжатый объём и сумму площадей изображений.
    /// Явный предел пикселей применяется и к старому пакету с одним PNG.
    ///
    /// # Errors
    /// Ошибки [`Self::open_with_limits`], неверные ссылки или превышение бюджетов атласов.
    pub fn open_with_atlas_limits(
        mut reader: R,
        limits: ChunkLimits,
        atlas_limits: ChunkAtlasLimits,
    ) -> Result<Self> {
        limit("chunk cache bytes", limits.cache_bytes, MAX_CACHE_BYTES)?;
        let (catalog, objects) = index::open(&mut reader, limits, atlas_limits)?;
        Ok(Self {
            reader,
            catalog,
            objects,
            cache: ChunkCache::new(limits.cache_bytes),
            max_window_cells: limits.max_window_cells.min(MAX_WINDOW_CELLS),
        })
    }

    /// Встроенные изображения и соответствие тайлсетам, пока набор не передан приложению.
    #[must_use]
    pub fn atlases(&self) -> Option<&ChunkAtlasSet> {
        self.catalog.atlases.as_ref()
    }

    /// Однократно передаёт все PNG без копирования. Работает и с одним тайлсетом.
    pub fn take_atlases(&mut self) -> Option<ChunkAtlasSet> {
        self.catalog.atlases.take()
    }

    /// Возвращает встроенный атлас только для карты с одним тайлсетом.
    #[must_use]
    pub fn atlas(&self) -> Option<&ChunkAtlas> {
        self.atlases()?.as_single()
    }

    /// Передаёт PNG без копирования и повторного чтения. После [`Self::into_stream`]
    /// незабранный атлас доступен через [`stream::ChunkStream::take_atlas`].
    pub fn take_atlas(&mut self) -> Option<ChunkAtlas> {
        ChunkAtlasSet::take_single(&mut self.catalog.atlases)
    }

    /// Число непустых чанков во всём пакете.
    #[must_use]
    pub fn chunk_count(&self) -> usize {
        self.catalog.pages.len()
    }

    /// Общий манифест YMAP с логическими именами зависимостей.
    #[must_use]
    pub fn manifest(&self) -> &CookManifest {
        &self.catalog.manifest
    }

    /// Размер тайла в пикселях.
    #[must_use]
    pub fn tile_pixel_size(&self) -> [u32; 2] {
        self.catalog.template.tile_pixel_size
    }

    /// Объём данных чанков, оставшихся в памяти между запросами.
    #[must_use]
    pub fn cache_bytes(&self) -> usize {
        self.cache.bytes()
    }

    /// Проверяет каждый чанк с повторным чтением в обход LRU. Окно не создаётся.
    ///
    /// # Errors
    /// Останавливается на первой ошибке чтения, контрольной суммы или данных.
    pub fn verify_all(&mut self) -> Result<()> {
        let map = &self.catalog.template;
        for (&origin, entry) in &self.catalog.pages {
            entry.read(&mut self.reader, origin, map)?;
        }
        Ok(())
    }

    /// Читает окно камеры в мировых единицах с осью Y вниз и без запаса.
    ///
    /// # Errors
    /// Некорректная камера либо ошибка [`Self::load`].
    pub fn load_camera(
        &mut self,
        center: [f64; 2],
        viewport: [f64; 2],
        tile_size: [f64; 2],
    ) -> Result<ChunkFrame> {
        let window =
            TiledRegion::from_camera(center, viewport, tile_size).map_err(ChunkError::Invalid)?;
        self.load(window)
    }

    /// Читает прямоугольник в тайлах. Промахи кэша выполняют синхронный ввод.
    /// При ошибке в кэше могут остаться уже проверенные чанки.
    ///
    /// # Errors
    /// Пустое окно, переполнение, превышение лимитов, повреждение чанка или ошибка ввода.
    pub fn load(&mut self, window: TiledRegion) -> Result<ChunkFrame> {
        let mut work = Window::prepare(self, window)?;
        work.advance(self, usize::MAX, || false)?;
        Ok(work.finish(self))
    }
}
