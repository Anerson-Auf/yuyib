//! The world directory and each YMAP stay unchanged. Image records are
//! addressed by fingerprints already covered by the maps' manifest stamps.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use yuyib_2d::{Texture, TextureHandle};
use yuyib_assets::{Assets, CookManifest, YPackDecodeLimits, content_hash_blake3};
#[cfg(feature = "source-import")]
use yuyib_assets::{ImportSource, YPackEntry, encode_ypack};

use super::{
    LdtkWorldPack, LoadedLdtkLevels2d, MAX_LAYOUT_BYTES, MAX_LEVEL_BYTES, MAX_WORLD_LEVELS,
    MAX_WORLD_PACK_BYTES, Result, WorldError, limit,
    pack::{CheckedWorld, DIRECTORY_ID, MAX_INDEX_BYTES},
};
use crate::cook::{
    MAP_COOKER_ID, MapCookError,
    atlas::{self, AtlasLimits, AtlasSet, MAX_ATLAS_IMAGES, atlas_error},
    chunks::Layout,
    pack,
};

/// Одна раскладка, до 64 карт и до 64 уникальных PNG.
pub const MAX_WORLD_ATLAS_ENTRIES: usize = 1 + MAX_WORLD_LEVELS + MAX_ATLAS_IMAGES;

const LIMITS: YPackDecodeLimits = YPackDecodeLimits {
    max_index_bytes: MAX_INDEX_BYTES,
    max_entries: MAX_WORLD_ATLAS_ENTRIES,
    max_artifact_bytes: MAX_WORLD_PACK_BYTES,
};

/// Самодостаточный мир `LDtk`. Карты и сжатые PNG принадлежат пакету.
/// Сетки этажей разворачиваются по запросу через [`Self::bind_levels`].
pub struct LdtkAtlasWorldPack {
    /// Раскладка и готовые карты в порядке проекта.
    pub world: LdtkWorldPack,
    /// Общие PNG в порядке первой ссылки из отсортированных URI.
    /// На каждый URI приходится одна строка привязки независимо от числа этажей.
    pub atlases: AtlasSet,
}

impl fmt::Debug for LdtkAtlasWorldPack {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LdtkAtlasWorldPack")
            .field("world", &self.world)
            .field("images", &self.atlases.images().len())
            .finish()
    }
}

impl LdtkAtlasWorldPack {
    /// Открывает один `YPack` из памяти без обращения к путям проекта.
    /// До чтения файла ограничьте его размер через [`MAX_WORLD_PACK_BYTES`].
    ///
    /// # Errors
    /// Для мира без изображений используйте [`LdtkWorldPack::open`]. Отсутствие
    /// PNG, ошибки манифеста, повреждения и превышение бюджета отклоняют пакет.
    pub fn open(bytes: &[u8]) -> Result<Self> {
        Self::open_with_limits(bytes, LIMITS, AtlasLimits::default())
    }

    /// Проверяет все зависимости и PNG до копирования карт и изображений.
    /// Лимиты хоста могут только уменьшать пределы формата. В общий бюджет
    /// записей входят раскладка, все YMAP и уникальные сжатые PNG.
    ///
    /// # Errors
    /// Помимо ошибок [`Self::open`] возвращает ошибку при превышении одного
    /// из бюджетов хоста. Декодирование пикселей с проверкой CRC выполняет хост.
    pub fn open_with_limits(
        bytes: &[u8],
        limits: YPackDecodeLimits,
        atlases: AtlasLimits,
    ) -> Result<Self> {
        limit("world pack bytes", bytes.len(), MAX_WORLD_PACK_BYTES)?;
        let records = pack::records::<MAX_WORLD_ATLAS_ENTRIES>(
            bytes,
            limits.max_index_bytes.min(MAX_INDEX_BYTES),
        )?;
        limit("world pack entries", records.len(), limits.max_entries)?;
        let payload = records.iter().map(|r| r.data.len()).sum();
        limit("world payload bytes", payload, limits.max_artifact_bytes)?;
        for record in &records {
            match record.manifest.key.cooker_id.as_str() {
                DIRECTORY_ID => limit("world layout bytes", record.data.len(), MAX_LAYOUT_BYTES)?,
                MAP_COOKER_ID => limit("encoded level bytes", record.data.len(), MAX_LEVEL_BYTES)?,
                atlas::ATLAS_COOKER_ID => {}
                _ => return Err(WorldError::Invalid("unexpected world atlas record")),
            }
        }
        let (pngs, maps): (Vec<_>, Vec<_>) = records
            .into_iter()
            .partition(|r| r.manifest.key.cooker_id == atlas::ATLAS_COOKER_ID);
        let images = atlas::png_records(&pngs, atlases)?;
        for record in pngs.iter().chain(&maps) {
            if content_hash_blake3(record.data) != record.hash {
                return Err(WorldError::Invalid("world atlas record checksum mismatch"));
            }
        }
        let mut links = Links::default();
        let world = CheckedWorld::read(
            maps.into_iter()
                .map(|record| (record.manifest, record.data)),
            Some(&mut links),
        )?;
        let layout = links.layout(atlases.max_pixels)?;
        let checked = layout.check_images(&images).map_err(atlas_error)?;
        Ok(Self {
            world: world.into_world(),
            atlases: checked.into_set(),
        })
    }

    /// Выбирает этажи по `iid`. Передайте по одному дескриптору на элемент
    /// `atlases.images()`. Общие текстуры повторно загружать не требуется.
    ///
    /// # Errors
    /// Отклоняет неверное число дескрипторов. Для выбранных этажей действуют
    /// все проверки [`LdtkWorldPack::bind_levels`], включая размеры текстур.
    pub fn bind_levels(
        &self,
        iids: &[&str],
        textures: &Assets<Texture>,
        handles: &[TextureHandle],
        units_per_pixel: [f32; 2],
    ) -> Result<LoadedLdtkLevels2d> {
        let bindings = self
            .atlases
            .texture_bindings(handles)
            .map_err(|_| WorldError::Invalid("expected one handle per unique world PNG"))?;
        self.world
            .bind_levels(iids, textures, &bindings, units_per_pixel)
    }
}

/// Собирает стандартный `YPack` с раскладкой `LDtk`, картами и всеми их PNG.
/// Передайте ровно один вход на каждый URI внешнего уровня или изображения.
/// Повторяющиеся PNG под разными именами занимают одну запись.
///
/// # Errors
/// Ошибка импорта, конфликт имён, лишний или пропущенный вход, неверные
/// размеры, CRC и превышение бюджета прерывают сборку всего мира.
#[cfg(feature = "source-import")]
pub fn cook_ldtk_world_with_atlases(
    source: ImportSource<'_>,
    inputs: &[ImportSource<'_>],
    limits: crate::TiledImportLimits,
) -> Result<Vec<u8>> {
    atlas::check_inputs(source, inputs)?;
    super::pack::build(source, inputs, limits, Some(Links::default()))
}

// LDtk stamps every used image URI and at most one external level per map.
// Resolve roles from the tilesets, never from extensions or filesystem paths.
#[derive(Default)]
pub(super) struct Links {
    images: BTreeMap<String, ([u32; 2], String)>,
    documents: BTreeSet<String>,
}

impl Links {
    pub(super) fn add<'a>(
        &mut self,
        iid: &str,
        sets: impl Iterator<Item = (&'a str, [u32; 2])>,
        manifest: &CookManifest,
    ) -> Result<()> {
        let failure = |why| WorldError::Level(iid.to_owned(), MapCookError::Invalid(why));
        let mut used = BTreeSet::new();
        for (uri, size) in sets {
            if self.documents.contains(uri) {
                return Err(failure("world URI used as both level and image"));
            }
            let slot = manifest
                .dependencies
                .binary_search_by(|name| name.as_str().cmp(uri))
                .map_err(|_| failure("world PNG missing from level dependencies"))?;
            let hash = &manifest.dependency_fingerprints[slot];
            if let Some((prior_size, prior_hash)) = self.images.get(uri) {
                if prior_size != &size || prior_hash != hash {
                    return Err(WorldError::Texture(
                        uri.to_owned(),
                        "inconsistent world PNG size or fingerprint",
                    ));
                }
            } else {
                limit("world image URIs", self.images.len() + 1, MAX_ATLAS_IMAGES)?;
                self.images.insert(uri.to_owned(), (size, hash.clone()));
            }
            used.insert(uri);
        }
        if used.is_empty() {
            return Err(failure("world level has no tilesets"));
        }
        let mut external = false;
        for name in &manifest.dependencies {
            if !used.contains(name.as_str()) {
                if external {
                    return Err(failure("multiple external documents for one level"));
                }
                if self.images.contains_key(name) || !self.documents.insert(name.clone()) {
                    return Err(failure("ambiguous external world level URI"));
                }
                external = true;
            }
        }
        Ok(())
    }

    pub(super) fn layout(self, max_pixels: usize) -> Result<Layout> {
        Ok(Layout::from_world(self.images, max_pixels).map_err(atlas_error)?)
    }

    #[cfg(feature = "source-import")]
    pub(super) fn encode(
        self,
        mut entries: Vec<YPackEntry>,
        inputs: &crate::cook::cache::Inputs<'_>,
        maps_bytes: usize,
    ) -> Result<Vec<u8>> {
        // build_artifact already required all dependencies of each level.
        if self.images.len() + self.documents.len() != inputs.len() {
            return Err(WorldError::Invalid("unexpected world atlas input"));
        }
        let layout = self.layout(atlas::MAX_ATLAS_PIXELS)?;
        let png_bytes = layout.check_inputs(inputs).map_err(atlas_error)?;
        let payload = maps_bytes + png_bytes;
        limit("world payload bytes", payload, MAX_WORLD_PACK_BYTES)?;
        let (_, pngs) = layout.encode(inputs);
        entries.extend(pngs.into_iter().map(atlas::entry));
        let bytes = encode_ypack(&entries).map_err(WorldError::Pack)?;
        limit(
            "world index bytes",
            bytes.len() - 12 - payload,
            MAX_INDEX_BYTES,
        )?;
        limit("world pack bytes", bytes.len(), MAX_WORLD_PACK_BYTES)?;
        Ok(bytes)
    }
}
