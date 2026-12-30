use std::borrow::Cow;

use winit::{event::MouseButton, keyboard::KeyCode};

/// A physical source. The persisted identifier never includes a device instance,
/// OS scan code, enum discriminant, keyboard layout, or localized label.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum InputControl {
    /// An identified Winit physical key.
    Key(KeyCode),
    /// A Winit mouse button, including numbered extra buttons.
    Mouse(MouseButton),
    /// One pulse per frame in this direction.
    Wheel(WheelDirection),
    /// A digital button on the host's current gamepad.
    Button(GamepadButton),
    /// A signed component after radial filtering.
    Axis(StickAxis),
}

/// Selects a pair of raw gamepad or virtual stick axes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GamepadStick {
    /// Left pair.
    Left,
    /// Right pair.
    Right,
}

impl GamepadStick {
    pub(super) const fn axes(self) -> [StickAxis; 2] {
        match self {
            Self::Left => [StickAxis::LeftX, StickAxis::LeftY],
            Self::Right => [StickAxis::RightX, StickAxis::RightY],
        }
    }
}

// These literal names form the v1 vocabulary. Keep them even if a backend
// renames a variant. Adding a backend variant does not extend the wire format.
macro_rules! named_controls {
    ($(#[$attr:meta])* $name:ident, $prefix:literal, $($variant:ident => $id:literal),+ $(,)?) => {
        $(#[$attr])*
        #[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
        pub enum $name {
            $(#[doc = concat!("Profile identifier `", $prefix, $id, "`.")]
              $variant,)+
        }
        impl $name {
            const fn id(self) -> &'static str {
                match self { $(Self::$variant => concat!($prefix, $id),)+ }
            }
            fn parse(id: &str) -> Option<Self> {
                match id {
                    $(concat!($prefix, $id) => Some(Self::$variant),)+
                    _ => None,
                }
            }
        }
    };
}

named_controls! {
    /// Wheel direction, independent of line or pixel units.
    WheelDirection, "wheel.",
    Up => "up", Down => "down", Left => "left", Right => "right",
}

named_controls! {
    /// Signed stick components in right-positive, down-positive coordinates.
    StickAxis, "stick.",
    LeftX => "left.x", LeftY => "left.y", RightX => "right.x", RightY => "right.y",
}

named_controls! {
    /// Standard gamepad positions, independent of the optional HID backend.
    GamepadButton, "pad.",
    South => "south", East => "east", North => "north", West => "west",
    C => "c", Z => "z", LeftTrigger => "left_trigger", LeftTrigger2 => "left_trigger2",
    RightTrigger => "right_trigger", RightTrigger2 => "right_trigger2",
    Select => "select", Start => "start", Mode => "mode",
    LeftThumb => "left_thumb", RightThumb => "right_thumb",
    DPadUp => "dpad_up", DPadDown => "dpad_down",
    DPadLeft => "dpad_left", DPadRight => "dpad_right",
}

// Physical position names are fixed tokens in this list, not Debug output.
macro_rules! physical_keys {
    ($($key:ident),+ $(,)?) => {
        fn key_id(key: KeyCode) -> Option<&'static str> {
            match key {
                $(KeyCode::$key => Some(concat!("key.", stringify!($key))),)+
                _ => None,
            }
        }
        fn key_from_id(id: &str) -> Option<KeyCode> {
            match id {
                $(concat!("key.", stringify!($key)) => Some(KeyCode::$key),)+
                _ => None,
            }
        }
        #[cfg(test)]
        pub(super) const KEYS: &[KeyCode] = &[$(KeyCode::$key,)+];
    };
}

physical_keys! {
    Backquote, Backslash, BracketLeft, BracketRight, Comma,
    Digit0, Digit1, Digit2, Digit3, Digit4, Digit5, Digit6, Digit7, Digit8, Digit9,
    Equal, IntlBackslash, IntlRo, IntlYen,
    KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM,
    KeyN, KeyO, KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    Minus, Period, Quote, Semicolon, Slash, AltLeft, AltRight, Backspace, CapsLock,
    ContextMenu, ControlLeft, ControlRight, Enter, SuperLeft, SuperRight, ShiftLeft,
    ShiftRight, Space, Tab, Convert, KanaMode, Lang1, Lang2, Lang3, Lang4, Lang5,
    NonConvert, Delete, End, Help, Home, Insert, PageDown, PageUp,
    ArrowDown, ArrowLeft, ArrowRight, ArrowUp, NumLock,
    Numpad0, Numpad1, Numpad2, Numpad3, Numpad4, Numpad5, Numpad6, Numpad7, Numpad8, Numpad9,
    NumpadAdd, NumpadBackspace, NumpadClear, NumpadClearEntry, NumpadComma, NumpadDecimal,
    NumpadDivide, NumpadEnter, NumpadEqual, NumpadHash, NumpadMemoryAdd, NumpadMemoryClear,
    NumpadMemoryRecall, NumpadMemoryStore, NumpadMemorySubtract, NumpadMultiply, NumpadParenLeft,
    NumpadParenRight, NumpadStar, NumpadSubtract, Escape, Fn, FnLock, PrintScreen, ScrollLock,
    Pause, BrowserBack, BrowserFavorites, BrowserForward, BrowserHome, BrowserRefresh,
    BrowserSearch, BrowserStop, Eject, LaunchApp1, LaunchApp2, LaunchMail, MediaPlayPause,
    MediaSelect, MediaStop, MediaTrackNext, MediaTrackPrevious, Power, Sleep, AudioVolumeDown,
    AudioVolumeMute, AudioVolumeUp, WakeUp, Meta, Hyper, Turbo, Abort, Resume, Suspend,
    Again, Copy, Cut, Find, Open, Paste, Props, Select, Undo, Hiragana, Katakana,
    F1, F2, F3, F4, F5, F6, F7, F8, F9, F10, F11, F12, F13, F14, F15, F16, F17, F18,
    F19, F20, F21, F22, F23, F24, F25, F26, F27, F28, F29, F30, F31, F32, F33, F34, F35,
}

impl InputControl {
    /// Returns the stable profile token, or `None` for an unsupported future key.
    #[must_use]
    pub fn id(self) -> Option<Cow<'static, str>> {
        Some(Cow::Borrowed(match self {
            Self::Key(k) => key_id(k)?,
            Self::Mouse(MouseButton::Left) => "mouse.left",
            Self::Mouse(MouseButton::Right) => "mouse.right",
            Self::Mouse(MouseButton::Middle) => "mouse.middle",
            Self::Mouse(MouseButton::Back) => "mouse.back",
            Self::Mouse(MouseButton::Forward) => "mouse.forward",
            Self::Mouse(MouseButton::Other(n)) => {
                return Some(Cow::Owned(format!("mouse.other.{n}")));
            }
            Self::Wheel(d) => d.id(),
            Self::Button(b) => b.id(),
            Self::Axis(a) => a.id(),
        }))
    }

    /// Parses an exact v1 token. Aliases, unknown keys and padded numbers fail.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "mouse.left" => Self::Mouse(MouseButton::Left),
            "mouse.right" => Self::Mouse(MouseButton::Right),
            "mouse.middle" => Self::Mouse(MouseButton::Middle),
            "mouse.back" => Self::Mouse(MouseButton::Back),
            "mouse.forward" => Self::Mouse(MouseButton::Forward),
            _ if id.starts_with("mouse.other.") => {
                let digits = id.strip_prefix("mouse.other.")?;
                if digits.len() > 5
                    || digits.starts_with('+')
                    || (digits.len() > 1 && digits.starts_with('0'))
                {
                    return None;
                }
                Self::Mouse(MouseButton::Other(digits.parse().ok()?))
            }
            _ if id.starts_with("key.") => Self::Key(key_from_id(id)?),
            _ if id.starts_with("wheel.") => Self::Wheel(WheelDirection::parse(id)?),
            _ if id.starts_with("pad.") => Self::Button(GamepadButton::parse(id)?),
            _ => Self::Axis(StickAxis::parse(id)?),
        })
    }
}
