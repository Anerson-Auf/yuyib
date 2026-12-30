//! Seekable subset of `YPack` v1. The standard decoder reads and copies every
//! payload, so open reads only the bounded index, template, directory and embedded PNGs.

use std::{
    collections::BTreeMap,
    io::{Read, Seek, SeekFrom},
};

use serde::{
    Deserialize, Deserializer,
    de::{Error as _, SeqAccess, Visitor},
};
use yuyib_assets::{
    CookKey, CookManifest, YPACK_FORMAT_ID, YPACK_FORMAT_VERSION, YPACK_MAGIC, YPackError,
    content_hash_blake3,
};

use super::{
    ATLAS_DIRECTORY_SCHEMA, CHUNK_SCHEMA, CHUNK_SIDE, ChunkAtlas, ChunkAtlasLimits, ChunkAtlasSet,
    ChunkError, ChunkLimits, DIRECTORY_ID, HEADER, ImportedTiledMap, MAX_ATLAS_IMAGES, MAX_CHUNKS,
    MAX_DIRECTORY, MAX_INDEX_BYTES, MAX_LAYER_BLOCKS, MAX_PACK_BYTES, MAX_TEMPLATE,
    MULTI_ATLAS_DIRECTORY_SCHEMA, MapCookError, ObjectIndex, PAGE_ID, Result, atlases::Layout,
    cell_bytes, edits::Target, embedded, limit, page,
};
use crate::{
    TILED_ID,
    bounds::bounded_list,
    cook::{HASH_LEN, MAX_TILESETS, atlas, decode, manifest::manifest_hash, valid_hash},
};
use ChunkError::Invalid;

pub(super) const MAGIC: &[u8; 4] = b"YDIR";
const DESCRIPTOR: usize = 8 + HASH_LEN;

pub(super) struct Catalog {
    pub target: Target,
    pub template: ImportedTiledMap,
    pub manifest: CookManifest,
    pub pages: BTreeMap<[i32; 2], Record>,
    pub atlases: Option<ChunkAtlasSet>,
}

pub(super) struct Record {
    pub id: usize,
    pub last_used: u64,
    pub offset: u64,
    pub len: usize,
    pub hash: String,
}

pub(super) fn record_key(map: &CookKey, kind: &str, id: usize, hash: &str) -> CookKey {
    let identity = format!("{}|{id}|{hash}", map.options_hash);
    CookKey {
        cooker_id: kind.to_owned(),
        schema_version: CHUNK_SCHEMA,
        options_hash: content_hash_blake3(identity.as_bytes()),
        ..map.clone()
    }
}

pub(super) fn directory_key(map: &CookKey, schema: u32, hash: &str) -> CookKey {
    CookKey {
        schema_version: schema,
        ..record_key(map, DIRECTORY_ID, 0, hash)
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index {
    format: String,
    format_version: u32,
    #[serde(deserialize_with = "entries")]
    entries: Table,
}

struct Table {
    manifest: CookManifest,
    stamp: String,
    template: Record,
    directory: Record,
    schema: u32,
    images: Vec<Record>,
    chunks: Vec<Record>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    relative_path: String,
    artifact_hash: String,
    byte_offset: u64,
    byte_length: u64,
    content_hash: String,
    importer_id: String,
    importer_version: String,
    cooker_id: String,
    cooker_version: String,
    options_hash: String,
    pub(super) artifact_schema_version: u32,
    #[serde(deserialize_with = "dependencies")]
    dependencies: Vec<String>,
    #[serde(deserialize_with = "dependencies")]
    dependency_fingerprints: Vec<String>,
}

// Discard per-entry strings as we go. Only the template can carry dependencies.
// Retaining all declared arrays until after parsing would multiply their memory
// cost by the number of records in a malformed index.
fn entries<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Table, D::Error> {
    struct Records;
    impl<'de> Visitor<'de> for Records {
        type Value = Table;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a template, a directory, optional PNGs and ordered chunks")
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Table, A::Error> {
            let first = seq
                .next_element::<Entry>()?
                .ok_or_else(|| A::Error::custom("missing template"))?;
            let (template, manifest) = first.split(0).map_err(A::Error::custom)?;
            if manifest.key.importer_id != TILED_ID {
                return Err(A::Error::custom("expected a Tiled template"));
            }
            let stamp = manifest_hash(&manifest).map_err(A::Error::custom)?;
            let (directory, meta) = seq
                .next_element::<Entry>()?
                .ok_or_else(|| A::Error::custom("missing chunk directory"))?
                .split(0)
                .map_err(A::Error::custom)?;
            let schema = meta.key.schema_version;
            if !matches!(
                schema,
                CHUNK_SCHEMA | ATLAS_DIRECTORY_SCHEMA | MULTI_ATLAS_DIRECTORY_SCHEMA
            ) {
                return Err(A::Error::custom("unsupported chunk directory schema"));
            }
            if meta.key != directory_key(&manifest.key, schema, &directory.hash)
                || !meta.dependencies.is_empty()
                || !meta.dependency_fingerprints.is_empty()
            {
                return Err(A::Error::custom(
                    "incompatible chunk directory key or dependencies",
                ));
            }
            let mut images = Vec::new();
            let mut chunks = Vec::new();
            while let Some(entry) = seq.next_element::<Entry>()? {
                if entry.cooker_id == atlas::ATLAS_COOKER_ID {
                    if !chunks.is_empty()
                        || schema == CHUNK_SCHEMA
                        || schema == ATLAS_DIRECTORY_SCHEMA && !images.is_empty()
                    {
                        return Err(A::Error::custom("unexpected or duplicate PNG record"));
                    }
                    if images.len() >= MAX_ATLAS_IMAGES {
                        return Err(A::Error::custom("too many PNG records"));
                    }
                    let (record, texture) = entry.split(images.len()).map_err(A::Error::custom)?;
                    if texture != atlas::atlas_manifest(record.hash.clone()) {
                        return Err(A::Error::custom("incompatible chunk atlas manifest"));
                    }
                    if images.iter().any(|r: &Record| r.hash == record.hash) {
                        return Err(A::Error::custom("duplicate PNG record"));
                    }
                    images.push(record);
                    continue;
                }
                if schema != CHUNK_SCHEMA && images.is_empty() {
                    return Err(A::Error::custom(
                        "expected PNG record after chunk directory",
                    ));
                }
                let id = chunks.len();
                if id >= MAX_CHUNKS {
                    return Err(A::Error::custom("too many chunk records"));
                }
                if entry.cooker_id != PAGE_ID {
                    return Err(A::Error::custom("unexpected record instead of chunk"));
                }
                let (record, meta) = entry.split(id).map_err(A::Error::custom)?;
                if meta.key != record_key(&manifest.key, PAGE_ID, id, &record.hash)
                    || !meta.dependencies.is_empty()
                    || !meta.dependency_fingerprints.is_empty()
                {
                    return Err(A::Error::custom("incompatible chunk key or dependencies"));
                }
                chunks.push(record);
            }
            if schema != CHUNK_SCHEMA && images.is_empty() {
                return Err(A::Error::custom(
                    "expected PNG record after chunk directory",
                ));
            }
            Ok(Table {
                manifest,
                stamp,
                template,
                directory,
                schema,
                images,
                chunks,
            })
        }
    }
    d.deserialize_seq(Records)
}

fn dependencies<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    bounded_list(d, MAX_TILESETS * 2, "too many chunk dependencies").map(Option::unwrap_or_default)
}

impl Entry {
    pub(super) fn split(self, id: usize) -> Result<(Record, CookManifest)> {
        let key = CookKey {
            content_hash: self.content_hash,
            importer_id: self.importer_id,
            importer_version: self.importer_version,
            cooker_id: self.cooker_id,
            cooker_version: self.cooker_version,
            options_hash: self.options_hash,
            schema_version: self.artifact_schema_version,
        };
        if !valid_hash(self.artifact_hash.as_bytes()) || self.relative_path != key.relative_path() {
            return Err(Invalid("invalid artifact hash or key path"));
        }
        let manifest = CookManifest {
            key,
            dependencies: self.dependencies,
            dependency_fingerprints: self.dependency_fingerprints,
        };
        let record = Record {
            id,
            last_used: 0,
            offset: self.byte_offset,
            len: usize::try_from(self.byte_length)
                .map_err(|_| Invalid("record length overflow"))?,
            hash: self.artifact_hash,
        };
        Ok((record, manifest))
    }
}

impl Record {
    fn read_at_cursor(&self, reader: &mut impl Read, error: &'static str) -> Result<Vec<u8>> {
        let mut bytes = vec![0; self.len];
        reader.read_exact(&mut bytes)?;
        if content_hash_blake3(&bytes) != self.hash {
            return Err(Invalid(error));
        }
        Ok(bytes)
    }
}

fn read_index(
    reader: &mut (impl Read + Seek),
    limits: ChunkLimits,
    atlas_limits: ChunkAtlasLimits,
) -> Result<Table> {
    let file_len = reader.seek(SeekFrom::End(0))?;
    let len = usize::try_from(file_len).unwrap_or(usize::MAX);
    limit(
        "chunk pack bytes",
        len,
        limits.max_pack_bytes.min(MAX_PACK_BYTES),
    )?;
    if len < HEADER {
        return Err(Invalid("truncated ypack header"));
    }
    reader.rewind()?;
    let mut header = [0; HEADER];
    reader.read_exact(&mut header)?;
    if &header[..4] != YPACK_MAGIC || header[4..8] != YPACK_FORMAT_VERSION.to_le_bytes() {
        return Err(Invalid("incompatible ypack header"));
    }
    let size = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    limit(
        "chunk index bytes",
        size,
        limits.max_index_bytes.min(MAX_INDEX_BYTES),
    )?;
    if size > len - HEADER {
        return Err(Invalid("truncated ypack index"));
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes)?;
    let index: Index = serde_json::from_slice(&bytes)
        .map_err(|e| MapCookError::Pack(YPackError::Format(e.to_string())))?;
    if index.format != YPACK_FORMAT_ID || index.format_version != YPACK_FORMAT_VERSION {
        return Err(Invalid("incompatible ypack index"));
    }
    let mut table = index.entries;
    limit(
        "chunk count",
        table.chunks.len(),
        limits.max_chunks.min(MAX_CHUNKS),
    )?;
    if table.schema == ATLAS_DIRECTORY_SCHEMA {
        limit("PNG count", 1, atlas_limits.max_images)?;
        limit(
            "PNG bytes",
            table.images[0].len,
            atlas_limits.max_png_bytes.min(atlas::MAX_PNG_BYTES),
        )?;
    } else {
        atlas_limits.check_lengths(table.images.iter().map(|r| r.len))?;
    }
    let base = (size + HEADER) as u64;
    let payload = file_len - base;
    let mut end = 0;
    for record in [&mut table.template, &mut table.directory]
        .into_iter()
        .chain(&mut table.images)
        .chain(&mut table.chunks)
    {
        if record.offset != end {
            return Err(Invalid("non-contiguous or unordered chunk pack range"));
        }
        if record.len == 0 {
            return Err(Invalid("empty chunk pack record"));
        }
        if record.len as u64 > payload - end {
            return Err(Invalid("truncated chunk pack record"));
        }
        record.offset += base;
        end += record.len as u64;
    }
    if end != payload {
        return Err(Invalid("trailing chunk pack bytes"));
    }
    Ok(table)
}

fn read_template(reader: &mut impl Read, entry: &Record, stamp: &str) -> Result<ImportedTiledMap> {
    limit("chunk template bytes", entry.len, MAX_TEMPLATE)?;
    let bytes = entry.read_at_cursor(reader, "chunk template checksum mismatch")?;
    // Reject a substituted full-level grid before allocating any of its cells.
    let (header, input) = decode::header(&bytes, Some(stamp))?;
    if header.grid != [1, 1] || header.tile_origin != [0, 0] {
        return Err(Invalid("expected a 1x1 chunk template at the origin"));
    }
    let map = decode::body(&header, input)?;
    if map.solid[0]
        || map
            .visual_layers
            .iter()
            .any(|layer| layer.cells[0].is_some())
    {
        return Err(Invalid("nonempty chunk template"));
    }
    Ok(map)
}

pub(super) fn open(
    reader: &mut (impl Read + Seek),
    limits: ChunkLimits,
    atlas_limits: ChunkAtlasLimits,
) -> Result<(Catalog, ObjectIndex)> {
    let Table {
        manifest,
        stamp,
        template: first,
        directory,
        schema,
        images,
        chunks,
    } = read_index(reader, limits, atlas_limits)?;
    limit("chunk directory bytes", directory.len, MAX_DIRECTORY)?;
    let mut template = read_template(reader, &first, &stamp)?;
    let bytes = directory.read_at_cursor(reader, "chunk directory checksum mismatch")?;
    let (header, data) = bytes
        .split_first_chunk::<{ 12 + HASH_LEN }>()
        .ok_or(Invalid("truncated chunk directory"))?;
    let count = u32::try_from(chunks.len()).map_err(|_| Invalid("chunk count"))?;
    if &header[..4] != MAGIC
        || header[4..8] != CHUNK_SIDE.to_le_bytes()
        || header[8..12] != count.to_le_bytes()
        || &header[12..] != first.hash.as_bytes()
    {
        return Err(Invalid(
            "chunk directory does not match the template or index",
        ));
    }
    let (data, layout) = match schema {
        MULTI_ATLAS_DIRECTORY_SCHEMA => {
            let layout = Layout::new(&template, &manifest, atlas_limits.max_pixels)?;
            (layout.check(data, &images)?, Some(layout))
        }
        ATLAS_DIRECTORY_SCHEMA => {
            let (&slot, data) = data
                .split_first()
                .ok_or(Invalid("missing PNG dependency index"))?;
            embedded::check_reference(&template, &manifest, slot, &images[0].hash)?;
            let [w, h] = template.image_pixel_size().map(|n| n as usize);
            limit("atlas pixels", w.saturating_mul(h), atlas_limits.max_pixels)?;
            (data, None)
        }
        _ => (data, None),
    };
    let positions = template
        .object_layers
        .iter()
        .map(|l| 1 + l.objects().len())
        .sum::<usize>();
    if data.len() != positions * 16 + chunks.len() * DESCRIPTOR {
        return Err(Invalid("chunk directory length"));
    }
    let (points, descriptors) = data.split_at(positions * 16);
    let positions = points.as_chunks::<16>().0.iter().map(|point| {
        let [x, y] = point.as_chunks::<8>().0 else {
            unreachable!("pair of doubles")
        };
        [f64::from_le_bytes(*x), f64::from_le_bytes(*y)]
    });
    let objects =
        ObjectIndex::from_templates(std::mem::take(&mut template.object_layers), positions)
            .map_err(Invalid)?;
    let pages = page_table(&template, chunks, descriptors)?;
    drop(bytes); // Release the directory buffer before allocating the PNGs.
    let atlases = if let Some(layout) = layout {
        Some(layout.read(reader, &images)?)
    } else if let Some(record) = images.first() {
        let png = record.read_at_cursor(reader, "PNG checksum mismatch")?;
        let image_pixel_size = template.image_pixel_size();
        embedded::check_png(image_pixel_size, &png)?;
        Some(ChunkAtlasSet::single(ChunkAtlas {
            image_uri: template.image_uri().to_owned(),
            image_pixel_size,
            png,
        }))
    } else {
        None
    };
    Ok((
        Catalog {
            target: Target::new(&template, directory.hash),
            template,
            manifest,
            pages,
            atlases,
        },
        objects,
    ))
}

fn page_table(
    template: &ImportedTiledMap,
    chunks: Vec<Record>,
    descriptors: &[u8],
) -> Result<BTreeMap<[i32; 2], Record>> {
    let mut pages = BTreeMap::new();
    let mut blocks = 0;
    let width = cell_bytes(template.region_count());
    for (entry, descriptor) in chunks
        .into_iter()
        .zip(descriptors.as_chunks::<DESCRIPTOR>().0)
    {
        let origin = [
            i32::from_le_bytes(descriptor[0..4].try_into().expect("fixed descriptor")),
            i32::from_le_bytes(descriptor[4..8].try_into().expect("fixed descriptor")),
        ];
        if origin.iter().any(|v| v.rem_euclid(CHUNK_SIDE) != 0)
            || pages
                .last_key_value()
                .is_some_and(|(prev, _)| *prev >= origin)
        {
            return Err(Invalid("unaligned, duplicate or unordered chunk origin"));
        }
        if &descriptor[8..] != entry.hash.as_bytes() {
            return Err(Invalid("chunk does not match the directory"));
        }
        blocks += page::block_count(entry.len, template.visual_layers.len(), width)
            .ok_or(Invalid("chunk length or layer count"))?;
        limit("chunk layer blocks", blocks, MAX_LAYER_BLOCKS)?;
        pages.insert(origin, entry);
    }
    Ok(pages)
}
