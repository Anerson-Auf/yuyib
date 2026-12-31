//! Read a world ZIP produced by `mapcheck bundle` without extracting files.
//!
//! Use [`load`] for a complete scene. [`WorldBundle::open`] only reads the
//! container and manifest, useful when a tool must repair a blocked route.

use crate::{
    world_file::{MAX_FILE, MAX_LEVELS, Manifest, WorldError},
    world_maps::{LoadedWorld, packed_map},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read},
};
use yuyib_tiled::cook::atlas::MAX_PACK_BYTES;
use zip::{CompressionMethod, ZipArchive, unstable::read::ZipIterable};

#[cfg(all(test, feature = "world-maps"))]
mod tests;

/// Upper bound for an entire stored bundle, including the directory.
pub const MAX_BUNDLE_BYTES: usize = 96 * 1024 * 1024;
const MANIFEST: &str = "world.yworld";

type Result<T> = std::result::Result<T, WorldError>;

fn invalid(err: impl std::error::Error + Send + Sync + 'static) -> WorldError {
    WorldError::Asset(Box::new(err))
}

/// Stored payloads referenced by one manifest. No OS paths are resolved.
pub struct WorldBundle {
    manifest: Manifest,
    maps: BTreeMap<String, Vec<u8>>,
}

impl WorldBundle {
    /// Check the ZIP structure, member checksums and all local references.
    /// The contents of the referenced YPACKs are checked at [`Self::load`].
    ///
    /// # Errors
    /// Rejects oversized input, foreign files, duplicate or overlapping entries,
    /// symlinks, encryption, compression, missing maps and invalid manifests.
    pub fn open(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > MAX_BUNDLE_BYTES {
            return Err(WorldError::Invalid("world ZIP exceeds 96 MiB"));
        }
        let count = ZipIterable::try_new(Cursor::new(bytes), zip::read::Config::default())
            .map_err(invalid)?
            .len();
        if !(2..=MAX_LEVELS + 1).contains(&count) {
            return Err(WorldError::Invalid(
                "expected a manifest and one to eight maps",
            ));
        }
        let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(invalid)?;
        if archive.len() != count
            || archive.has_duplicate_names()
            || archive.offset() != 0
            || archive.has_overlapping_entries().map_err(invalid)?
        {
            return Err(WorldError::Invalid("ambiguous world ZIP directory"));
        }
        archive.validate_header_consistency().map_err(invalid)?;
        let mut maps = BTreeMap::new();
        let mut manifest = None;
        let mut remaining = bytes.len();
        for index in 0..count {
            let entry = archive.by_index(index).map_err(invalid)?;
            if !entry.is_file()
                || entry.is_symlink()
                || entry.encrypted()
                || entry.compression() != CompressionMethod::Stored
                || entry.compressed_size() != entry.size()
            {
                return Err(WorldError::Invalid("expected regular, uncompressed files"));
            }
            let name = std::str::from_utf8(entry.name_raw()).map_err(invalid)?;
            let limit = if name == MANIFEST {
                MAX_FILE
            } else if (1..=MAX_LEVELS).any(|n| name == format!("level-{n}.ypack")) {
                MAX_PACK_BYTES
            } else {
                return Err(WorldError::Invalid("unexpected member in world ZIP"));
            };
            let size = usize::try_from(entry.size()).map_err(invalid)?;
            if size > limit || size > remaining {
                return Err(WorldError::Invalid("world ZIP member exceeds budget"));
            }
            remaining -= size;
            let name = name.to_owned();
            let mut data = Vec::with_capacity(size);
            // The final read reaches the ZIP reader's CRC check.
            entry
                .take(size as u64 + 1)
                .read_to_end(&mut data)
                .map_err(invalid)?;
            if data.len() != size {
                return Err(WorldError::Invalid("wrong world ZIP member size"));
            }
            if name == MANIFEST {
                manifest = Some(Manifest::parse(&data)?);
            } else {
                maps.insert(name, data);
            }
        }
        let manifest = manifest.ok_or(WorldError::Invalid("world.yworld is missing"))?;
        let expected: BTreeSet<_> = manifest.levels.iter().map(|l| &l.map).collect();
        if !maps.keys().eq(expected) {
            return Err(WorldError::Invalid(
                "world ZIP member list differs from manifest",
            ));
        }
        Ok(Self { manifest, maps })
    }

    /// The immutable, validated world description.
    #[must_use]
    pub const fn manifest(&self) -> &Manifest {
        &self.manifest
    }

    /// Name lookup only. Names are case-sensitive and come from [`Self::manifest`].
    #[must_use]
    pub fn map_bytes(&self, name: &str) -> Option<&[u8]> {
        self.maps.get(name).map(Vec::as_slice)
    }

    /// Decode all floors and validate navigation before publishing the world.
    ///
    /// # Errors
    /// Rejects invalid packs, atlas and grid limits, blocked links and impossible routes.
    pub fn load(&self) -> Result<LoadedWorld> {
        LoadedWorld::load_with(self.manifest.clone(), |name| {
            let bytes = self
                .map_bytes(name)
                .ok_or(WorldError::Invalid("missing map in world ZIP"))?;
            packed_map(bytes)
        })
    }
}

/// Read the manifest, images, tile geometry, links and optional route from one ZIP.
///
/// # Errors
/// Propagates [`WorldBundle::open`] and [`WorldBundle::load`] validation errors.
pub fn load(bytes: &[u8]) -> Result<LoadedWorld> {
    WorldBundle::open(bytes)?.load()
}
