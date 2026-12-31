//! Stable user assignments. Only the application's registry knows typed
//! actions and decides whether a command belongs to a panel or to the window.

use std::{collections::BTreeMap, error::Error, fmt, path::Path};

use winit::keyboard::{KeyCode, ModifiersState};
use yuyib_ui::WidgetId;

use super::{
    InputControl, KeyChord, MAX_ACTION_ID_BYTES, MAX_PROFILE_BYTES, MAX_SHORTCUTS, ProfileError,
    ShortcutError, ShortcutKeys, storage, valid_id,
};

#[cfg(test)]
mod tests;

/// Wire version of the independent `yuyib.shortcuts` file.
pub const SHORTCUT_PROFILE_VERSION: u32 = 1;

const HEADER: &str = "yuyib.shortcuts ";
const MAX_STROKE_BYTES: usize = 30;
const MODIFIERS: [(ModifiersState, &str); 4] = [
    (ModifiersState::CONTROL, "C+"),
    (ModifiersState::SHIFT, "S+"),
    (ModifiersState::ALT, "A+"),
    (ModifiersState::SUPER, "M+"),
];

// Header and footer together occupy fewer than 48 bytes in v1.
const _: () = assert!(
    48 + MAX_SHORTCUTS * (MAX_ACTION_ID_BYTES + 2 * (1 + MAX_STROKE_BYTES) + 1)
        <= MAX_PROFILE_BYTES
);

/// A rejected registry definition, shortcut edit, file or scope resolution.
#[derive(Debug)]
#[non_exhaustive]
pub enum ShortcutProfileError {
    /// File access, byte budget, version, framing, UTF-8 or integrity failure.
    File(ProfileError),
    /// A command name must start with an ASCII letter and fit the name budget.
    InvalidCommand,
    /// A panel name follows the same rules as a command name.
    InvalidScope,
    /// The catalog or file declares a command twice.
    DuplicateCommand(String),
    /// A command in the candidate profile was not registered by the host.
    UnknownCommand(String),
    /// Two distinct named scopes resolve to the same live control.
    ScopeCollision(WidgetId),
    /// Invalid modifier order, token or physical key at this one-based line.
    InvalidStroke(usize),
    /// A future Winit key has no bounded stable representation.
    UnsupportedKey(KeyCode),
    /// The named command could not be inserted into its scope.
    Binding {
        /// First rejected command in stable name order.
        command: String,
        /// Duplicate or ambiguous prefix in the same scope.
        reason: ShortcutError,
    },
    /// Reserved stroke, capacity or device conflict.
    Shortcut(ShortcutError),
}

impl fmt::Display for ShortcutProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(error) => write!(f, "shortcut file error ({error})"),
            Self::InvalidCommand => write!(
                f,
                "invalid shortcut command name (1..={MAX_ACTION_ID_BYTES} ASCII bytes)"
            ),
            Self::InvalidScope => write!(
                f,
                "invalid shortcut scope name (1..={MAX_ACTION_ID_BYTES} ASCII bytes)"
            ),
            Self::DuplicateCommand(name) => write!(f, "duplicate shortcut command {name}"),
            Self::UnknownCommand(name) => write!(f, "unknown shortcut command {name}"),
            Self::ScopeCollision(id) => write!(f, "multiple shortcut scopes resolved to {id:?}"),
            Self::InvalidStroke(line) => write!(f, "invalid shortcut stroke at line {line}"),
            Self::UnsupportedKey(key) => write!(f, "no stable shortcut token for {key:?}"),
            Self::Binding { command, reason } => {
                write!(f, "cannot bind command {command} ({reason})")
            }
            Self::Shortcut(error) => error.fmt(f),
        }
    }
}

impl Error for ShortcutProfileError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::File(error) => Some(error),
            Self::Binding { reason, .. } | Self::Shortcut(reason) => Some(reason),
            _ => None,
        }
    }
}

impl From<ProfileError> for ShortcutProfileError {
    fn from(error: ProfileError) -> Self {
        Self::File(error)
    }
}

impl From<ShortcutError> for ShortcutProfileError {
    fn from(error: ShortcutError) -> Self {
        Self::Shortcut(error)
    }
}

pub(super) fn valid_name(name: &str) -> bool {
    valid_id(name) && name.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
}

/// A complete snapshot keyed by stable command name. An absent command is
/// unbound, including commands that had a default shortcut at startup.
/// Edit a clone and pass it to [`crate::ShortcutRegistry::apply`]. The snapshot
/// alone cannot choose an action, scope, widget ID or sequence timeout.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ShortcutProfile {
    bindings: BTreeMap<String, ShortcutKeys>,
}

impl ShortcutProfile {
    /// Assignments ordered by command name.
    #[must_use]
    pub const fn bindings(&self) -> &BTreeMap<String, ShortcutKeys> {
        &self.bindings
    }

    /// Set or replace a named assignment in this candidate. Pass a [`KeyChord`]
    /// or an array of two. Cross-command checks run on the complete candidate
    /// so two existing assignments can be swapped without a transient conflict.
    ///
    /// # Errors
    /// Rejects invalid identifiers, reserved or unsupported keys and more than
    /// [`MAX_SHORTCUTS`] assignments without changing the prior value.
    pub fn set(
        &mut self,
        command: &str,
        keys: impl Into<ShortcutKeys>,
    ) -> Result<(), ShortcutProfileError> {
        if !valid_name(command) {
            return Err(ShortcutProfileError::InvalidCommand);
        }
        let keys = keys.into();
        keys.validate()?;
        for key in keys.strokes() {
            let Some(token) = InputControl::Key(key.key).id() else {
                return Err(ShortcutProfileError::UnsupportedKey(key.key));
            };
            let prefix_len: usize = MODIFIERS
                .iter()
                .filter(|(flag, _)| key.modifiers.contains(*flag))
                .map(|(_, prefix)| prefix.len())
                .sum();
            if token.len() + prefix_len > MAX_STROKE_BYTES {
                return Err(ShortcutProfileError::UnsupportedKey(key.key));
            }
        }
        if self.bindings.len() == MAX_SHORTCUTS && !self.bindings.contains_key(command) {
            return Err(ShortcutError::Full.into());
        }
        self.bindings.insert(command.to_owned(), keys);
        Ok(())
    }

    /// Remove one assignment. Saving this snapshot preserves the removal.
    pub fn unbind(&mut self, command: &str) -> bool {
        self.bindings.remove(command).is_some()
    }

    /// Canonical bounded UTF-8 with exact physical key tokens, LF and FNV-1a.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut text = format!("{HEADER}{SHORTCUT_PROFILE_VERSION}\n");
        for (command, keys) in &self.bindings {
            text.push_str(command);
            for chord in keys.strokes() {
                text.push(' ');
                for (flag, prefix) in MODIFIERS {
                    if chord.modifiers.contains(flag) {
                        text.push_str(prefix);
                    }
                }
                let token = InputControl::Key(chord.key)
                    .id()
                    .expect("validated shortcut key");
                text.push_str(&token);
            }
            text.push('\n');
        }
        storage::finish(text, self.bindings.len())
    }

    /// Parse a candidate without touching the runtime or consulting any UI.
    /// Use [`crate::ShortcutRegistry::apply`] before accepting it.
    ///
    /// # Errors
    /// Rejects malformed or oversized input, unsupported versions, duplicate
    /// names, invalid strokes, missing or extra records and damaged payloads.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ShortcutProfileError> {
        let mut lines = storage::records(bytes, HEADER, SHORTCUT_PROFILE_VERSION)?;
        let footer = lines.next_back().ok_or(ProfileError::Malformed(2))?;
        let mut candidate = Self::default();
        for (index, line) in lines.enumerate() {
            let number = index + 2;
            let mut fields = line.split(' ');
            let command = fields.next().ok_or(ProfileError::Malformed(number))?;
            let first = fields.next().ok_or(ProfileError::Malformed(number))?;
            let second = fields.next();
            if fields.next().is_some() {
                return Err(ProfileError::Malformed(number).into());
            }
            if candidate.bindings.contains_key(command) {
                return Err(ShortcutProfileError::DuplicateCommand(command.to_owned()));
            }
            let keys = ShortcutKeys {
                first: decode_stroke(first, number)?,
                second: second.map(|s| decode_stroke(s, number)).transpose()?,
            };
            candidate.set(command, keys)?;
        }
        let count = candidate.bindings.len();
        storage::verify_footer(bytes, footer, count, count + 2)?;
        Ok(candidate)
    }

    /// Read a regular file outside the event loop, with the [`MAX_PROFILE_BYTES`] limit.
    ///
    /// # Errors
    /// Propagates file access and [`Self::from_bytes`] errors.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, ShortcutProfileError> {
        Self::from_bytes(&storage::read_bytes(path.as_ref())?)
    }

    /// Sync and rename a temporary sibling in an application-owned directory.
    /// Choose a separate path from the device profile. No directory is created.
    /// This only serializes a snapshot. To validate an edit against the host
    /// before writing, use [`crate::ShortcutRegistry::apply_and_save`].
    ///
    /// # Errors
    /// Reports invalid targets and I/O failures. Never deletes the destination
    /// or opens it for writing to recover from a failed replacement.
    pub fn save(&self, path: impl AsRef<Path>) -> Result<(), ShortcutProfileError> {
        Ok(storage::write_bytes(path.as_ref(), &self.to_bytes())?)
    }
}

fn decode_stroke(mut token: &str, line: usize) -> Result<KeyChord, ShortcutProfileError> {
    let invalid = ShortcutProfileError::InvalidStroke(line);
    if token.len() > MAX_STROKE_BYTES {
        return Err(invalid);
    }
    let mut modifiers = ModifiersState::empty();
    for (flag, prefix) in MODIFIERS {
        if let Some(rest) = token.strip_prefix(prefix) {
            modifiers.insert(flag);
            token = rest;
        }
    }
    let Some(InputControl::Key(key)) = InputControl::from_id(token) else {
        return Err(invalid);
    };
    Ok(KeyChord::new(key, modifiers))
}
