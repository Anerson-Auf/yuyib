//! Windows UI Automation for an explicitly provided, still-hidden Winit window.
//!
//! Attach once on the window thread before first show, publish a new snapshot
//! after each change and drain requests on the same thread. The adapter does
//! not create a window, render, grant OS focus or own an event loop.

use std::{
    error::Error,
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
};

use accesskit::{ActionData, ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::{HWND, SubclassingAdapter};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

use super::TextSnapshot;

/// Maximum pending UI Automation requests per field.
pub const QUEUE_CAPACITY: usize = 16;

/// A host supplied a window unsuitable for installing a UI Automation provider.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AttachError {
    /// The window must be created with `with_visible(false)` and not yet focused.
    NotHidden,
    /// The native Win32 handle was unavailable.
    NoHandle,
}

impl fmt::Display for AttachError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NotHidden => "attach accessibility before showing or focusing the window",
            Self::NoHandle => "no Win32 window handle",
        })
    }
}

impl Error for AttachError {}

#[derive(Clone)]
struct Source(Arc<Mutex<Arc<TextSnapshot>>>);

impl Source {
    fn current(&self) -> Arc<TextSnapshot> {
        Arc::clone(&self.0.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

impl ActivationHandler for Source {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(self.current().tree().clone())
    }
}

type Pending = (Arc<TextSnapshot>, ActionRequest);

struct Actions<W> {
    source: Source,
    sender: SyncSender<Pending>,
    dropped: Arc<AtomicUsize>,
    wake: W,
}

impl<W: FnMut()> ActionHandler for Actions<W> {
    fn do_action(&mut self, request: ActionRequest) {
        let snapshot = self.source.current();
        // This callback can run on a UIA worker. Never call the editor from
        // here or wait for room in the host's queue.
        if matches!(&request.data, Some(ActionData::Value(text)) if text.len() > snapshot.max_bytes())
            || self.sender.try_send((snapshot, request)).is_err()
        {
            // An oversized first action has no matching queue entry. Wake
            // once per unread batch so an idle host can report the rejection.
            if self.dropped.fetch_add(1, Ordering::Relaxed) == 0 {
                (self.wake)();
            }
            return;
        }
        (self.wake)();
    }
}

/// A single editable child of a Win32 window. The host owns rendering and input.
/// The provider is removed before the last window reference can be dropped.
pub struct WindowsTextAdapter {
    adapter: SubclassingAdapter,
    window: Arc<Window>,
    source: Source,
    receiver: Receiver<Pending>,
    dropped: Arc<AtomicUsize>,
}

impl WindowsTextAdapter {
    /// Installs AccessKit on the window's owning thread before first show.
    /// Pass the window directly or clone the `Arc<Window>` held by the renderer.
    /// `wake` should notify the event loop, for example via `EventLoopProxy`.
    /// It must not block, panic or call the editor.
    ///
    /// # Errors
    /// Returns [`AttachError`] for a visible, focused or unavailable window.
    ///
    /// # Panics
    /// AccessKit requires exclusive ownership of the accessibility provider.
    /// It can panic if another provider is installed or Win32 registration fails.
    pub fn attach(
        window: impl Into<Arc<Window>>,
        initial: TextSnapshot,
        wake: impl FnMut() + Send + 'static,
    ) -> Result<Self, AttachError> {
        let window = window.into();
        if window.is_visible() != Some(false) || window.has_focus() {
            return Err(AttachError::NotHidden);
        }
        let RawWindowHandle::Win32(handle) = window
            .window_handle()
            .map_err(|_| AttachError::NoHandle)?
            .as_raw()
        else {
            return Err(AttachError::NoHandle);
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        let source = Source(Arc::new(Mutex::new(Arc::new(initial))));
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        let dropped = Arc::new(AtomicUsize::new(0));
        let actions = Actions {
            source: source.clone(),
            sender,
            dropped: Arc::clone(&dropped),
            wake,
        };
        let adapter = SubclassingAdapter::new(hwnd, source.clone(), actions);
        Ok(Self {
            adapter,
            window,
            source,
            receiver,
            dropped,
        })
    }

    /// The original Winit window, also usable for host-owned rendering.
    #[must_use]
    pub const fn window(&self) -> &Arc<Window> {
        &self.window
    }

    /// Publishes a complete snapshot and raises pending UI Automation events.
    /// Call on the window thread outside application locks.
    pub fn publish(&mut self, snapshot: TextSnapshot) {
        let snapshot = Arc::new(snapshot);
        *self.source.0.lock().unwrap_or_else(|p| p.into_inner()) = Arc::clone(&snapshot);
        if let Some(events) = self.adapter.update_if_active(|| snapshot.tree().clone()) {
            events.raise();
        }
    }

    /// Dequeues one request and the snapshot against which to validate it.
    /// Call [`TextSnapshot::apply`] or the native field's action handler.
    #[must_use]
    pub fn next_request(&self) -> Option<(Arc<TextSnapshot>, ActionRequest)> {
        self.receiver.try_recv().ok()
    }

    /// Number of oversized or excess requests refused since the last read.
    #[must_use]
    pub fn take_dropped(&self) -> usize {
        self.dropped.swap(0, Ordering::Relaxed)
    }
}

#[test]
fn callback_bounds_the_queue_and_preserves_the_request_snapshot() {
    use super::{
        AccessError, FIELD,
        tests::{editor, request, snapshot},
    };
    use accesskit::Action;

    let mut field = editor("初");
    let view = Arc::new(snapshot(&field).unwrap());
    let mut source = Source(Arc::new(Mutex::new(view.clone())));
    assert_eq!(source.request_initial_tree().unwrap().focus, FIELD);
    let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
    let wakes = std::cell::Cell::new(0);
    let mut actions = Actions {
        source: source.clone(),
        sender,
        dropped: Arc::new(AtomicUsize::new(0)),
        wake: || wakes.set(wakes.get() + 1),
    };
    let set = |value: &str| request(Action::SetValue, Some(ActionData::Value(value.into())));
    actions.do_action(set(&"a".repeat(view.max_bytes() + 1)));
    assert_eq!(wakes.get(), 1);
    assert!(receiver.try_recv().is_err());
    for _ in 0..=QUEUE_CAPACITY {
        actions.do_action(set("次"));
    }
    assert_eq!(actions.dropped.swap(0, Ordering::Relaxed), 2);
    assert_eq!(wakes.get(), QUEUE_CAPACITY + 1);
    actions.do_action(set("次"));
    assert_eq!(wakes.get(), QUEUE_CAPACITY + 2);
    let (first, action) = receiver.try_recv().unwrap();
    first.apply(&mut field, &action).unwrap();
    *source.0.lock().unwrap() = Arc::new(snapshot(&field).unwrap());
    assert_eq!(source.current().text(), "次");
    let (old, action) = receiver.try_recv().unwrap();
    assert_eq!(old.text(), "初");
    assert_eq!(
        old.apply(&mut field, &action),
        Err(AccessError::StaleSnapshot)
    );
}
