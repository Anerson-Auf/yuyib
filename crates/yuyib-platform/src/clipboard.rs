//! Explicit, synchronous plain-text transfers on the current Windows station.
//! No clipboard is opened during initialization. There is no polling or retry.

use std::{error::Error, fmt};

#[allow(unsafe_code)]
mod win32;

#[cfg(test)]
mod tests;

/// Maximum UTF-8 bytes per transfer, counting both bytes of CRLF.
pub const MAX_TEXT_BYTES: usize = 1024 * 1024;

/// Transfer failures never include the clipboard contents.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipboardError {
    /// The clipboard is busy or Windows could not open it.
    Unavailable,
    /// Windows cannot supply Unicode text for the current formats.
    NoText,
    /// Invalid UTF-16, a missing terminator, or an embedded NUL on export.
    InvalidText,
    /// The transfer would exceed the smaller of the caller and platform budgets.
    TooManyBytes {
        /// Effective maximum UTF-8 byte count.
        limit: usize,
    },
    /// A native read failed before the complete value could be copied.
    ReadFailed,
    /// Windows did not confirm the entire write.
    WriteFailed,
}

impl fmt::Display for ClipboardError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => f.write_str("Windows clipboard unavailable"),
            Self::NoText => f.write_str("Windows clipboard has no Unicode text"),
            Self::InvalidText => f.write_str("invalid Windows clipboard text"),
            Self::TooManyBytes { limit } => write!(f, "clipboard byte limit {limit} exceeded"),
            Self::ReadFailed => f.write_str("Windows clipboard read failed"),
            Self::WriteFailed => f.write_str("Windows clipboard write failed"),
        }
    }
}

impl Error for ClipboardError {}

/// Reads one complete `CF_UNICODETEXT` value, preserving CRLF for the editor.
/// The owner can render data on demand during this synchronous call.
///
/// # Errors
/// Returns an error on contention, unavailable text, invalid encoding or an
/// oversized transfer. At most `min(max_bytes, MAX_TEXT_BYTES) + 1` UTF-16
/// units are examined even if Windows reports a larger allocation.
pub fn read_text(max_bytes: usize) -> Result<String, ClipboardError> {
    win32::read(max_bytes.min(MAX_TEXT_BYTES))
}

/// Publishes immediate `CF_UNICODETEXT` data with CRLF line breaks.
/// Both the input and the UTF-8 representation with CRLF must fit the budget.
///
/// # Errors
/// Rejects oversized or NUL-containing input before opening the clipboard.
/// Windows cannot restore the old formats if publication fails after
/// `EmptyClipboard`. The caller must retain the selected text on any error.
pub fn write_text(text: &str, max_bytes: usize) -> Result<(), ClipboardError> {
    let units = encode(text, max_bytes.min(MAX_TEXT_BYTES))?;
    win32::write(&units)
}

fn encode(text: &str, limit: usize) -> Result<Vec<u16>, ClipboardError> {
    const CR: u16 = 13;
    const LF: u16 = 10;

    let mut bytes = text.len();
    if bytes > limit {
        return Err(ClipboardError::TooManyBytes { limit });
    }
    let mut result = Vec::with_capacity((bytes * 2).min(limit) + 1);
    let mut units = text.encode_utf16().peekable();
    while let Some(unit) = units.next() {
        match unit {
            0 => return Err(ClipboardError::InvalidText),
            CR | LF => {
                if unit != CR || units.next_if_eq(&LF).is_none() {
                    bytes += 1;
                    if bytes > limit {
                        return Err(ClipboardError::TooManyBytes { limit });
                    }
                }
                result.extend([CR, LF]);
            }
            _ => result.push(unit),
        }
    }
    result.push(0);
    Ok(result)
}

fn decode(units: impl Iterator<Item = u16>, limit: usize) -> Result<String, ClipboardError> {
    let mut text = String::with_capacity(units.size_hint().0.min(limit));
    let mut terminated = false;
    let prefix = units.take(limit + 1).take_while(|&unit| {
        terminated = unit == 0;
        !terminated
    });
    for scalar in char::decode_utf16(prefix) {
        let ch = scalar.map_err(|_| ClipboardError::InvalidText)?;
        if text.len() + ch.len_utf8() > limit {
            return Err(ClipboardError::TooManyBytes { limit });
        }
        text.push(ch);
    }
    if terminated {
        Ok(text)
    } else {
        Err(ClipboardError::InvalidText)
    }
}
