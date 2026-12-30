use std::{error::Error, fmt, ops::ControlFlow, time::Duration};

use yuyib_platform::winit::window::Window;
use yuyib_ui_text::accessibility::{AccessError, windows::AttachError};

use crate::{ApplicationError, ApplicationUiError};

type HiddenCallback = Box<dyn FnMut(&Window) -> ControlFlow<(), Duration>>;

/// Windows UI Automation for one named field or group of an [`Application`](crate::Application).
///
/// The normal window is shown after provider installation. The name and the
/// displayed value, including any IME preview, are readable by UI Automation.
/// Do not enable this on a password or other sensitive field.
pub struct WindowsTextAccess {
    pub(crate) label: String,
    pub(crate) hidden: Option<HiddenCallback>,
    pub(crate) rejected: Option<Box<dyn FnMut(WindowsTextError)>>,
}

impl WindowsTextAccess {
    /// Names the editable control or the group window. Empty, whitespace-only or NUL-containing
    /// names are rejected before the event loop starts.
    #[must_use]
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            hidden: None,
            rejected: None,
        }
    }

    /// Observes invalid, stale or dropped assistive actions on the UI thread,
    /// including native edits that would exceed AccessKit's grapheme limit.
    /// Invalid requests do not terminate the application. Successful edits and
    /// layout failures use the ordinary text response callback.
    #[must_use]
    pub fn on_rejected(mut self, callback: impl FnMut(WindowsTextError) + 'static) -> Self {
        self.rejected = Some(Box::new(callback));
        self
    }

    /// Keeps the real application window hidden for an isolated UIA client.
    /// Poll the client without blocking in the event loop's idle phase. Return
    /// `Continue(delay)` for the next wake or `Break(())` to exit.
    ///
    /// The caller can start with an editing session on synthetic data. Only
    /// selection and value changes are accepted in that session. This mode
    /// never grants keyboard focus, enables IME or activates a visible window.
    #[must_use]
    pub fn with_hidden_window(
        mut self,
        poll: impl FnMut(&Window) -> ControlFlow<(), Duration> + 'static,
    ) -> Self {
        self.hidden = Some(Box::new(poll));
        self
    }
}

/// Failures starting or updating the provider and refusals from its action queue.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum WindowsTextError {
    /// Installation failed before first show.
    Attach(AttachError),
    /// The measured field could not be represented by AccessKit.
    Snapshot(AccessError),
    /// A native or assistive edit was rejected without changing the value.
    Action(AccessError),
    /// Number of missing targets, oversized values or excess requests.
    Dropped(usize),
    /// The isolated window became visible or received native keyboard focus.
    Activated,
}

impl fmt::Display for WindowsTextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Attach(error) => write!(f, "UI Automation attachment failed: {error}"),
            Self::Snapshot(error) => write!(f, "UI Automation snapshot failed: {error}"),
            Self::Action(error) => write!(f, "UI Automation action rejected: {error}"),
            Self::Dropped(count) => write!(
                f,
                "UI Automation dropped {count} invalid or excess requests"
            ),
            Self::Activated => {
                f.write_str("the hidden UI Automation window became visible or focused")
            }
        }
    }
}

impl Error for WindowsTextError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Attach(error) => Some(error),
            Self::Snapshot(error) | Self::Action(error) => Some(error),
            Self::Dropped(_) | Self::Activated => None,
        }
    }
}

impl From<WindowsTextError> for ApplicationError {
    fn from(error: WindowsTextError) -> Self {
        Self::Ui(ApplicationUiError::TextAccess(error))
    }
}
