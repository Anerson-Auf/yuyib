//! A bounded group of independent editors on the existing Application window.

use std::{error::Error, fmt, num::NonZeroU32, sync::Arc};

use yuyib_platform::winit::keyboard::ModifiersState;
use yuyib_ui::{Point, Rect};
use yuyib_ui_text::{
    TextEditLimits,
    accessibility::{AccessError, FieldIdentity, MAX_WINDOW_FIELDS, TextSnapshot, WindowSnapshot},
};

use super::{Field, NativeTextInput, TextInputResponse, validate_initial};
use crate::text_input::accessibility::physical;

mod input;
mod surface;
#[cfg(test)]
mod tests;

/// Visibility and editing policy. Only enabled, visible fields participate
/// in pointer targeting, Tab traversal and assistive actions.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextFieldState {
    /// Available for an explicit focus request.
    Enabled,
    /// Painted and readable, with no supported actions.
    Disabled,
    /// Omitted from both the render pass and the accessibility tree.
    Hidden,
}

/// Failure to register or address an editor. The existing group is unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextGroupError {
    /// The stable key does not meet the documented ASCII format.
    InvalidId,
    /// The key is already registered, including hidden fields.
    DuplicateId,
    /// No current editor has this key.
    UnknownId,
    /// No free editor slot or registration number remains.
    FieldLimit,
    /// The label or editor budgets exceed the group limits.
    BudgetExceeded,
    /// A focused editor already exists in the group.
    FocusConflict,
    /// The requested field cannot own keyboard focus.
    Unavailable,
    /// The initial editor value, preview or label cannot be represented.
    Snapshot(AccessError),
}

impl fmt::Display for TextGroupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidId => {
                "expected 1 to 64 ASCII letters, digits, dots, underscores or hyphens"
            }
            Self::DuplicateId => "duplicate text field identifier",
            Self::UnknownId => "unknown text field identifier",
            Self::FieldLimit => "no more text fields can be registered",
            Self::BudgetExceeded => "text group label or editor limit exceeded",
            Self::FocusConflict => "another text field already has focus",
            Self::Unavailable => "the text field cannot receive focus",
            Self::Snapshot(error) => return error.fmt(f),
        })
    }
}

impl Error for TextGroupError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Snapshot(error) => Some(error),
            _ => None,
        }
    }
}

struct Entry {
    key: Arc<str>,
    label: String,
    instance: NonZeroU32,
    state: TextFieldState,
    field: Field,
    snapshot: Option<Arc<TextSnapshot>>,
}

impl Entry {
    fn visible(&self, clip: Option<Rect>) -> bool {
        let content = physical(self.field.input.content());
        self.state != TextFieldState::Hidden
            && !clip
                .map_or(content, |rect| content.intersect(physical(rect)))
                .is_empty()
    }

    fn enabled(&self, clip: Option<Rect>) -> bool {
        self.state == TextFieldState::Enabled && self.visible(clip)
    }

    fn snapshot(&mut self, clip: Rect) -> Result<Arc<TextSnapshot>, AccessError> {
        if let Some(view) = &self.snapshot {
            return Ok(Arc::clone(view));
        }
        let input = &self.field.input;
        let identity = FieldIdentity {
            instance: self.instance,
            key: &self.key,
            enabled: self.state == TextFieldState::Enabled,
        };
        let area = physical(input.content()).intersect(physical(clip));
        let view = Arc::new(input.editor().access_field(
            identity,
            &self.label,
            input.layout(),
            area,
            1.0,
        )?);
        self.snapshot = Some(Arc::clone(&view));
        Ok(view)
    }
}

/// Editable controls in Tab order for
/// [`Application::run_with_accessible_text_group`](crate::Application::run_with_accessible_text_group).
/// Each editor retains its own selection, scroll and undo history. Keys are
/// stable UI Automation IDs. Labels are human-readable and may repeat.
#[derive(Default)]
pub struct NativeTextGroup {
    entries: Vec<Entry>,
    last_instance: u32,
    clip: Option<Rect>,
    pointer: Option<Point>,
    modifiers: ModifiersState,
    window_focused: bool,
    hidden_window: bool,
    reset_ime: bool,
}

type Replies = Vec<(NonZeroU32, TextInputResponse)>;

impl NativeTextGroup {
    /// Maximum number of registered fields, including disabled and hidden ones.
    pub const MAX_FIELDS: usize = MAX_WINDOW_FIELDS;

    /// Creates an empty group. Insert editors in keyboard traversal order.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers an editor. Use 1 to 64 ASCII letters, digits, `.`, `-` or `_`
    /// for the persistent key, and up to 256 UTF-8 bytes for the spoken label.
    /// Each editor's budgets must fit [`TextEditLimits::default`].
    ///
    /// # Errors
    /// Rejects invalid or duplicate keys, unavailable focus, excessive budgets
    /// and values that cannot be represented after IME cancellation or Escape.
    pub fn insert(
        &mut self,
        key: &str,
        label: &str,
        mut input: NativeTextInput,
    ) -> Result<(), TextGroupError> {
        if !(1..=64).contains(&key.len())
            || !key
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        {
            return Err(TextGroupError::InvalidId);
        }
        if self.get(key).is_some() {
            return Err(TextGroupError::DuplicateId);
        }
        if self.entries.len() >= Self::MAX_FIELDS {
            return Err(TextGroupError::FieldLimit);
        }
        let instance = self
            .last_instance
            .checked_add(1)
            .and_then(NonZeroU32::new)
            .ok_or(TextGroupError::FieldLimit)?;
        let limits = input.editor().limits();
        let cap = TextEditLimits::default();
        if label.len() > 256
            || limits.max_bytes > cap.max_bytes
            || limits.max_lines > cap.max_lines
            || limits.max_history > cap.max_history
        {
            return Err(TextGroupError::BudgetExceeded);
        }
        validate_initial(&input, label).map_err(TextGroupError::Snapshot)?;
        if input.editor().is_focused() && self.active().is_some() {
            return Err(TextGroupError::FocusConflict);
        }
        input.window_focused = self.window_focused;
        input.modifiers = self.modifiers;
        input.pointer = None;
        input.dragging = false;
        input.ime_enabled = false;
        input.ime_requested = false;
        input.reset_ime = false;
        let entry = Entry {
            instance,
            key: key.into(),
            label: label.to_owned(),
            state: TextFieldState::Enabled,
            field: Field {
                input,
                failure: None,
                keys: Default::default(),
            },
            snapshot: None,
        };
        if entry.field.input.editor().is_focused()
            && self.clip.is_some()
            && (!self.can_focus() || !entry.enabled(self.clip))
        {
            return Err(TextGroupError::Unavailable);
        }
        self.last_instance = instance.get();
        self.entries.push(entry);
        Ok(())
    }

    /// Returns the field for reading its editor, selection or caret.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&NativeTextInput> {
        self.index(key).ok().map(|i| &self.entries[i].field.input)
    }

    /// Current logical editing session. This never grants OS focus.
    #[must_use]
    pub fn focused(&self) -> Option<&str> {
        self.active().map(|i| self.entries[i].key.as_ref())
    }

    /// Switches the editing session, discarding the previous IME preview.
    /// A hidden test window only changes the synthetic document's selection.
    ///
    /// # Errors
    /// Returns [`TextGroupError::UnknownId`] or [`TextGroupError::Unavailable`]
    /// before releasing the current session.
    pub fn focus(&mut self, key: &str) -> Result<(), TextGroupError> {
        let i = self.index(key)?;
        if !self.can_focus() || !self.entries[i].enabled(self.clip) {
            return Err(TextGroupError::Unavailable);
        }
        if self.active() != Some(i) {
            self.blur();
            let input = &mut self.entries[i].field.input;
            input.editor.set_focused(true);
            input.reveal_caret();
            self.entries[i].snapshot = None;
        }
        Ok(())
    }

    /// Ends editing without moving focus into any other control.
    pub fn blur(&mut self) {
        if let Some(i) = self.active() {
            self.leave(i);
        }
    }

    /// Hiding or disabling the owner cancels its preview and releases focus.
    ///
    /// # Errors
    /// Returns [`TextGroupError::UnknownId`] for a missing field.
    pub fn set_state(&mut self, key: &str, state: TextFieldState) -> Result<(), TextGroupError> {
        let i = self.index(key)?;
        if self.entries[i].state != state {
            if self.active() == Some(i) {
                self.leave(i);
            }
            self.entries[i].state = state;
            self.entries[i].snapshot = None;
        }
        Ok(())
    }

    /// Removes an editor without reusing its native node ID.
    ///
    /// # Errors
    /// Returns [`TextGroupError::UnknownId`] for a missing field.
    pub fn remove(&mut self, key: &str) -> Result<NativeTextInput, TextGroupError> {
        let i = self.index(key)?;
        if self.active() == Some(i) {
            self.leave(i);
        }
        Ok(self.entries.remove(i).field.input)
    }

    fn index(&self, key: &str) -> Result<usize, TextGroupError> {
        self.entries
            .iter()
            .position(|e| e.key.as_ref() == key)
            .ok_or(TextGroupError::UnknownId)
    }

    fn active(&self) -> Option<usize> {
        self.entries
            .iter()
            .position(|e| e.field.input.editor().is_focused())
    }

    fn can_focus(&self) -> bool {
        self.clip.is_none() || self.window_focused || self.hidden_window
    }

    fn invalidate_window(&mut self) {
        for entry in &mut self.entries {
            entry.snapshot = None;
            entry.field.keys.reset();
        }
    }

    fn leave(&mut self, index: usize) {
        let entry = &mut self.entries[index];
        let field = &mut entry.field;
        self.reset_ime |= std::mem::take(&mut field.input.ime_requested);
        field.input.set_focused(false);
        field.keys.reset();
        entry.snapshot = None;
    }

    fn snapshot(&mut self, label: &str, clip: Rect) -> Result<WindowSnapshot, AccessError> {
        let mut window = WindowSnapshot::new(label)?;
        for entry in &mut self.entries {
            if entry.visible(Some(clip)) {
                window.push(entry.snapshot(clip)?)?;
            }
        }
        Ok(window)
    }
}
