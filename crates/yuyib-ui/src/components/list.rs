use super::{Component, Element};
use crate::{
    Dimension, Insets, LayoutConstraints, UiError, UiInputState, UiLimits, Widget, WidgetId,
    WidgetStyle,
};
use std::num::NonZeroU32;
use std::ops::Range;

/// A fixed-height vertical list backed by the native scroll view.
///
/// Rebuild the list after scrolling, resizing, sorting or changing the data.
/// The application owns the records and supplies stable row keys. Use the same
/// [`UiInputState`] for mounting, layout and event dispatch.
#[derive(Clone, Copy, Debug)]
pub struct UniformList {
    id: WidgetId,
    row: u32,
    height: u32,
    content: u32,
}

impl UniformList {
    /// Describes a viewport in layout units. The final row may be partly visible.
    ///
    /// # Errors
    ///
    /// Rejects content taller than the signed layout coordinate range and
    /// windows exceeding the default widget budget even before rendering rows.
    pub fn new(
        id: WidgetId,
        count: usize,
        row_height: NonZeroU32,
        height: u32,
    ) -> Result<Self, UiError> {
        let row = row_height.get();
        let content = u32::try_from(count)
            .ok()
            .and_then(|n| n.checked_mul(row))
            .filter(|&v| i32::try_from(v).is_ok())
            .ok_or(UiError::CoordinateOverflow)?;
        let limit = UiLimits::default().max_widgets;
        // A partial row can appear at both edges. Reserve neighbors for Tab
        // and include the scroll view and its content column in the budget.
        let visible = u64::from(height)
            .saturating_add(u64::from(row - 1))
            .div_ceil(u64::from(row));
        if height > 0 && (visible + 2).min(u64::from(content / row)) + 2 > limit as u64 {
            return Err(UiError::TooManyWidgets { limit });
        }
        Ok(Self {
            id,
            row,
            height,
            content,
        })
    }

    fn max_offset(self) -> u32 {
        self.content.saturating_sub(self.height)
    }

    /// Scopes a stable record key separately from the list's own content ID.
    #[must_use]
    pub fn row_id(self, key: &str) -> WidgetId {
        self.id.child("row").child(key)
    }

    /// The rows to mount, with one extra row on either side for Tab traversal.
    #[must_use]
    pub fn range(self, state: &UiInputState) -> Range<usize> {
        if self.height == 0 {
            return 0..0;
        }
        let offset = state.scroll_offset(self.id).min(self.max_offset());
        let start = (offset / self.row).saturating_sub(1);
        let end = offset
            .saturating_add(self.height)
            .div_ceil(self.row)
            .saturating_add(1)
            .min(self.content / self.row);
        start as usize..end as usize
    }

    /// Scrolls just enough to expose a record before rebuilding, e.g. after sorting.
    /// Returns false for a missing index or an empty viewport.
    pub fn reveal(self, state: &mut UiInputState, index: usize) -> bool {
        if self.height == 0 || index >= (self.content / self.row) as usize {
            return false;
        }
        state.stop_scroll();
        let top = index as u32 * self.row;
        let bottom = top + self.row;
        let offset = state.scroll_offset(self.id);
        let next = offset.max(bottom.saturating_sub(self.height)).min(top);
        if offset != next {
            state.scroll_offsets.insert(self.id, next);
        }
        true
    }

    /// Mounts just the current range and clamps stale offsets after filtering.
    ///
    /// Each row fills the list width and is assigned exactly one row height.
    /// The scroll thumb represents the full data set. Use
    /// [`crate::layout_with_input_state`] for translation and clipping.
    pub fn rows<A, C: Component<A>>(
        self,
        state: &mut UiInputState,
        mut render: impl FnMut(usize) -> C,
    ) -> Element<A> {
        let offset = state.scroll_offset(self.id);
        if offset > self.max_offset() {
            state.scroll_offsets.insert(self.id, self.max_offset());
        }
        let range = self.range(state);
        let padding = Insets {
            top: range.start as u32 * self.row,
            ..Insets::default()
        };
        let size = |height| {
            LayoutConstraints::auto()
                .with_width(Dimension::Fill)
                .with_height(Dimension::Points(height))
        };
        let content = super::column(self.id.child("content"))
            .with_constraints(size(self.content))
            .with_style(WidgetStyle::default().with_padding(padding))
            .children(range.map(|index| render(index).render().with_constraints(size(self.row))));
        Widget::scroll_view(self.id)
            .with_constraints(size(self.height))
            .render()
            .child(content)
    }
}
