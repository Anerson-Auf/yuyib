use super::{Arc, ClipboardError, NativeTextInput, TextClipboard};
use yuyib_platform::clipboard::ClipboardError as NativeError;
#[cfg(not(test))]
use yuyib_platform::clipboard::{read_text, write_text};

#[cfg(test)]
mod tests;
#[cfg(test)]
use tests::{read_text, write_text};

struct WindowsClipboard {
    limit: usize,
}

impl NativeTextInput {
    /// Attaches the Windows plain-text clipboard to this field only.
    ///
    /// Requires `windows-clipboard`. Attaching never opens the clipboard.
    /// Explicit copy, cut and paste run synchronously on the input thread.
    /// The field byte budget also covers CRLF expansion, up to 1 MiB.
    /// The existing export policy still applies. Use [`Self::set_clipboard`]
    /// with `None` to detach, or pass an application adapter to replace it.
    ///
    /// ```
    /// use yuyib_app::NativeTextInput;
    ///
    /// fn allow_paste(field: &mut NativeTextInput) {
    ///     field.set_clipboard_export_allowed(false);
    ///     field.use_windows_clipboard();
    /// }
    /// ```
    pub fn use_windows_clipboard(&mut self) {
        self.set_clipboard(Some(Arc::new(WindowsClipboard {
            limit: self.editor().limits().max_bytes,
        })));
    }
}

impl TextClipboard for WindowsClipboard {
    fn read(&self, max_bytes: usize) -> Result<Vec<u8>, ClipboardError> {
        read_text(max_bytes.min(self.limit))
            .map(String::into_bytes)
            .map_err(|error| transfer_error(error, ClipboardError::ReadFailed))
    }

    fn write(&self, text: &str) -> Result<(), ClipboardError> {
        write_text(text, self.limit)
            .map_err(|error| transfer_error(error, ClipboardError::WriteFailed))
    }
}

fn transfer_error(error: NativeError, failure: ClipboardError) -> ClipboardError {
    match error {
        NativeError::Unavailable | NativeError::NoText => ClipboardError::Unavailable,
        NativeError::TooManyBytes { limit } => ClipboardError::TooManyBytes { limit },
        NativeError::InvalidText | NativeError::ReadFailed | NativeError::WriteFailed => failure,
    }
}
