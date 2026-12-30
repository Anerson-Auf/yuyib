//! Finite and chunked maps share a table derived from the stamped YMAP.
//! YDIR 3 also stores one pair of indices per distinct image URI.

use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
};

use super::{
    super::{ChunkError::Invalid, ImportedTiledMap, Record, embedded},
    ChunkAtlas, ChunkAtlasSet, MAX_ATLAS_PIXELS, MAX_ATLAS_SIDE, Result, limit,
};
use crate::ImportedTiledTileset2d;
use yuyib_assets::{CookManifest, content_hash_blake3};

struct Image {
    uri: String,
    size: [u32; 2],
    hash: String,
}

#[derive(Default)]
struct Images {
    unique: Vec<Image>,
    pixels: usize,
}

impl Images {
    fn index(
        &mut self,
        uri: &str,
        hash: &str,
        size: [u32; 2],
        max_pixels: usize,
        size_conflict: &'static str,
    ) -> Result<usize> {
        if let Some(index) = self.unique.iter().position(|i| i.hash == hash) {
            if self.unique[index].size != size {
                return Err(Invalid(size_conflict));
            }
            return Ok(index);
        }
        let [w, h] = size.map(|v| v as usize);
        limit("PNG side", w.max(h), MAX_ATLAS_SIDE)?;
        self.pixels = self.pixels.saturating_add(w.saturating_mul(h));
        limit(
            "atlas pixels",
            self.pixels,
            max_pixels.min(MAX_ATLAS_PIXELS),
        )?;
        self.unique.push(Image {
            uri: uri.to_owned(),
            size,
            hash: hash.to_owned(),
        });
        Ok(self.unique.len() - 1)
    }
}

pub(in crate::cook) struct Layout {
    images: Vec<Image>,
    bindings: Vec<(String, usize)>,
    links: Vec<u8>,
}

pub(in crate::cook) struct CheckedImages<'a> {
    images: Vec<(Image, &'a [u8])>,
    bindings: Vec<(String, usize)>,
}

impl CheckedImages<'_> {
    pub(in crate::cook) fn into_set(self) -> ChunkAtlasSet {
        let images = self
            .images
            .into_iter()
            .map(|(image, png)| ChunkAtlas {
                image_uri: image.uri,
                image_pixel_size: image.size,
                png: png.to_vec(),
            })
            .collect();
        ChunkAtlasSet {
            images,
            bindings: self.bindings,
        }
    }
}

impl Layout {
    // The seekable world reader needs the same stable slots before it has
    // the image payloads. Each hash has already passed the pixel budget.
    pub(in crate::cook) fn into_image_order(self) -> impl Iterator<Item = (String, String)> {
        self.images.into_iter().map(|image| (image.uri, image.hash))
    }

    pub(in crate::cook::chunks) fn new(
        map: &ImportedTiledMap,
        scene: &CookManifest,
        max_pixels: usize,
    ) -> Result<Self> {
        if map.tilesets().len() < 2 {
            return Err(Invalid("expected multiple tilesets for the atlas table"));
        }
        Self::build(
            map.tilesets(),
            scene,
            max_pixels,
            "conflicting sizes for shared chunk PNG",
            "chunk atlas URI missing from template dependencies",
        )
    }

    pub(in crate::cook) fn from_tilesets(
        sets: &[ImportedTiledTileset2d],
        scene: &CookManifest,
        max_pixels: usize,
    ) -> Result<Self> {
        Self::build(
            sets,
            scene,
            max_pixels,
            "conflicting sizes for shared PNG",
            "atlas URI missing from map dependencies",
        )
    }

    // A world binds each distinct URI once. Individual maps can then resolve
    // different tileset orders against the same handle table.
    pub(in crate::cook) fn from_world(
        names: BTreeMap<String, ([u32; 2], String)>,
        max_pixels: usize,
    ) -> Result<Self> {
        let mut images = Images::default();
        let mut bindings = Vec::with_capacity(names.len());
        for (uri, (size, hash)) in names {
            let index = images.index(
                &uri,
                &hash,
                size,
                max_pixels,
                "conflicting sizes for shared world PNG",
            )?;
            bindings.push((uri, index));
        }
        Ok(Self {
            images: images.unique,
            bindings,
            links: Vec::new(),
        })
    }

    fn build(
        sets: &[ImportedTiledTileset2d],
        scene: &CookManifest,
        max_pixels: usize,
        size_conflict: &'static str,
        missing_uri: &'static str,
    ) -> Result<Self> {
        // The stamped manifest contains sorted, unique dependencies and
        // fingerprints. Finite maps reach this point before full YMAP validation.
        let mut names = BTreeMap::new();
        for set in sets {
            let size = set.image_pixel_size();
            if names
                .insert(set.image_uri(), size)
                .is_some_and(|prev| prev != size)
            {
                return Err(Invalid("conflicting image dimensions for one URI"));
            }
        }
        let mut images = Images::default();
        let mut indices = BTreeMap::new();
        let mut links = vec![
            0,
            u8::try_from(names.len()).map_err(|_| Invalid("atlas URI count"))?,
        ];
        for (slot, (uri, hash)) in scene
            .dependencies
            .iter()
            .zip(&scene.dependency_fingerprints)
            .enumerate()
        {
            let Some(size) = names.remove(uri.as_str()) else {
                continue; // An external tileset, needed only during import.
            };
            let index = images.index(uri, hash, size, max_pixels, size_conflict)?;
            indices.insert(uri.as_str(), index);
            links.push(u8::try_from(slot).map_err(|_| Invalid("atlas dependency index"))?);
            links.push(u8::try_from(index).map_err(|_| Invalid("atlas record index"))?);
        }
        if !names.is_empty() {
            return Err(Invalid(missing_uri));
        }
        if scene.dependencies.len() - indices.len() > sets.len() {
            return Err(Invalid("too many external tileset dependencies"));
        }
        links[0] = u8::try_from(images.unique.len()).map_err(|_| Invalid("atlas image count"))?;
        let bindings = sets
            .iter()
            .map(|set| {
                let uri = set.image_uri();
                (uri.to_owned(), indices[uri])
            })
            .collect();
        Ok(Self {
            images: images.unique,
            bindings,
            links,
        })
    }

    #[cfg(feature = "source-import")]
    pub(in crate::cook) fn check_inputs(
        &self,
        inputs: &crate::cook::cache::Inputs<'_>,
    ) -> Result<usize> {
        // build_artifact already required every stamped dependency. Check the
        // whole set before copying compressed data into the YPack entries.
        let source = |image: &Image| inputs[image.uri.as_str()].bytes;
        super::ChunkAtlasLimits::default()
            .check_lengths(self.images.iter().map(|image| source(image).len()))?;
        let mut bytes = 0;
        for image in &self.images {
            let png = source(image);
            embedded::check_source(image.size, png)?;
            bytes += png.len();
        }
        Ok(bytes)
    }

    #[cfg(feature = "source-import")]
    pub(in crate::cook) fn encode(
        self,
        inputs: &crate::cook::cache::Inputs<'_>,
    ) -> (Vec<u8>, Vec<yuyib_assets::CookedArtifact>) {
        let entries = self
            .images
            .into_iter()
            .map(|image| yuyib_assets::CookedArtifact {
                bytes: inputs[image.uri.as_str()].bytes.to_vec(),
                manifest: crate::cook::atlas::atlas_manifest(image.hash),
            })
            .collect();
        (self.links, entries)
    }

    // YMAP fingerprints define every link independently of record order.
    pub(in crate::cook) fn check_images<'a>(
        self,
        pngs: &BTreeMap<&str, &'a [u8]>,
    ) -> Result<CheckedImages<'a>> {
        if self.images.len() != pngs.len() {
            return Err(Invalid("PNG record count does not match the map"));
        }
        let mut checked = Vec::with_capacity(self.images.len());
        for image in self.images {
            let png = pngs
                .get(image.hash.as_str())
                .ok_or(Invalid("missing PNG for tileset fingerprint"))?;
            embedded::check_png(image.size, png)?;
            checked.push((image, *png));
        }
        Ok(CheckedImages {
            images: checked,
            bindings: self.bindings,
        })
    }

    pub(in crate::cook::chunks) fn check<'a>(
        &self,
        data: &'a [u8],
        records: &[Record],
    ) -> Result<&'a [u8]> {
        if self.images.len() != records.len() {
            return Err(Invalid("PNG record count does not match the template"));
        }
        let rest = data
            .strip_prefix(self.links.as_slice())
            .ok_or(Invalid("chunk atlas links do not match the template"))?;
        if self
            .images
            .iter()
            .zip(records)
            .any(|(image, record)| image.hash != record.hash)
        {
            return Err(Invalid(
                "chunk PNG order or fingerprint does not match the template",
            ));
        }
        Ok(rest)
    }

    pub(in crate::cook::chunks) fn read(
        self,
        reader: &mut (impl Read + Seek),
        records: &[Record],
    ) -> Result<ChunkAtlasSet> {
        // Preflight even the last image before allocating the first full PNG.
        // Reuse every byte of the probe during the bounded payload read.
        const HEADER: usize = 33;
        const END: &[u8; 12] = b"\0\0\0\0IEND\xae\x42\x60\x82";
        let mut headers = Vec::with_capacity(records.len());
        for (image, record) in self.images.iter().zip(records) {
            if record.len <= HEADER + 12 + END.len() {
                return Err(Invalid("truncated chunk PNG"));
            }
            reader.seek(SeekFrom::Start(record.offset))?;
            let mut header = [0; HEADER];
            reader.read_exact(&mut header)?;
            embedded::check_header(image.size, &header)?;
            reader.seek(SeekFrom::Start(
                record.offset + (record.len - END.len()) as u64,
            ))?;
            let mut end = [0; END.len()];
            reader.read_exact(&mut end)?;
            if &end != END {
                return Err(Invalid("invalid chunk PNG end"));
            }
            headers.push(header);
        }
        let mut images = Vec::with_capacity(records.len());
        for ((image, record), header) in self.images.into_iter().zip(records).zip(headers) {
            let mut png = vec![0; record.len];
            png[..HEADER].copy_from_slice(&header);
            let end = record.len - END.len();
            png[end..].copy_from_slice(END);
            reader.seek(SeekFrom::Start(record.offset + HEADER as u64))?;
            reader.read_exact(&mut png[HEADER..end])?;
            if content_hash_blake3(&png) != record.hash {
                return Err(Invalid("PNG checksum mismatch"));
            }
            embedded::check_png(image.size, &png)?;
            images.push(ChunkAtlas {
                image_uri: image.uri,
                image_pixel_size: image.size,
                png,
            });
        }
        Ok(ChunkAtlasSet {
            images,
            bindings: self.bindings,
        })
    }
}
