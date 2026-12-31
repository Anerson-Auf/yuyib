//! A discrete horizontal slider with shared logical-pixel geometry.

use super::Navigation;
use crate::{
    LayoutKind, Point, Rect, Size, UiCustomEvent, UiCustomPointerEventKind, UiInputState,
    UiSliderRange, Widget, WidgetId, to_i32,
};

#[cfg(test)]
mod tests;

impl UiSliderRange {
    /// Returns the position requested by a navigation key. Right and Up
    /// increase, Left and Down decrease, and Page keys use [`Self::jump`].
    /// Home and End select the limits. At a limit a supported direction
    /// still returns `Some(current_value)`. Escape returns `None`.
    #[must_use]
    pub fn navigated(self, direction: Navigation) -> Option<u32> {
        Some(match direction {
            Navigation::Left | Navigation::Down => self.shifted(false, 1),
            Navigation::Right | Navigation::Up => self.shifted(true, 1),
            Navigation::PageDown => self.shifted(false, self.jump()),
            Navigation::PageUp => self.shifted(true, self.jump()),
            Navigation::Home => 0,
            Navigation::End => self.steps(),
            Navigation::Escape => return None,
        })
    }

    fn shifted(self, increasing: bool, distance: u32) -> u32 {
        if increasing {
            self.value().saturating_add(distance).min(self.steps())
        } else {
            self.value().saturating_sub(distance)
        }
    }
}

/// One snapshot of the geometry used by the slider and its painter.
/// Use the full layout bounds and apply any scroll clip when painting.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SliderProjection {
    bounds: Rect,
    range: UiSliderRange,
    radius: u32,
}

// Round to nearest, breaking ties upwards. The numerator fits in u64 even
// when both the input and output ranges reach u32::MAX.
fn scale(value: u32, from: u32, to: u32) -> u32 {
    let numerator = u64::from(value) * u64::from(to) + u64::from(from / 2);
    u32::try_from(numerator / u64::from(from)).expect("value within source range")
}

impl SliderProjection {
    /// Full hit area of the widget in logical coordinates.
    #[must_use]
    pub const fn bounds(self) -> Rect {
        self.bounds
    }

    /// One-pixel centre line. The first and last pixels are the handle
    /// centres at zero and the maximum. Thicken it around this axis to paint.
    #[must_use]
    pub fn track(self) -> Rect {
        Rect {
            origin: Point::new(
                self.bounds.origin.x + to_i32(self.radius),
                self.bounds.origin.y + to_i32(self.bounds.size.height / 2),
            ),
            size: Size::new(self.bounds.size.width - 2 * self.radius, 1),
        }
    }

    /// Centre of the handle at the current value.
    #[must_use]
    pub fn handle(self) -> Point {
        let track = self.track();
        let offset = scale(self.range.value(), self.range.steps(), track.size.width - 1);
        Point::new(track.origin.x + to_i32(offset), track.origin.y)
    }

    /// Square enclosing the handle, up to 13 logical pixels across.
    /// Its horizontal grab area extends through the full widget height.
    #[must_use]
    pub fn handle_bounds(self) -> Rect {
        let centre = self.handle();
        let radius = to_i32(self.radius);
        let side = 2 * self.radius + 1;
        Rect {
            origin: Point::new(centre.x - radius, centre.y - radius),
            size: Size::new(side, side),
        }
    }

    /// Nearest step for an absolute track position, clamped horizontally.
    /// Y is ignored. Several values can share a pixel on a short track.
    /// Use [`Slider::handle`] for dragging so the original precision survives.
    #[must_use]
    pub fn value_at(self, point: Point) -> u32 {
        let track = self.track();
        let left = track.origin.x;
        let span = track.size.width - 1;
        let offset = point.x.max(left).abs_diff(left).min(span);
        scale(offset, span, self.range.steps())
    }
}

/// A slider event for the host's preview and persistence callbacks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SliderAction {
    /// A track press or captured move changed the live value.
    Changed(u32),
    /// Final value on release, or the current value on Enter or Space.
    /// Release can supply a new position even without a preceding move.
    Committed(u32),
    /// A layout change invalidated a gesture and restored this value.
    Cancelled(u32),
}

#[derive(Clone, Copy, Debug)]
struct Press {
    start: SliderProjection,
    grab_x: Option<i32>,
}

impl Press {
    fn value_at(self, point: Point) -> u32 {
        let Some(grab) = self.grab_x else {
            return self.start.value_at(point);
        };
        // Scale the total displacement from the exact initial value. Mapping
        // a rounded handle pixel back to a step would drift on dense ranges.
        let range = self.start.range;
        if point.x == grab {
            return range.value();
        }
        let track = self.start.track();
        let span = track.size.width - 1;
        let offset = self.start.handle().x.abs_diff(track.origin.x);
        let distance = point.x.abs_diff(grab);
        let right = point.x > grab;
        let remaining = if right { span - offset } else { offset };
        if distance >= remaining {
            return if right { range.steps() } else { 0 };
        }
        range.shifted(right, scale(distance, span, range.steps()))
    }
}

/// Optional wheel input for a [`Slider`]. Keep one accumulator per input
/// stream and offer the vertical delta to the focused slider before scrolling
/// its parent. Call [`Self::clear`] on loss of hover, focus or window activity
/// even if no wheel event arrives during the transition.
///
/// ```
/// use yuyib_ui::{UiInputState, components::{Slider, SliderWheel}};
///
/// # fn on_wheel(wheel: &mut SliderWheel, slider: &mut Slider, state: &UiInputState,
/// #             lines: f64, publish: impl FnOnce(u32), scroll_parent: impl FnOnce(f64)) {
/// let before = slider.value();
/// if !wheel.apply(slider, state, lines) {
///     scroll_parent(lines);
/// } else if slider.value() != before {
///     publish(slider.value());
/// }
/// # }
/// ```
#[derive(Clone, Debug, Default)]
pub struct SliderWheel {
    source: Option<(WidgetId, UiSliderRange)>,
    remainder: f64,
    roundoff: f64,
}

impl SliderWheel {
    /// Discards an unfinished step without changing the slider.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// One normalized vertical line equals one step. Positive lines increase
    /// the value. Only a hovered, focused, enabled slider without pointer or
    /// scrollbar capture accepts input. A reversal, a different slider or an
    /// external value or range change starts a fresh accumulation.
    ///
    /// Returns `true` when consumed, including fractions and movement against
    /// a limit, so the surrounding view stays still. Zero, non-finite input
    /// and ineligible targets clear the remainder and return `false`.
    #[must_use]
    pub fn apply(&mut self, slider: &mut Slider, state: &UiInputState, lines: f64) -> bool {
        if !slider.enabled() || slider.dragging() {
            self.clear();
            return false;
        }
        let Some(value) = self.value_for(slider.id, slider.range, state, lines) else {
            return false;
        };
        slider.set_value(value);
        true
    }

    /// Resolve wheel input against a mounted [range](Widget::slider_range)
    /// without changing the model. One positive vertical line adds one step.
    /// The host checks visibility, enabled state and handler ownership first.
    /// Call [`Self::clear`] if the target becomes ineligible between events.
    ///
    /// `None` lets the parent scroll. A focused, hovered target without pointer
    /// or scrollbar capture consumes finite nonzero input. `Some(current)` means
    /// a partial step or a limit. Dispatch only changed values, then read the
    /// owner's published range before the next event. A different ID, value,
    /// maximum or direction discards the previous fraction.
    ///
    /// ```
    /// use yuyib_ui::{UiBehaviorRegistry, UiInputState, UiSliderRange, WidgetId, components::SliderWheel};
    /// # fn on_wheel(wheel: &mut SliderWheel, id: WidgetId, range: UiSliderRange,
    /// #             state: &UiInputState, lines: f64, registry: &mut UiBehaviorRegistry,
    /// #             refresh: impl FnOnce()) -> bool {
    /// let Some(value) = wheel.value_for(id, range, state, lines) else {
    ///     return false;
    /// };
    /// if value != range.value() && registry.dispatch_slider_value(id, range, value) {
    ///     refresh();
    /// }
    /// true
    /// # }
    /// ```
    #[must_use]
    pub fn value_for(
        &mut self,
        id: WidgetId,
        range: UiSliderRange,
        state: &UiInputState,
        lines: f64,
    ) -> Option<u32> {
        if !lines.is_finite()
            || lines == 0.0
            || state.focused() != Some(id)
            || state.hovered() != Some(id)
            || state.pressed().is_some()
            || state.scroll_dragging().is_some()
        {
            self.clear();
            return None;
        }

        let up = lines > 0.0;
        if self.source != Some((id, range)) || self.remainder.is_sign_positive() != up {
            self.clear();
        }
        // Compensate for rounding so ten successive tenths reach a full line.
        let increment = lines - self.roundoff;
        let total = self.remainder + increment;
        self.roundoff = (total - self.remainder) - increment;
        self.remainder = total.fract();

        // Truncate the magnitude to whole steps. Rust saturates the cast at
        // u32::MAX, enough to cross even the widest range in one operation.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let distance = total.abs() as u32;
        let value = range.shifted(up, distance);
        let limit = if up { range.steps() } else { 0 };
        if value == limit || self.remainder == 0.0 {
            self.clear();
        } else {
            // Carry the fraction only if the owner publishes the requested value.
            self.source = Some((id, UiSliderRange { value, ..range }));
        }
        Some(value)
    }
}

/// A focusable horizontal control with integer positions `0..=steps`.
/// Mount [`Self::widget`] with layout constraints and an accessible name.
/// Forward [`UiCustomEvent`]s through [`crate::UiBehaviorRegistry::on_event`]
/// and send navigation keys while focused. Draw from a fresh projection
/// after each change. Call [`Self::cancel_pointer`] on capture loss or hiding.
///
/// ```
/// use yuyib_ui::{Point, Rect, Size, UiCustomEvent, WidgetId};
/// use yuyib_ui::components::{Navigation, Slider, SliderAction};
///
/// let id = WidgetId::from_key("audio.volume");
/// let mut volume = Slider::new(id, 100).unwrap();
/// let widget = volume.widget().with_accessible_label("Volume");
/// assert!(widget.enabled());
/// assert_eq!(widget.slider_range().unwrap().jump(), 10);
/// volume.set_value(49);
/// assert!(volume.navigate(Navigation::Right));
/// assert_eq!(volume.widget().slider_range().unwrap().value(), 50);
/// let area = Rect { origin: Point::new(0, 0), size: Size::new(113, 24) };
/// let paint = volume.projection(area).unwrap();
/// assert_eq!(paint.handle(), Point::new(56, 12));
/// assert_eq!(paint.value_at(paint.handle()), 50);
/// assert_eq!(volume.handle(UiCustomEvent::Activated(id)),
///            Some(SliderAction::Committed(50)));
/// ```
#[derive(Clone, Debug)]
pub struct Slider {
    id: WidgetId,
    range: UiSliderRange,
    enabled: bool,
    press: Option<Press>,
}

impl Slider {
    /// Starts enabled at zero. Returns `None` for zero intervals. Storage
    /// is constant even for `u32::MAX` intervals.
    #[must_use]
    pub fn new(id: WidgetId, steps: u32) -> Option<Self> {
        Some(Self {
            id,
            range: UiSliderRange::new(0, steps)?,
            enabled: true,
            press: None,
        })
    }

    /// The retained custom widget with its current [`UiSliderRange`].
    /// Rebuild it after changing [`Self::value`] or [`Self::enabled`].
    /// Register absolute value requests with
    /// [`crate::UiBehaviorRegistry::on_slider_value`].
    #[must_use]
    pub fn widget(&self) -> Widget {
        Widget::custom(self.id, LayoutKind::Absolute)
            .with_enabled(self.enabled)
            .with_slider_range(self.range)
    }

    /// Returns `None` for a width below two pixels, zero height or bounds
    /// whose signed dimensions or exclusive ends cannot be represented.
    #[must_use]
    pub fn projection(&self, bounds: Rect) -> Option<SliderProjection> {
        let Size { width, height } = bounds.size;
        if width < 2 || height == 0 {
            return None;
        }
        bounds.origin.x.checked_add(i32::try_from(width).ok()?)?;
        bounds.origin.y.checked_add(i32::try_from(height).ok()?)?;
        // Reserve at least half the width for travel, even on tiny tracks.
        let radius = 6.min((height - 1) / 2).min((width - 1) / 4);
        Some(SliderProjection {
            bounds,
            range: self.range,
            radius,
        })
    }

    /// Number of intervals, also the maximum value.
    #[must_use]
    pub const fn steps(&self) -> u32 {
        self.range.steps()
    }

    /// Current value, including any uncommitted pointer preview.
    #[must_use]
    pub const fn value(&self) -> u32 {
        self.range.value()
    }

    /// Sets the model value, clamped to the maximum, even while disabled.
    /// A different value supersedes a pending drag. Echoing the preview
    /// leaves capture intact. Returns whether the value changed.
    pub fn set_value(&mut self, value: u32) -> bool {
        if !self.range.set_clamped(value) {
            return false;
        }
        self.press = None;
        true
    }

    /// Whether this control accepts input.
    #[must_use]
    pub const fn enabled(&self) -> bool {
        self.enabled
    }

    /// Returns whether the enabled state changed. Disabling restores the
    /// pre-press value. Read [`Self::value`] to refresh an external preview.
    pub fn set_enabled(&mut self, enabled: bool) -> bool {
        if enabled == self.enabled {
            return false;
        }
        if !enabled {
            self.cancel_pointer();
        }
        self.enabled = enabled;
        true
    }

    /// True between primary press and release, including a track press.
    #[must_use]
    pub const fn dragging(&self) -> bool {
        self.press.is_some()
    }

    /// Restores the pre-press value and ignores any later release.
    /// Returns whether a gesture was cancelled, even if it had not moved.
    pub fn cancel_pointer(&mut self) -> bool {
        let Some(press) = self.press.take() else {
            return false;
        };
        self.range = press.start.range;
        true
    }

    /// Right and Up increase by one. Left and Down decrease by one.
    /// Page Up and Page Down use a tenth of the range rounded up. Home
    /// and End jump to the limits. Returns whether the value changed.
    /// During capture only Escape acts. It returns the result of
    /// [`Self::cancel_pointer`].
    pub fn navigate(&mut self, direction: Navigation) -> bool {
        if !self.enabled || (self.dragging() && direction != Navigation::Escape) {
            return false;
        }
        let Some(value) = self.range.navigated(direction) else {
            return self.cancel_pointer();
        };
        self.set_value(value)
    }

    /// Pressing the track previews the nearest step immediately. Grabbing
    /// the handle preserves the offset. Captured motion and release clamp
    /// outside the widget. Only release commits, so a following click is
    /// harmless. Keyboard activation commits only when no drag is active.
    pub fn handle(&mut self, event: UiCustomEvent) -> Option<SliderAction> {
        use UiCustomPointerEventKind::{Click, Enter, Leave, Move, Press as Down, Release};
        if !self.enabled || event.widget() != self.id {
            return None;
        }
        let UiCustomEvent::Pointer(event) = event else {
            return (!self.dragging()).then_some(SliderAction::Committed(self.value()));
        };
        if self.press.is_some_and(|p| p.start.bounds != event.bounds()) {
            self.cancel_pointer();
            return Some(SliderAction::Cancelled(self.value()));
        }
        let point = event.position();
        match event.kind() {
            Enter | Leave | Click => return None,
            Down => {
                let start = self.projection(event.bounds())?;
                if self.dragging() || !start.bounds.contains(point) {
                    return None;
                }
                let on_handle = point.x.abs_diff(start.handle().x) <= start.radius;
                self.press = Some(Press {
                    start,
                    grab_x: on_handle.then_some(point.x),
                });
            }
            Move | Release => {}
        }
        let changed = self.range.set_clamped(self.press?.value_at(point));
        let value = self.value();
        if event.kind() == Release {
            self.press = None;
            Some(SliderAction::Committed(value))
        } else {
            changed.then_some(SliderAction::Changed(value))
        }
    }
}
