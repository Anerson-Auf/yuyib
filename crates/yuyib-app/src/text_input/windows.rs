use std::{collections::BTreeMap, error::Error, fmt, ops::ControlFlow, time::Duration};

use yuyib_platform::winit::window::Window;
use yuyib_ui::WidgetId;
use yuyib_ui_text::accessibility::{AccessError, windows::AttachError};

use crate::{ApplicationError, ApplicationUiError};

type HiddenCallback = Box<dyn FnMut(&Window) -> ControlFlow<(), Duration>>;

/// Windows UI Automation for fields or retained controls of an [`Application`](crate::Application).
///
/// The normal window is shown after provider installation. The name and the
/// displayed value, including any IME preview, are readable by UI Automation.
/// Do not enable this on a password or other sensitive field.
pub struct WindowsTextAccess {
    pub(crate) label: String,
    pub(crate) controls: bool,
    pub(crate) list_labels: BTreeMap<WidgetId, String>,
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
            controls: false,
            list_labels: BTreeMap::new(),
            hidden: None,
            rejected: None,
        }
    }

    /// Also expose the active [`ApplicationUi`](crate::ApplicationUi) buttons,
    /// checkboxes and switches alongside the editors on this HWND.
    /// Uses the Winit input adapter's DPI policy and requires nonempty labels.
    /// A live IME composition makes these controls temporarily unavailable.
    /// In mixed windows Tab visits enabled editors in registration order,
    /// followed by the visible retained controls. Shift+Tab reverses the order.
    #[must_use]
    pub fn with_ui_controls(mut self) -> Self {
        self.controls = true;
        self
    }

    /// Expose a named [keyed list](yuyib_ui::components::UniformList::keyed_rows)
    /// with the total number of records and the position of each visible
    /// button, checkbox or switch. Enables [`Self::with_ui_controls`].
    /// Unnamed lists keep their existing flat representation.
    /// On [typed layers](crate::ApplicationUi::from_components) Tab treats
    /// this list as one stop. Arrow keys, Page Up/Down, Home and End then
    /// move inside the list. Enter or Space activates the focused row.
    /// Use a nonempty label within [`Self::MAX_CONTROL_LABEL_BYTES`].
    #[must_use]
    pub fn with_list_label(mut self, list: WidgetId, label: impl Into<String>) -> Self {
        self.controls = true;
        self.list_labels.insert(list, label.into());
        self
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
    /// Use synthetic data. The client can edit a preselected field or invoke
    /// opted-in controls. This mode never grants keyboard focus, enables IME
    /// or activates a visible window.
    #[must_use]
    pub fn with_hidden_window(
        mut self,
        poll: impl FnMut(&Window) -> ControlFlow<(), Duration> + 'static,
    ) -> Self {
        self.hidden = Some(Box::new(poll));
        self
    }
}

/// Configuration, snapshot and dispatch errors for retained controls.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UiAccessError {
    /// No retained UI was installed on the application.
    MissingUi,
    /// The retained UI has no response handler.
    MissingInput,
    /// The viewport or a control edge cannot be represented at the current scale.
    LogicalCoordinates,
    /// A visible control name is blank, contains NUL or exceeds the UTF-8 budget.
    InvalidLabel(WidgetId),
    /// Too many widgets in a mounted tree.
    TreeLimit,
    /// Too many controls intersect the viewport.
    ControlLimit,
    /// All 31-bit registration numbers have been used for this window.
    IdentityExhausted,
    /// The HWND lacks native focus or the caller requested focus on a hidden window.
    InactiveWindow,
    /// Native input may change the layout before the next frame.
    InputPending,
}

impl fmt::Display for UiAccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MissingUi => "install ApplicationUi before enabling control access",
            Self::MissingInput => "accessible controls require a Winit input handler",
            Self::LogicalCoordinates => "accessible geometry is out of range at this DPI scale",
            Self::InvalidLabel(id) => return write!(f, "invalid label on control {id:?}"),
            Self::TreeLimit => "mounted widget budget exceeded",
            Self::ControlLimit => "visible control budget exceeded",
            Self::IdentityExhausted => "control registration space exhausted",
            Self::InactiveWindow => "control action requires an active window",
            Self::InputPending => "native UI input is still pending",
        })
    }
}

impl Error for UiAccessError {}

impl From<UiAccessError> for ApplicationUiError {
    fn from(error: UiAccessError) -> Self {
        Self::TextAccess(WindowsTextError::Control(error))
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
    /// A retained control was misconfigured or its action could not run.
    Control(UiAccessError),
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
            Self::Control(error) => write!(f, "UI Automation control error: {error}"),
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
            Self::Control(error) => Some(error),
            Self::Dropped(_) | Self::Activated => None,
        }
    }
}

impl From<WindowsTextError> for ApplicationUiError {
    fn from(error: WindowsTextError) -> Self {
        Self::TextAccess(error)
    }
}

impl From<WindowsTextError> for ApplicationError {
    fn from(error: WindowsTextError) -> Self {
        Self::Ui(ApplicationUiError::TextAccess(error))
    }
}
