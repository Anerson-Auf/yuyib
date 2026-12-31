use yuyib_ui::{Point, Rect, Size};
use yuyib_ui_text::accessibility::{
    AccessError, TextSnapshot,
    accesskit::{Action, ActionRequest, Rect as AccessRect},
};

use super::{NativeTextInput, TextEditError, TextInputResponse};

pub(super) fn physical(rect: Rect) -> AccessRect {
    let x = f64::from(rect.origin.x);
    let y = f64::from(rect.origin.y);
    AccessRect::new(
        x,
        y,
        x + f64::from(rect.size.width),
        y + f64::from(rect.size.height),
    )
}

pub(super) fn clipped_area(caret: Rect, content: Rect, clip: Rect) -> Option<Rect> {
    let area = physical(caret)
        .intersect(physical(content))
        .intersect(physical(clip));
    (!area.is_empty()).then(|| Rect {
        origin: Point::new(area.x0 as i32, area.y0 as i32),
        size: Size::new(area.width() as u32, area.height() as u32),
    })
}

impl NativeTextInput {
    /// Makes a single-field accessibility tree from the current measurement.
    /// The host clip, scroll and glyph positions already use physical client pixels.
    /// Pass the client viewport or its intersection with a scrolling parent.
    ///
    /// # Errors
    /// Returns [`AccessError`] for invalid labels or unrepresentable text geometry.
    pub fn access_snapshot(&self, label: &str, clip: Rect) -> Result<TextSnapshot, AccessError> {
        let visible = physical(self.content()).intersect(physical(clip));
        self.editor
            .access_snapshot(label, self.layout(), visible, 1.0)
    }

    /// Applies an assistive request on the UI thread, reflows before committing
    /// and scrolls the active end into view. Publish a fresh snapshot after changes.
    ///
    /// # Errors
    /// Rejects requests for an inactive window, another field, a stale snapshot,
    /// or an invalid edit. A rejected measurement returns `LayoutRejected` without
    /// changing the value, selection or history.
    pub fn handle_access_action(
        &mut self,
        snapshot: &TextSnapshot,
        request: &ActionRequest,
    ) -> Result<TextInputResponse, AccessError> {
        if !self.window_focused {
            return Err(AccessError::Edit(TextEditError::Unfocused));
        }
        self.apply_access_action(snapshot, request)
    }

    pub(super) fn apply_access_action(
        &mut self,
        snapshot: &TextSnapshot,
        request: &ActionRequest,
    ) -> Result<TextInputResponse, AccessError> {
        let next = snapshot.prepare(&self.editor, request)?;
        if matches!(request.action, Action::Focus | Action::Blur) {
            return Ok(self.set_focused(next.is_focused()));
        }
        let response = self.commit(next);
        if matches!(response, TextInputResponse::Updated) {
            self.dragging = false;
        }
        Ok(response)
    }
}
