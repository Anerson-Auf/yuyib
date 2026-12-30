//! Strict `YPack` v1 index fields shared by finite maps, chunks and their edits.
//! Callers check profile-specific counts, offsets and budgets before reading data.

use super::{MAX_TILESETS, MapCookError, limit, valid_hash};
use crate::bounds::bounded_list;
use serde::{
    Deserialize, Deserializer,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{fmt, marker::PhantomData};
use yuyib_assets::{
    CookKey, CookManifest, YPACK_FORMAT_ID, YPACK_FORMAT_VERSION, YPACK_MAGIC, YPackError,
};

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
    pub(super) cooker_id: String,
    cooker_version: String,
    options_hash: String,
    pub(super) artifact_schema_version: u32,
    #[serde(deserialize_with = "dependencies")]
    dependencies: Vec<String>,
    #[serde(deserialize_with = "dependencies")]
    dependency_fingerprints: Vec<String>,
}

fn dependencies<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<String>, D::Error> {
    bounded_list(d, MAX_TILESETS * 2, "too many map dependencies").map(Option::unwrap_or_default)
}

pub(super) struct Span {
    pub offset: u64,
    pub len: usize,
    pub hash: String,
}

impl Entry {
    pub(super) fn parts(self) -> Result<(Span, CookManifest), &'static str> {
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
            return Err("invalid artifact hash or key path");
        }
        let manifest = CookManifest {
            key,
            dependencies: self.dependencies,
            dependency_fingerprints: self.dependency_fingerprints,
        };
        let span = Span {
            offset: self.byte_offset,
            len: usize::try_from(self.byte_length).map_err(|_| "record length overflow")?,
            hash: self.artifact_hash,
        };
        Ok((span, manifest))
    }
}

// Serde also accepts positional arrays for structs. YPack v1 requires named
// fields in both the root object and each entry. Keep duplicate-key checks.
struct Object<T>(T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Fields<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a YPack index object with named fields")
            }

            fn visit_map<A: MapAccess<'de>>(
                self,
                map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }

        d.deserialize_map(Fields(PhantomData))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Index<const N: usize> {
    format: String,
    format_version: u32,
    #[serde(deserialize_with = "entries::<_, N>")]
    entries: Vec<Object<Entry>>,
}

fn entries<'de, D: Deserializer<'de>, const N: usize>(
    d: D,
) -> std::result::Result<Vec<Object<Entry>>, D::Error> {
    bounded_list(d, N, "too many atlas pack records").map(Option::unwrap_or_default)
}

pub(super) struct Record<'a> {
    pub manifest: CookManifest,
    pub hash: String,
    pub data: &'a [u8],
}

// Validate the physical layout independently of tileset order. The entire
// payload must be covered once, without gaps, overlap or ignored suffixes.
pub(super) fn records<const N: usize>(
    bytes: &[u8],
    index_limit: usize,
) -> super::Result<Vec<Record<'_>>> {
    const HEADER_BYTES: usize = 12;
    use MapCookError::{Invalid, Truncated};
    let (header, body) = bytes.split_first_chunk::<HEADER_BYTES>().ok_or(Truncated)?;
    if &header[..4] != YPACK_MAGIC || header[4..8] != YPACK_FORMAT_VERSION.to_le_bytes() {
        return Err(Invalid("incompatible ypack header"));
    }
    let len = u32::from_le_bytes([header[8], header[9], header[10], header[11]]) as usize;
    limit("pack index bytes", len, index_limit)?;
    let (metadata, payload) = body.split_at_checked(len).ok_or(Truncated)?;
    let Object(index): Object<Index<N>> = serde_json::from_slice(metadata)
        .map_err(|e| MapCookError::Pack(YPackError::Format(e.to_string())))?;
    if index.format != YPACK_FORMAT_ID || index.format_version != YPACK_FORMAT_VERSION {
        return Err(Invalid("incompatible atlas pack index"));
    }
    let mut spans = Vec::with_capacity(index.entries.len());
    for Object(entry) in index.entries {
        spans.push(entry.parts().map_err(Invalid)?);
    }
    spans.sort_unstable_by_key(|(span, _)| span.offset);
    let mut result = Vec::with_capacity(spans.len());
    let mut remaining = payload;
    for (span, manifest) in spans {
        if span.offset != (payload.len() - remaining.len()) as u64 || span.len == 0 {
            return Err(Invalid("invalid atlas pack range"));
        }
        let (data, rest) = remaining.split_at_checked(span.len).ok_or(Truncated)?;
        remaining = rest;
        result.push(Record {
            manifest,
            hash: span.hash,
            data,
        });
    }
    if !remaining.is_empty() {
        return Err(Invalid("trailing atlas pack bytes"));
    }
    Ok(result)
}
