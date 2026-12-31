use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
    sync::Arc,
};

use yuyib_assets::{CookManifest, content_hash_blake3};

use super::{
    super::{
        Directory, MAX_LAYOUT_BYTES, MAX_LEVEL_BYTES, MAX_WORLD_ATLAS_ENTRIES,
        MAX_WORLD_PACK_BYTES, WorldError,
        atlases::Links,
        pack::{DIRECTORY_ID, MAX_INDEX_BYTES},
    },
    Result,
};
use crate::{
    LdtkWorld2d,
    cook::{
        MAP_COOKER_ID, MapCookError,
        atlas::{self, AtlasLimits},
        chunks::embedded,
        limit,
        pack::{self, Span},
    },
};
use WorldError::Invalid;

/// Слот одного уникального PNG в том же порядке, что у `LdtkAtlasWorldPack`.
pub struct LdtkAtlasInfo {
    /// Первый логический URI этого содержимого. Не используется для ввода-вывода.
    pub image_uri: String,
    /// Ширина и высота из IHDR. Пиксели загружает хост после выдачи этажа.
    pub image_pixel_size: [u32; 2],
    pub(super) span: Span,
}

impl LdtkAtlasInfo {
    /// Размер сжатого PNG плюс резерв на одну копию пикселей RGBA8.
    #[must_use]
    pub fn bytes(&self) -> usize {
        let [w, h] = self.image_pixel_size.map(|v| v as usize);
        self.span.len + 4 * w * h
    }
}

pub(super) struct Level {
    pub span: Span,
    pub stamp: String,
    pub origin: [i32; 2],
    pub bindings: Vec<(String, usize)>,
}

pub(super) struct Catalog {
    pub world_id: String,
    pub directory: Directory,
    pub levels: Vec<Level>,
    pub images: Vec<LdtkAtlasInfo>,
    pub opening_bytes: usize,
}

/// Открытый неизменяемый файл мира. Содержимое этажей ещё не прочитано.
pub struct LdtkWorldReader<R> {
    pub(super) reader: R,
    pub(super) catalog: Arc<Catalog>,
}

impl<R: Read + Seek> LdtkWorldReader<R> {
    /// Читает индекс, раскладку и 33 байта заголовка каждого уникального PNG.
    /// Вызывайте вне кадра. Формат совпадает с `LdtkAtlasWorldPack`.
    ///
    /// # Errors
    /// Ошибки чтения, структуры, бюджета, отсутствующие или лишние записи.
    /// Тела карт и PNG проверяются при первом запросе и после вытеснения.
    pub fn open(reader: R) -> Result<Self> {
        Self::open_with_limits(reader, AtlasLimits::default())
    }

    /// Ограничивает также число, сжатые байты и пиксели PNG всего мира.
    ///
    /// # Errors
    /// Ошибки [`Self::open`] или превышение более строгого лимита хоста.
    pub fn open_with_limits(mut reader: R, limits: AtlasLimits) -> Result<Self> {
        let size = usize::try_from(reader.seek(SeekFrom::End(0))?)
            .map_err(|_| Invalid("world pack length overflow"))?;
        limit("world pack bytes", size, MAX_WORLD_PACK_BYTES)?;
        reader.rewind()?;
        let mut header = [0; 12];
        reader.read_exact(&mut header)?;
        let len = pack::index_length(&header, MAX_INDEX_BYTES)?;
        let start = header.len() + len;
        let payload = size.checked_sub(start).ok_or(MapCookError::Truncated)?;
        let mut index = vec![0; len];
        reader.read_exact(&mut index)?;
        let spans = pack::spans::<MAX_WORLD_ATLAS_ENTRIES>(&index, payload)?;
        let mut entries = Entries::default();
        for (mut span, manifest) in spans {
            span.offset += start as u64;
            entries.add(span, manifest)?;
        }
        let catalog = entries.resolve(&mut reader, limits, start)?;
        Ok(Self {
            reader,
            catalog: Arc::new(catalog),
        })
    }

    /// Раскладка в порядке проекта с постоянными ID.
    #[must_use]
    pub fn layout(&self) -> &LdtkWorld2d {
        &self.catalog.directory.layout
    }

    /// По одному дескриптору текстуры на слот, включая общие изображения.
    #[must_use]
    pub fn atlases(&self) -> &[LdtkAtlasInfo] {
        &self.catalog.images
    }
}

#[derive(Default)]
struct Entries {
    world: Option<(Span, CookManifest)>,
    maps: BTreeMap<String, (Span, CookManifest)>,
    images: BTreeMap<String, (Span, [u32; 2])>,
}

impl Entries {
    fn add(&mut self, span: Span, manifest: CookManifest) -> Result<()> {
        match manifest.key.cooker_id.as_str() {
            DIRECTORY_ID => {
                limit("world layout bytes", span.len, MAX_LAYOUT_BYTES)?;
                if self.world.replace((span, manifest)).is_some() {
                    return Err(Invalid("multiple world directories").into());
                }
            }
            MAP_COOKER_ID => {
                limit("encoded level bytes", span.len, MAX_LEVEL_BYTES)?;
                if self
                    .maps
                    .insert(manifest.key.relative_path(), (span, manifest))
                    .is_some()
                {
                    return Err(Invalid("duplicate level entry").into());
                }
            }
            atlas::ATLAS_COOKER_ID => {
                if manifest != atlas::atlas_manifest(span.hash.clone()) || span.len < 33 {
                    return Err(Invalid("invalid world PNG manifest or length").into());
                }
                if self
                    .images
                    .insert(span.hash.clone(), (span, [0; 2]))
                    .is_some()
                {
                    return Err(Invalid("duplicate world PNG").into());
                }
            }
            _ => return Err(Invalid("unexpected world atlas record").into()),
        }
        Ok(())
    }

    fn resolve(
        mut self,
        reader: &mut (impl Read + Seek),
        limits: AtlasLimits,
        start: usize,
    ) -> Result<Catalog> {
        limits.check_lengths(self.images.values().map(|(span, _)| span.len))?;
        let (world, manifest) = self.world.ok_or(Invalid("missing world directory"))?;
        if self.images.is_empty() {
            return Err(Invalid(
                "world stream requires embedded PNGs, use LdtkWorldPack for external textures",
            )
            .into());
        }
        let bytes = read_record(reader, &world, || {
            Invalid("world directory checksum mismatch")
        })?;
        let directory = Directory::read(&manifest.key, &bytes)?;
        let origins = directory.record_origins(&manifest, self.maps.len())?;

        for (span, size) in self.images.values_mut() {
            *size = png_header(reader, span)?;
        }
        // Only a fingerprint present in the PNG table can denote an image.
        // Confirm this provisional partition against the YMAP tilesets on demand.
        let mut links = Links::default();
        let mut records = Vec::with_capacity(origins.len());
        for (i, (level, origin)) in directory.layout.levels.iter().zip(origins).enumerate() {
            let failure = |e| WorldError::Level(level.iid.clone(), e);
            let (span, map) = self
                .maps
                .remove(&manifest.dependencies[i])
                .ok_or_else(|| failure(MapCookError::Invalid("missing level entry")))?;
            let stamp = directory.level_stamp(i, &manifest, &map, &span.hash)?;
            let mut sets = map
                .dependencies
                .iter()
                .zip(&map.dependency_fingerprints)
                .filter_map(|(uri, hash)| {
                    self.images.get(hash).map(|(_, size)| (uri.as_str(), *size))
                })
                .peekable();
            if sets.peek().is_none() {
                return Err(failure(MapCookError::Invalid(
                    "level has no embedded PNG dependency",
                ))
                .into());
            }
            links.add(&level.iid, sets, &map)?;
            records.push((span, stamp, origin, map));
        }

        let mut images = Vec::with_capacity(self.images.len());
        for (image_uri, hash) in links.layout(limits.max_pixels)?.into_image_order() {
            let (span, image_pixel_size) = self
                .images
                .remove(&hash)
                .ok_or(Invalid("missing world PNG"))?;
            images.push(LdtkAtlasInfo {
                image_uri,
                image_pixel_size,
                span,
            });
        }
        if !self.images.is_empty() {
            return Err(Invalid("unexpected world PNG").into());
        }
        let levels = records
            .into_iter()
            .map(|(span, stamp, origin, map)| {
                let bindings = map
                    .dependencies
                    .into_iter()
                    .zip(map.dependency_fingerprints)
                    .filter_map(|(uri, hash)| {
                        images
                            .iter()
                            .position(|image| image.span.hash == hash)
                            .map(|slot| (uri, slot))
                    })
                    .collect();
                Level {
                    span,
                    stamp,
                    origin,
                    bindings,
                }
            })
            .collect();
        let opening_bytes = start + world.len + 33 * images.len();
        // Fixed-width hashes in layout order. Each checked YMAP includes
        // its manifest stamp with the PNG dependency fingerprints.
        let mut identity = world.hash.into_bytes();
        for hash in &manifest.dependency_fingerprints {
            identity.extend_from_slice(hash.as_bytes());
        }
        Ok(Catalog {
            world_id: content_hash_blake3(&identity),
            directory,
            levels,
            images,
            opening_bytes,
        })
    }
}

fn png_header(reader: &mut (impl Read + Seek), span: &Span) -> Result<[u32; 2]> {
    reader.seek(SeekFrom::Start(span.offset))?;
    let mut bytes = [0; 33];
    reader.read_exact(&mut bytes)?;
    let size =
        [16, 20].map(|i| u32::from_be_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]));
    embedded::check_header(size, &bytes).map_err(atlas::atlas_error)?;
    Ok(size)
}

pub(super) fn read_record(
    reader: &mut (impl Read + Seek),
    span: &Span,
    checksum_error: impl FnOnce() -> WorldError,
) -> Result<Vec<u8>> {
    reader.seek(SeekFrom::Start(span.offset))?;
    let mut data = vec![0; span.len];
    reader.read_exact(&mut data)?;
    if content_hash_blake3(&data) != span.hash {
        return Err(checksum_error().into());
    }
    Ok(data)
}
