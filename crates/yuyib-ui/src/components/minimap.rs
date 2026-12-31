//! An interactive overview of a cell grid. No renderer or world dependency.

use super::Navigation;
use crate::{
    LayoutKind, Point, Rect, Size, UiCustomEvent, UiCustomPointerEventKind, Widget, WidgetId,
};

#[cfg(test)]
mod tests;

/// One aspect-preserving transform shared by painting and hit testing.
/// Coordinates in this API are logical UI pixels. Map coordinates increase
/// to the right and down. The upper-left corner of the first tile is (0,0).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MinimapProjection {
    grid: [u32; 2],
    area: Rect,
}

impl MinimapProjection {
    /// Fits square cells into a widget, centring any unused space. Returns
    /// `None` for empty dimensions or unrepresentable signed pixel bounds.
    #[must_use]
    pub fn fit(grid: [u32; 2], bounds: Rect) -> Option<Self> {
        let [cols, rows] = grid.map(u64::from);
        let [width, height] = [bounds.size.width, bounds.size.height].map(u64::from);
        if cols == 0
            || rows == 0
            || width == 0
            || height == 0
            || width.max(height) > i32::MAX as u64
        {
            return None;
        }
        let w = width.min((height * cols + rows / 2) / rows).max(1);
        let h = height.min((width * rows + cols / 2) / cols).max(1);
        let axis = |origin: i32, size: u64, extent: u64| {
            let at = origin.checked_add(i32::try_from((size - extent) / 2).ok()?)?;
            at.checked_add(i32::try_from(extent).ok()?)?;
            Some(at)
        };
        let area = Rect {
            origin: Point::new(
                axis(bounds.origin.x, width, w)?,
                axis(bounds.origin.y, height, h)?,
            ),
            size: Size::new(u32::try_from(w).ok()?, u32::try_from(h).ok()?),
        };
        Some(Self { grid, area })
    }

    /// Destination for the complete map texture.
    #[must_use]
    pub const fn bounds(self) -> Rect {
        self.area
    }

    /// Nearest texel at the logical pixel centre. The gutters are inert.
    #[must_use]
    pub fn cell_at(self, point: Point) -> Option<[u32; 2]> {
        self.area.contains(point).then(|| self.clamped_cell(point))
    }

    fn clamped_cell(self, point: Point) -> [u32; 2] {
        let map = |coord: i32, origin: i32, extent: u32, cells: u32| {
            let i = coord
                .saturating_sub(origin)
                .clamp(0, i32::try_from(extent - 1).expect("pixel range"));
            let pixel = u64::try_from(i).expect("clamped");
            u32::try_from((2 * pixel + 1) * u64::from(cells) / (2 * u64::from(extent)))
                .expect("in grid")
        };
        [
            map(
                point.x,
                self.area.origin.x,
                self.area.size.width,
                self.grid[0],
            ),
            map(
                point.y,
                self.area.origin.y,
                self.area.size.height,
                self.grid[1],
            ),
        ]
    }

    /// Logical pixel containing the centre of a tile. Very small overviews
    /// can map several cells to the same pixel.
    #[must_use]
    pub fn marker(self, cell: [u32; 2]) -> Option<Point> {
        self.project(cell.map(|v| f64::from(v) + 0.5))
    }

    /// Projects a fractional position in tile units, such as a moving actor.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn project(self, point: [f64; 2]) -> Option<Point> {
        let axis = |axis: usize, origin: i32, extent: u32| {
            let n = f64::from(self.grid[axis]);
            let p = point[axis];
            if !(0.0..n).contains(&p) {
                return None;
            }
            let offset = (p / n * f64::from(extent))
                .floor()
                .min(f64::from(extent - 1));
            Some(origin + offset as i32)
        };
        Some(Point::new(
            axis(0, self.area.origin.x, self.area.size.width)?,
            axis(1, self.area.origin.y, self.area.size.height)?,
        ))
    }

    /// Outward-rounded, map-clipped viewport for a camera frame. Returns
    /// `None` for a non-finite, empty, inverted or fully off-map region.
    #[must_use]
    #[allow(clippy::cast_possible_truncation)]
    pub fn viewport(self, min: [f64; 2], max: [f64; 2]) -> Option<Rect> {
        let axis = |axis: usize, origin: i32, extent: u32| {
            let (lo, hi) = (min[axis], max[axis]);
            if !lo.is_finite() || !hi.is_finite() {
                return None;
            }
            let n = f64::from(self.grid[axis]);
            let (lo, hi) = (lo.max(0.), hi.min(n));
            if lo >= hi {
                return None;
            }
            let start = (lo / n * f64::from(extent)).floor() as i32;
            let end = (hi / n * f64::from(extent)).ceil() as i32;
            Some((origin + start, end.abs_diff(start)))
        };
        let (x, w) = axis(0, self.area.origin.x, self.area.size.width)?;
        let (y, h) = axis(1, self.area.origin.y, self.area.size.height)?;
        Some(Rect {
            origin: Point::new(x, y),
            size: Size::new(w, h),
        })
    }
}

/// A minimap distinguishes issuing a command from moving the camera.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MinimapAction {
    /// Primary click inside the map, or keyboard activation of the cursor.
    Select([u32; 2]),
    /// A captured drag moved to this cell. Clamp to the nearest map edge.
    PanTo([u32; 2]),
}

#[derive(Clone, Copy, Debug)]
struct Press {
    at: Point,
    projection: MinimapProjection,
    panned: Option<[u32; 2]>,
}

/// A single focusable custom widget for a map of any size. Feed detailed
/// [`UiCustomEvent`]s from [`crate::UiBehaviorRegistry`] to [`Self::handle`].
/// Forward arrows to [`Self::navigate`] while focused. Draw the terrain
/// and camera frame with the same [`Self::projection`] as input.
///
/// Call [`Self::cancel_pointer`] when the host loses capture or hides the
/// control. Resize during a press cancels it rather than selecting a tile
/// from the previous layout.
#[derive(Clone, Debug)]
pub struct Minimap {
    id: WidgetId,
    grid: [u32; 2],
    cursor: [u32; 2],
    hover: Option<[u32; 2]>,
    press: Option<Press>,
    click: Option<[u32; 2]>,
}

impl Minimap {
    /// Returns `None` for an empty grid. No grid-sized allocation.
    #[must_use]
    pub fn new(id: WidgetId, grid: [u32; 2]) -> Option<Self> {
        (!grid.contains(&0)).then_some(Self {
            id,
            grid,
            cursor: [0, 0],
            hover: None,
            press: None,
            click: None,
        })
    }

    /// Apply layout constraints to this widget and register a custom painter.
    #[must_use]
    pub fn widget(&self) -> Widget {
        Widget::custom(self.id, LayoutKind::Absolute)
    }

    /// The transform for the widget's current layout bounds.
    #[must_use]
    pub fn projection(&self, bounds: Rect) -> Option<MinimapProjection> {
        MinimapProjection::fit(self.grid, bounds)
    }

    /// Cell selected by the keyboard. Hover alone does not move it.
    #[must_use]
    pub const fn cursor(&self) -> [u32; 2] {
        self.cursor
    }

    /// Cell under the pointer, excluding the centred map's gutters.
    #[must_use]
    pub const fn hovered(&self) -> Option<[u32; 2]> {
        self.hover
    }

    /// Moves the keyboard cursor to a valid cell. Returns whether it changed.
    pub fn set_cursor(&mut self, cell: [u32; 2]) -> bool {
        if cell == self.cursor || cell[0] >= self.grid[0] || cell[1] >= self.grid[1] {
            return false;
        }
        self.cursor = cell;
        true
    }

    /// Moves the keyboard cursor by one tile, one row edge (Home/End) or
    /// one column edge (Page Up/Down). Escape cancels a pointer gesture.
    pub fn navigate(&mut self, direction: Navigation) -> bool {
        let [x, y] = self.cursor;
        self.set_cursor(match direction {
            Navigation::Left => [x.saturating_sub(1), y],
            Navigation::Right => [x + 1, y],
            Navigation::Up => [x, y.saturating_sub(1)],
            Navigation::Down => [x, y + 1],
            Navigation::Home => [0, y],
            Navigation::End => [self.grid[0] - 1, y],
            Navigation::PageUp => [x, 0],
            Navigation::PageDown => [x, self.grid[1] - 1],
            Navigation::Escape => return self.cancel_pointer(),
        })
    }

    /// Releases the gesture and hover. Keyboard selection is retained.
    pub fn cancel_pointer(&mut self) -> bool {
        let changed = self.hover.is_some() || self.press.is_some() || self.click.is_some();
        self.hover = None;
        self.press = None;
        self.click = None;
        changed
    }

    /// Processes one detail event. Four logical pixels of motion along
    /// either axis start a drag. A drag cannot also end in a selection.
    pub fn handle(&mut self, event: UiCustomEvent) -> Option<MinimapAction> {
        use UiCustomPointerEventKind::{Click, Enter, Leave, Move, Press as Down, Release};
        if event.widget() != self.id {
            return None;
        }
        let UiCustomEvent::Pointer(event) = event else {
            return Some(MinimapAction::Select(self.cursor));
        };
        let Some(projection) = self.projection(event.bounds()) else {
            self.cancel_pointer();
            return None;
        };
        if self.press.is_some_and(|p| p.projection != projection) {
            self.cancel_pointer();
        }
        let point = event.position();
        let hit = projection.cell_at(point);
        self.hover = if event.kind() == Leave { None } else { hit };
        match event.kind() {
            Enter | Leave => None,
            Down => {
                self.click = None;
                self.press = hit.map(|_| Press {
                    at: point,
                    projection,
                    panned: None,
                });
                None
            }
            Move | Release => {
                let mut press = self.press.take()?;
                let drag = press.panned.is_some()
                    || point
                        .x
                        .abs_diff(press.at.x)
                        .max(point.y.abs_diff(press.at.y))
                        >= 4;
                let mut action = None;
                if drag {
                    let cell = projection.clamped_cell(point);
                    if press.panned != Some(cell) {
                        press.panned = Some(cell);
                        self.cursor = cell;
                        action = Some(MinimapAction::PanTo(cell));
                    }
                }
                if event.kind() == Move {
                    self.press = Some(press);
                } else if !drag {
                    // Click follows Release only when the widget still wins
                    // hit testing, including scroll clips and overlays.
                    self.click = hit;
                }
                action
            }
            Click => {
                let cell = self.click.take()?;
                self.cursor = cell;
                Some(MinimapAction::Select(cell))
            }
        }
    }
}
