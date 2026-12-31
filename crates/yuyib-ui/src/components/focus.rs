use crate::{
    KeyboardInput, Rect, UiAction, UiInputState, UiLayout, Widget, WidgetId, WidgetKind,
    intersect_rect, to_i32,
};

pub(super) fn visible(layout: &UiLayout, id: WidgetId) -> bool {
    layout
        .bounds(id)
        .is_some_and(|bounds| visible_at(layout, id, bounds))
}

fn visible_at(layout: &UiLayout, id: WidgetId, bounds: Rect) -> bool {
    clipped_bounds(layout, id, bounds).is_some()
}

pub(super) fn clipped_bounds(layout: &UiLayout, id: WidgetId, bounds: Rect) -> Option<Rect> {
    let rect = intersect_rect(bounds, layout.viewport()?)?;
    match layout.clip(id) {
        Some(clip) => intersect_rect(rect, clip),
        None => Some(rect),
    }
}

impl UiLayout {
    /// Bounds intersected with the root viewport and all scroll clips.
    /// Hidden overscan and zero-sized controls have no visible bounds.
    #[must_use]
    pub fn visible_bounds(&self, id: WidgetId) -> Option<Rect> {
        clipped_bounds(self, id, self.bounds(id)?)
    }
}

impl UiInputState {
    pub(super) fn reveal_list_ancestors(
        &mut self,
        tree: &crate::UiTree,
        layout: &UiLayout,
        list: WidgetId,
        target: Rect,
    ) -> bool {
        if clipped_bounds(layout, list, target) == Some(target) {
            return false;
        }
        let mut changed = false;
        reveal_ancestors(tree.root(), layout, list, target, self, &mut |_| {
            changed = true
        });
        changed
    }

    /// Gives focus to a visible enabled control. Returns false without changing
    /// focus if it is absent, clipped out, disabled or non-interactive.
    pub fn focus(&mut self, layout: &UiLayout, id: WidgetId) -> bool {
        if layout.interactive.contains(&id) && visible(layout, id) {
            self.stop_scroll();
            self.focused = Some(id);
            true
        } else {
            false
        }
    }

    /// Like [`Self::focus`], returning the same focus notification as Tab.
    /// For hosts that combine retained controls and native text fields in
    /// one keyboard traversal. Invalid targets leave the state untouched.
    pub fn focus_response(&mut self, layout: &UiLayout, id: WidgetId) -> Option<crate::UiResponse> {
        self.focus(layout, id).then(|| crate::UiResponse {
            target: Some(id),
            actions: vec![UiAction::Focused(id)],
        })
    }

    /// Retires stale targets after replacing or filtering a model.
    ///
    /// For an ordinary scroll keep the state instead. A temporarily unmounted
    /// row can then regain focus by key when it reappears.
    pub fn reconcile(&mut self, layout: &UiLayout) {
        self.reconcile_lists(layout);
        self.reconcile_controls(layout);
        self.scroll_offsets
            .retain(|id, _| layout.bounds.contains_key(id));
    }

    pub(super) fn reconcile_lists(&mut self, layout: &UiLayout) {
        self.keyed_lists.retain(|id, _| {
            layout.bounds.contains_key(id) && layout.bounds.contains_key(&id.child("content"))
        });
    }

    pub(super) fn reconcile_controls(&mut self, layout: &UiLayout) {
        let enabled = |id: &WidgetId| layout.interactive.contains(id);
        self.focused = self
            .focused
            .filter(|id| enabled(id) || self.keyed_lists.values().any(|list| list.suspended(*id)));
        self.pressed = self.pressed.filter(enabled);
        self.hovered = self.hovered.filter(enabled);
        self.scroll_drag = self
            .scroll_drag
            .filter(|drag| layout.bounds.contains_key(&drag.scroll_view));
        if self
            .scroll_inertia_target()
            .is_some_and(|id| !layout.bounds.contains_key(&id))
        {
            self.stop_scroll();
        }
    }
}

// Overscan may extend a Tab sequence, but must never become an invisible
// activation target, or steal focus on first entry into a scrolled list.
pub(crate) fn focus_target(
    layout: &UiLayout,
    focused: Option<WidgetId>,
    candidate: WidgetId,
    input: KeyboardInput,
) -> bool {
    if visible(layout, candidate) {
        return true;
    }
    let Some(current) =
        focused.filter(|id| layout.interactive.contains(id) && visible(layout, *id))
    else {
        return false;
    };
    let (Some(clip), Some(mut bounds)) = (layout.clip(candidate), layout.bounds(candidate)) else {
        return false;
    };
    if layout.clip(current) != Some(clip) {
        return false;
    }
    // Only vertical movement is possible. A control outside the horizontal
    // viewport stays unreachable even when its row slides into view.
    let bottom = clip.origin.y.saturating_add(to_i32(clip.size.height));
    bounds.origin.y = match input {
        KeyboardInput::Tab if bounds.origin.y >= bottom => clip
            .origin
            .y
            .saturating_add(to_i32(clip.size.height.saturating_sub(bounds.size.height))),
        KeyboardInput::ShiftTab if bounds.origin.y < clip.origin.y => clip.origin.y,
        _ => return false,
    };
    visible_at(layout, candidate, bounds)
}

// Return target bounds after each inner scroll, so outer scroll views can
// reveal the same control without a second layout pass for every ancestor.
pub(crate) fn reveal_focus(
    widget: &Widget,
    layout: &UiLayout,
    id: WidgetId,
    state: &mut UiInputState,
    actions: &mut Vec<UiAction>,
) -> Option<Rect> {
    reveal_ancestors(widget, layout, id, layout.bounds(id)?, state, &mut |view| {
        actions.push(UiAction::Scrolled(view));
    })
}

// For a virtual destination the row need not be mounted yet. The caller
// supplies its bounds inside the list after the proposed inner scroll.
pub(super) fn reveal_ancestors(
    widget: &Widget,
    layout: &UiLayout,
    id: WidgetId,
    bounds: Rect,
    state: &mut UiInputState,
    scrolled: &mut impl FnMut(WidgetId),
) -> Option<Rect> {
    if widget.id() == id {
        return Some(bounds);
    }
    let mut target = widget
        .children()
        .iter()
        .find_map(|child| reveal_ancestors(child, layout, id, bounds, state, scrolled))?;
    if matches!(widget.kind(), WidgetKind::ScrollView) {
        let viewport = layout.bounds(widget.id())?;
        let content = layout.bounds(widget.children().first()?.id())?;
        let max = content.size.height.saturating_sub(viewport.size.height);
        // Layout already clamps stale offsets to the new scroll range on resize.
        let old = state.scroll_offset(widget.id()).min(max);
        let delta = target.origin.y.saturating_sub(viewport.origin.y);
        let slack = to_i32(viewport.size.height.saturating_sub(target.size.height));
        let next = old
            .saturating_add_signed(delta - delta.clamp(0, slack))
            .min(max);
        if next != old {
            state.scroll_offsets.insert(widget.id(), next);
            scrolled(widget.id());
            target.origin.y = target
                .origin
                .y
                .saturating_add(to_i32(old).saturating_sub(to_i32(next)));
        }
    }
    Some(target)
}
