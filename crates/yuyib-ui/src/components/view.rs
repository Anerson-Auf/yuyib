use super::{ActionMap, Binding, Choice, Element, Navigation, focus::visible, navigation::Popup};
use crate::{
    Size, UiAction, UiError, UiInputState, UiLayout, UiResponse, UiScrollInertia, UiTree, WidgetId,
    layout_with_input_state,
};

/// Typed local state for a retained component. Keep the model cheap to clone,
/// for example by sharing immutable records. A failed rebuild discards the
/// proposed value and leaves the previous frame available.
pub trait View: Clone + PartialEq {
    /// Application command emitted by controls.
    type Action: Clone;

    /// Applies a command to a candidate copy of the model.
    fn update(&mut self, action: Self::Action);

    /// Prepare a resized viewport, for example by revealing the focused
    /// record in a shorter virtual list. Use the previous layer to distinguish
    /// a visible record from one already scrolled away by the user.
    ///
    /// # Errors
    ///
    /// Return a geometry error to keep the previous model, size and input.
    fn resized(
        &mut self,
        _previous: &ViewLayer<Self::Action>,
        _size: Size,
        _input: &mut UiInputState,
    ) -> Result<(), UiError> {
        Ok(())
    }

    /// Composes the current viewport. Use the supplied input for virtual lists.
    ///
    /// # Errors
    ///
    /// Return a layout or construction error to keep the last valid view.
    fn render(
        &self,
        size: Size,
        input: &mut UiInputState,
    ) -> Result<Element<Self::Action>, UiError>;
}

/// A drawable tree and the layout, input and actions belonging to that tree.
pub struct ViewLayer<A> {
    tree: UiTree,
    pub(super) layout: UiLayout,
    pub(super) input: UiInputState,
    actions: ActionMap<A>,
}

impl<A> ViewLayer<A> {
    pub(super) fn build(
        element: Element<A>,
        size: Size,
        mut input: UiInputState,
    ) -> Result<Self, UiError> {
        let (tree, actions) = element.build()?;
        let layout = layout_with_input_state(&tree, size, &input)?;
        input.reconcile_lists(&layout);
        Ok(Self {
            tree,
            actions,
            layout,
            input,
        })
    }

    pub(super) fn items(&self, id: WidgetId) -> Option<&[Choice<A>]> {
        match self.actions.0.get(&id)? {
            Binding::Menu(items) => Some(items),
            _ => None,
        }
    }

    /// Retained widget tree.
    pub fn tree(&self) -> &UiTree {
        &self.tree
    }
    /// Current viewport geometry and scroll clips.
    pub fn layout(&self) -> &UiLayout {
        &self.layout
    }

    /// Bounds intersected with both the window and inherited scroll clips.
    /// Excludes off-screen overscan from custom paint and text passes.
    #[must_use]
    pub fn visible_bounds(&self, id: WidgetId) -> Option<crate::Rect> {
        super::focus::clipped_bounds(&self.layout, id, self.layout.bounds(id)?)
    }

    fn reveal_list_ancestors(
        &self,
        list: WidgetId,
        target: crate::Rect,
        input: &mut UiInputState,
    ) -> bool {
        if super::focus::clipped_bounds(&self.layout, list, target) == Some(target) {
            return false;
        }
        let mut changed = false;
        super::focus::reveal_ancestors(
            self.tree.root(),
            &self.layout,
            list,
            target,
            input,
            &mut |_| changed = true,
        );
        changed
    }

    fn restored_row(&self, previous: &Self) -> Option<(WidgetId, crate::Rect)> {
        let old = previous.input.focused()?;
        let list = previous.focused_list(old)?;
        let current = self.input.focused()?;
        if self.focused_list(current)? != list {
            return None;
        }
        // Preserve the fraction hidden by the list itself. Only the clipping
        // imposed by its ancestors should trigger an additional scroll.
        let target =
            crate::intersect_rect(self.layout.bounds(current)?, self.layout.bounds(list)?)?;
        let visible = self.visible_bounds(current);
        if visible == Some(target) {
            return None;
        }
        // A wheel may have left the focus partly visible. An activation or
        // unrelated model edit must not snap that row back into full view.
        if let Some(before) = previous.visible_bounds(old) {
            if visible.is_some() && before.size.height < previous.layout.bounds(old)?.size.height {
                return None;
            }
        } else if !previous.input.keyed_lists.get(&list)?.suspended(old) {
            return None;
        }
        Some((list, target))
    }

    /// Input to use for hover, focus and scroll feedback.
    pub fn input(&self) -> &UiInputState {
        &self.input
    }
}

/// Owns a component's model, cached tree and transient state. Route one native
/// event at a time so a popup transition or scroll precedes the next hit test.
/// Only the top layer receives input. Draw [`Self::layers`] in iteration order.
pub struct ViewState<V: View> {
    model: V,
    size: Size,
    base: ViewLayer<V::Action>,
    popup: Option<Popup<V::Action>>,
    revision: u64,
}

impl<V: View> ViewState<V> {
    /// Builds the initial viewport.
    ///
    /// # Errors
    ///
    /// Reports model construction, validation and layout errors.
    pub fn new(model: V, size: Size) -> Result<Self, UiError> {
        let mut input = UiInputState::default();
        let base = ViewLayer::build(model.render(size, &mut input)?, size, input)?;
        Ok(Self {
            model,
            size,
            base,
            popup: None,
            revision: 1,
        })
    }

    /// The last successfully rendered model.
    pub fn model(&self) -> &V {
        &self.model
    }
    /// Physical or logical size supplied by the host.
    #[must_use]
    pub fn size(&self) -> Size {
        self.size
    }
    /// Changes when a drawable tree changes. Hover and focus alone only need paint.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }
    /// The trigger of the active menu, if any.
    #[must_use]
    pub fn open_menu(&self) -> Option<WidgetId> {
        self.popup.as_ref().map(|p| p.trigger)
    }
    /// The input layer, either the popup or the main view.
    pub fn active(&self) -> &ViewLayer<V::Action> {
        self.popup.as_ref().map_or(&self.base, |popup| &popup.layer)
    }

    /// Enables or disables wheel deceleration for this view and its menus.
    pub fn set_scroll_inertia(&mut self, policy: Option<UiScrollInertia>) {
        self.base.input.set_scroll_inertia(policy);
        if let Some(popup) = &mut self.popup {
            popup.layer.input.set_scroll_inertia(policy);
        }
    }

    /// Advances the active layer and remounts virtual rows only when the
    /// integer offset changes. Returns whether to request another frame.
    ///
    /// # Errors
    ///
    /// Propagates layout and view errors without committing a partial update.
    pub fn advance_scroll(&mut self, elapsed: std::time::Duration) -> Result<bool, UiError> {
        if self.active().input.scroll_inertia_target().is_none() {
            return Ok(false);
        }
        self.route::<UiError>(|tree, layout, input| {
            Ok(vec![crate::advance_scroll(tree, layout, input, elapsed)?])
        })?;
        Ok(self.active().input.scroll_inertia_target().is_some())
    }
    /// Layers in paint order. Paint the full base, including text, before the popup.
    pub fn layers(&self) -> impl Iterator<Item = &ViewLayer<V::Action>> {
        std::iter::once(&self.base).chain(self.popup.as_ref().map(|popup| &popup.layer))
    }

    /// Apply a typed action. Returns false if the model is unchanged.
    ///
    /// # Errors
    ///
    /// Propagates a failed rebuild without publishing a partial update.
    pub fn dispatch(&mut self, action: V::Action) -> Result<bool, UiError> {
        self.update(|model| model.update(action))
    }

    /// Atomically apply several local edits as a single revision. Revealing
    /// a relocated row in an ancestor can require a second composition.
    ///
    /// # Errors
    ///
    /// Propagates a failed rebuild. Keep side effects outside the edit closure.
    pub fn update(&mut self, edit: impl FnOnce(&mut V)) -> Result<bool, UiError> {
        let mut next = self.model.clone();
        edit(&mut next);
        if next == self.model {
            return Ok(false);
        }
        self.rebuild(next, self.size, self.base_input(), false)?;
        Ok(true)
    }

    fn base_input(&self) -> UiInputState {
        let mut input = self.base.input.clone();
        if let Some(trigger) = self.open_menu() {
            input.focus(&self.base.layout, trigger);
        }
        input
    }

    /// Reflow when the viewport changes. Cancel any active press and
    /// dismiss a popup whose anchor may have moved.
    ///
    /// # Errors
    ///
    /// Preserves the previous size and tree if the new layout fails.
    pub fn resize(&mut self, size: Size) -> Result<bool, UiError> {
        if self.size == size {
            return Ok(false);
        }
        let mut input = self.base_input();
        input.clear_pointer();
        let mut model = self.model.clone();
        model.resized(&self.base, size, &mut input)?;
        self.rebuild(model, size, input, false)?;
        Ok(true)
    }

    fn rebuild(
        &mut self,
        model: V,
        size: Size,
        mut input: UiInputState,
        scrolling: bool,
    ) -> Result<(), UiError> {
        if !scrolling {
            input.stop_scroll();
        }
        let element = model.render(size, &mut input)?;
        let mut next = ViewLayer::build(element, size, input)?;
        // A tab can temporarily unmount its list. Keep offsets keyed to the
        // view lifetime, while retiring targets removed by a model change.
        // Minimizing a window can temporarily leave a list with no rows.
        if size.width == 0 || size.height == 0 {
            next.suspend_visible_row(&self.base);
        } else if !scrolling {
            if let Some((list, target)) = next.restored_row(&self.base) {
                let mut input = next.input.clone();
                if next.reveal_list_ancestors(list, target, &mut input) {
                    input.clear_pointer();
                    next = ViewLayer::build(model.render(size, &mut input)?, size, input)?;
                }
            }
            next.input.reconcile_controls(&next.layout);
        }
        self.base = next;
        self.popup = None;
        self.size = size;
        self.model = model;
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    /// Route one platform event through its normal retained input adapter.
    /// The returned raw events can also be used for custom pointer gestures.
    /// A frame adapter should be drained after each native event. Only the
    /// first activation in a batch can change the current tree.
    ///
    /// # Errors
    ///
    /// Returns adapter errors or an unsuccessful model, list or popup rebuild.
    pub fn route<E: From<UiError>>(
        &mut self,
        handle: impl FnOnce(&UiTree, &UiLayout, &mut UiInputState) -> Result<Vec<UiResponse>, E>,
    ) -> Result<Vec<UiResponse>, E> {
        let active = self.active();
        let mut input = active.input.clone();
        let replies = handle(&active.tree, &active.layout, &mut input)?;
        let scrolled = input.scroll_offsets != active.input.scroll_offsets;
        if scrolled {
            // A row moved away from the pointer. Retain any scrollbar drag,
            // but never complete a click across two different scroll frames.
            input.hovered = None;
            input.pressed = None;
        }
        let activation = replies.iter().find(|response| {
            response
                .actions()
                .iter()
                .any(|a| matches!(a, UiAction::Clicked(_) | UiAction::Activated(_)))
        });
        let action = activation.and_then(|reply| active.actions.resolve(reply));
        if let Some(trigger) = self.open_menu() {
            if let Some(action) = action {
                self.dispatch(action)?;
                self.dismiss();
            } else if input.focused().is_none() {
                // A primary press on the backdrop is consumed here. Its
                // release cannot complete a press on a control underneath.
                self.dismiss();
                if replies.is_empty() {
                    // A host focus-loss clear has no pointer response.
                    self.base.input.clear();
                }
            } else if scrolled {
                self.mount(trigger, input, None)?;
            } else if let Some(popup) = &mut self.popup {
                popup.layer.input = input;
            }
        } else if let Some(trigger) = activation
            .and_then(UiResponse::target)
            .filter(|id| self.base.items(*id).is_some())
        {
            if !self.show(trigger, false)? {
                self.base.input = input;
            }
        } else if let Some(action) = action {
            let mut next = self.model.clone();
            next.update(action);
            if next != self.model || scrolled {
                self.rebuild(next, self.size, input, false)?;
            } else {
                self.base.input = input;
            }
        } else if scrolled {
            self.rebuild(self.model.clone(), self.size, input, true)?;
        } else {
            self.base.input = input;
        }
        Ok(replies)
    }

    fn mount(
        &mut self,
        trigger: WidgetId,
        input: UiInputState,
        reveal: Option<usize>,
    ) -> Result<(), UiError> {
        let popup = Popup::mount(&self.base, trigger, self.size, input, reveal)?;
        self.base.input.clear();
        self.popup = Some(popup);
        self.revision = self.revision.wrapping_add(1);
        Ok(())
    }

    fn show(&mut self, trigger: WidgetId, reverse: bool) -> Result<bool, UiError> {
        if !visible(&self.base.layout, trigger) {
            return Ok(false);
        }
        let Some(items) = self.base.items(trigger) else {
            return Ok(false);
        };
        let index = if reverse {
            items.iter().rposition(|item| item.enabled)
        } else {
            items.iter().position(|item| item.enabled)
        };
        let Some(index) = index else {
            return Ok(false);
        };
        let mut input = UiInputState::default();
        input.set_scroll_inertia(self.base.input.scroll_inertia());
        self.mount(trigger, input, Some(index))?;
        Ok(true)
    }

    fn dismiss(&mut self) -> bool {
        let Some(popup) = self.popup.take() else {
            return false;
        };
        self.base.input.focus(&self.base.layout, popup.trigger);
        self.revision = self.revision.wrapping_add(1);
        true
    }

    /// Give focus to a visible enabled widget in the top layer only.
    pub fn focus(&mut self, id: WidgetId) -> bool {
        let layer = self.popup.as_mut().map_or(&mut self.base, |p| &mut p.layer);
        layer.input.focus(&layer.layout, id)
    }

    pub(super) fn commit_list_focus(
        &mut self,
        list: WidgetId,
        id: WidgetId,
        target: crate::Rect,
        mut input: UiInputState,
    ) -> Result<bool, UiError> {
        if self.popup.is_some() {
            return Ok(false);
        }
        self.base.reveal_list_ancestors(list, target, &mut input);
        if input.scroll_offsets == self.base.input.scroll_offsets {
            if !input.focus(&self.base.layout, id) {
                return Ok(false);
            }
            self.base.input = input;
        } else {
            let element = self.model.render(self.size, &mut input)?;
            let mut next = ViewLayer::build(element, self.size, input)?;
            if !next.input.focus(&next.layout, id) {
                return Ok(false);
            }
            self.base = next;
            self.revision = self.revision.wrapping_add(1);
        }
        Ok(true)
    }

    /// Route arrows, Page Up, Page Down, Home, End and Escape. Page keys
    /// are reserved for keyed lists. Returns whether the focused control
    /// consumed the key, so the host can retain unrelated shortcuts.
    ///
    /// # Errors
    ///
    /// Returns a failed menu layout, keyed list rebuild or tab update.
    pub fn navigate(&mut self, key: Navigation) -> Result<bool, UiError> {
        if key == Navigation::Escape {
            return Ok(self.dismiss());
        }
        let Some(current) = self.active().input.focused() else {
            return Ok(false);
        };
        if let Some(list) = self.active().focused_list(current) {
            return self.navigate_list(list, key);
        }
        if matches!(key, Navigation::PageUp | Navigation::PageDown) {
            return Ok(false);
        }
        if let Some(popup) = &self.popup {
            if matches!(key, Navigation::Left | Navigation::Right) {
                return Ok(false);
            }
            let items = self
                .base
                .items(popup.trigger)
                .ok_or(UiError::UnknownLayoutWidget(popup.trigger))?;
            let index = next_index(
                items.len(),
                key,
                items.iter().position(|item| item.id == current),
                |i| items[i].enabled,
            );
            if let Some(i) = index {
                let mut input = popup.layer.input.clone();
                input.clear_pointer();
                let id = items[i].id;
                let fully_visible = popup
                    .layer
                    .visible_bounds(id)
                    .is_some_and(|area| popup.layer.layout.bounds(id) == Some(area));
                if fully_visible && input.focus(&popup.layer.layout, id) {
                    if let Some(popup) = &mut self.popup {
                        popup.layer.input = input;
                    }
                } else {
                    self.mount(popup.trigger, input, Some(i))?;
                }
            }
            return Ok(true);
        }
        if !visible(&self.base.layout, current) {
            return Ok(false);
        }
        if matches!(key, Navigation::Up | Navigation::Down) {
            return self.show(current, key == Navigation::Up);
        }
        let Some(Binding::Tab(group, _)) = self.base.actions.0.get(&current) else {
            return Ok(false);
        };
        let ids: Vec<_> = self
            .base
            .layout
            .focus_order()
            .filter(|id| {
                matches!(self.base.actions.0.get(id), Some(Binding::Tab(g, _)) if g == group)
                    && visible(&self.base.layout, *id)
            })
            .collect();
        let Some(index) = next_index(
            ids.len(),
            key,
            ids.iter().position(|id| *id == current),
            |_| true,
        ) else {
            return Ok(false);
        };
        let id = ids[index];
        if let Some(Binding::Tab(_, action)) = self.base.actions.0.get(&id) {
            self.dispatch(action.clone())?;
            self.focus(id);
        }
        Ok(true)
    }
}

fn next_index(
    len: usize,
    key: Navigation,
    current: Option<usize>,
    enabled: impl Fn(usize) -> bool,
) -> Option<usize> {
    let reverse = matches!(key, Navigation::Left | Navigation::Up | Navigation::End);
    let start = match (key, current) {
        (Navigation::Home | Navigation::End, _) | (_, None) => 0,
        (_, Some(i)) if reverse => len - i,
        (_, Some(i)) => i + 1,
    };
    (0..len)
        .map(|offset| {
            let index = (start + offset) % len;
            if reverse { len - 1 - index } else { index }
        })
        .find(|i| enabled(*i))
}
