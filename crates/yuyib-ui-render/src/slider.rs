//! Logical-pixel slider decoration for the retained custom paint pass.

use super::{UiClipRect, UiCustomPaintContext, UiPaintCanvas, to_i32};
use yuyib_ui::{
    Color, Point, Rect, Size,
    components::{Slider, SliderProjection},
};

#[cfg(test)]
mod tests;

/// Compact slider colours for a dark surface. The handle follows the same
/// [`SliderProjection`] as input. Keyboard focus accents the handle, leaving
/// the widget outline to [`crate::UiVisualStyle`].
///
/// ```
/// use std::{cell::RefCell, rc::Rc};
/// use yuyib_ui::{WidgetId, components::Slider};
/// use yuyib_ui_render::{UiCustomPaintRegistry, UiSliderStyle};
///
/// let id = WidgetId::from_key("music.volume");
/// let volume = Rc::new(RefCell::new(Slider::new(id, 100).unwrap()));
/// let widget = volume.borrow().widget().with_accessible_label("Volume");
/// let paint = volume.clone();
/// let style = UiSliderStyle::default();
/// let mut painters = UiCustomPaintRegistry::default();
/// painters.on_paint(widget.id(), move |ctx, canvas| {
///     let Some(projection) = style.paint(&paint.borrow(), ctx, canvas) else { return };
///     // Use the same logical coordinates for any additional decorations.
///     debug_assert!(projection.bounds().contains(projection.handle()));
/// });
/// ```
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UiSliderStyle {
    /// Unfilled part of the track.
    pub track: Color,
    /// Track up to the handle.
    pub filled: Color,
    /// Resting handle face.
    pub handle: Color,
    /// Handle face while the pointer is over the control.
    pub hover: Color,
    /// Handle face during a captured press, including outside the widget.
    pub active: Color,
    /// Keyboard focus ring inside the handle.
    pub focus: Color,
    /// Outer handle edge for contrast on light and multicolour tracks.
    pub outline: Color,
    /// Inactive handle and filled track when the widget or model is disabled.
    pub disabled: Color,
}

impl Default for UiSliderStyle {
    fn default() -> Self {
        Self {
            track: Color::rgb(59, 79, 98),
            filled: Color::rgb(61, 205, 179),
            handle: Color::rgb(237, 247, 248),
            hover: Color::rgb(164, 250, 230),
            active: Color::rgb(67, 227, 193),
            focus: Color::rgb(255, 201, 102),
            outline: Color::rgb(7, 19, 30),
            disabled: Color::rgb(123, 143, 156),
        }
    }
}

impl UiSliderStyle {
    /// Paints the track, fill and handle. Returns the full projection for
    /// further decoration, or `None` for invalid or fully clipped bounds.
    pub fn paint(
        &self,
        slider: &Slider,
        ctx: UiCustomPaintContext<'_>,
        canvas: &mut UiPaintCanvas,
    ) -> Option<SliderProjection> {
        let (projection, _) = visible_projection(slider, ctx, canvas)?;
        let handle = projection.handle_bounds();
        let mut track = projection.track();
        if handle.size.height >= 5 {
            track.origin.y -= 1;
            track.size.height = 3;
        }
        // Adjacent fills share one edge, including at fractional DPI.
        let width = if slider.value() == slider.steps() {
            track.size.width
        } else {
            projection.handle().x.abs_diff(track.origin.x)
        };
        if width > 0 {
            let fill = if slider.enabled() && ctx.widget().enabled() {
                self.filled
            } else {
                self.disabled
            };
            let mut filled = track;
            filled.size.width = width;
            rectangle(canvas, filled, fill);
        }
        if width < track.size.width {
            track.origin.x += to_i32(width);
            track.size.width -= width;
            rectangle(canvas, track, self.track);
        }
        self.paint_handle(slider, ctx, canvas, handle);
        Some(projection)
    }

    /// Replaces both track segments with one callback, then paints the
    /// standard handle on top. The callback receives the original projection
    /// even when only part of the control is visible. Its output is clipped
    /// to the widget and the current pass. The caller's clip is restored
    /// before returning. Invalid or fully clipped bounds skip the callback.
    pub fn paint_with_track(
        &self,
        slider: &Slider,
        ctx: UiCustomPaintContext<'_>,
        canvas: &mut UiPaintCanvas,
        draw_track: impl FnOnce(SliderProjection, &mut UiPaintCanvas),
    ) -> Option<SliderProjection> {
        let (projection, clip) = visible_projection(slider, ctx, canvas)?;
        // Only application-provided geometry can exceed the widget bounds.
        let previous = canvas.clip.replace(clip);
        draw_track(projection, canvas);
        canvas.clip = previous;
        self.paint_handle(slider, ctx, canvas, projection.handle_bounds());
        Some(projection)
    }

    fn paint_handle(
        &self,
        slider: &Slider,
        ctx: UiCustomPaintContext<'_>,
        canvas: &mut UiPaintCanvas,
        mut bounds: Rect,
    ) {
        let enabled = slider.enabled() && ctx.widget().enabled();
        let pressed = enabled && (ctx.is_pressed() || slider.dragging());
        let hovered = enabled && ctx.is_hovered();
        let focused = enabled && ctx.is_focused();
        let face = if !enabled {
            self.disabled
        } else if pressed {
            self.active
        } else if focused && bounds.size.width < 5 {
            self.focus
        } else if hovered {
            self.hover
        } else {
            self.handle
        };

        // The projection always gives an odd square. Drop inner layers in
        // small spaces but keep the centre pixel at the exact input position.
        if bounds.size.width >= 3 {
            cap(canvas, bounds, self.outline);
            bounds = inset(bounds);
        }
        if focused && bounds.size.width >= 3 {
            cap(canvas, bounds, self.focus);
            bounds = inset(bounds);
        }
        if bounds.size.width >= 7 && (!hovered || pressed) {
            bounds = inset(bounds);
        }
        cap(canvas, bounds, face);
    }
}

fn visible_projection(
    slider: &Slider,
    ctx: UiCustomPaintContext<'_>,
    canvas: &UiPaintCanvas,
) -> Option<(SliderProjection, UiClipRect)> {
    let projection = slider.projection(ctx.bounds())?;
    let visible = match canvas.clip {
        Some(clip) => clip.intersection(ctx.bounds())?,
        None => ctx.bounds(),
    };
    Some((projection, UiClipRect::new(visible)))
}

// One logical pixel on each side of a square at least three pixels wide.
fn inset(bounds: Rect) -> Rect {
    Rect {
        origin: Point::new(bounds.origin.x + 1, bounds.origin.y + 1),
        size: Size::new(bounds.size.width - 2, bounds.size.height - 2),
    }
}

// Cut the corners with non-overlapping strips, preserving translucent colours.
fn cap(canvas: &mut UiPaintCanvas, bounds: Rect, color: Color) {
    let side = bounds.size.width;
    if side < 9 {
        rectangle(canvas, bounds, color);
        return;
    }
    let cut = if side >= 11 { 2 } else { 1 };
    let Point { x, y } = bounds.origin;
    let middle = side - 2 * cut;
    for (dx, dy, width, height) in [
        (cut, 0, middle, cut),
        (0, cut, side, middle),
        (cut, side - cut, middle, cut),
    ] {
        let strip = Rect {
            origin: Point::new(x + to_i32(dx), y + to_i32(dy)),
            size: Size::new(width, height),
        };
        rectangle(canvas, strip, color);
    }
}

// Off-clip primitives would otherwise consume the canvas budget before
// extraction crops them.
fn rectangle(canvas: &mut UiPaintCanvas, bounds: Rect, color: Color) {
    if color.alpha != 0
        && canvas
            .clip
            .is_none_or(|clip| clip.intersection(bounds).is_some())
    {
        canvas.rectangle(bounds, color);
    }
}
