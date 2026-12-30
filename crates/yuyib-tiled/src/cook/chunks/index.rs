//! Seekable subset of `YPack` v1. The standard decoder reads and copies every
//! payload, so only the bounded index and the first two records are read here.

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
    CHUNK_SCHEMA, CHUNK_SIDE, ChunkError, ChunkLimits, DIRECTORY_ID, HEADER, ImportedTiledMap,
    MAX_CHUNKS, MAX_DIRECTORY, MAX_INDEX_BYTES, MAX_LAYER_BLOCKS, MAX_PACK_BYTES, MAX_TEMPLATE,
    MapCookError, ObjectIndex, PAGE_ID, Result, cell_bytes, limit, page,
};
use crate::{
    TILED_ID,
    bounds::bounded_list,
    cook::{HASH_LEN, MAX_TILESETS, decode, manifest::manifest_hash, valid_hash},
};
use ChunkError::Invalid;

pub(super) const MAGIC: &[u8; 4] = b"YDIR";
const DESCRIPTOR: usize = 8 + HASH_LEN;

pub(super) struct Catalog {
    pub template: ImportedTiledMap,
    pub manifest: CookManifest,
    pub pages: BTreeMap<[i32; 2], Record>,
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
    records: Vec<Record>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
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
    artifact_schema_version: u32,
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
            f.write_str("a template, a directory and ordered chunks")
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
            let mut records = vec![template];
            while let Some(entry) = seq.next_element::<Entry>()? {
                if records.len() >= MAX_CHUNKS + 2 {
                    return Err(A::Error::custom("too many chunk records"));
                }
                let (kind, id) = if records.len() == 1 {
                    (DIRECTORY_ID, 0)
                } else {
                    (PAGE_ID, records.len() - 2)
                };
                let (record, meta) = entry.split(id).map_err(A::Error::custom)?;
                if meta.key != record_key(&manifest.key, kind, id, &record.hash)
                    || !meta.dependencies.is_empty()
                    || !meta.dependency_fingerprints.is_empty()
                {
                    return Err(A::Error::custom("incompatible chunk key or dependencies"));
                }
                records.push(record);
            }
            Ok(Table {
                manifest,
                stamp,
                records,
            })
        }
    }
    d.deserialize_seq(Records)
}

fn dependencies<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<Vec<String>, D::Error> {
    bounded_list(d, MAX_TILESETS * 2, "too many chunk dependencies").map(Option::unwrap_or_default)
}

impl Entry {
    fn split(self, id: usize) -> Result<(Record, CookManifest)> {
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
    fn read_at_cursor(&self, reader: &mut impl Read) -> Result<Vec<u8>> {
        let mut bytes = vec![0; self.len];
        reader.read_exact(&mut bytes)?;
        if content_hash_blake3(&bytes) != self.hash {
            return Err(Invalid("metadata checksum mismatch"));
        }
        Ok(bytes)
    }
}

fn read_index(reader: &mut (impl Read + Seek), limits: ChunkLimits) -> Result<Table> {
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
    let count = table
        .records
        .len()
        .checked_sub(2)
        .ok_or(Invalid("missing map or directory"))?;
    limit("chunk count", count, limits.max_chunks.min(MAX_CHUNKS))?;
    let base = (size + HEADER) as u64;
    let payload = file_len - base;
    let mut end = 0;
    for record in &mut table.records {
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
    let bytes = entry.read_at_cursor(reader)?;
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
) -> Result<(Catalog, ObjectIndex)> {
    let Table {
        manifest,
        stamp,
        records,
    } = read_index(reader, limits)?;
    let mut chunks = records.into_iter();
    let first = chunks.next().ok_or(Invalid("missing template"))?;
    let directory = chunks.next().ok_or(Invalid("missing directory"))?;
    limit("chunk directory bytes", directory.len, MAX_DIRECTORY)?;
    let mut template = read_template(reader, &first, &stamp)?;
    let bytes = directory.read_at_cursor(reader)?;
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
    let mut pages = BTreeMap::new();
    let mut blocks = 0;
    let width = cell_bytes(template.region_count());
    for (entry, descriptor) in chunks.zip(descriptors.as_chunks::<DESCRIPTOR>().0) {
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
    Ok((
        Catalog {
            template,
            manifest,
            pages,
        },
        objects,
    ))
}
