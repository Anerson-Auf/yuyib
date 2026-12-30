//! Strict `YPack` v1 index fields shared by finite maps, chunks and their edits.
//! Callers check profile-specific counts, offsets and budgets before reading data.

use super::{MAX_TILESETS, valid_hash};
use crate::bounds::bounded_list;
use serde::{Deserialize, Deserializer};
use yuyib_assets::{CookKey, CookManifest};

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
