//! Tiny versions of the world pins, independent of OS font coverage.

use super::{GOLD, Game, INK, Rect, UiPaintCanvas, art};
use crate::markers::MarkerLayout;
use yuyib::ui::{Point, Size, components::MinimapProjection};

pub(super) fn paint(game: &Game, map: MinimapProjection, canvas: &mut UiPaintCanvas) {
    if game.route.waypoints().len() < 2 {
        return;
    }
    let mut layout = MarkerLayout::new(map.bounds(), 9);
    for (i, cell) in game.route.waypoints().enumerate() {
        let Some(pin) = map.marker(cell).and_then(|p| layout.place(p)) else {
            continue;
        };
        let Point { x, y } = pin.origin;
        canvas.rectangle(pin, INK);
        canvas.border(pin, GOLD, 1);
        for (row, bits) in art::waypoint_digit(i + 1).into_iter().enumerate() {
            for dx in 0..3 {
                if bits & (4 >> dx) != 0 {
                    canvas.rectangle(
                        Rect {
                            origin: Point::new(x + 3 + dx, y + 2 + row as i32),
                            size: Size::new(1, 1),
                        },
                        GOLD,
                    );
                }
            }
        }
    }
}
