use super::{Cell, Editor, Layer, Plane, Result, Tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub start: Cell,
    pub width: u32,
    pub height: u32,
}

impl Area {
    fn span(a: Cell, b: Cell) -> Self {
        Self {
            start: Cell::new(a.x.min(b.x), a.y.min(b.y)),
            width: a.x.abs_diff(b.x) + 1,
            height: a.y.abs_diff(b.y) + 1,
        }
    }

    fn cells(self) -> impl Iterator<Item = Cell> {
        (0..self.height).flat_map(move |y| {
            (0..self.width).map(move |x| Cell::new(self.start.x + x, self.start.y + y))
        })
    }

    fn index(self, cell: Cell) -> Option<usize> {
        let x = cell.x.checked_sub(self.start.x)?;
        let y = cell.y.checked_sub(self.start.y)?;
        (x < self.width && y < self.height).then(|| (self.width * y + x) as usize)
    }
}

struct Clip {
    plane: Plane,
    area: Area,
    tiles: Vec<u8>,
}

#[derive(Default)]
pub(super) struct Regions {
    pub(super) dragging: Option<Cell>,
    area: Option<Area>,
    copy: Option<Clip>,
    preview: bool,
}

impl Regions {
    pub(super) fn clear(&mut self) {
        self.dragging = None;
        self.area = None;
        self.preview = false;
    }
}

impl Editor {
    pub fn region(&self) -> Option<Area> {
        self.regions.area
    }

    pub fn pasting(&self) -> bool {
        self.regions.preview
    }

    pub fn can_paste(&self) -> bool {
        self.visible[self.plane.index()]
            && self
                .regions
                .copy
                .as_ref()
                .is_some_and(|c| c.plane == self.plane)
    }

    pub fn fits_paste(&self) -> bool {
        self.can_paste()
            && self.pasting()
            && self.region().is_some_and(|r| {
                r.start.x <= self.map().width() - r.width
                    && r.start.y <= self.map().height() - r.height
            })
    }

    pub(super) fn begin_region(&mut self, cell: Cell, cancel: bool) -> Result<()> {
        if cancel {
            self.regions.clear();
        } else if !self.visible[self.plane.index()] || self.plane.layer().is_none() {
            return Err("Для выделения покажите пол или стены".into());
        } else if self.pasting() {
            self.preview_at(cell);
            self.commit_paste();
        } else {
            self.regions.dragging = Some(cell);
            self.drag_region(cell);
        }
        Ok(())
    }

    pub(super) fn drag_region(&mut self, cell: Cell) {
        if let Some(first) = self.regions.dragging {
            self.regions.area = Some(Area::span(first, cell));
        }
    }

    pub fn copy_region(&mut self) -> Result<()> {
        self.finish();
        let area = self
            .region()
            .filter(|_| !self.pasting())
            .ok_or("Сначала выделите область на карте")?;
        let layer = self
            .plane
            .layer()
            .filter(|_| self.visible[self.plane.index()])
            .ok_or("Выберите видимый плиточный слой")?;
        let gid = match layer {
            Layer::Floor => 1,
            Layer::Walls => 2,
        };
        let tiles = area
            .cells()
            .map(|cell| {
                self.map()
                    .tile(layer, cell)
                    .filter(|v| *v == 0 || *v == gid)
                    .ok_or_else(|| format!("Исправьте плитку в клетке ({}, {})", cell.x, cell.y))
            })
            .collect::<Result<Vec<_>>>()?;
        self.regions.copy = Some(Clip {
            plane: self.plane,
            area,
            tiles,
        });
        Ok(())
    }

    pub fn start_paste(&mut self, hover: Option<Cell>) -> Result<()> {
        let Some(clip) = self.regions.copy.as_ref() else {
            return Err("Сначала выделите область и нажмите Ctrl+C".into());
        };
        if !self.can_paste() {
            return Err("Вернитесь на видимый слой, с которого скопировали область".into());
        }
        let area = clip.area;
        self.set_tool(Tool::Region);
        self.regions.area = Some(area);
        self.regions.preview = true;
        self.preview_at(hover.unwrap_or(area.start));
        Ok(())
    }

    pub fn preview_at(&mut self, cell: Cell) {
        if self.pasting()
            && self.map().contains(cell)
            && let Some(area) = &mut self.regions.area
        {
            area.start = cell;
        }
    }

    pub(super) fn nudge_paste(&mut self, dx: i32, dy: i32) {
        if let Some(at) = self.region().map(|area| area.start) {
            self.preview_at(Cell::new(
                at.x.saturating_add_signed(dx).min(self.map().width() - 1),
                at.y.saturating_add_signed(dy).min(self.map().height() - 1),
            ));
        }
    }

    pub fn preview_tile(&self, layer: Layer, cell: Cell) -> Option<u8> {
        if self.plane.layer() != Some(layer) || !self.fits_paste() {
            return None;
        }
        let index = self.region()?.index(cell)?;
        self.regions.copy.as_ref()?.tiles.get(index).copied()
    }

    pub fn commit_paste(&mut self) -> bool {
        if !self.fits_paste() {
            return false;
        }
        let (Some(area), Some(clip), Some(layer)) =
            (self.region(), &self.regions.copy, self.plane.layer())
        else {
            return false;
        };
        let before = self.snapshot();
        for (cell, &tile) in area.cells().zip(&clip.tiles) {
            self.doc.map.paint(layer, cell, tile != 0);
        }
        self.regions.preview = false;
        self.record(before);
        true
    }
}
