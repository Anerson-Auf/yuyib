//! Explicit plain-text transfer between fields. Nothing here accesses the OS.

use std::{error::Error, fmt, sync::Mutex};

/// One user request from a menu, toolbar or keyboard.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipboardAction {
    /// Export the selected committed text in logical order.
    Copy,
    /// Export the selection and remove it only after a successful write.
    Cut,
    /// Replace the selection with plain UTF-8 text.
    Paste,
}

/// A failed transfer. Diagnostics never contain the selected or imported text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipboardError {
    /// No adapter is installed or it is temporarily unavailable.
    Unavailable,
    /// This field disallows copy and cut.
    ExportDisabled,
    /// The adapter could not retrieve plain text.
    ReadFailed,
    /// The adapter could not store the complete selection.
    WriteFailed,
    /// The adapter or field rejected the raw byte count before normalization.
    TooManyBytes {
        /// Maximum bytes accepted for this operation.
        limit: usize,
    },
    /// The adapter supplied malformed UTF-8.
    InvalidUtf8 {
        /// Byte offset of the first invalid sequence.
        valid_up_to: usize,
    },
}

impl fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("text clipboard unavailable"),
            Self::ExportDisabled => f.write_str("clipboard export disabled for this field"),
            Self::ReadFailed => f.write_str("could not read clipboard text"),
            Self::WriteFailed => f.write_str("could not write clipboard text"),
            Self::TooManyBytes { limit } => write!(f, "clipboard byte limit {limit} exceeded"),
            Self::InvalidUtf8 { valid_up_to } => {
                write!(f, "invalid clipboard UTF-8 at byte {valid_up_to}")
            }
        }
    }
}

impl Error for ClipboardError {}

/// Application-owned adapter. Calls are synchronous on the input thread.
/// Do not block or re-enter the host. An unavailable service should return an error.
pub trait TextClipboard: Send + Sync {
    /// Reads one complete UTF-8 payload. Empty means no text to paste.
    ///
    /// # Errors
    /// Check `max_bytes` before allocating. Return [`ClipboardError::TooManyBytes`]
    /// instead of truncating. The caller also checks the length and encoding.
    fn read(&self, max_bytes: usize) -> Result<Vec<u8>, ClipboardError>;

    /// Stores one complete selection with LF line endings.
    ///
    /// # Errors
    /// Return an error if the whole write cannot be confirmed. A successful
    /// return authorizes the field to remove the selection during a cut.
    fn write(&self, text: &str) -> Result<(), ClipboardError>;
}

/// A bounded, process-local clipboard. Share the same instance between fields
/// with [`std::sync::Arc`]. Its contents never leave the application.
pub struct MemoryClipboard {
    limit: usize,
    text: Mutex<String>,
}

impl MemoryClipboard {
    /// Starts empty. A zero-byte budget accepts only the empty string.
    #[must_use]
    pub const fn new(max_bytes: usize) -> Self {
        Self {
            limit: max_bytes,
            text: Mutex::new(String::new()),
        }
    }
}

impl TextClipboard for MemoryClipboard {
    fn read(&self, max_bytes: usize) -> Result<Vec<u8>, ClipboardError> {
        let text = self
            .text
            .try_lock()
            .map_err(|_| ClipboardError::Unavailable)?;
        if text.len() > max_bytes {
            return Err(ClipboardError::TooManyBytes { limit: max_bytes });
        }
        Ok(text.as_bytes().to_vec())
    }

    fn write(&self, text: &str) -> Result<(), ClipboardError> {
        if text.len() > self.limit {
            return Err(ClipboardError::TooManyBytes { limit: self.limit });
        }
        let mut stored = self
            .text
            .try_lock()
            .map_err(|_| ClipboardError::Unavailable)?;
        text.clone_into(&mut stored);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_byte_budgets_reject_without_truncating_the_previous_value() {
        let clipboard = MemoryClipboard::new(4);
        assert_eq!(clipboard.read(0).unwrap(), b"");
        clipboard.write("яё").unwrap();
        assert_eq!(
            clipboard.write("яё!"),
            Err(ClipboardError::TooManyBytes { limit: 4 })
        );
        assert_eq!(
            clipboard.read(3),
            Err(ClipboardError::TooManyBytes { limit: 3 })
        );
        assert_eq!(clipboard.read(4).unwrap(), "яё".as_bytes());
        clipboard.write("").unwrap();
        assert_eq!(clipboard.read(0).unwrap(), b"");
    }

    #[test]
    fn busy_clipboard_returns_immediately_and_keeps_its_contents() {
        let clipboard = MemoryClipboard::new(4);
        clipboard.write("ok").unwrap();
        let guard = clipboard.text.lock().unwrap();
        assert_eq!(clipboard.read(4), Err(ClipboardError::Unavailable));
        assert_eq!(clipboard.write("no"), Err(ClipboardError::Unavailable));
        drop(guard);
        assert_eq!(clipboard.read(4).unwrap(), b"ok");
    }
}
