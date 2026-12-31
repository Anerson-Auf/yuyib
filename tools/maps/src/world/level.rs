use crate::{Result, read_limited};
use std::path::Path;
use yuyib_assets::{ImportSource, content_hash_blake3};
use yuyib_game_2d::TileNavGrid2d;
use yuyib_profile_2d::world_maps::{Budget, Terrain, decode_atlas, limits, packed_map, source_map};
use yuyib_tiled::{
    ImportedTiledMap,
    cook::atlas::{MAX_PACK_BYTES, MAX_PNG_BYTES, cook_atlas_pack},
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Tile {
    Gap,
    Floor,
    Wall,
}

pub struct Sheet {
    map: ImportedTiledMap,
    pub(super) nav: TileNavGrid2d,
    tiles: Vec<Tile>,
    png_len: usize,
    file_hash: String,
    sidecar_hash: Option<String>,
}

fn read(path: &Path) -> Result<(Vec<u8>, bool)> {
    let packaged = path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ypack"));
    let limit = if packaged {
        MAX_PACK_BYTES
    } else {
        limits().max_manifest_bytes
    };
    Ok((read_limited(path, limit as u64)?, packaged))
}

fn sidecar(path: &Path, map: &ImportedTiledMap) -> Result<Vec<u8>> {
    // source_map has already checked that the image is a local sibling.
    read_limited(&path.with_file_name(map.image_uri()), MAX_PNG_BYTES as u64)
}

impl Sheet {
    pub(super) fn load(path: &Path, budget: &mut Budget) -> Result<Self> {
        let (bytes, packaged) = read(path)?;
        let (map, png) = if packaged {
            packed_map(&bytes).map_err(|e| e.to_string())?
        } else {
            let map = source_map(&bytes).map_err(|e| e.to_string())?;
            let png = sidecar(path, &map)?;
            (map, png)
        };
        Self::from_parts(&bytes, map, &png, packaged, budget)
    }

    pub(super) fn embedded(bytes: &[u8], budget: &mut Budget) -> Result<Self> {
        let (map, png) = packed_map(bytes).map_err(|e| e.to_string())?;
        Self::from_parts(bytes, map, &png, true, budget)
    }

    fn from_parts(
        bytes: &[u8],
        map: ImportedTiledMap,
        png: &[u8],
        packaged: bool,
        budget: &mut Budget,
    ) -> Result<Self> {
        budget.include(&map, png.len()).map_err(|e| e.to_string())?;
        decode_atlas(&map, png).map_err(|e| e.to_string())?;
        let terrain = Terrain::new(&map, true).map_err(|e| e.to_string())?;
        let nav = terrain.nav().map_err(|e| e.to_string())?;
        let (walls, floor) = terrain.into_parts();
        let tiles = walls
            .into_iter()
            .enumerate()
            .map(|(i, solid)| {
                if solid {
                    Tile::Wall
                } else if floor.as_ref().is_some_and(|cells| !cells[i]) {
                    Tile::Gap
                } else {
                    Tile::Floor
                }
            })
            .collect();
        Ok(Self {
            map,
            nav,
            tiles,
            png_len: png.len(),
            file_hash: content_hash_blake3(bytes),
            sidecar_hash: (!packaged).then(|| content_hash_blake3(png)),
        })
    }

    pub(super) fn count(&self, budget: &mut Budget) -> Result<()> {
        budget
            .include(&self.map, self.png_len)
            .map_err(|e| e.to_string())
    }

    pub fn grid(&self) -> [u32; 2] {
        self.nav.grid()
    }

    pub fn tile(&self, [x, y]: [u32; 2]) -> Option<Tile> {
        let [w, h] = self.grid();
        if x >= w || y >= h {
            return None;
        }
        self.tiles.get((y * w + x) as usize).copied()
    }

    pub fn walkable(&self, cell: [u32; 2]) -> bool {
        self.nav.is_walkable(cell)
    }

    /// Check the exact input again without keeping compressed assets in the undo stack.
    pub(super) fn checked_bytes(&self, path: &Path, cook: bool) -> Result<Vec<u8>> {
        let changed = || {
            format!(
                "Файл {} или его атлас изменён. Обновите этажи",
                path.display()
            )
        };
        let (bytes, packaged) = read(path)?;
        if content_hash_blake3(&bytes) != self.file_hash {
            return Err(changed());
        }
        if packaged {
            return Ok(bytes);
        }
        let png = sidecar(path, &self.map)?;
        if self.sidecar_hash.as_ref() != Some(&content_hash_blake3(&png)) {
            return Err(changed());
        }
        if !cook {
            return Ok(bytes);
        }
        let pack = cook_atlas_pack(
            ImportSource::new("preview.tmx", &bytes),
            ImportSource::new(self.map.image_uri(), &png),
            limits(),
        )
        .map_err(|e| e.to_string())?;
        let (map, embedded) = packed_map(&pack).map_err(|e| e.to_string())?;
        if map.grid() != self.grid()
            || embedded != png
            || Terrain::new(&map, true).map_err(|e| e.to_string())?
                != Terrain::new(&self.map, true).map_err(|e| e.to_string())?
        {
            return Err("После упаковки плитки или атлас изменились".into());
        }
        Ok(pack)
    }
}
