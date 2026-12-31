use std::time::Duration;

use yuyib_input::KeyStroke;
use yuyib_platform::winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
use yuyib_ui::{Rect, UiInputState, UiLayout, WidgetId, components::Navigation};

use super::super::TextSurface;
use super::{ApplicationUi, ApplicationUiError, Controls, UiAccessError};

/// Indices are local to the current editor registration order. Never hold a
/// group borrow across control callbacks or the final change of focus.
pub(in crate::text_input::host) struct EditorStops {
    pub(in crate::text_input::host) current: Option<usize>,
    pub(in crate::text_input::host) next: Option<usize>,
    pub(in crate::text_input::host) modifiers: ModifiersState,
}

impl Controls {
    pub(in crate::text_input::host::access) fn navigate(
        &self,
        surface: &mut impl TextSurface,
        ui: &mut ApplicationUi,
        clip: Rect,
        key: KeyStroke<'_>,
    ) -> Result<bool, ApplicationUiError> {
        if !key.state.is_pressed()
            || !ui.is_active()
            || clip.size.width == 0
            || clip.size.height == 0
        {
            return Ok(false);
        }
        let movement = match key.key {
            PhysicalKey::Code(KeyCode::Tab) => None,
            PhysicalKey::Code(KeyCode::ArrowUp) => Some(Navigation::Up),
            PhysicalKey::Code(KeyCode::ArrowDown) => Some(Navigation::Down),
            PhysicalKey::Code(KeyCode::PageUp) => Some(Navigation::PageUp),
            PhysicalKey::Code(KeyCode::PageDown) => Some(Navigation::PageDown),
            PhysicalKey::Code(KeyCode::Home) => Some(Navigation::Home),
            PhysicalKey::Code(KeyCode::End) => Some(Navigation::End),
            _ => return Ok(false),
        };
        let Some(editors) = surface.editor_stops(clip) else {
            return Ok(false);
        };
        let named = ui.components().is_some() && !self.list_labels.is_empty();
        if !named && editors.next.is_none() {
            return Ok(false);
        }
        let modifiers = editors.modifiers;
        if modifiers.control_key() || modifiers.alt_key() || modifiers.super_key() {
            // Do not turn Ctrl+Tab, Alt+Tab or a system shortcut into a Tab.
            return Ok(movement.is_none());
        }
        if movement.is_some() && (!named || editors.current.is_some() || modifiers.shift_key()) {
            return Ok(false);
        }
        if key.synthetic || (movement.is_none() && key.repeat) {
            return Ok(true);
        }
        // A click or Enter ahead of this key may have reordered, removed
        // or deactivated a control. Complete that input before choosing a row.
        if ui
            .input
            .as_ref()
            .is_some_and(|input| input.adapter.pending_len() != 0 || input.pending_error.is_some())
        {
            ui.update_input(clip.size, Duration::ZERO)?;
        }
        if !ui.is_active() {
            return Ok(false);
        }
        let size = ui.scale().logical_size(clip.size)?;
        ui.layout_for(size)?;
        let input = ui.input.as_mut().ok_or(UiAccessError::MissingInput)?;
        let (_, _, layout) = ui
            .layout
            .as_ref()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        if let Some(movement) = movement {
            let Some(list) = input
                .state
                .focused()
                .and_then(|id| self.named_list(&input.state, id))
            else {
                return Ok(false);
            };
            return ui.navigate_list(list, movement, clip.size);
        }
        let target = self.tab_target(layout, &input.state, &editors, named);
        if let Some(id) = target {
            let Some(response) = input.state.focus_response(layout, id) else {
                return Ok(false);
            };
            input.state.clear_pointer();
            surface.blur_for_control();
            ui.dispatch_responses(&[response], size)?;
        } else if let Some(index) = editors.next {
            input.state.clear();
            surface.focus_editor(index);
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    fn named_list(&self, state: &UiInputState, id: WidgetId) -> Option<WidgetId> {
        state
            .list_for_row(id)
            .filter(|list| self.list_labels.contains_key(list))
    }

    // Editors come first. A named keyed list occupies a single Tab stop,
    // independent of its row count. Never tab into clipped overscan.
    fn tab_target(
        &self,
        layout: &UiLayout,
        state: &UiInputState,
        editors: &EditorStops,
        named: bool,
    ) -> Option<WidgetId> {
        let reverse = editors.modifiers.shift_key();
        if let (Some(a), Some(b)) = (editors.current, editors.next)
            && (if reverse { b < a } else { b > a })
        {
            return None;
        }
        let mut order: Vec<_> = layout
            .focus_order()
            .filter(|&id| layout.visible_bounds(id).is_some())
            .collect();
        if reverse {
            order.reverse();
        }
        if editors.current.is_some() {
            return order.first().copied();
        }
        let Some(current) = state.focused() else {
            return if reverse || editors.next.is_none() {
                order.first().copied()
            } else {
                None
            };
        };
        let group = named.then(|| self.named_list(state, current)).flatten();
        let same = |id| {
            id == current || group.is_some_and(|list| self.named_list(state, id) == Some(list))
        };
        let next = order
            .iter()
            .copied()
            .skip_while(|&id| !same(id))
            .find(|&id| !same(id));
        if next.is_none() && editors.next.is_none() {
            order.first().copied()
        } else {
            next
        }
    }
}
