//! Versioned semantic bindings. File access is explicit and stays off the event path.

use std::{collections::BTreeMap, error::Error, fmt, io};

use yuyib_gameplay::ActionId;

use crate::{KeyBinding, KeyboardActionMap, VirtualStick2d};

mod adapter;
mod controls;
mod shortcut_profile;
mod storage;
#[cfg(test)]
mod tests;

pub use adapter::{
    KeyChord, KeyStroke, KeyboardRoute, KeyboardTextInput, MAX_SHORTCUTS, ShortcutError,
    ShortcutKeys, ShortcutMap, ShortcutRegistry, ShortcutScope, TextKeyFilter, WinitProfileAdapter,
};
pub use controls::{GamepadButton, GamepadStick, InputControl, StickAxis, WheelDirection};
pub use shortcut_profile::{SHORTCUT_PROFILE_VERSION, ShortcutProfile, ShortcutProfileError};

/// Wire version of the `yuyib.input` profile.
pub const INPUT_PROFILE_VERSION: u32 = 1;
/// Maximum file length, including header and checksum.
pub const MAX_PROFILE_BYTES: usize = 32 * 1024;
/// Maximum number of distinct physical bindings across all devices.
pub const MAX_PROFILE_BINDINGS: usize = 256;
/// Maximum length of a persisted action name.
pub const MAX_ACTION_ID_BYTES: usize = 64;

/// A complete set of bindings for one input context. Start with a default
/// keyboard map or an empty profile. Multiple controls can share an action.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct InputProfile {
    bindings: BTreeMap<InputControl, ActionId>,
    stick: VirtualStick2d,
}

impl InputProfile {
    /// Copies keyboard assignments without modifying the source map.
    ///
    /// # Errors
    /// Rejects names, keys or counts that cannot be persisted in v1.
    pub fn from_keyboard(map: &KeyboardActionMap) -> Result<Self, ProfileError> {
        let mut profile = Self::default();
        for binding in map.bindings() {
            profile.bind(InputControl::Key(binding.key), &binding.action)?;
        }
        Ok(profile)
    }

    /// Extracts the keyboard subset for [`crate::WinitKeyboardAdapter::replace_map`].
    #[must_use]
    pub fn keyboard_map(&self) -> KeyboardActionMap {
        let bindings = self
            .bindings
            .iter()
            .filter_map(|(&control, action)| {
                if let InputControl::Key(key) = control {
                    Some(KeyBinding::new(key, action.clone()))
                } else {
                    None
                }
            })
            .collect();
        KeyboardActionMap { bindings }
    }

    /// Returns the validated control assignments.
    #[must_use]
    pub const fn bindings(&self) -> &BTreeMap<InputControl, ActionId> {
        &self.bindings
    }

    /// Adds a unique physical control. Names start with an ASCII letter or digit
    /// and may also contain `_`, `-`, `.` or `/` after the first character.
    ///
    /// # Errors
    /// Rejects invalid names, unsupported or occupied controls and full profiles.
    pub fn bind(
        &mut self,
        control: InputControl,
        action: impl AsRef<str>,
    ) -> Result<(), ProfileError> {
        let name = action.as_ref();
        if !valid_id(name) {
            return Err(ProfileError::InvalidAction);
        }
        self.check_target(control)?;
        if self.bindings.len() == MAX_PROFILE_BINDINGS {
            return Err(ProfileError::TooManyBindings);
        }
        self.bindings.insert(control, ActionId::from(name));
        Ok(())
    }

    /// Moves a binding, including between device classes, without overwriting
    /// any existing assignment. Moving a binding to itself is a no-op.
    ///
    /// # Errors
    /// Fails without changing either binding on a missing source or invalid target.
    pub fn rebind(&mut self, from: InputControl, to: InputControl) -> Result<(), ProfileError> {
        if !self.bindings.contains_key(&from) {
            return Err(ProfileError::Unbound(from));
        }
        if from != to {
            self.check_target(to)?;
            let action = self.bindings.remove(&from).expect("checked source");
            self.bindings.insert(to, action);
        }
        Ok(())
    }

    /// Removes one assignment without affecting other sources for the same action.
    pub fn unbind(&mut self, control: InputControl) -> Option<ActionId> {
        self.bindings.remove(&control)
    }

    /// Radial filter shared by the two sticks.
    #[must_use]
    pub const fn stick(&self) -> VirtualStick2d {
        self.stick
    }

    /// Uses an already validated radial filter. Default deadzone is 0.15.
    pub fn set_stick(&mut self, stick: VirtualStick2d) {
        self.stick = stick;
    }

    fn check_target(&self, control: InputControl) -> Result<(), ProfileError> {
        if matches!(control, InputControl::Key(_)) && control.id().is_none() {
            return Err(ProfileError::UnsupportedControl);
        }
        if self.bindings.contains_key(&control) {
            return Err(ProfileError::DuplicateControl(control));
        }
        Ok(())
    }
}

fn valid_id(name: &str) -> bool {
    name.len() <= MAX_ACTION_ID_BYTES
        && name
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphanumeric)
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'.' | b'/'))
}

/// A rejected profile or binding. Decoding never produces a partial map.
#[derive(Debug)]
#[non_exhaustive]
pub enum ProfileError {
    /// An explicit read, write, sync or rename failed.
    Io(io::Error),
    /// The caller supplied a directory, symlink or special file.
    NotRegularFile,
    /// The file exceeded [`MAX_PROFILE_BYTES`].
    TooLarge,
    /// First invalid UTF-8 byte, zero-based.
    InvalidUtf8(usize),
    /// A malformed record, one-based line number.
    Malformed(usize),
    /// The header contains a numeric version unknown to this reader.
    UnsupportedVersion(u32),
    /// An input token is not in the v1 vocabulary, one-based line number.
    UnknownControl(usize),
    /// A backend control has no stable v1 representation.
    UnsupportedControl,
    /// A control occurs twice, even if both actions are equal.
    DuplicateControl(InputControl),
    /// The source of a rebind was not assigned.
    Unbound(InputControl),
    /// The identifier fails the syntax or byte budget of [`InputProfile::bind`].
    InvalidAction,
    /// The file names an action outside the application's catalog.
    UnknownAction(ActionId),
    /// More than [`MAX_PROFILE_BINDINGS`] assignments.
    TooManyBindings,
    /// The radial deadzone is not finite or is outside `[0, 1)`.
    InvalidDeadzone,
    /// The declared number of bindings or checksum disagrees with the payload.
    Integrity,
}

impl fmt::Display for ProfileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "input profile I/O failed ({error})"),
            Self::NotRegularFile => f.write_str("expected a regular input profile file"),
            Self::TooLarge => write!(f, "input profile exceeds {MAX_PROFILE_BYTES} bytes"),
            Self::InvalidUtf8(offset) => write!(f, "invalid UTF-8 at byte {offset}"),
            Self::Malformed(line) => write!(f, "malformed input profile at line {line}"),
            Self::UnsupportedVersion(version) => {
                write!(f, "unsupported input profile version {version}")
            }
            Self::UnknownControl(line) => write!(f, "unknown input control at line {line}"),
            Self::UnsupportedControl => f.write_str("control has no stable profile identifier"),
            Self::DuplicateControl(control) => write!(f, "control {control:?} already bound"),
            Self::Unbound(control) => write!(f, "no binding for {control:?}"),
            Self::InvalidAction => write!(
                f,
                "invalid action identifier (1..={MAX_ACTION_ID_BYTES} ASCII bytes)"
            ),
            Self::UnknownAction(id) => write!(f, "unknown action {id}"),
            Self::TooManyBindings => {
                write!(f, "input profile exceeds {MAX_PROFILE_BINDINGS} bindings")
            }
            Self::InvalidDeadzone => f.write_str("stick deadzone must be finite and in [0, 1)"),
            Self::Integrity => f.write_str("input profile count or checksum mismatch"),
        }
    }
}

impl Error for ProfileError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        if let Self::Io(error) = self {
            Some(error)
        } else {
            None
        }
    }
}

impl From<io::Error> for ProfileError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}
