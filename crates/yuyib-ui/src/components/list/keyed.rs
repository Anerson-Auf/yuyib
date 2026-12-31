use super::UniformList;
use crate::components::{Component, Element, Navigation, View, ViewLayer, ViewState};
use crate::{Rect, UiError, UiInputState, UiLayout, UiTree, WidgetId};
use std::{collections::HashMap, fmt, sync::Arc};

/// Immutable order of the application's stable row IDs. Build this once per
/// data change, then share it between the model and [`UiInputState`]. It holds
/// no widgets, actions or application records.
#[derive(Clone, Default, Eq)]
pub struct ListKeys(Arc<KeyIndex>);

#[derive(Default, Eq, PartialEq)]
struct KeyIndex {
    ids: Vec<WidgetId>,
    positions: HashMap<WidgetId, usize>,
}

impl PartialEq for ListKeys {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0) || self.0.ids == other.0.ids
    }
}

impl fmt::Debug for ListKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ListKeys")
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

impl ListKeys {
    /// Index globally unique control IDs, for example [`UniformList::row_id`].
    /// The order can change independently of the records' identity.
    ///
    /// # Errors
    ///
    /// Rejects duplicate IDs even outside the viewport, and lengths that
    /// exceed the coordinate range even for one-unit rows.
    pub fn new(ids: Vec<WidgetId>) -> Result<Self, UiError> {
        i32::try_from(ids.len()).map_err(|_| UiError::CoordinateOverflow)?;
        let mut positions = HashMap::with_capacity(ids.len());
        for (index, &id) in ids.iter().enumerate() {
            if positions.insert(id, index).is_some() {
                return Err(UiError::DuplicateWidgetId(id));
            }
        }
        Ok(Self(Arc::new(KeyIndex { ids, positions })))
    }

    /// Ordered IDs, including unmounted records.
    #[must_use]
    pub fn as_slice(&self) -> &[WidgetId] {
        &self.0.ids
    }

    /// Number of records, independent of the viewport.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.ids.len()
    }

    /// Whether there are no records.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.ids.is_empty()
    }

    /// Zero-based index of a stable ID in the current order.
    #[must_use]
    pub fn index_of(&self, id: WidgetId) -> Option<usize> {
        self.0.positions.get(&id).copied()
    }

    // Prefer the next surviving record in the old order, then its predecessor.
    // Replacing every record must not transfer focus to an unrelated action.
    fn survivor(&self, previous: &Self, index: usize) -> Option<usize> {
        if self.is_empty() {
            return None;
        }
        let (before, after) = previous.as_slice().split_at(index);
        after
            .iter()
            .chain(before.iter().rev())
            .find_map(|&id| self.index_of(id))
    }
}

// Carry the original fraction through consecutive scale changes, including
// downscales where rounding once to layout units would lose the remainder.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Fraction {
    part: u32,
    row: u32,
}

impl Fraction {
    fn at(offset: u32, row: u32) -> Self {
        Self {
            part: offset % row,
            row,
        }
    }

    fn scaled(self, row: u32) -> u32 {
        let rounded =
            (u64::from(self.part) * u64::from(row) + u64::from(self.row / 2)) / u64::from(self.row);
        u32::try_from(rounded)
            .expect("fraction cannot exceed row height")
            .min(row - 1)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MountedList {
    list: UniformList,
    keys: ListKeys,
    offset: u32,
    fraction: Fraction,
    resume_focus: Option<WidgetId>,
}

impl MountedList {
    pub(in crate::components) fn suspended(&self, id: WidgetId) -> bool {
        self.resume_focus == Some(id)
    }

    fn visible(&self, index: usize, offset: u32) -> bool {
        let top = self.list.row_top(index);
        self.list.height > 0
            && top < offset.saturating_add(self.list.height)
            && top + self.list.row > offset
    }

    fn restore(&mut self, old: &Self, focused: &mut Option<WidgetId>) {
        let offset = self.offset.min(old.list.max_offset());
        let first = (offset / old.list.row) as usize;
        let fraction = if offset == old.offset {
            old.fraction
        } else {
            Fraction::at(offset, old.list.row)
        };
        let within = fraction.scaled(self.list.row);
        let at = |i: usize| self.list.row_top(i) + within;
        let anchor = self.keys.survivor(&old.keys, first);
        self.offset = anchor.map_or(0, at).min(self.list.max_offset());

        if let Some(id) = *focused
            && let Some(previous) = old.keys.index_of(id)
        {
            if old.visible(previous, offset) || old.suspended(id) {
                let target = anchor.and_then(|_| self.keys.survivor(&old.keys, previous));
                *focused = target.map(|i| self.keys.as_slice()[i]);
                if self.list.height == 0 {
                    self.resume_focus = *focused;
                } else if let Some(i) = target {
                    // Sorting can move the two anchors apart. Preserve the
                    // focused row's screen slot if they cannot both fit.
                    if !self.visible(i, self.offset) {
                        let slot = previous.saturating_sub(first);
                        self.offset = at(i.saturating_sub(slot)).min(self.list.max_offset());
                    }
                    let was_complete =
                        old.suspended(id) || old.list.revealed_offset(previous, offset) == offset;
                    if !self.visible(i, self.offset)
                        || (was_complete && self.list.row_top(i) >= self.offset)
                    {
                        self.offset = self.list.fit_focus(i, self.offset, within);
                    }
                }
            } else if self.keys.index_of(id).is_none() {
                *focused = None;
            }
        }
        self.fraction = if anchor.is_some() && self.offset % self.list.row == within {
            fraction
        } else {
            Fraction::at(self.offset, self.list.row)
        };
    }
}

impl UniformList {
    // At a shorter height, the smallest scroll that fits the focused row
    // can destroy the previous fractional offset. Advance to the first
    // matching fraction if it still fits the whole row on this page.
    fn fit_focus(self, index: usize, offset: u32, within: u32) -> u32 {
        let minimum = self.revealed_offset(index, offset);
        if minimum <= offset {
            return minimum;
        }
        let aligned = minimum.saturating_sub(within).div_ceil(self.row) * self.row + within;
        if aligned <= self.row_top(index).min(self.max_offset()) {
            aligned
        } else {
            minimum
        }
    }

    /// Mount enabled controls with stable root IDs, including a one-row
    /// overscan. Changes to the order or geometry retain the first visible
    /// record and its fractional offset. A previously visible focused record
    /// takes priority if it moves outside that window. Removed keys fall
    /// forward, then backward in the old order. No survivors clear focus.
    ///
    /// Use [`ViewState::navigate`] for a focused row, or
    /// [`ViewState::navigate_list`] to enter the list. For heterogeneous rows
    /// with independent focus targets use [`Self::rows`] instead.
    ///
    /// ```
    /// use std::num::NonZeroU32;
    /// use yuyib_ui::{UiInputState, WidgetId, components::{ListKeys, UniformList, button}};
    ///
    /// let list = UniformList::new(WidgetId::new(1), 2, NonZeroU32::new(32).unwrap(), 48)?;
    /// let order = ListKeys::new(vec![list.row_id("oak"), list.row_id("pine")])?;
    /// let mut input = UiInputState::default();
    /// let rows = list.keyed_rows(&mut input, &order, |i, id| button(id, ["Oak", "Pine"][i], id))?;
    /// let (tree, actions) = rows.build()?;
    /// # Ok::<(), yuyib_ui::UiError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// A length mismatch, reserved ID, wrong or non-focusable row root fails
    /// without modifying the input state. Tree validation still runs on build.
    pub fn keyed_rows<A, C: Component<A>>(
        self,
        state: &mut UiInputState,
        keys: &ListKeys,
        mut render: impl FnMut(usize, WidgetId) -> C,
    ) -> Result<Element<A>, UiError> {
        let expected = (self.content / self.row) as usize;
        if keys.len() != expected {
            return Err(UiError::ListLength {
                list: self.id,
                expected,
                actual: keys.len(),
            });
        }
        for reserved in [self.id, self.id.child("content")] {
            if keys.index_of(reserved).is_some() {
                return Err(UiError::DuplicateWidgetId(reserved));
            }
        }
        let offset = state.scroll_offset(self.id);
        let mut focused = state.focused;
        let mut mounted = MountedList {
            list: self,
            keys: keys.clone(),
            offset,
            fraction: Fraction::at(offset, self.row),
            resume_focus: None,
        };
        let mut cancel_pointer = false;
        if let Some(old) = state.keyed_lists.get(&self.id) {
            if old.list != self || &old.keys != keys {
                cancel_pointer = state.scroll_dragging() == Some(self.id)
                    || state.scroll_inertia_target() == Some(self.id)
                    || [state.pressed, state.hovered]
                        .into_iter()
                        .flatten()
                        .any(|id| old.keys.index_of(id).is_some());
                mounted.restore(old, &mut focused);
            } else if old.offset == offset {
                mounted.fraction = old.fraction;
                if self.height == 0 {
                    mounted.resume_focus = old.resume_focus;
                }
            }
        }
        if mounted.offset > self.max_offset() {
            mounted.offset = self.max_offset();
            mounted.fraction = Fraction::at(mounted.offset, self.row);
        }
        let mut error = None;
        let rows = self.rows_at(mounted.offset, |i| {
            let expected = keys.as_slice()[i];
            let row = render(i, expected).render();
            let root = &row.widget;
            if root.id() != expected || !root.enabled() || !root.kind().interactive() {
                error.get_or_insert(UiError::InvalidListRow {
                    expected,
                    actual: root.id(),
                });
            }
            row
        });
        if let Some(err) = error {
            return Err(err);
        }
        if cancel_pointer {
            state.clear_pointer();
        }
        state.focused = focused;
        if offset != mounted.offset {
            state.scroll_offsets.insert(self.id, mounted.offset);
        }
        state.keyed_lists.insert(self.id, mounted);
        Ok(rows)
    }
}

impl UiInputState {
    /// Full ordered keys of a mounted [`UniformList::keyed_rows`] list.
    /// Hosts can report a visible control's absolute position and collection
    /// size without creating widgets for the hidden records. Use the same
    /// input state for composition and layout and [reconcile](Self::reconcile)
    /// it after removing a list.
    #[must_use]
    pub fn list_keys(&self, list: WidgetId) -> Option<&ListKeys> {
        self.keyed_lists.get(&list).map(|mounted| &mounted.keys)
    }
}

/// A visible control's logical position and clipped geometry for host
/// accessibility or paint. Overscan and fully clipped controls are excluded.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VisibleListRow {
    /// Stable interactive control ID.
    pub id: WidgetId,
    /// Zero-based index in the current data order.
    pub index: usize,
    /// Full number of records, including unmounted records.
    pub count: usize,
    /// Intersection with the viewport and all ancestors' scroll clips.
    pub bounds: Rect,
    /// Whether this control currently has keyboard focus.
    pub focused: bool,
}

impl<A> ViewLayer<A> {
    /// Visible keyed rows in reading order. An absent, empty or fully clipped
    /// list yields nothing. Only expose the active layer to assistive clients.
    pub fn visible_list_rows(
        &self,
        list: WidgetId,
    ) -> impl DoubleEndedIterator<Item = VisibleListRow> + '_ {
        self.input.visible_list_rows(&self.layout, list)
    }

    pub(in crate::components) fn focused_list(&self, id: WidgetId) -> Option<WidgetId> {
        self.input.list_for_row(id)
    }

    // A fixed-height list can stay mounted while its window has no area.
    // Carry a visible focus through minimization, never one scrolled away.
    pub(in crate::components) fn suspend_visible_row(&mut self, previous: &Self) {
        if let Some(old) = previous.input.focused()
            && let Some(list) = previous.focused_list(old)
            && (previous.visible_bounds(old).is_some()
                || previous.input.keyed_lists[&list].suspended(old))
            && let Some(id) = self.input.focused()
            && let Some(mounted) = self.input.keyed_lists.get_mut(&list)
            && mounted.keys.index_of(id).is_some()
        {
            mounted.resume_focus = Some(id);
        }
    }
}

impl<V: View> ViewState<V> {
    /// Reveal and focus a record by stable ID, even if its row is not mounted.
    /// Use this for a search result or a host focus request. The current key
    /// index determines the row after reordering. No activation is emitted.
    ///
    /// Returns false without changing the view for a missing list, filtered
    /// key, open popup, zero viewport or unreachable destination. Use
    /// [`Self::focus`] when scrolling to a hidden row is not desired.
    ///
    /// # Errors
    ///
    /// Propagates rendering and layout errors without publishing a partial scroll.
    pub fn focus_list_row(&mut self, list: WidgetId, row: WidgetId) -> Result<bool, UiError> {
        let layer = self.active();
        let Some(mounted) = layer.input.keyed_lists.get(&list) else {
            return Ok(false);
        };
        let Some(index) = mounted.keys.index_of(row) else {
            return Ok(false);
        };
        let mut input = layer.input.clone();
        if !input.reveal_list_row(layer.tree(), layer.layout(), mounted.list, index)? {
            return Ok(false);
        }
        self.commit_list_focus(row, input)
    }

    /// Direct arrow, page, Home or End keys to a specific keyed list. With no
    /// visible focus, Down enters at the first visible row and Up at the last.
    /// Page keys start at the same respective edges and move by the number of
    /// row heights in the clipped viewport (at least one). A fully visible
    /// focused row keeps its screen position until a scroll limit is reached.
    /// Ancestor scroll views reveal the target in the same update. If it is
    /// unreachable, the previous focus and offsets remain intact. No wrapping,
    /// activation or traversal through a popup.
    ///
    /// # Errors
    ///
    /// Propagates a failed rebuild without committing the proposed scroll.
    pub fn navigate_list(&mut self, list: WidgetId, key: Navigation) -> Result<bool, UiError> {
        let layer = self.active();
        let Some((id, input)) =
            layer
                .input
                .list_navigation(layer.tree(), layer.layout(), list, key)?
        else {
            return Ok(false);
        };
        self.commit_list_focus(id, input)
    }
}

impl UiInputState {
    /// Find a mounted keyed list that owns this globally unique row ID.
    /// The row may be outside the window.
    #[must_use]
    pub fn list_for_row(&self, id: WidgetId) -> Option<WidgetId> {
        self.keyed_lists
            .iter()
            .find_map(|(&list, mounted)| mounted.keys.index_of(id).map(|_| list))
    }

    /// Reading order and clipped bounds of mounted rows that actually appear
    /// on screen. Pass the layout measured with this state.
    pub fn visible_list_rows<'a>(
        &'a self,
        layout: &'a UiLayout,
        list: WidgetId,
    ) -> impl DoubleEndedIterator<Item = VisibleListRow> + 'a {
        self.keyed_lists
            .get(&list)
            .into_iter()
            .flat_map(move |mounted| {
                mounted.list.range(self).filter_map(move |index| {
                    let id = mounted.keys.as_slice()[index];
                    Some(VisibleListRow {
                        id,
                        index,
                        count: mounted.keys.len(),
                        bounds: layout.visible_bounds(id)?,
                        focused: self.focused == Some(id),
                    })
                })
            })
    }

    /// Plan an arrow, page, Home or End move without changing the displayed
    /// state. For custom hosts with a text measurer. For ordinary views use
    /// [`ViewState::navigate_list`].
    ///
    /// If the scroll offsets changed, rebuild with the returned state first.
    /// Only publish it after [`Self::focus`] accepts the returned key in that
    /// layout. A missing list, empty viewport or unrelated key returns `None`.
    ///
    /// # Errors
    ///
    /// Returns an error when the supplied layout is missing list geometry.
    pub fn list_navigation(
        &self,
        tree: &UiTree,
        layout: &UiLayout,
        list: WidgetId,
        key: Navigation,
    ) -> Result<Option<(WidgetId, Self)>, UiError> {
        let Some(mounted) = self.keyed_lists.get(&list) else {
            return Ok(None);
        };
        let mut visible = self.visible_list_rows(layout, list);
        let Some(first) = visible.next() else {
            return Ok(None);
        };
        let end = mounted.keys.len() - 1;
        let current = self
            .focused
            .filter(|&id| layout.visible_bounds(id).is_some())
            .and_then(|id| mounted.keys.index_of(id));
        let geometry = mounted.list;
        let mut input = self.clone();
        let index = match key {
            Navigation::Up => current.map_or_else(
                || visible.next_back().unwrap_or(first).index,
                |i| i.saturating_sub(1),
            ),
            Navigation::Down => current.map_or(first.index, |i| (i + 1).min(end)),
            Navigation::PageUp | Navigation::PageDown => {
                let height = layout
                    .visible_bounds(list)
                    .ok_or(UiError::UnknownLayoutWidget(list))?
                    .size
                    .height;
                let step = (height / geometry.row).max(1) as usize;
                let (from, to) = if key == Navigation::PageUp {
                    let from =
                        current.unwrap_or_else(|| visible.next_back().unwrap_or(first).index);
                    (from, from.saturating_sub(step))
                } else {
                    let from = current.unwrap_or(first.index);
                    (from, from.saturating_add(step).min(end))
                };
                let distance = geometry.row_top(from.abs_diff(to));
                let old = input.scroll_offset(list);
                let next = if from > to {
                    old.saturating_sub(distance)
                } else {
                    old.saturating_add(distance).min(geometry.max_offset())
                };
                if next != old {
                    input.scroll_offsets.insert(list, next);
                }
                to
            }
            Navigation::Home => 0,
            Navigation::End => end,
            _ => return Ok(None),
        };
        let id = mounted.keys.as_slice()[index];
        if !input.reveal_list_row(tree, layout, geometry, index)? {
            return Ok(None);
        }
        Ok(Some((id, input)))
    }

    fn reveal_list_row(
        &mut self,
        tree: &UiTree,
        layout: &UiLayout,
        geometry: UniformList,
        index: usize,
    ) -> Result<bool, UiError> {
        let list = geometry.id;
        if layout
            .viewport()
            .is_none_or(|v| v.size.width == 0 || v.size.height == 0)
            || !geometry.reveal(self, index)
        {
            return Ok(false);
        }
        self.clear_pointer();
        let mut target = layout
            .bounds(list)
            .ok_or(UiError::UnknownLayoutWidget(list))?;
        let top = geometry
            .row_top(index)
            .saturating_sub(self.scroll_offset(list));
        target.origin.y = target.origin.y.saturating_add(crate::to_i32(top));
        target.size.height = geometry.row.min(target.size.height.saturating_sub(top));
        self.reveal_list_ancestors(tree, layout, list, target);
        Ok(true)
    }
}
