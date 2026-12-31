use super::{
    Arc, ClipboardAction, ClipboardError, KeyCode, ModifiersState, NativeTextInput, TextClipboard,
    TextInputResponse,
};

#[cfg(all(windows, feature = "windows-clipboard"))]
mod windows;

pub(super) fn shortcut(code: Option<KeyCode>, mods: ModifiersState) -> Option<ClipboardAction> {
    use ClipboardAction::{Copy, Cut, Paste};
    use ModifiersState as Mods;

    match code? {
        KeyCode::KeyC | KeyCode::Insert if mods == Mods::CONTROL => Some(Copy),
        KeyCode::KeyX if mods == Mods::CONTROL => Some(Cut),
        KeyCode::KeyV if mods == Mods::CONTROL || mods == (Mods::CONTROL | Mods::SHIFT) => {
            Some(Paste)
        }
        KeyCode::Delete if mods == Mods::SHIFT => Some(Cut),
        KeyCode::Insert if mods == Mods::SHIFT => Some(Paste),
        KeyCode::Copy if mods.is_empty() => Some(Copy),
        KeyCode::Cut if mods.is_empty() => Some(Cut),
        KeyCode::Paste if mods.is_empty() => Some(Paste),
        _ => None,
    }
}

impl NativeTextInput {
    /// Connects an application clipboard or detaches it with `None` (the default).
    /// Share the same [`Arc`] to transfer text between fields. No OS service is
    /// opened implicitly. The export policy survives adapter changes.
    ///
    /// ```
    /// use std::sync::Arc;
    /// use yuyib_app::NativeTextInput;
    /// use yuyib_ui_text::clipboard::MemoryClipboard;
    ///
    /// fn connect(first: &mut NativeTextInput, second: &mut NativeTextInput) {
    ///     let shared = Arc::new(MemoryClipboard::new(16 * 1024));
    ///     first.set_clipboard(Some(shared.clone()));
    ///     second.set_clipboard(Some(shared));
    ///     second.set_clipboard_export_allowed(false);
    /// }
    /// ```
    pub fn set_clipboard(&mut self, clipboard: Option<Arc<dyn TextClipboard>>) {
        self.clipboard = clipboard;
    }

    /// Disables or enables copy and cut, including keyboard shortcuts. The
    /// default is enabled once a clipboard is attached. Paste stays available.
    /// This does not mask the field or change its accessibility settings.
    pub const fn set_clipboard_export_allowed(&mut self, allowed: bool) {
        self.export_allowed = allowed;
    }

    /// Runs the same request as Ctrl+C, Ctrl+X or Ctrl+V. An unfocused field,
    /// active IME preview, empty selection on export or empty paste is ignored.
    /// The field checks the raw UTF-8 byte budget before CRLF normalization.
    /// A successful cut or paste is one edit under the existing history budget.
    /// Any transfer, edit or measurement error leaves the session unchanged.
    pub fn clipboard_action(&mut self, action: ClipboardAction) -> TextInputResponse {
        use ClipboardAction::{Copy, Cut, Paste};
        use TextInputResponse::{ClipboardRejected, Copied, Ignored, Rejected};

        if !self.window_focused || !self.editor.is_focused() || self.editor.marked_range().is_some()
        {
            return Ignored;
        }
        let range = self.editor.selection().range();
        if action != Paste {
            if range.is_empty() {
                return Ignored;
            }
            if !self.export_allowed {
                return ClipboardRejected(ClipboardError::ExportDisabled);
            }
        }
        let Some(clipboard) = &self.clipboard else {
            return ClipboardRejected(ClipboardError::Unavailable);
        };
        match action {
            Copy => clipboard
                .write(&self.editor.text()[range])
                .map_or_else(ClipboardRejected, |()| Copied),
            Cut => {
                let mut next = self.editor.clone();
                if let Err(error) = next.replace_selection("") {
                    return Rejected(error);
                }
                let clipboard = Arc::clone(clipboard);
                self.commit_after(next, |field| clipboard.write(&field.editor.text()[range]))
            }
            Paste => {
                let limit = self.editor.limits().max_bytes;
                let bytes = match clipboard.read(limit) {
                    Ok(bytes) => bytes,
                    Err(error) => return ClipboardRejected(error),
                };
                if bytes.is_empty() {
                    return Ignored;
                }
                if bytes.len() > limit {
                    return ClipboardRejected(ClipboardError::TooManyBytes { limit });
                }
                match str::from_utf8(&bytes) {
                    Ok(text) => self.replace_selection(text),
                    Err(error) => ClipboardRejected(ClipboardError::InvalidUtf8 {
                        valid_up_to: error.valid_up_to(),
                    }),
                }
            }
        }
    }
}
