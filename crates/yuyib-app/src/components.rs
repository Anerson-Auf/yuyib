//! A single retained component layer with bindings owned by the application.
//! Reflow and input both use the same mounted list state and text measurer.

use super::{
    ApplicationUi, ApplicationUiError, Cell, Rc, UiAction, UiError, UiInputState, UiResponse,
    UiResponseCallback, UiSize, UiTree, WinitUiAdapter,
};
use yuyib_ui::{
    KeyboardInput, UiLayout, UiLimits, UiSliderRange, WidgetId,
    components::{ActionMap, Element, Navigation, SliderWheel},
    handle_keyboard_input,
};

#[cfg(test)]
mod control_navigation;
#[cfg(test)]
mod slider_navigation;
#[cfg(test)]
mod slider_wheel;
#[cfg(test)]
mod tests;

/// Coalesces external model changes for one component layer. Request a
/// redraw separately when using an on-demand event loop.
#[derive(Clone)]
pub struct ComponentRefresh(Rc<Cell<Refresh>>);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Refresh {
    Clean,
    Requested,
    PointerCancelled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Overlay,
    Scroll,
    Command,
}

fn change(response: &UiResponse) -> Change {
    let mut result = Change::Overlay;
    for action in response.actions() {
        match action {
            UiAction::Clicked(_) | UiAction::Activated(_) | UiAction::Toggled(_, _) => {
                return Change::Command;
            }
            UiAction::Scrolled(_) => result = Change::Scroll,
            _ => {}
        }
    }
    result
}

// Plain UiBuilder trees include clipped controls in their keyboard order.
// Find the first (Tab) or last (Shift+Tab) visible stop on either side of
// the hidden one. Wrap only if there is no candidate in the given direction.
fn visible_neighbor(layout: &UiLayout, hidden: WidgetId, key: KeyboardInput) -> Option<WidgetId> {
    let forward = match key {
        KeyboardInput::Tab => true,
        KeyboardInput::ShiftTab => false,
        KeyboardInput::Enter | KeyboardInput::Space => return None,
    };
    let mut before = None;
    let mut after = None;
    let mut passed = false;
    for id in layout.focus_order() {
        if id == hidden {
            passed = true;
            continue;
        }
        let candidate = if passed { &mut after } else { &mut before };
        if (!forward || candidate.is_none()) && layout.visible_bounds(id).is_some() {
            *candidate = Some(id);
        }
    }
    if forward {
        after.or(before)
    } else {
        before.or(after)
    }
}

impl ComponentRefresh {
    /// Recompose before the next layout, hit test or accessibility snapshot.
    /// Calling this multiple times before a frame still builds the tree once.
    pub fn request(&self) {
        self.0.set(Refresh::Requested);
    }
}

pub(super) struct Components {
    size: UiSize,
    refresh: ComponentRefresh,
    limits: UiLimits,
    source: Box<dyn Source>,
}

impl super::ApplicationUiInput {
    // Drop clicks belonging to the old model once, before the next input
    // event or reflow. New clicks after a resize must still reach the UI.
    pub(super) fn cancel_stale_pointer(&mut self, resized: bool) {
        let UiResponseCallback::Components(layer) = &self.on_response else {
            return;
        };
        if layer.refresh.0.get() == Refresh::Requested {
            layer.refresh.0.set(Refresh::PointerCancelled);
        } else if !resized {
            return;
        }
        self.discard_pointer_input();
    }
}

// Stage the bindings until layout succeeds. An invalid candidate must never
// leave an old button wired to a new command.
trait Source {
    fn prepare(
        &mut self,
        response: Option<&UiResponse>,
        state: &mut UiInputState,
        size: UiSize,
        limits: UiLimits,
    ) -> Result<UiTree, UiError>;

    fn finish(&mut self, accepted: bool);
}

struct Bound<A, F> {
    render: F,
    actions: ActionMap<A>,
    pending: Option<ActionMap<A>>,
}

impl<A: Clone, F> Source for Bound<A, F>
where
    F: FnMut(Option<A>, &mut UiInputState, UiSize) -> Result<Element<A>, UiError>,
{
    fn prepare(
        &mut self,
        response: Option<&UiResponse>,
        state: &mut UiInputState,
        size: UiSize,
        limits: UiLimits,
    ) -> Result<UiTree, UiError> {
        let action = response.and_then(|event| self.actions.resolve(event));
        let (tree, bindings) = (self.render)(action, state, size)?.build_with_limits(limits)?;
        self.pending = Some(bindings);
        Ok(tree)
    }

    fn finish(&mut self, accepted: bool) {
        if let Some(actions) = self.pending.take()
            && accepted
        {
            self.actions = actions;
        }
    }
}

impl ApplicationUi {
    /// Creates a single layer of typed controls, including virtual lists.
    ///
    /// The callback receives a command for activation, and `None` on first
    /// mount, resize, scrolling or an external [refresh](ComponentRefresh).
    /// Build rows with the supplied state and logical viewport. Reuse an
    /// immutable [key index](yuyib_ui::components::ListKeys) across frames.
    /// Changes to captured application data are the caller's responsibility.
    ///
    /// Buffered interactions use the tree produced by the previous command.
    /// If Tab cannot reveal its target, queued Enter and Space are ignored
    /// until a new focus choice or the next batch. A layout error during that
    /// move drops the remaining batch.
    /// Hover and focus alone do not rebuild. For layered menus and custom
    /// navigation use [ViewState](yuyib_ui::components::ViewState) directly.
    /// Replacing the tree or installing another input handler detaches the
    /// component bindings and their refresh handle.
    ///
    /// # Errors
    ///
    /// Returns errors from initial composition or widget validation.
    pub fn from_components<A: Clone + 'static>(
        adapter: WinitUiAdapter,
        size: UiSize,
        mut render: impl FnMut(Option<A>, &mut UiInputState, UiSize) -> Result<Element<A>, UiError>
        + 'static,
    ) -> Result<Self, UiError> {
        let mut state = UiInputState::default();
        let (tree, actions) = render(None, &mut state, size)?.build()?;
        let components = Components {
            size,
            refresh: ComponentRefresh(Rc::new(Cell::new(Refresh::Clean))),
            limits: UiLimits::default(),
            source: Box::new(Bound {
                render,
                actions,
                pending: None,
            }),
        };
        let mut ui = Self::new(tree)
            .with_input_callback(adapter, UiResponseCallback::Components(components));
        if let Some(input) = &mut ui.input {
            input.state = state;
        }
        Ok(ui)
    }

    /// Returns a handle to notify the layer of changes made outside its
    /// command handler. Only available on [component layers](Self::from_components).
    #[must_use]
    pub fn component_refresh(&self) -> Option<ComponentRefresh> {
        Some(self.components()?.refresh.clone())
    }

    /// Focus a visible, enabled control without activating it. Pass physical
    /// surface dimensions after flushing native input with [`Self::update_input`].
    ///
    /// Returns true when a focus response was dispatched, even for the current
    /// focus. Returns false for an unreachable target, inactive or empty surface,
    /// missing input handler, queued input, pointer capture or a new refresh
    /// requested during layout.
    ///
    /// # Errors
    ///
    /// Propagates input, layout, text measurement and callback failures.
    pub fn focus_control(
        &mut self,
        size: UiSize,
        id: WidgetId,
    ) -> Result<bool, ApplicationUiError> {
        let Some((size, mut next)) = self.prepare_control_input(size)? else {
            return Ok(false);
        };
        let layout = self
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        let Some(response) = next.focus_response(layout, id) else {
            return Ok(false);
        };
        self.dispatch_control(size, next, response)
    }

    /// Send Tab, Shift+Tab, Enter or Space from a virtual input device.
    /// Pass physical surface dimensions after [`Self::update_input`].
    ///
    /// Returns true when a focus or activation response was dispatched. Returns
    /// false under the same conditions as [`Self::focus_control`] or if a refresh
    /// replaced the focus before activation. If Tab or Shift+Tab cannot reveal
    /// the requested row after remounting a typed list, returns false and keeps
    /// the previous focus and scroll position.
    ///
    /// # Errors
    ///
    /// Propagates input, layout, text measurement and callback failures.
    pub fn control_input(
        &mut self,
        size: UiSize,
        key: KeyboardInput,
    ) -> Result<bool, ApplicationUiError> {
        let previous = self.input_state().and_then(UiInputState::focused);
        let Some((size, mut next)) = self.prepare_control_input(size)? else {
            return Ok(false);
        };
        // A refresh can move focus to a removed row's successor.
        let activate = matches!(key, KeyboardInput::Enter | KeyboardInput::Space);
        if activate && (previous.is_none() || next.focused() != previous) {
            return Ok(false);
        }
        let layout = self
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        let mut response = handle_keyboard_input(&self.tree, layout, &mut next, key)
            .map_err(ApplicationUiError::Layout)?;
        let Some(id) = response.target() else {
            return Ok(false);
        };
        // Component traversal can bring a clipped row into view by scrolling.
        // Activation must always address a currently visible control.
        if layout.visible_bounds(id).is_none() && change(&response) != Change::Scroll {
            let Some(focus) =
                visible_neighbor(layout, id, key).and_then(|id| next.focus_response(layout, id))
            else {
                return Ok(false);
            };
            response = focus;
        }
        self.dispatch_control(size, next, response)
    }

    /// Re-evaluate the stationary cursor after a component refresh cleared
    /// hover. Pass the physical surface size, after [`Self::update_input`].
    ///
    /// Dispatches a pointer move only when the hovered widget changes.
    /// Never issues a click, steals capture or skips queued platform events.
    /// Returns true if the hover transition was dispatched.
    ///
    /// # Errors
    ///
    /// Propagates input, scale, layout and callback failures.
    pub fn refresh_hover(&mut self, size: UiSize) -> Result<bool, ApplicationUiError> {
        let Some((size, mut state)) = self.prepare_control_input(size)? else {
            return Ok(false);
        };
        let Some(point) = self
            .input
            .as_ref()
            .and_then(|input| input.adapter.cursor_position())
        else {
            return Ok(false);
        };
        let layout = self
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        let previous = state.hovered();
        let response = yuyib_ui::handle_input(
            &self.tree,
            layout,
            &mut state,
            yuyib_ui::PointerInput::Move(point),
        )
        .map_err(ApplicationUiError::Layout)?;
        if state.hovered() == previous {
            return Ok(false);
        }
        self.dispatch_control(size, state, response)
    }

    /// Routes a navigation key to the focused slider after [`Self::update_input`].
    /// Pass physical surface dimensions. A visible enabled custom leaf needs a
    /// [slider range](yuyib_ui::Widget::slider_range) and an
    /// [absolute value handler](yuyib_ui::UiBehaviorRegistry::on_slider_value).
    /// The accessible name is optional.
    ///
    /// Returns true for a handled key, including at a limit where no callback
    /// runs. Escape, a focus change during refresh, an ineligible target or
    /// pending native input return false. Capture stays with the pointer.
    ///
    /// Update the model in the handler. A [typed layer](Self::from_components)
    /// reads it back before the next layout or navigation. A plain retained
    /// tree mirrors the delivered position in its range snapshot.
    ///
    /// # Errors
    ///
    /// Propagates input adapter, scale, layout and text measurement failures.
    pub fn navigate_slider(
        &mut self,
        size: UiSize,
        direction: Navigation,
    ) -> Result<bool, ApplicationUiError> {
        let Some(id) = self.input_state().and_then(UiInputState::focused) else {
            return Ok(false);
        };
        if direction == Navigation::Escape
            || self
                .behaviors
                .as_ref()
                .is_none_or(|registry| !registry.has_slider_handler(id))
        {
            return Ok(false);
        }
        let Some((_, mut next)) = self.prepare_control_input(size)? else {
            return Ok(false);
        };
        let layout = self
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        // Check the old ID against the refreshed layout without moving actual
        // focus or cancelling scroll on rejection. A keyed row can be replaced.
        if next.focused() != Some(id) || !next.focus(layout, id) {
            return Ok(false);
        }
        Ok(self.change_slider_value(id, |range| range.navigated(direction)))
    }

    /// Apply vertical wheel lines to a focused slider under the cursor.
    /// Call after [`Self::update_input`] with the physical surface size, before
    /// forwarding unconsumed lines to a parent scroll view. One positive line
    /// adds one step. Keep `wheel` across events and [clear it](SliderWheel::clear)
    /// when the pointer leaves the target or the window loses focus.
    ///
    /// Returns true for partial steps and limits, too. Only a value change
    /// invokes the same handler as [`Self::navigate_slider`]. A rejected event
    /// discards any fraction. A refresh cannot redirect input to another row.
    ///
    /// # Errors
    ///
    /// Propagates input, scale, layout and hover callback failures.
    pub fn scroll_slider(
        &mut self,
        size: UiSize,
        wheel: &mut SliderWheel,
        lines: f64,
    ) -> Result<bool, ApplicationUiError> {
        let result = self.scroll_slider_input(size, wheel, lines);
        if !matches!(result, Ok(true)) {
            wheel.clear();
        }
        result
    }

    fn scroll_slider_input(
        &mut self,
        size: UiSize,
        wheel: &mut SliderWheel,
        lines: f64,
    ) -> Result<bool, ApplicationUiError> {
        let Some(id) = self.input_state().and_then(UiInputState::focused) else {
            return Ok(false);
        };
        if !lines.is_finite()
            || lines == 0.0
            || self
                .input
                .as_ref()
                .and_then(|input| input.adapter.cursor_position())
                .is_none()
            || self
                .behaviors
                .as_ref()
                .is_none_or(|registry| !registry.has_slider_handler(id))
        {
            return Ok(false);
        }
        // A remount clears hover, and a scrolled row can move away from a
        // stationary cursor. Re-hit first, then check for changes from callbacks.
        self.refresh_hover(size)?;
        let Some((_, mut next)) = self.prepare_control_input(size)? else {
            return Ok(false);
        };
        let layout = self
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        if next.focused() != Some(id) || !next.focus(layout, id) {
            return Ok(false);
        }
        Ok(self.change_slider_value(id, |range| wheel.value_for(id, range, &next, lines)))
    }

    /// Applies a value request to the current mount. The caller checks input
    /// readiness, visibility, enabled state and any required focus first.
    /// Return `None` from `update` to reject a stale snapshot. A valid request
    /// for the current value succeeds without dispatching or invalidating it.
    pub(super) fn change_slider_value(
        &mut self,
        id: WidgetId,
        update: impl FnOnce(UiSliderRange) -> Option<u32>,
    ) -> bool {
        // A typed handler may have snapped the last request to another value.
        // Never replay it against the old range while reflow is pending.
        if self.components_dirty() {
            return false;
        }
        let refresh = self.component_refresh();
        let Some(registry) = self
            .behaviors
            .as_mut()
            .filter(|registry| registry.has_slider_handler(id))
        else {
            return false;
        };
        let Some(range) = self.tree.slider_range_mut(id) else {
            return false;
        };
        let Some(updated) =
            update(*range).and_then(|value| UiSliderRange::new(value, range.steps()))
        else {
            return false;
        };
        if updated == *range {
            return true;
        }
        if !registry.dispatch_slider_value(id, *range, updated.value()) {
            return false;
        }
        if let Some(refresh) = refresh {
            refresh.request();
        } else {
            *range = updated;
            #[cfg(all(windows, feature = "windows-accessibility"))]
            {
                self.tree_revision = self.tree_revision.wrapping_add(1);
            }
        }
        true
    }

    fn prepare_control_input(
        &mut self,
        size: UiSize,
    ) -> Result<Option<(UiSize, UiInputState)>, ApplicationUiError> {
        if !self.is_active() || size.width == 0 || size.height == 0 {
            return Ok(None);
        }
        let Some(input) = &mut self.input else {
            return Ok(None);
        };
        if let Some(error) = input.pending_error.take() {
            return Err(ApplicationUiError::Input(error));
        }
        if input.adapter.pending_len() != 0
            || input.state.pressed().is_some()
            || input.state.scroll_dragging().is_some()
        {
            return Ok(None);
        }
        let size = self.scale().logical_size(size)?;
        self.layout_for(size)?;
        if !self.is_active() || self.components_dirty() {
            return Ok(None);
        }
        Ok(self.input_state().cloned().map(|state| (size, state)))
    }

    fn dispatch_control(
        &mut self,
        size: UiSize,
        next: UiInputState,
        response: UiResponse,
    ) -> Result<bool, ApplicationUiError> {
        let Some(input) = &mut self.input else {
            return Ok(false);
        };
        let previous = std::mem::replace(&mut input.state, next);
        let result = self.dispatch_transition(size, response);
        if !matches!(result, Ok(true)) {
            // A rejected virtual list remount must retain the old focus and offset.
            if let Some(input) = &mut self.input {
                input.state = previous;
            }
            return result;
        }
        if self.is_active() {
            self.layout_for(size)?;
        } else {
            self.suspend_input();
        }
        Ok(true)
    }

    // Tab can scroll several ancestors. Validate the original target in the
    // measured candidate before publishing any rows or command bindings.
    // A plain wheel/drag scroll may legitimately unmount the focused row.
    fn dispatch_transition(
        &mut self,
        size: UiSize,
        response: UiResponse,
    ) -> Result<bool, ApplicationUiError> {
        if let [UiAction::Focused(id), UiAction::Scrolled(_), ..] = response.actions()
            && let Some(input) = &self.input
            && matches!(input.on_response, UiResponseCallback::Components(_))
        {
            let next = input.state.clone();
            return self.compose(size, Some(&response), Some((*id, next)));
        }
        self.dispatch_responses(&[response], size)?;
        Ok(true)
    }

    /// Move focus inside a keyed list on a [typed layer](Self::from_components).
    /// Pass physical surface dimensions. Earlier input is processed first.
    /// Only the destination window of rows is mounted, even for Home and End.
    /// Navigation never activates the row. Request a redraw after a move.
    ///
    /// Returns false for a missing or inactive list, an unsupported key, or
    /// an unreachable row. The previous scroll and focus survive a failed move.
    ///
    /// # Errors
    ///
    /// Propagates input, component validation and text measurement failures.
    pub fn navigate_list(
        &mut self,
        list: WidgetId,
        key: Navigation,
        size: UiSize,
    ) -> Result<bool, ApplicationUiError> {
        if self.components().is_none() || !self.is_active() || size.width == 0 || size.height == 0 {
            return Ok(false);
        }
        if self
            .input
            .as_ref()
            .is_some_and(|input| input.adapter.pending_len() != 0 || input.pending_error.is_some())
        {
            self.update_input(size, std::time::Duration::ZERO)?;
        }
        if !self.is_active() {
            return Ok(false);
        }
        let size = self.scale().logical_size(size)?;
        self.layout_for(size)?;
        let Some(input) = &mut self.input else {
            return Ok(false);
        };
        let (_, _, layout) = self
            .layout
            .as_ref()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        let Some((id, mut next)) = input
            .state
            .list_navigation(&self.tree, layout, list, key)
            .map_err(ApplicationUiError::Layout)?
        else {
            return Ok(false);
        };
        if input.state.scroll_layout_fingerprint() == next.scroll_layout_fingerprint() {
            if !next.focus(layout, id) {
                return Ok(false);
            }
            input.state = next;
            return Ok(true);
        }
        self.compose(size, None, Some((id, next)))
    }

    pub(super) fn components(&self) -> Option<&Components> {
        match &self.input.as_ref()?.on_response {
            UiResponseCallback::Components(layer) => Some(layer),
            _ => None,
        }
    }

    pub(super) fn components_dirty(&self) -> bool {
        self.components()
            .is_some_and(|layer| layer.refresh.0.get() != Refresh::Clean)
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    pub(super) fn limit_component_widgets(&mut self, count: usize) {
        if let Some(input) = &mut self.input
            && let UiResponseCallback::Components(layer) = &mut input.on_response
        {
            layer.limits.max_widgets = count;
        }
    }

    pub(super) fn refresh_components(&mut self, size: UiSize) -> Result<(), ApplicationUiError> {
        if self.components_dirty() || self.components().is_some_and(|layer| layer.size != size) {
            self.compose(size, None, None)?;
        }
        Ok(())
    }

    fn compose(
        &mut self,
        size: UiSize,
        response: Option<&UiResponse>,
        focus: Option<(WidgetId, UiInputState)>,
    ) -> Result<bool, ApplicationUiError> {
        let Some(input) = &mut self.input else {
            return Ok(false);
        };
        input.cancel_stale_pointer(false);
        let UiResponseCallback::Components(layer) = &mut input.on_response else {
            return Ok(false);
        };
        let scrolling = response.is_some_and(|event| change(event) == Change::Scroll);
        let (target, mut next) = match focus {
            Some((id, state)) => (Some(id), state),
            None => (None, input.state.clone()),
        };
        if response.is_none() {
            next.clear_pointer();
        } else if !scrolling {
            next.stop_scroll();
        }
        let dirty = layer.refresh.0.replace(Refresh::Clean);
        let candidate = layer
            .source
            .prepare(response, &mut next, size, layer.limits)
            .map_err(ApplicationUiError::Layout)
            .and_then(|tree| {
                let layout = super::measure_ui(
                    &tree,
                    size,
                    &next,
                    #[cfg(feature = "ui-text")]
                    self.text.as_mut(),
                )?;
                Ok((tree, layout))
            });
        let (tree, layout) = match candidate {
            Ok(view) => view,
            Err(error) => {
                layer.source.finish(false);
                if dirty != Refresh::Clean || response.is_some() {
                    layer.refresh.request();
                }
                return Err(error);
            }
        };
        if let Some(id) = target
            && !next.focus(&layout, id)
        {
            layer.source.finish(false);
            if dirty != Refresh::Clean {
                layer.refresh.request();
            }
            return Ok(false);
        }
        if !scrolling {
            next.reconcile(&layout);
        }
        layer.source.finish(true);
        layer.size = size;
        let scroll = next.scroll_layout_fingerprint();
        input.state = next;
        self.install_tree(tree);
        self.layout = Some((size, scroll, layout));
        Ok(true)
    }

    pub(super) fn apply_component_response(
        &mut self,
        response: &UiResponse,
        size: UiSize,
    ) -> Result<(), ApplicationUiError> {
        if change(response) != Change::Overlay {
            self.compose(size, Some(response), None)?;
        }
        Ok(())
    }

    // Only the typed layer needs a fresh tree between two commands in the
    // same frame. The raw batch callback retains its per-frame contract.
    pub(super) fn flush_component_input(
        &mut self,
        size: UiSize,
        elapsed: std::time::Duration,
    ) -> Result<(), ApplicationUiError> {
        let Some(input) = &self.input else {
            return Ok(());
        };
        if input.adapter.pending_len() == 0 && input.state.scroll_inertia_target().is_none() {
            return Ok(());
        }
        // A rejected mount must not leave the old rows at the new scroll
        // offset. ListKeys shares its immutable index across checkpoints.
        let mut checkpoint = input.state.clone();
        let mut scrolled = false;
        let mut rejected_focus = false;
        while let Some(input) = &mut self.input {
            let (_, _, layout) = self
                .layout
                .as_ref()
                .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
            let response = input
                .adapter
                .emit_next(&self.tree, layout, &mut input.state)
                .map_err(ApplicationUiError::Input)?;
            let tick = response.is_none();
            let response = if let Some(response) = response {
                response
            } else {
                if std::mem::take(&mut input.suppress_inertia) {
                    input.state.stop_scroll();
                }
                if scrolled || input.state.scroll_inertia_target().is_none() {
                    break;
                }
                super::advance_scroll(&self.tree, layout, &mut input.state, elapsed)
                    .map_err(ApplicationUiError::Layout)?
            };
            let change = change(&response);
            scrolled |= change == Change::Scroll;
            // An activation queued for a rejected Tab must not fall through
            // to the previous row. A new focus choice ends that guard.
            if rejected_focus && matches!(response.actions(), [UiAction::Activated(_), ..]) {
                continue;
            }
            let chose_focus = response
                .actions()
                .iter()
                .any(|action| matches!(action, UiAction::Focused(_) | UiAction::Pressed(_)));
            let accepted = match self.dispatch_transition(size, response) {
                Ok(accepted) => accepted,
                Err(error) => {
                    if let Some(input) = &mut self.input {
                        checkpoint.clear_pointer();
                        input.state = checkpoint;
                        input.adapter.discard_pointer_input();
                        // A failed Tab aborts this batch. Never replay its queued
                        // activation against a different row on retry.
                        if chose_focus && input.adapter.pending_len() != 0 {
                            self.suspend_input();
                        }
                    }
                    return Err(error);
                }
            };
            if !accepted && let Some(input) = &mut self.input {
                input.state.clone_from(&checkpoint);
            }
            if chose_focus {
                rejected_focus = !accepted;
            }
            if !self.is_active() {
                // A command may have closed this panel. Drop buffered input
                // before it can activate a hidden or later reopened control.
                self.suspend_input();
                break;
            }
            if tick {
                break;
            }
            if accepted
                && let Some(input) = &self.input
                && input.adapter.pending_len() != 0
                && (change != Change::Overlay
                    || checkpoint.focused() != input.state.focused()
                    || checkpoint.pressed() != input.state.pressed()
                    || checkpoint.scroll_dragging() != input.state.scroll_dragging())
            {
                checkpoint.clone_from(&input.state);
            }
        }
        Ok(())
    }
}
