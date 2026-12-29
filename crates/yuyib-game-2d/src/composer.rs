//! Deterministic CPU tile-map composition (fill + stamp + border).

use yuyib_2d::TextureRegion;

use crate::{TileCollision2d, TileCollisionError, TileMap2d, TileMapError};

pub(super) fn rect_end([x, y, w, h]: [u32; 4], grid: [u32; 2]) -> Option<[u32; 2]> {
    let end = [x.checked_add(w)?, y.checked_add(h)?];
    (end[0] <= grid[0] && end[1] <= grid[1]).then_some(end)
}

/// One cell written by [`TileMapComposer2d::stamp`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileStamp2d {
    /// Local atlas index, or empty when `None`.
    pub tile: Option<u32>,
    /// Whether the cell is solid for [`TileCollision2d`].
    pub solid: bool,
}

impl TileStamp2d {
    /// Empty non-solid cell.
    #[must_use]
    pub const fn empty() -> Self {
        Self {
            tile: None,
            solid: false,
        }
    }

    /// Filled cell with optional solidity.
    #[must_use]
    pub const fn filled(tile: u32, solid: bool) -> Self {
        Self {
            tile: Some(tile),
            solid,
        }
    }
}

/// Builds a [`TileMap2d`] + [`TileCollision2d`] by filling and stamping a grid.
#[derive(Clone, Debug)]
pub struct TileMapComposer2d {
    grid: [u32; 2],
    tile_size: [f32; 2],
    regions: Vec<TextureRegion>,
    tiles: Vec<Option<u32>>,
    solid: Vec<bool>,
}

impl TileMapComposer2d {
    /// Предел обычного конструктора, 4096 × 4096 клеток.
    pub const DEFAULT_MAX_CELLS: usize = 16_777_216;

    /// Creates an empty (all `None`, non-solid) composer for `grid`.
    ///
    /// # Errors
    ///
    /// Returns [`TileMapComposerError2d`] for zero grid, invalid tile size, or
    /// empty / multi-texture atlases, or a grid above [`Self::DEFAULT_MAX_CELLS`].
    pub fn new(
        grid: [u32; 2],
        tile_size: [f32; 2],
        regions: Vec<TextureRegion>,
    ) -> Result<Self, TileMapComposerError2d> {
        Self::with_cell_limit(grid, tile_size, regions, Self::DEFAULT_MAX_CELLS)
    }

    /// Проверяет бюджет клеток до выделения памяти под плитки и маску.
    ///
    /// # Errors
    ///
    /// Возвращает ошибки [`Self::new`] с указанным вместо стандартного пределом.
    pub fn with_cell_limit(
        grid: [u32; 2],
        tile_size: [f32; 2],
        regions: Vec<TextureRegion>,
        max_cells: usize,
    ) -> Result<Self, TileMapComposerError2d> {
        if grid[0] == 0 || grid[1] == 0 {
            return Err(TileMapComposerError2d::ZeroGrid);
        }
        if !tile_size
            .iter()
            .all(|value| value.is_finite() && *value > 0.0)
        {
            return Err(TileMapComposerError2d::InvalidTileSize);
        }
        if regions.is_empty() {
            return Err(TileMapComposerError2d::NoRegions);
        }
        let texture = regions[0].texture();
        if regions.iter().any(|region| region.texture() != texture) {
            return Err(TileMapComposerError2d::MultipleTextures);
        }
        let expected = usize::try_from(u64::from(grid[0]) * u64::from(grid[1]))
            .map_err(|_| TileMapComposerError2d::GridTooLarge)?;
        if expected > max_cells {
            return Err(TileMapComposerError2d::GridTooLarge);
        }
        let mut tiles = Vec::new();
        let mut solid = Vec::new();
        tiles
            .try_reserve_exact(expected)
            .map_err(|_| TileMapComposerError2d::GridTooLarge)?;
        solid
            .try_reserve_exact(expected)
            .map_err(|_| TileMapComposerError2d::GridTooLarge)?;
        tiles.resize(expected, None);
        solid.resize(expected, false);
        Ok(Self {
            grid,
            tile_size,
            regions,
            tiles,
            solid,
        })
    }

    /// Fills every cell with the same atlas index (or clears when `None`).
    #[must_use]
    pub fn fill(mut self, tile: Option<u32>) -> Self {
        self.tiles.fill(tile);
        self
    }

    /// Sets solidity for every cell.
    #[must_use]
    pub fn fill_solid(mut self, solid: bool) -> Self {
        self.solid.fill(solid);
        self
    }

    /// Writes a solid border using `tile` (outermost ring of the grid).
    ///
    /// # Errors
    ///
    /// Returns [`TileMapComposerError2d::InvalidTileIndex`] when `tile` is
    /// outside the atlas.
    pub fn border(mut self, tile: u32, solid: bool) -> Result<Self, TileMapComposerError2d> {
        self.ensure_tile_index(tile)?;
        let width = self.grid[0];
        let height = self.grid[1];
        for column in 0..width {
            self.write_cell(column, 0, Some(tile), solid)?;
            self.write_cell(column, height - 1, Some(tile), solid)?;
        }
        for row in 1..height.saturating_sub(1) {
            self.write_cell(0, row, Some(tile), solid)?;
            self.write_cell(width - 1, row, Some(tile), solid)?;
        }
        Ok(self)
    }

    /// Stamps a rectangle `[x, y, w, h]` (tile units) via `stamp`.
    ///
    /// Callback receives absolute column/row. Returning `None` leaves the cell
    /// unchanged. Stamps are applied in row-major order inside the rect.
    ///
    /// # Errors
    ///
    /// Returns OOB or invalid atlas index errors.
    pub fn stamp<F>(mut self, rect: [u32; 4], mut stamp: F) -> Result<Self, TileMapComposerError2d>
    where
        F: FnMut(u32, u32) -> Option<TileStamp2d>,
    {
        let [x, y, width, height] = rect;
        let [end_x, end_y] =
            rect_end(rect, self.grid).ok_or(TileMapComposerError2d::RectOutOfBounds { rect })?;
        if width == 0 || height == 0 {
            return Ok(self);
        }
        for row in y..end_y {
            for column in x..end_x {
                if let Some(cell) = stamp(column, row) {
                    if let Some(tile) = cell.tile {
                        self.ensure_tile_index(tile)?;
                    }
                    self.write_cell(column, row, cell.tile, cell.solid)?;
                }
            }
        }
        Ok(self)
    }

    /// Builds validated map + collision components.
    ///
    /// # Errors
    ///
    /// Forwards [`TileMap2d`] / [`TileCollision2d`] construction failures.
    pub fn build(self) -> Result<(TileMap2d, TileCollision2d), TileMapComposerError2d> {
        let map = TileMap2d::new(self.grid, self.tile_size, self.regions, self.tiles)
            .map_err(TileMapComposerError2d::TileMap)?;
        let collision = TileCollision2d::new(self.grid, self.solid)
            .map_err(TileMapComposerError2d::Collision)?;
        Ok((map, collision))
    }

    fn ensure_tile_index(&self, tile: u32) -> Result<(), TileMapComposerError2d> {
        let index =
            usize::try_from(tile).map_err(|_| TileMapComposerError2d::InvalidTileIndex {
                tile,
                regions: self.regions.len(),
            })?;
        if index >= self.regions.len() {
            return Err(TileMapComposerError2d::InvalidTileIndex {
                tile,
                regions: self.regions.len(),
            });
        }
        Ok(())
    }

    fn write_cell(
        &mut self,
        column: u32,
        row: u32,
        tile: Option<u32>,
        solid: bool,
    ) -> Result<(), TileMapComposerError2d> {
        let index = usize::try_from(u64::from(row) * u64::from(self.grid[0]) + u64::from(column))
            .map_err(|_| TileMapComposerError2d::GridTooLarge)?;
        let Some(slot) = self.tiles.get_mut(index) else {
            return Err(TileMapComposerError2d::RectOutOfBounds {
                rect: [column, row, 1, 1],
            });
        };
        *slot = tile;
        self.solid[index] = solid;
        Ok(())
    }
}

/// Failure while composing a tile map.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileMapComposerError2d {
    /// Grid has a zero dimension.
    ZeroGrid,
    /// Tile size was non-finite or not positive.
    InvalidTileSize,
    /// Grid exceeds the cell budget, address space or available allocation.
    GridTooLarge,
    /// No atlas regions supplied.
    NoRegions,
    /// Atlas regions use different texture handles.
    MultipleTextures,
    /// Stamp rectangle leaves the grid.
    RectOutOfBounds {
        /// Requested `[x, y, w, h]`.
        rect: [u32; 4],
    },
    /// Atlas index outside `regions`.
    InvalidTileIndex {
        /// Requested index.
        tile: u32,
        /// Available region count.
        regions: usize,
    },
    /// [`TileMap2d`] rejected the composed data.
    TileMap(TileMapError),
    /// [`TileCollision2d`] rejected the solid flags.
    Collision(TileCollisionError),
}

impl std::fmt::Display for TileMapComposerError2d {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ZeroGrid => formatter.write_str("tile map composer grid has a zero dimension"),
            Self::InvalidTileSize => formatter.write_str("tile map composer tile size is invalid"),
            Self::GridTooLarge => formatter.write_str("tile map composer grid is too large"),
            Self::NoRegions => formatter.write_str("tile map composer requires atlas regions"),
            Self::MultipleTextures => {
                formatter.write_str("tile map composer requires a single atlas texture")
            }
            Self::RectOutOfBounds { rect } => write!(
                formatter,
                "tile map composer stamp {:?} is outside the grid",
                rect
            ),
            Self::InvalidTileIndex { tile, regions } => write!(
                formatter,
                "tile map composer tile {tile} is outside 0..{regions}"
            ),
            Self::TileMap(error) => write!(formatter, "tile map composer map: {error}"),
            Self::Collision(error) => write!(formatter, "tile map composer collision: {error}"),
        }
    }
}

impl std::error::Error for TileMapComposerError2d {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::TileMap(error) => Some(error),
            Self::Collision(error) => Some(error),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{TileMapComposer2d, TileStamp2d};
    use crate::{TileCollision2d, TileLevel2d, TileLevelError2d, TileLevels2d};
    use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
    use yuyib_assets::Assets;

    fn atlas() -> Vec<TextureRegion> {
        let mut textures = Assets::new();
        let size = TextureSize::new(16, 16).expect("size");
        let texture = textures.insert(Texture::new(size));
        let cell = TextureSize::new(8, 8).expect("cell");
        vec![
            TextureRegion::new(texture, size, PixelPoint { x: 0, y: 0 }, cell).expect("r0"),
            TextureRegion::new(texture, size, PixelPoint { x: 8, y: 0 }, cell).expect("r1"),
        ]
    }

    #[test]
    fn fill_border_and_stamp_build_room() {
        let (map, collision) = TileMapComposer2d::new([5, 4], [16.0, 16.0], atlas())
            .expect("composer")
            .fill(Some(0))
            .fill_solid(false)
            .border(1, true)
            .expect("border")
            .stamp([2, 1, 1, 1], |_, _| Some(TileStamp2d::empty()))
            .expect("stamp")
            .build()
            .expect("build");
        assert_eq!(map.grid(), [5, 4]);
        assert!(collision.solid()[0]);
        assert!(!collision.solid()[map.grid()[0] as usize + 2]);
    }

    fn room(id: &str, position: [f32; 2], grid: [u32; 2], size: [f32; 2]) -> TileLevel2d {
        let (map, collision) = TileMapComposer2d::new(grid, size, atlas())
            .unwrap()
            .fill(Some(1))
            .stamp([0, 0, 1, 1], |_, _| {
                Some(TileStamp2d {
                    tile: None,
                    solid: true,
                })
            })
            .unwrap()
            .build()
            .unwrap();
        TileLevel2d {
            id: id.into(),
            name: "Hall".into(),
            map: map.with_position(position),
            collision,
        }
    }

    #[test]
    fn overlapping_levels_keep_their_own_origins_cells_and_ids() {
        let mut levels = TileLevels2d::default();
        let mut upper = room("b", [-16.0, 8.0], [4, 3], [8.0, 12.0]);
        upper.map = upper
            .map
            .with_layer(5)
            .with_parallax_factor([0.5; 2])
            .unwrap();
        levels.insert(upper).unwrap();
        levels
            .insert(room("a", [0.0, 20.0], [2, 3], [12.0, 6.0]))
            .unwrap();
        assert!(levels.active().is_none());
        assert_eq!(levels.activate("Hall"), Err(TileLevelError2d::UnknownId));
        levels.activate("a").unwrap();

        let world = [5.0, 25.0];
        let hits: Vec<_> = levels.visible_at(world).collect();
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].level.id, "b");
        assert_eq!(hits[0].local, [21.0, 17.0]);
        assert_eq!(hits[0].cell, [2, 1]);
        assert_eq!(hits[0].stamp, TileStamp2d::filled(1, false));
        assert_eq!(hits[1].level.id, "a");
        assert_eq!(hits[1].local, [5.0, 5.0]);
        assert_eq!(hits[1].cell, [0, 0]);
        assert_eq!(
            hits[1].stamp,
            TileStamp2d {
                tile: None,
                solid: true
            }
        );
        assert_eq!(levels.active().unwrap().id, "a");
        assert!(levels.active().unwrap().sample([-1.0, 25.0]).is_none());
        assert_eq!(levels.visible_at([-1.0, 25.0]).count(), 1);
    }

    #[test]
    fn switching_is_atomic_and_visibility_never_selects_a_fallback() {
        let mut levels = TileLevels2d::default();
        levels
            .insert(room("a", [0.0; 2], [2; 2], [8.0; 2]))
            .unwrap();
        levels.activate("a").unwrap();
        let mut other = room("b", [-4.0, 2.0], [2, 3], [5.0, 4.0]);
        other.map.visible = false;
        levels.insert(other).unwrap();
        assert_eq!(levels.activate("b"), Err(TileLevelError2d::Hidden));
        assert_eq!(levels.activate("B"), Err(TileLevelError2d::UnknownId));
        assert_eq!(levels.visible_at([2.0, 4.0]).count(), 1);
        let hidden = levels.get("b").unwrap();
        assert_eq!(hidden.world_to_local([2.0, 4.0]), Some([6.0, 2.0]));
        assert!(hidden.sample([2.0, 4.0]).is_none());
        levels.set_visible("b", true).unwrap();
        for local in [[-0.1, 0.0], [10.0, 0.0], [0.0, 12.0], [f32::NAN, 1.0]] {
            assert_eq!(
                levels.activate_at("b", local),
                Err(TileLevelError2d::OutOfBounds)
            );
            assert_eq!(levels.active().unwrap().id, "a");
        }
        let world = levels.activate_at("b", [6.0, 2.0]).unwrap();
        assert_eq!(world, [2.0, 4.0]);
        assert_eq!(levels.active().unwrap().sample(world).unwrap().cell, [1, 0]);
        levels.set_visible("a", false).unwrap();
        assert_eq!(levels.active().unwrap().id, "b");
        levels.set_visible("b", false).unwrap();
        assert!(levels.active().is_none());
        assert_eq!(levels.visible_at(world).count(), 0);
        levels.set_visible("a", true).unwrap();
        assert!(levels.active().is_none());
        levels.activate("a").unwrap();
        assert_eq!(levels.active().unwrap().id, "a");
    }

    #[test]
    fn touching_edges_belong_to_only_one_level() {
        let mut levels = TileLevels2d::default();
        levels
            .insert(room("left", [-7.5, 1.5], [3, 2], [2.5, 4.0]))
            .unwrap();
        levels
            .insert(room("right", [0.0, 1.5], [1, 2], [8.0, 4.0]))
            .unwrap();
        let left = levels.get("left").unwrap();
        assert_eq!(left.sample([-7.5, 1.5]).unwrap().cell, [0, 0]);
        assert_eq!(left.sample([-5.0, 5.5]).unwrap().cell, [1, 1]);
        assert_eq!(left.sample([-0.01, 9.49]).unwrap().cell, [2, 1]);
        assert!(left.sample([0.0, 1.5]).is_none());
        let mut seam = levels.visible_at([0.0, 1.5]);
        assert_eq!(seam.next().unwrap().level.id, "right");
        assert!(seam.next().is_none());
        for point in [
            [-7.51, 2.0],
            [-4.0, 1.49],
            [0.0, 9.5],
            [8.0, 2.0],
            [f32::NAN, 2.0],
            [0.0, f32::INFINITY],
        ] {
            assert!(levels.visible_at(point).next().is_none());
        }
    }

    #[test]
    fn fractional_edges_use_the_same_origins_as_tile_extraction() {
        let level = room("decimal", [0.0; 2], [6, 1], [0.2, 1.0]);
        assert_eq!(level.sample([1.0, 0.0]).unwrap().cell, [5, 0]);
        assert_eq!(
            level.sample([1.0_f32.next_down(), 0.0]).unwrap().cell,
            [4, 0]
        );
    }

    #[test]
    fn rounding_a_negative_offset_does_not_open_a_gap() {
        let level = room("west", [-32.0, 0.0], [2, 1], [16.0; 2]);
        let hit = level.sample([-0.000_000_1, 0.0]).unwrap();
        assert_eq!(hit.cell, [1, 0]);
        assert!(hit.local[0] < 32.0);
    }

    #[test]
    fn a_local_entry_stays_in_its_cell_when_adding_an_offset() {
        let mut levels = TileLevels2d::default();
        levels
            .insert(room("east", [128.0, 64.0], [2, 1], [16.0; 2]))
            .unwrap();
        for (x, column) in [
            (16.0_f32.next_down(), 0),
            (16.0, 1),
            (32.0_f32.next_down(), 1),
        ] {
            let world = levels.activate_at("east", [x, 0.0]).unwrap();
            let hit = levels.active().unwrap().sample(world).unwrap();
            assert_eq!(hit.cell, [column, 0]);
        }
    }

    #[test]
    fn rejected_registration_keeps_the_original_level() {
        let mut levels = TileLevels2d::default();
        let original = room("id", [1.0, 2.0], [2; 2], [4.0; 2]);
        levels.insert(original).unwrap();
        levels.activate("id").unwrap();
        let make = |id| room(id, [0.0; 2], [1; 2], [2.0; 2]);
        assert_eq!(
            levels.insert(make("id")),
            Err(TileLevelError2d::DuplicateId)
        );
        assert_eq!(levels.insert(make("  ")), Err(TileLevelError2d::EmptyId));
        let mut invalid = make("x");
        invalid.collision = TileCollision2d::new([2, 1], vec![false; 2]).unwrap();
        assert_eq!(levels.insert(invalid), Err(TileLevelError2d::CollisionSize));
        for x in [f32::NAN, f32::INFINITY, f32::MAX] {
            let mut level = make("x");
            level.map.position[0] = x;
            assert_eq!(levels.insert(level), Err(TileLevelError2d::InvalidBounds));
        }
        assert_eq!(
            levels.insert(room("x", [16_777_216.0, 0.0], [2, 1], [1.0; 2])),
            Err(TileLevelError2d::InvalidBounds)
        );
        assert_eq!(
            levels.insert(room("x", [0.0; 2], [2; 2], [f32::MAX; 2])),
            Err(TileLevelError2d::InvalidBounds)
        );
        assert!(levels.get("x").is_none());
        assert_eq!(levels.active().unwrap().map.position, [1.0, 2.0]);
    }
}
