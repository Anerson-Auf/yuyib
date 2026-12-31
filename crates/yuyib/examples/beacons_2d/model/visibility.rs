//! Incremental chart and terrain share one transition. A visibility change
//! still takes effect immediately for pathfinding, saving and hit testing.
use super::*;

fn point([x, y]: Cell) -> Point {
    Point::new(x as i32, y as i32)
}

fn chart_color(tile: Tile, amount: f32) -> [u8; 4] {
    let [r, g, b]: [u8; 3] = match tile {
        Tile::Sea => [29, 100, 129],
        Tile::Pine => [26, 72, 75],
        Tile::Rock => [85, 111, 121],
        Tile::Grass => [72, 154, 119],
        Tile::Trail => [211, 170, 104],
        Tile::Bridge => [241, 150, 73],
    };
    let blend = |dim: u8, full: u8| {
        let start = f32::from(dim);
        (start + (f32::from(full) - start) * amount).round() as u8
    };
    [
        blend(r / 2, r),
        blend(g / 2 + 8, g),
        blend(b / 2 + 20, b),
        255,
    ]
}

impl Game {
    pub(super) fn publish_chart(&self) -> Result<()> {
        let pixels: Vec<_> = cells().flat_map(|cell| self.pixel(cell)).collect();
        self.images
            .insert_rgba8(CHART, Size::new(GRID[0], GRID[1]), &pixels)?;
        Ok(())
    }

    pub(super) fn reveal(&mut self, cell: Cell) -> Result<()> {
        let mut sources = [TileVision2d { cell, radius: 10 }; 4];
        let mut count = 1;
        for (lit, cell) in self.status.lit.into_iter().zip(LIGHTS) {
            if lit {
                sources[count] = TileVision2d { cell, radius: 6 };
                count += 1;
            }
        }
        self.fog
            .update_with(&sources[..count], |p| self.tiles[index(p)].opaque())?;
        Ok(())
    }

    pub fn visibility_amount(&self, cell: Cell) -> f32 {
        self.fog
            .visibility(cell)
            .map_or(0., |state| self.fade.amount(cell, state))
    }

    pub(in super::super) fn pixel(&self, cell: Cell) -> [u8; 4] {
        if !self.fog.is_explored(cell) {
            return [13, 29, 47, 255];
        }
        chart_color(self.tiles[index(cell)], self.visibility_amount(cell))
    }

    pub(super) fn collect_chart_changes(&mut self) {
        for (cell, state) in self.fog.changes() {
            self.fade.change(cell, state);
            self.chart_edits.push((point(cell), self.pixel(cell)));
        }
    }

    pub(super) fn advance_transitions(&mut self, delta: Duration) {
        let edits = &mut self.chart_edits;
        self.fade.advance_with(delta, |cell, amount| {
            // Unknown cells are removed from the fade at the change itself.
            debug_assert!(self.fog.is_explored(cell));
            edits.push((point(cell), chart_color(self.tiles[index(cell)], amount)));
        });
    }

    pub(super) fn flush_chart(&mut self) -> Result<()> {
        // A cell may have changed several times in one catch-up frame. Keep
        // chronological order and publish just one revision to the renderer.
        if !self.chart_edits.is_empty() {
            self.images.patch_pixels_rgba8(CHART, &self.chart_edits)?;
            self.chart_edits.clear();
        }
        Ok(())
    }
}
