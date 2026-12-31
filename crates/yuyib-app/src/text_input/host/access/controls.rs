use std::{collections::BTreeMap, num::NonZeroU32};

use yuyib_ui::{
    KeyboardInput, Rect, Size, UiInputState, UiSliderRange, Widget, WidgetId, WidgetKind,
    components::ListKeys, handle_keyboard_input,
};
use yuyib_ui_text::accessibility::{
    AccessError, MAX_WINDOW_CONTROLS, WindowSnapshot,
    accesskit::{Action, ActionData, ActionRequest, Live, Node, NodeId, Role, TreeId},
};

use crate::{
    ApplicationUi, ApplicationUiError, UiAccessError, UiScale, WindowsTextAccess, WindowsTextError,
    text_input::accessibility::physical,
};

mod navigation;
pub(in crate::text_input::host) use navigation::EditorStops;

#[cfg(test)]
mod tests;

impl ApplicationUi {
    /// Stable UI Automation ID derived from the application's widget key.
    /// Distinct from the ASCII keys of [`crate::NativeTextGroup`] fields.
    #[must_use]
    pub fn automation_id(id: WidgetId) -> String {
        format!("ui:{:016x}", id.get())
    }
}

impl WindowsTextAccess {
    /// Maximum number of mounted widgets, including noninteractive containers.
    pub const MAX_MOUNTED_WIDGETS: usize = 4096;
    /// Maximum number of simultaneously visible retained controls per HWND.
    pub const MAX_VISIBLE_CONTROLS: usize = MAX_WINDOW_CONTROLS;
    /// Maximum UTF-8 bytes in a visible control, list or status name.
    pub const MAX_CONTROL_LABEL_BYTES: usize = 256;
}

pub(in crate::text_input::host) fn validate_controls(
    ui: Option<&ApplicationUi>,
) -> Result<(), UiAccessError> {
    let ui = ui.ok_or(UiAccessError::MissingUi)?;
    ui.input.as_ref().ok_or(UiAccessError::MissingInput)?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
struct View {
    revision: u64,
    size: Size,
    scale: UiScale,
    scroll: u64,
    focused: Option<WidgetId>,
    active: bool,
}

impl View {
    fn current(ui: &ApplicationUi, size: Size) -> Option<Self> {
        let state = &ui.input.as_ref()?.state;
        Some(Self {
            revision: ui.tree_revision,
            size,
            scale: ui.scale(),
            scroll: state.scroll_layout_fingerprint(),
            focused: state.focused(),
            active: ui.is_active(),
        })
    }
}

struct Registration {
    role: Role,
    instance: NonZeroU32,
    node: NodeId,
    enabled: bool,
    range: Option<UiSliderRange>,
}

impl Registration {
    // Validate against the exact range we published. No rounding and no
    // implicit Enter for a numeric control, even on a hidden test window.
    fn slider_edit(
        &self,
        request: &ActionRequest,
    ) -> Result<Option<(UiSliderRange, u32)>, AccessError> {
        let edit = match (self.range, request.action, request.data.as_ref()) {
            (_, Action::Focus, None) | (None, Action::Click, None) => return Ok(None),
            (Some(range), Action::Increment, None) => {
                (range, range.value().saturating_add(1).min(range.steps()))
            }
            (Some(range), Action::Decrement, None) => (range, range.value().saturating_sub(1)),
            (Some(range), Action::SetValue, Some(ActionData::NumericValue(value)))
                if (0.0..=f64::from(range.steps())).contains(value) && value.fract() == 0.0 =>
            {
                // Every u32 has an exact f64 representation. The guards above
                // exclude NaN, infinities, negatives and fractional steps.
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let value = *value as u32;
                (range, value)
            }
            _ => return Err(AccessError::UnsupportedAction),
        };
        Ok(Some(edit))
    }
}

// A custom container already exposes its descendants. Only a named leaf
// represents a single control. Live status text belongs at the window root,
// never in a named list's set of rows.
fn control_semantics(widget: &Widget, in_list: bool) -> Option<(Role, &str)> {
    let name = widget.accessible_label();
    Some(match widget.kind() {
        WidgetKind::Button(text) => (Role::Button, name.unwrap_or(text)),
        WidgetKind::Checkbox(text, _) => (Role::CheckBox, name.unwrap_or(text)),
        WidgetKind::Toggle(text, _) => (Role::Switch, name.unwrap_or(text)),
        WidgetKind::Custom(_) if widget.children().is_empty() => {
            let role = if widget.slider_range().is_some() {
                Role::Slider
            } else {
                Role::Button
            };
            (role, name?)
        }
        WidgetKind::Label(_) if !in_list => (Role::Status, name?),
        _ => return None,
    })
}

/// Only live registrations survive a publication. An old UIA object cannot
/// address a different row, even when a virtual list later reuses the same key.
#[derive(Default)]
pub(super) struct Controls {
    serial: u32,
    visible: BTreeMap<WidgetId, Registration>,
    list_labels: BTreeMap<WidgetId, String>,
    view: Option<View>,
}

impl Controls {
    pub(super) fn new(list_labels: BTreeMap<WidgetId, String>) -> Self {
        Self {
            list_labels,
            ..Self::default()
        }
    }

    pub(super) fn changed(&self, ui: &ApplicationUi, size: Size) -> bool {
        self.view != View::current(ui, size)
            || (size.width > 0 && size.height > 0 && ui.is_active() && ui.components_dirty())
    }

    pub(super) fn append(
        &mut self,
        ui: &mut ApplicationUi,
        clip: Rect,
        window: &mut WindowSnapshot,
    ) -> Result<(), ApplicationUiError> {
        validate_controls(Some(ui))?;
        let size = clip.size;
        if !ui.is_active() || size.width == 0 || size.height == 0 {
            self.visible.clear();
            self.view = View::current(ui, size);
            return Ok(());
        }
        let scale = ui.scale();
        let logical_size = scale
            .logical_size(size)
            .map_err(|_| UiAccessError::LogicalCoordinates)?;
        // Bound both the initial tree and subsequent component mounts before
        // layout. No traversal or temporary stack for an oversized column.
        ui.limit_component_widgets(WindowsTextAccess::MAX_MOUNTED_WIDGETS);
        if ui.tree().widget_count() > WindowsTextAccess::MAX_MOUNTED_WIDGETS {
            return Err(UiAccessError::TreeLimit.into());
        }
        let input = ui.input.as_mut().ok_or(UiAccessError::MissingInput)?;
        if window.has_text_focus() && input.state.focused().is_some() {
            input.state.clear();
        }
        let composing = window.is_composing();
        ui.layout_for(logical_size)?;
        let layout = ui
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        let viewport = physical(clip);
        // The text surface and client clip are already physical. Convert
        // only retained geometry, rounding both edges as the renderer does.
        let to_pixels = |rect| {
            scale
                .physical_rect(rect)
                .map(physical)
                .map_err(|_| UiAccessError::LogicalCoordinates)
        };
        let mut serial = self.serial;
        let mut visible = BTreeMap::new();
        let state = ui.input_state().ok_or(UiAccessError::MissingInput)?;
        let focused = state.focused();
        let mut pending = vec![(ui.tree().root(), None::<(NodeId, &ListKeys)>)];
        while let Some((widget, parent)) = pending.pop() {
            let id = widget.id();
            let list = self
                .list_labels
                .get(&id)
                .filter(|_| matches!(widget.kind(), WidgetKind::ScrollView))
                .and_then(|label| state.list_keys(id).map(|keys| (label, keys)));
            let (role, label) = if let Some((name, _)) = list {
                (Role::List, name.as_str())
            } else {
                pending.extend(widget.children().iter().rev().map(|child| (child, parent)));
                let Some(control) = control_semantics(widget, parent.is_some()) else {
                    continue;
                };
                control
            };
            let range = widget.slider_range().filter(|_| role == Role::Slider);
            let bound = range.is_none()
                || ui
                    .behaviors
                    .as_ref()
                    .is_some_and(|registry| registry.has_slider_handler(id));
            // ScrollView.enabled governs scrolling alone. Rows keep their own
            // focus and pointer eligibility. Disabling the non-interactive UIA
            // group here would also disable every row in the snapshot.
            let enabled = !composing && bound && (role == Role::List || widget.enabled());
            let bounds = layout
                .bounds(id)
                .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
            let mut bounds = to_pixels(bounds)?.intersect(viewport);
            if let Some(clip) = layout.clip(id) {
                bounds = bounds.intersect(to_pixels(clip)?);
            }
            if bounds.is_empty() {
                continue;
            }
            if visible.len() == MAX_WINDOW_CONTROLS {
                return Err(UiAccessError::ControlLimit.into());
            }
            if label.len() > WindowsTextAccess::MAX_CONTROL_LABEL_BYTES
                || label.trim().is_empty()
                || label.contains('\0')
            {
                return Err(UiAccessError::InvalidLabel(id).into());
            }
            let instance = match self.visible.get(&id).filter(|old| old.role == role) {
                Some(old) => old.instance,
                None => {
                    if serial >= i32::MAX as u32 {
                        return Err(UiAccessError::IdentityExhausted.into());
                    }
                    serial += 1;
                    NonZeroU32::new(serial).ok_or(UiAccessError::IdentityExhausted)?
                }
            };
            let mut node = Node::new(role);
            node.set_label(label);
            node.set_author_id(ApplicationUi::automation_id(id));
            node.set_bounds(bounds);
            if let Some(value) = widget.is_checked() {
                node.set_toggled(value.into());
            }
            if let Some(range) = range {
                node.set_min_numeric_value(0.0);
                node.set_max_numeric_value(f64::from(range.steps()));
                node.set_numeric_value(f64::from(range.value()));
                node.set_numeric_value_step(1.0);
                node.set_numeric_value_jump(f64::from(range.jump()));
            }
            if !enabled {
                node.set_disabled();
            }
            let has_focus = enabled && focused == Some(id);
            let node = if let Some((_, keys)) = list {
                let group = window
                    .push_list(instance, node, keys.len())
                    .map_err(WindowsTextError::Snapshot)?;
                pending.extend(
                    widget
                        .children()
                        .iter()
                        .rev()
                        .map(|child| (child, Some((group, keys)))),
                );
                group
            } else if role == Role::Status {
                node.set_live(Live::Polite);
                window
                    .push_status(instance, node)
                    .map_err(WindowsTextError::Snapshot)?
            } else if let Some((group, keys)) = parent
                && let Some(index) = keys.index_of(id)
            {
                window
                    .push_list_row(group, index, instance, node, has_focus)
                    .map_err(WindowsTextError::Snapshot)?
            } else {
                window
                    .push_control(instance, node, has_focus)
                    .map_err(WindowsTextError::Snapshot)?
            };
            visible.insert(
                id,
                Registration {
                    role,
                    instance,
                    node,
                    range,
                    enabled: enabled
                        && matches!(
                            role,
                            Role::Button | Role::CheckBox | Role::Switch | Role::Slider
                        ),
                },
            );
        }
        self.serial = serial;
        self.visible = visible;
        self.view = View::current(ui, size);
        Ok(())
    }

    pub(super) fn apply(
        &self,
        ui: &mut ApplicationUi,
        surface: &mut impl super::TextSurface,
        size: Size,
        request: &ActionRequest,
        hidden: bool,
        has_focus: bool,
    ) -> Result<bool, ApplicationUiError> {
        let publish = self.dispatch(ui, size, request, hidden, has_focus)?;
        // Release the editor only after validating the exact target. A stale
        // or disabled node must never cancel an editing session.
        if request.action == Action::Focus {
            surface.blur_for_control();
        }
        Ok(publish)
    }

    // The result tells the host whether to redraw and replace the publication.
    fn dispatch(
        &self,
        ui: &mut ApplicationUi,
        size: Size,
        request: &ActionRequest,
        hidden: bool,
        has_focus: bool,
    ) -> Result<bool, ApplicationUiError> {
        let active = !hidden && has_focus;
        let isolated_edit = hidden
            && !has_focus
            && matches!(
                request.action,
                Action::Click | Action::SetValue | Action::Increment | Action::Decrement
            );
        if !active && !isolated_edit {
            return Err(UiAccessError::InactiveWindow.into());
        }
        if self.changed(ui, size) || !ui.is_active() {
            return Err(WindowsTextError::Action(AccessError::StaleSnapshot).into());
        }
        if request.target_tree != TreeId::ROOT {
            return Err(WindowsTextError::Action(AccessError::UnsupportedAction).into());
        }
        let (&id, target) = self
            .visible
            .iter()
            .find(|(_, target)| target.enabled && target.node == request.target_node)
            .ok_or(WindowsTextError::Action(AccessError::WrongTarget))?;
        let edit = target
            .slider_edit(request)
            .map_err(WindowsTextError::Action)?;
        let logical_size = ui
            .scale()
            .logical_size(size)
            .map_err(|_| UiAccessError::LogicalCoordinates)?;
        let input = ui.input.as_mut().ok_or(UiAccessError::MissingInput)?;
        // A flushed press still owns the gesture until release or cancellation.
        if input.adapter.pending_len() != 0
            || input.pending_error.is_some()
            || input.state.pressed().is_some()
            || input.state.scroll_dragging().is_some()
        {
            return Err(UiAccessError::InputPending.into());
        }
        let (cached_size, scroll, layout) = ui
            .layout
            .as_ref()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        if *cached_size != logical_size || *scroll != input.state.scroll_layout_fingerprint() {
            return Err(WindowsTextError::Action(AccessError::StaleSnapshot).into());
        }
        // Invoke, Toggle and RangeValue affect a specific target without moving either
        // keyboard focus or the editor's selection. Only Focus changes owners.
        let mut isolated = UiInputState::default();
        let state = if request.action == Action::Focus {
            &mut input.state
        } else {
            &mut isolated
        };
        if !state.focus(layout, id) {
            return Err(WindowsTextError::Action(AccessError::WrongTarget).into());
        }
        if request.action == Action::Focus {
            return Ok(true);
        }
        if let Some((range, value)) = edit {
            if !ui.change_slider_value(id, |mounted| (mounted == range).then_some(value)) {
                return Err(WindowsTextError::Action(AccessError::WrongTarget).into());
            }
            // Republishing an unchanged value would invalidate the next
            // queued request even though its exact snapshot is still current.
            if value == range.value() {
                return Ok(false);
            }
            if let Some(input) = &mut ui.input {
                input.state.stop_scroll();
            }
            return Ok(true);
        }
        let response = handle_keyboard_input(&ui.tree, layout, state, KeyboardInput::Enter)
            .map_err(ApplicationUiError::Layout)?;
        if response.target() != Some(id) {
            return Err(WindowsTextError::Action(AccessError::WrongTarget).into());
        }
        input.state.stop_scroll();
        ui.dispatch_responses(&[response], logical_size)?;
        Ok(true)
    }
}
