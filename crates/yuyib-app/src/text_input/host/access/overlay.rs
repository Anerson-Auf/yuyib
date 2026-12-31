use std::{num::NonZeroU32, sync::Arc};

use yuyib_ui_text::accessibility::{FieldIdentity, TextSnapshot};

use super::{
    AccessError, NativeTextInput, Rect, Request, TextInputResponse, WindowSnapshot, action,
};
use crate::{NativeTextOverlay, text_input::accessibility::physical};

#[cfg(test)]
mod tests;

struct Published {
    id: u64,
    instance: NonZeroU32,
    label: String,
    snapshot: Arc<TextSnapshot>,
}

#[derive(Default)]
pub(in crate::text_input::host) struct OverlayAccess {
    serial: u32,
    field: Option<Published>,
}

impl OverlayAccess {
    pub(in crate::text_input::host) fn changed(
        &self,
        id: u64,
        label: &str,
        input: &NativeTextInput,
    ) -> bool {
        match &self.field {
            Some(field) => {
                field.id != id
                    || field.label != label
                    || field.snapshot.text() != input.editor().display_text()
            }
            // No published field while a local edit or preview is too long
            // for AccessKit. Don't continually republish the same empty slot.
            None => input.editor().check_accessible_graphemes().is_ok(),
        }
    }

    pub(in crate::text_input::host) fn snapshot(
        &mut self,
        label: &str,
        clip: Rect,
        active: Option<(u64, &str, &mut NativeTextInput)>,
    ) -> Result<WindowSnapshot, AccessError> {
        let mut window = WindowSnapshot::new(label)?;
        let previous = self.field.take();
        let Some((id, name, input)) = active else {
            return Ok(window);
        };
        // Check before allocating any runs or measuring their geometry.
        // The local editor remains usable. Re-entry gets a fresh instance.
        if let Err(AccessError::GraphemeTooLong) = input.editor().check_accessible_graphemes() {
            return Ok(window);
        }
        let instance = match previous {
            Some(field) if field.id == id => field.instance,
            _ => self
                .serial
                .checked_add(1)
                .and_then(NonZeroU32::new)
                .ok_or(AccessError::WrongTarget)?,
        };
        let identity = FieldIdentity {
            instance,
            key: "overlay",
            enabled: true,
        };
        let area = physical(input.content()).intersect(physical(clip));
        let snapshot =
            Arc::new(
                input
                    .editor()
                    .access_field(identity, name, input.layout(), area, 1.0)?,
            );
        window.push(Arc::clone(&snapshot))?;
        self.serial = instance.get();
        self.field = Some(Published {
            id,
            instance,
            label: name.to_owned(),
            snapshot,
        });
        Ok(window)
    }

    pub(in crate::text_input::host) fn apply(
        &self,
        session: &mut impl NativeTextOverlay,
        request: &Request<'_>,
    ) -> Result<bool, AccessError> {
        let field = self.field.as_ref().ok_or(AccessError::StaleSnapshot)?;
        let (id, label, input) = session.active_input().ok_or(AccessError::StaleSnapshot)?;
        if id != field.id || label != field.label || !Arc::ptr_eq(&field.snapshot, request.snapshot)
        {
            return Err(AccessError::StaleSnapshot);
        }
        let response = action(
            input,
            request.snapshot,
            request.request,
            request.hidden,
            request.has_focus,
        )?;
        if matches!(response, TextInputResponse::Ignored) {
            return Ok(false);
        }
        session.on_text_response(response);
        Ok(true)
    }
}
