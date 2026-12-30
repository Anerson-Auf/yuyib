//! Windows UI Automation for an explicitly provided, still-hidden Winit window.
//!
//! Attach once on the window thread before first show, publish a new snapshot
//! after each change and drain requests on the same thread. The adapter does
//! not create a window, render, grant OS focus or own an event loop.

use std::{
    error::Error,
    fmt,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
};

use accesskit::{Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use accesskit_windows::{HWND, SubclassingAdapter};
use winit::{
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

use super::{AccessError, TextSnapshot, TreeId, WindowSnapshot};

/// Maximum pending UI Automation requests per window, shared by its fields.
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
struct Source(Arc<Mutex<Arc<WindowSnapshot>>>);

impl Source {
    fn current(&self) -> Arc<WindowSnapshot> {
        Arc::clone(&self.0.lock().unwrap_or_else(|p| p.into_inner()))
    }
}

impl ActivationHandler for Source {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        Some(self.current().tree())
    }
}

type FieldRequest = (Arc<TextSnapshot>, ActionRequest);

struct Pending {
    target: FieldRequest,
    window: Weak<WindowSnapshot>,
}

impl Pending {
    fn checked(self, current: &Arc<WindowSnapshot>) -> Result<FieldRequest, AccessError> {
        let (snapshot, request) = &self.target;
        // A delayed Focus on C must not undo a Tab from A to B. The contents
        // of C can be unchanged across both sessions. Keep only a weak link
        // to the publication so queued actions never retain unrelated editors.
        if (request.action == Action::Focus && !self.window.ptr_eq(&Arc::downgrade(current)))
            || !current
                .field(request.target_node)
                .is_some_and(|field| Arc::ptr_eq(field, snapshot))
        {
            return Err(AccessError::StaleSnapshot);
        }
        Ok(self.target)
    }
}

struct Actions<W> {
    source: Source,
    sender: SyncSender<Pending>,
    dropped: Arc<AtomicUsize>,
    wake: W,
}

impl<W: FnMut()> ActionHandler for Actions<W> {
    fn do_action(&mut self, request: ActionRequest) {
        let window = self.source.current();
        // This callback can run on a UIA worker. Never call the editor from
        // here or wait for room in the host's queue.
        if request.target_tree == TreeId::ROOT
            && let Some(field) = window.field(request.target_node)
            && !matches!(&request.data, Some(ActionData::Value(text)) if text.len() > field.max_bytes())
            && self
                .sender
                .try_send(Pending {
                    target: (Arc::clone(field), request),
                    window: Arc::downgrade(&window),
                })
                .is_ok()
        {
            (self.wake)();
        } else if self.dropped.fetch_add(1, Ordering::Relaxed) == 0 {
            // Wake once per unread batch, including invalid first actions.
            (self.wake)();
        }
    }
}

/// One provider for a Win32 window. The host owns rendering and input.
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
    /// Pass a [`TextSnapshot`] for one editor or a [`WindowSnapshot`] for a group.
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
        initial: impl Into<WindowSnapshot>,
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
        let source = Source(Arc::new(Mutex::new(Arc::new(initial.into()))));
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
    pub fn publish(&mut self, snapshot: impl Into<WindowSnapshot>) {
        let snapshot = Arc::new(snapshot.into());
        let previous = std::mem::replace(
            &mut *self.source.0.lock().unwrap_or_else(|p| p.into_inner()),
            Arc::clone(&snapshot),
        );
        if let Some(events) = self
            .adapter
            .update_if_active(|| snapshot.update_from(&previous))
        {
            events.raise();
        }
    }

    /// Dequeues one request and the snapshot against which to validate it.
    /// Call [`TextSnapshot::apply`] or the native field's action handler.
    /// For groups use [`Self::next_checked_request`] to reject stale focus.
    #[must_use]
    pub fn next_request(&self) -> Option<(Arc<TextSnapshot>, ActionRequest)> {
        self.receiver.try_recv().ok().map(|pending| pending.target)
    }

    /// Dequeues one action for the current field. Publish changes before
    /// taking another request. A focus request also requires an unchanged
    /// window publication, including the previous keyboard owner.
    ///
    /// # Errors
    /// Returns [`AccessError::StaleSnapshot`] for a superseded request.
    pub fn next_checked_request(&self) -> Result<Option<FieldRequest>, AccessError> {
        self.receiver
            .try_recv()
            .ok()
            .map(|pending| pending.checked(&self.source.current()))
            .transpose()
    }

    /// Missing targets, oversized values and excess requests since the last read.
    #[must_use]
    pub fn take_dropped(&self) -> usize {
        self.dropped.swap(0, Ordering::Relaxed)
    }
}

#[test]
fn callback_bounds_the_queue_and_preserves_the_request_snapshot() {
    use super::{
        FIELD,
        tests::{editor, request, snapshot},
    };

    let mut field = editor("初");
    let view = Arc::new(WindowSnapshot::from(snapshot(&field).unwrap()));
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
    actions.do_action(set(&"a".repeat(view.field(FIELD).unwrap().max_bytes() + 1)));
    assert_eq!(wakes.get(), 1);
    assert!(receiver.try_recv().is_err());
    for _ in 0..=QUEUE_CAPACITY {
        actions.do_action(set("次"));
    }
    assert_eq!(actions.dropped.swap(0, Ordering::Relaxed), 2);
    assert_eq!(wakes.get(), QUEUE_CAPACITY + 1);
    actions.do_action(set("次"));
    assert_eq!(wakes.get(), QUEUE_CAPACITY + 2);
    let (first, action) = receiver.try_recv().unwrap().checked(&view).unwrap();
    first.apply(&mut field, &action).unwrap();
    *source.0.lock().unwrap() = Arc::new(snapshot(&field).unwrap().into());
    assert_eq!(source.current().field(FIELD).unwrap().text(), "次");
    let (old, action) = receiver.try_recv().unwrap().target;
    assert_eq!(old.text(), "初");
    assert_eq!(
        old.apply(&mut field, &action),
        Err(AccessError::StaleSnapshot)
    );
}

#[test]
fn callback_checks_each_budget_and_rejects_focus_from_an_old_window() {
    use super::tests::{editor, named, request};
    use crate::{TextEditLimits, TextEditor};

    let short = TextEditor::new(
        "x",
        TextEditLimits {
            max_bytes: 4,
            ..Default::default()
        },
    )
    .unwrap();
    let note = named(&short, 3, "note", true).unwrap();
    let window = |owner: u32| {
        let mut tree = WindowSnapshot::new("Layers").unwrap();
        tree.push(named(&editor("A"), owner, "active", true).unwrap())
            .unwrap();
        tree.push(Arc::clone(&note)).unwrap();
        Arc::new(tree)
    };
    let source = Source(Arc::new(Mutex::new(window(1))));
    let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
    let mut actions = Actions {
        source: source.clone(),
        sender,
        dropped: Arc::new(AtomicUsize::new(0)),
        wake: || {},
    };
    let mut set = request(Action::SetValue, Some(ActionData::Value("東京".into())));
    set.target_node = note.field_node();
    actions.do_action(set.clone());
    set.target_node = source.current().tree().focus;
    actions.do_action(set.clone());
    set.target_node = super::ROOT;
    actions.do_action(set);
    assert_eq!(actions.dropped.load(Ordering::Relaxed), 2);
    let pending = receiver.try_recv().unwrap();
    let mut focus = request(Action::Focus, None);
    focus.target_node = note.field_node();
    actions.do_action(focus.clone());
    *source.0.lock().unwrap() = window(2);
    assert!(matches!(
        pending.checked(&source.current()),
        Err(AccessError::StaleSnapshot)
    ));
    assert!(matches!(
        receiver.try_recv().unwrap().checked(&source.current()),
        Err(AccessError::StaleSnapshot)
    ));
    actions.do_action(focus);
    let (target, _) = receiver
        .try_recv()
        .unwrap()
        .checked(&source.current())
        .unwrap();
    assert!(Arc::ptr_eq(&target, &note));
}
