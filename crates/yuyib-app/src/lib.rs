//! High-level native application facade for Yuyib.
//!
//! [`Application`] provides the simplest path to a Windows window and GPU
//! surface. Lower-level crates remain available for custom scheduling.

#![forbid(unsafe_code)]

mod redraw;
mod views;
pub use redraw::RedrawTimer;
pub use views::{MAX_VIEWS, ViewError, ViewHandle, ViewLayer, ViewLayers, ViewLayout, ViewRect};

#[cfg(feature = "ui")]
mod components;
#[cfg(feature = "ui")]
pub use components::ComponentRefresh;
#[cfg(feature = "ui")]
mod ui_layer;
#[cfg(feature = "ui")]
pub use ui_layer::{ApplicationUiLayer, UiPoll};

#[cfg(feature = "ui")]
use std::cell::Cell;
#[cfg(all(feature = "ui", not(feature = "webview")))]
use std::rc::Rc;
#[cfg(feature = "webview")]
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use std::{error::Error, fmt};

use yuyib_core::{FrameInfo, Runtime};
#[cfg(feature = "ui")]
use yuyib_input::WinitUiUpdate;
#[cfg(feature = "ui")]
pub use yuyib_input::{UiDpiPolicy, WinitUiAdapter, WinitUiError};
#[cfg(feature = "webview")]
use yuyib_platform::winit::event_loop::EventLoopProxy;
use yuyib_platform::{
    CursorControl, CursorControlError, Window, WindowConfig,
    winit::{
        application::ApplicationHandler,
        error::{EventLoopError, OsError},
        event::{DeviceEvent, DeviceId, WindowEvent},
        event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
        window::WindowId,
    },
};
use yuyib_render::{
    ClearColor, ColorPostProcess, RenderFrame, RenderGraph, RenderGraphExecutionError,
    RenderStatus, Renderer, RendererInitError, RendererOptions, SurfaceValidationError,
};
#[cfg(feature = "ui")]
use yuyib_ui::UiResponse;
#[cfg(feature = "ui")]
use yuyib_ui::{
    Color as UiColor, ColorToken, Dimension, Insets, LayoutConstraints, LayoutKind, Point,
    Size as UiSize, UiBehaviorRegistry, UiBuilder, UiError, UiLayout, UiTokens, UiTree, Widget,
    WidgetId, WidgetStyle, layout_with_input_state,
};
#[cfg(feature = "ui-text")]
use yuyib_ui::{LayoutWithMeasureError, UiMeasurer, layout_with_measurer_and_input_state};
#[cfg(feature = "ui")]
use yuyib_ui::{UiAction, UiInputState, advance_scroll};
#[cfg(feature = "ui")]
pub use yuyib_ui::{UiScrollInertia, UiScrollInertiaError};
#[cfg(feature = "ui-text")]
use yuyib_ui_render::UiRectangle;
#[cfg(feature = "ui")]
use yuyib_ui_render::{
    UiCustomPaintRegistry, UiInputRenderOptions, UiPaintList, UiRenderError, UiRenderLimits,
    UiRenderer, extract_draw_list, extract_draw_list_with_input,
    extract_draw_list_with_input_and_custom_paint, extract_image_draw_list,
};
#[cfg(feature = "ui-text")]
use yuyib_ui_text::{FontSource, TextEngine, TextError, TextLayoutOptions, TextLimits};
#[cfg(feature = "ui-text")]
use yuyib_ui_text_render::{
    GlyphAtlasConfig, GpuGlyphAtlas, TextClipRect, TextColor, TextDrawList, TextGlyphDrawOptions,
    TextGlyphRenderLimits, TextGlyphRenderer, TextGpuRenderError, TextRasterizer, TextRenderError,
    TextViewport,
};
#[cfg(feature = "webview")]
use yuyib_webview::{
    HostEventError, PageEvent, PageSessionId, WebViewBounds, WebViewBoundsError, WebViewBuilder,
    WebViewError, WebViewHost,
};

#[cfg(feature = "ui")]
pub use yuyib_ui_render::{
    UiDrawList, UiImageDrawList, UiImageError, UiImageLimits, UiImageOptions, UiImages,
    UiPaintStats, UiScale, UiVisualStyle,
};

#[cfg(feature = "ui-text")]
mod caption;
#[cfg(all(test, windows, feature = "ui-text"))]
mod control_tests;
#[cfg(feature = "ui-text")]
mod text_input;
#[cfg(feature = "ui-text")]
mod tooltip;
#[cfg(all(windows, feature = "windows-accessibility"))]
pub use text_input::{NativeTextGroup, TextFieldState, TextGroupError};
#[cfg(feature = "ui-text")]
pub use text_input::{NativeTextInput, NativeTextOverlay, TextInputResponse};
#[cfg(feature = "ui-text")]
pub use tooltip::NativeUiTooltip;
#[cfg(all(windows, feature = "windows-accessibility"))]
#[path = "text_input/windows.rs"]
mod windows_text;
#[cfg(all(windows, feature = "windows-accessibility"))]
pub use windows_text::{UiAccessError, WindowsTextAccess, WindowsTextError};

/// Render scheduling policy for a high-level application.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum RenderLoop {
    /// Draw only when the window requires it; best for normal native applications.
    #[default]
    OnDemand,
    /// Request a redraw after each event-loop wait; suited to games and live views.
    Continuous,
}

/// Context passed to a high-level frame callback.
pub struct FrameContext<'runtime> {
    frame: FrameInfo,
    runtime: &'runtime mut Runtime,
    cursor_control: &'runtime mut Option<CursorControl>,
}

impl FrameContext<'_> {
    /// Returns the timing snapshot of this frame.
    #[must_use]
    pub const fn frame(&self) -> FrameInfo {
        self.frame
    }

    /// Returns the shared runtime for lifecycle events and future resources.
    pub fn runtime(&mut self) -> &mut Runtime {
        self.runtime
    }

    /// Requests an orderly shutdown after the current callback returns.
    pub fn request_exit(&mut self) {
        self.runtime.request_exit();
    }

    /// Requests cursor behaviour after this frame callback returns.
    ///
    /// This is the frame-time counterpart of
    /// [`WindowEventContext::set_cursor_control`]. It is useful when a game
    /// changes mode asynchronously: for example, an initial loading screen
    /// can keep the cursor free, then lock and hide it in the same frame that
    /// a first-person scene becomes playable.
    pub fn set_cursor_control(&mut self, control: CursorControl) {
        *self.cursor_control = Some(control);
    }
}

type FrameCallback = Box<dyn FnMut(&mut FrameContext<'_>)>;
type RenderCallback = Box<dyn for<'frame> FnMut(&mut RenderFrame<'frame>)>;
type WindowEventCallback = Box<dyn FnMut(&WindowEvent, &mut WindowEventContext)>;
type DeviceEventCallback = Box<dyn FnMut(&DeviceEvent, &mut WindowEventContext)>;

/// Explicit control requests available while observing a native window event.
///
/// [`Application`] creates this context for each [`Application::on_window_event`]
/// callback. It intentionally exposes neither the Winit event loop nor mutable
/// window/GPU objects, so a callback cannot create a second loop, reconfigure a
/// surface, or present outside the application's render lifecycle.
#[derive(Default)]
pub struct WindowEventContext {
    scale_factor: Option<f64>,
    exit_requested: bool,
    close_prevented: bool,
    redraw_requested: bool,
    cursor_control: Option<CursorControl>,
    title: Option<String>,
}

impl WindowEventContext {
    /// Native logical-to-physical scale, including the first redraw and
    /// the new value during a scale change. Absent before window creation.
    /// Custom UI hosts can use this to initialise logical pointer routing.
    #[must_use]
    pub const fn scale_factor(&self) -> Option<f64> {
        self.scale_factor
    }

    /// Requests orderly event-loop exit after the event callback returns.
    pub fn request_exit(&mut self) {
        self.exit_requested = true;
    }

    /// Keep the window open for this [`WindowEvent::CloseRequested`] and
    /// schedule a redraw, for example to show a confirmation prompt.
    /// Other events and later close attempts are unaffected.
    /// [`Self::request_exit`] takes precedence in either call order.
    pub fn prevent_close(&mut self) {
        self.close_prevented = true;
    }

    fn resolve_close(&mut self, event: &WindowEvent) {
        if self.exit_requested() || !matches!(event, WindowEvent::CloseRequested) {
            return;
        }
        if self.close_prevented {
            self.request_redraw();
        } else {
            self.request_exit();
        }
    }

    /// Requests a later native redraw without exposing the window object.
    pub fn request_redraw(&mut self) {
        self.redraw_requested = true;
    }

    /// Set the native window title after this callback. The last accepted
    /// request wins and persists if the window has to be created again.
    /// Control characters are rejected without changing an earlier request.
    pub fn set_title(&mut self, title: &str) -> bool {
        if title.chars().any(char::is_control) {
            return false;
        }
        title.clone_into(self.title.get_or_insert_with(String::new));
        true
    }

    /// Requests cursor behaviour to be applied after this event callback.
    ///
    /// [`CursorControl::LockedHidden`] is useful for a first-person camera.
    /// The runtime attempts a true operating-system lock and safely falls back
    /// to confining the hidden cursor to the window. Call this again with
    /// [`CursorControl::Released`] before displaying normal UI.
    pub fn set_cursor_control(&mut self, control: CursorControl) {
        self.cursor_control = Some(control);
    }

    /// Returns whether this event callback requested exit.
    #[must_use]
    pub const fn exit_requested(&self) -> bool {
        self.exit_requested
    }

    /// Returns whether this event callback requested a later redraw.
    #[must_use]
    pub const fn redraw_requested(&self) -> bool {
        self.redraw_requested
    }

    fn requested_cursor_control(&self) -> Option<CursorControl> {
        self.cursor_control
    }
}

/// Optional child `WebView` configuration owned by [`Application`].
///
/// This type is available with the `webview` feature. It accepts a safe Yuyib
/// [`WebViewBuilder`], not `Wry`'s raw builder or controller. The high-level
/// lifecycle always places the child over the complete native client area and
/// updates that rectangle after resize and DPI-scale changes; use
/// `yuyib-webview` directly when an application needs a custom child rectangle.
#[cfg(feature = "webview")]
pub struct ApplicationWebView {
    builder: WebViewBuilder,
    visible: bool,
    events: Option<ApplicationWebViewEventQueue>,
}

#[cfg(feature = "webview")]
impl ApplicationWebView {
    /// Wraps a prepared page/bridge builder with a visible child by default.
    #[must_use]
    pub fn new(builder: WebViewBuilder) -> Self {
        Self {
            builder,
            visible: true,
            events: None,
        }
    }

    /// Sets the desired child visibility when the native window is not occluded.
    ///
    /// The host also hides a visible child while Windows reports the parent as
    /// occluded and restores this desired value when occlusion ends.
    #[must_use]
    pub fn with_visible(mut self, visible: bool) -> Self {
        self.visible = visible;
        self
    }

    /// Adds a bounded UI-thread outbound-event queue and returns its safe handle.
    ///
    /// The returned [`ApplicationWebViewHandle`] deliberately uses `Rc`, so it is
    /// not `Send` or `Sync`; clone and use it only from application callbacks
    /// running on the native UI thread. Events are queued, never dispatched
    /// directly from a callback. A successful enqueue wakes the Winit event
    /// loop; multiple pending events coalesce onto one outstanding wake.
    /// [`Application`] drains FIFO events after `on_frame` returns and before it
    /// acquires the GPU frame for that redraw.
    ///
    /// The handle becomes ready only after the native child is created with a
    /// local page and a typed bridge. It rejects calls made earlier, after
    /// close, with a stale session, or when capacity events are pending.
    ///
    /// # Errors
    ///
    /// Returns an error for zero capacity or when this configuration already
    /// has an outbound-event queue.
    pub fn with_event_queue(
        mut self,
        capacity: usize,
    ) -> Result<(Self, ApplicationWebViewHandle), ApplicationWebViewQueueConfigError> {
        if capacity == 0 {
            return Err(ApplicationWebViewQueueConfigError::ZeroCapacity);
        }
        if self.events.is_some() {
            return Err(ApplicationWebViewQueueConfigError::AlreadyConfigured);
        }
        let events = ApplicationWebViewEventQueue::new(capacity);
        let handle = ApplicationWebViewHandle {
            events: events.clone(),
        };
        self.events = Some(events);
        Ok((self, handle))
    }

    fn build(self, window: &Window) -> Result<LiveApplicationWebView, ApplicationWebViewError> {
        let Self {
            builder,
            visible,
            events,
        } = self;
        let bounds =
            match webview_client_bounds(window.physical_size(), window.raw().scale_factor()) {
                Ok(bounds) => bounds,
                Err(error) => {
                    ApplicationWebViewEventQueue::close_optional(events.as_ref());
                    return Err(error);
                }
            };
        let host = builder
            .with_bounds(bounds)
            .with_visible(visible)
            .build(window)
            .map_err(ApplicationWebViewError::Host);
        let host = match host {
            Ok(host) => host,
            Err(error) => {
                ApplicationWebViewEventQueue::close_optional(events.as_ref());
                return Err(error);
            }
        };
        if let Some(events) = &events {
            match host.page_session() {
                Some(session) => events.ready(session),
                None => events.no_local_bridge(),
            }
        }
        Ok(LiveApplicationWebView {
            host,
            desired_visible: visible,
            events,
        })
    }

    fn close_events(&self) {
        ApplicationWebViewEventQueue::close_optional(self.events.as_ref());
    }

    fn install_event_loop_proxy(&self, proxy: EventLoopProxy<()>) {
        if let Some(events) = &self.events {
            events.install_event_loop_proxy(proxy);
        }
    }
}

#[cfg(feature = "webview")]
impl From<WebViewBuilder> for ApplicationWebView {
    /// Wraps a builder with the default visible child policy.
    fn from(builder: WebViewBuilder) -> Self {
        Self::new(builder)
    }
}

/// `WebView` lifecycle failure in a high-level [`Application`].
#[cfg(feature = "webview")]
#[derive(Debug)]
pub enum ApplicationWebViewError {
    /// Winit supplied a non-finite or non-positive native window scale factor.
    InvalidScaleFactor(f64),
    /// Current parent client dimensions could not produce valid child bounds.
    Bounds(WebViewBoundsError),
    /// `WebView2` or its native child controller rejected a lifecycle operation.
    Host(WebViewError),
    /// A bounded fixed-format event could not be dispatched to the local page.
    Event(HostEventError),
}

#[cfg(feature = "webview")]
impl fmt::Display for ApplicationWebViewError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidScaleFactor(scale_factor) => {
                write!(formatter, "invalid WebView scale factor {scale_factor}")
            }
            Self::Bounds(source) => {
                write!(formatter, "application WebView bounds failed: {source}")
            }
            Self::Host(source) => write!(formatter, "application WebView host failed: {source}"),
            Self::Event(source) => write!(formatter, "application WebView event failed: {source}"),
        }
    }
}

#[cfg(feature = "webview")]
impl Error for ApplicationWebViewError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidScaleFactor(_) => None,
            Self::Bounds(source) => Some(source),
            Self::Host(source) => Some(source),
            Self::Event(source) => Some(source),
        }
    }
}

/// Configuration error for an [`ApplicationWebView`] outbound-event queue.
#[cfg(feature = "webview")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationWebViewQueueConfigError {
    /// The queue cannot preserve a bounded delivery contract with zero slots.
    ZeroCapacity,
    /// This webview configuration already owns one event queue.
    AlreadyConfigured,
}

#[cfg(feature = "webview")]
impl fmt::Display for ApplicationWebViewQueueConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroCapacity => {
                formatter.write_str("WebView event queue capacity must be non-zero")
            }
            Self::AlreadyConfigured => {
                formatter.write_str("WebView configuration already has an event queue")
            }
        }
    }
}

#[cfg(feature = "webview")]
impl Error for ApplicationWebViewQueueConfigError {}

/// Non-blocking result of enqueueing an outbound [`PageEvent`].
///
/// This type never exposes `WebViewHost`, `Wry`, arbitrary script execution, or
/// a cross-thread synchronization primitive.
#[cfg(feature = "webview")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationWebViewCommandError {
    /// The native child has not yet established its current page session.
    NotReady,
    /// The configured page has no local typed bridge.
    NoLocalBridge,
    /// The application lifecycle has closed its native child.
    Closed,
    /// The bounded queue already contains its configured maximum event count.
    Full {
        /// Configured maximum number of pending events.
        capacity: usize,
    },
    /// The caller supplied an event for an earlier or different page session.
    StaleSession {
        /// Session accepted by the live local page.
        expected: PageSessionId,
        /// Session carried by the attempted event.
        actual: PageSessionId,
    },
}

#[cfg(feature = "webview")]
impl fmt::Display for ApplicationWebViewCommandError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotReady => formatter.write_str("WebView event queue is not ready"),
            Self::NoLocalBridge => {
                formatter.write_str("WebView event queue requires a local typed bridge")
            }
            Self::Closed => formatter.write_str("WebView event queue is closed"),
            Self::Full { capacity } => {
                write!(
                    formatter,
                    "WebView event queue is full (capacity {capacity})"
                )
            }
            Self::StaleSession { .. } => {
                formatter.write_str("WebView event belongs to a stale page session")
            }
        }
    }
}

#[cfg(feature = "webview")]
impl Error for ApplicationWebViewCommandError {}

/// Cloneable UI-thread handle for bounded host-to-page event commands.
///
/// Create it with [`ApplicationWebView::with_event_queue`] before
/// [`Application::run`]. The handle is intentionally neither `Send` nor `Sync`; an
/// application must hand work from background threads to its own UI-thread
/// scheduling boundary before enqueueing an event.
#[cfg(feature = "webview")]
#[derive(Clone, Debug)]
pub struct ApplicationWebViewHandle {
    events: ApplicationWebViewEventQueue,
}

#[cfg(feature = "webview")]
impl ApplicationWebViewHandle {
    /// Returns the session accepted by the live local typed bridge.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationWebViewCommandError::NotReady`] before the child is
    /// created, [`ApplicationWebViewCommandError::NoLocalBridge`] for a page
    /// without a bridge, or [`ApplicationWebViewCommandError::Closed`] after
    /// shutdown.
    pub fn page_session(&self) -> Result<PageSessionId, ApplicationWebViewCommandError> {
        self.events.page_session()
    }

    /// Enqueues one pre-validated, session-bound event without touching Wry.
    ///
    /// Use [`PageEvent::from_typed`] to serialize a Rust payload before calling
    /// this method. Enqueueing wakes the application event loop; at the next
    /// redraw, Yuyib drains events in FIFO order after `on_frame` and before GPU
    /// rendering. An event queued by `on_render` therefore waits for the
    /// automatically requested following redraw.
    ///
    /// # Errors
    ///
    /// Returns an explicit lifecycle, capacity, or stale-session error. A
    /// later native dispatch failure terminates [`Application::run`] with
    /// [`ApplicationError::WebView`].
    pub fn enqueue(&self, event: PageEvent) -> Result<(), ApplicationWebViewCommandError> {
        self.events.enqueue(event)
    }
}

#[cfg(feature = "webview")]
#[derive(Clone, Debug)]
struct ApplicationWebViewEventQueue {
    state: Rc<RefCell<ApplicationWebViewEventQueueState>>,
}

#[cfg(feature = "webview")]
#[derive(Debug)]
struct ApplicationWebViewEventQueueState {
    capacity: usize,
    lifecycle: ApplicationWebViewEventQueueLifecycle,
    pending: VecDeque<PageEvent>,
    event_loop_proxy: Option<EventLoopProxy<()>>,
    wake_requested: bool,
}

#[cfg(feature = "webview")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ApplicationWebViewEventQueueLifecycle {
    Pending,
    Ready(PageSessionId),
    NoLocalBridge,
    Closed,
}

#[cfg(feature = "webview")]
impl ApplicationWebViewEventQueue {
    fn new(capacity: usize) -> Self {
        Self {
            state: Rc::new(RefCell::new(ApplicationWebViewEventQueueState {
                capacity,
                lifecycle: ApplicationWebViewEventQueueLifecycle::Pending,
                pending: VecDeque::with_capacity(capacity),
                event_loop_proxy: None,
                wake_requested: false,
            })),
        }
    }

    fn install_event_loop_proxy(&self, proxy: EventLoopProxy<()>) {
        let mut state = self.state.borrow_mut();
        if !matches!(
            state.lifecycle,
            ApplicationWebViewEventQueueLifecycle::Closed
        ) {
            state.event_loop_proxy = Some(proxy);
        }
    }

    fn close_optional(queue: Option<&Self>) {
        if let Some(queue) = queue {
            queue.close();
        }
    }

    fn ready(&self, session: PageSessionId) {
        let mut state = self.state.borrow_mut();
        if !matches!(
            state.lifecycle,
            ApplicationWebViewEventQueueLifecycle::Closed
        ) {
            state.lifecycle = ApplicationWebViewEventQueueLifecycle::Ready(session);
        }
    }

    fn no_local_bridge(&self) {
        let mut state = self.state.borrow_mut();
        if !matches!(
            state.lifecycle,
            ApplicationWebViewEventQueueLifecycle::Closed
        ) {
            state.lifecycle = ApplicationWebViewEventQueueLifecycle::NoLocalBridge;
        }
    }

    fn close(&self) {
        let mut state = self.state.borrow_mut();
        state.lifecycle = ApplicationWebViewEventQueueLifecycle::Closed;
        state.pending.clear();
        state.event_loop_proxy = None;
        state.wake_requested = false;
    }

    fn page_session(&self) -> Result<PageSessionId, ApplicationWebViewCommandError> {
        match self.state.borrow().lifecycle {
            ApplicationWebViewEventQueueLifecycle::Pending => {
                Err(ApplicationWebViewCommandError::NotReady)
            }
            ApplicationWebViewEventQueueLifecycle::Ready(session) => Ok(session),
            ApplicationWebViewEventQueueLifecycle::NoLocalBridge => {
                Err(ApplicationWebViewCommandError::NoLocalBridge)
            }
            ApplicationWebViewEventQueueLifecycle::Closed => {
                Err(ApplicationWebViewCommandError::Closed)
            }
        }
    }

    fn enqueue(&self, event: PageEvent) -> Result<(), ApplicationWebViewCommandError> {
        let mut state = self.state.borrow_mut();
        match state.lifecycle {
            ApplicationWebViewEventQueueLifecycle::Pending => {
                return Err(ApplicationWebViewCommandError::NotReady);
            }
            ApplicationWebViewEventQueueLifecycle::NoLocalBridge => {
                return Err(ApplicationWebViewCommandError::NoLocalBridge);
            }
            ApplicationWebViewEventQueueLifecycle::Closed => {
                return Err(ApplicationWebViewCommandError::Closed);
            }
            ApplicationWebViewEventQueueLifecycle::Ready(session) => {
                if event.session() != session {
                    return Err(ApplicationWebViewCommandError::StaleSession {
                        expected: session,
                        actual: event.session(),
                    });
                }
            }
        }
        if state.pending.len() == state.capacity {
            return Err(ApplicationWebViewCommandError::Full {
                capacity: state.capacity,
            });
        }
        state.pending.push_back(event);
        if !state.wake_requested
            && let Some(proxy) = &state.event_loop_proxy
        {
            if proxy.send_event(()).is_err() {
                state.pending.clear();
                state.lifecycle = ApplicationWebViewEventQueueLifecycle::Closed;
                state.event_loop_proxy = None;
                return Err(ApplicationWebViewCommandError::Closed);
            }
            state.wake_requested = true;
        }
        Ok(())
    }

    fn dequeue(&self) -> Option<PageEvent> {
        let mut state = self.state.borrow_mut();
        if !matches!(
            state.lifecycle,
            ApplicationWebViewEventQueueLifecycle::Ready(_)
        ) {
            return None;
        }
        let event = state.pending.pop_front();
        if state.pending.is_empty() {
            state.wake_requested = false;
        }
        event
    }
}

#[cfg(feature = "webview")]
struct LiveApplicationWebView {
    host: WebViewHost,
    desired_visible: bool,
    events: Option<ApplicationWebViewEventQueue>,
}

#[cfg(feature = "webview")]
impl LiveApplicationWebView {
    fn resize(
        &self,
        physical_size: yuyib_platform::winit::dpi::PhysicalSize<u32>,
        scale_factor: f64,
    ) -> Result<(), ApplicationWebViewError> {
        self.host
            .set_bounds(webview_client_bounds(physical_size, scale_factor)?)
            .map_err(ApplicationWebViewError::Host)
    }

    fn set_occluded(&self, occluded: bool) -> Result<(), ApplicationWebViewError> {
        self.host
            .set_visible(self.desired_visible && !occluded)
            .map_err(ApplicationWebViewError::Host)
    }

    fn flush_events(&self) -> Result<(), ApplicationWebViewError> {
        let Some(events) = &self.events else {
            return Ok(());
        };
        while let Some(event) = events.dequeue() {
            self.host
                .emit_event(&event)
                .map_err(ApplicationWebViewError::Event)?;
        }
        Ok(())
    }

    fn close_events(&self) {
        ApplicationWebViewEventQueue::close_optional(self.events.as_ref());
    }
}

#[cfg(feature = "webview")]
fn webview_client_bounds(
    physical_size: yuyib_platform::winit::dpi::PhysicalSize<u32>,
    scale_factor: f64,
) -> Result<WebViewBounds, ApplicationWebViewError> {
    if !scale_factor.is_finite() || scale_factor <= 0.0 {
        return Err(ApplicationWebViewError::InvalidScaleFactor(scale_factor));
    }
    WebViewBounds::new(
        0.0,
        0.0,
        (f64::from(physical_size.width) / scale_factor).max(1.0),
        (f64::from(physical_size.height) / scale_factor).max(1.0),
    )
    .map_err(ApplicationWebViewError::Bounds)
}

/// Явная настройка нативного текста для [`ApplicationUi`].
///
/// Шрифт всегда задаёт приложение: bytes из его assets либо точный путь.
/// Высокоуровневый UI не сканирует системные шрифты, поэтому размер labels и
/// buttons одинаков на машинах с одинаковым пакетом приложения.
#[cfg(feature = "ui-text")]
#[derive(Clone, Debug)]
pub struct NativeUiTextConfig {
    source: FontSource,
    font_size: f32,
    line_height: f32,
    text_limits: TextLimits,
    atlas: GlyphAtlasConfig,
    gpu_limits: TextGlyphRenderLimits,
}

#[cfg(feature = "ui-text")]
impl NativeUiTextConfig {
    /// Создаёт настройки с выбранным приложением шрифтом и читаемыми значениями.
    #[must_use]
    pub fn new(source: FontSource) -> Self {
        Self {
            source,
            font_size: 16.0,
            line_height: 20.0,
            text_limits: TextLimits::default(),
            atlas: GlyphAtlasConfig::default(),
            gpu_limits: TextGlyphRenderLimits::default(),
        }
    }

    /// Задаёт размер шрифта и расстояние между базовыми линиями в логических пикселях.
    #[must_use]
    pub const fn with_metrics(mut self, font_size: f32, line_height: f32) -> Self {
        self.font_size = font_size;
        self.line_height = line_height;
        self
    }

    /// Заменяет лимиты CPU-подготовки и формирования текста.
    #[must_use]
    pub const fn with_text_limits(mut self, limits: TextLimits) -> Self {
        self.text_limits = limits;
        self
    }

    /// Заменяет лимиты постоянного атласа глифов.
    #[must_use]
    pub const fn with_atlas(mut self, atlas: GlyphAtlasConfig) -> Self {
        self.atlas = atlas;
        self
    }

    /// Заменяет лимиты загрузки в GPU и геометрии глифов.
    #[must_use]
    pub const fn with_gpu_limits(mut self, limits: TextGlyphRenderLimits) -> Self {
        self.gpu_limits = limits;
        self
    }
}

/// Ошибка при создании состояния [`NativeUiTextConfig`].
#[cfg(feature = "ui-text")]
#[derive(Debug)]
pub enum NativeUiTextInitError {
    /// Шрифт или лимиты его формирования недопустимы.
    Shape(TextError),
    /// Не удалось создать совместимый rasterizer либо атлас.
    Rasterizer(TextRenderError),
}

#[cfg(feature = "ui-text")]
impl fmt::Display for NativeUiTextInitError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape(error) => write!(formatter, "native UI text shaping setup failed: {error}"),
            Self::Rasterizer(error) => {
                write!(formatter, "native UI text rasterizer setup failed: {error}")
            }
        }
    }
}

#[cfg(feature = "ui-text")]
impl Error for NativeUiTextInitError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Shape(error) => Some(error),
            Self::Rasterizer(error) => Some(error),
        }
    }
}

#[cfg(feature = "ui-text")]
#[derive(Debug)]
/// Ошибка измерения, rasterization или рисования нативного текста готового UI.
pub enum NativeUiTextError {
    /// Формирование текста отклонило подпись, шрифт или настройки разметки.
    Shape(TextError),
    /// Не удалась rasterization глифов либо вставка в атлас.
    Rasterize(TextRenderError),
    /// Не удалась ограниченная загрузка атласа либо GPU-проход текста.
    Gpu(TextGpuRenderError),
    /// Не удался проход прямоугольников, нужный для сохранения порядка виджетов.
    Ui(UiRenderError),
    /// Метрики текста не помещаются в размер UI в логических пикселях.
    MetricsOutsideUiRange,
}

#[cfg(feature = "ui-text")]
impl fmt::Display for NativeUiTextError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shape(error) => write!(formatter, "native UI text shaping failed: {error}"),
            Self::Rasterize(error) => {
                write!(formatter, "native UI text rasterization failed: {error}")
            }
            Self::Gpu(error) => write!(formatter, "native UI text GPU pass failed: {error}"),
            Self::Ui(error) => write!(formatter, "native UI rectangle pass failed: {error}"),
            Self::MetricsOutsideUiRange => {
                formatter.write_str("native UI text size is outside UI range")
            }
        }
    }
}

#[cfg(feature = "ui-text")]
impl Error for NativeUiTextError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Shape(error) => Some(error),
            Self::Rasterize(error) => Some(error),
            Self::Gpu(error) => Some(error),
            Self::Ui(error) => Some(error),
            Self::MetricsOutsideUiRange => None,
        }
    }
}

/// Optional retained native UI lifecycle owned by [`Application`].
///
/// This type is available with the `ui` feature. It owns an existing
/// [`UiTree`] and recomputes its [`UiLayout`] when the presentation size
/// changes. [`Application`] creates the WGPU backend only after it owns a
/// [`Renderer`], then renders this UI after the application's custom
/// [`Application::on_render`] callback so native UI is a foreground overlay.
///
/// With [`Self::with_winit_input`], it also owns a caller-configured
/// [`WinitUiAdapter`]. [`Application`] forwards native events into that adapter
/// and flushes ordered [`UiResponse`] values before `on_render` and this UI's
/// overlay pass. The adapter keeps its explicit [`yuyib_input::UiDpiPolicy`].
/// [`Self::with_scroll_inertia`] enables bounded motion for wheel input.
/// With the `ui-text` feature, `ApplicationUi::with_text` adds labels and button
/// captions from one explicitly configured font. Glyph draws honour retained
/// [`UiLayout::clip`] from `ScrollView` (WGPU scissor). Customise rectangle
/// chrome via [`Self::with_visual_style`]. [`Self::with_images`] enables
/// sampled icons in retained paint order. For custom passes use
/// [`Self::extract_draw_list`] and [`Self::extract_image_draw_list`].
/// With `windows-accessibility`, `run_with_accessible_ui` exposes retained
/// buttons, checkboxes and switches to Windows UI Automation.
/// [`Widget::custom`] can use [`Self::with_behaviors`] for detailed events and
/// [`Self::with_custom_paint`] for retained, bounded rectangle paint.
#[cfg(feature = "ui")]
pub struct ApplicationUi {
    tree: UiTree,
    tokens: UiTokens,
    limits: UiRenderLimits,
    visuals: UiVisualStyle,
    /// Cached layout keyed by presentation size and scroll fingerprint.
    layout: Option<(UiSize, u64, UiLayout)>,
    #[cfg(all(windows, feature = "windows-accessibility"))]
    tree_revision: u64,
    renderer: Option<UiRenderer>,
    images: Option<UiImages>,
    scale: UiScale,
    scroll_inertia: Option<UiScrollInertia>,
    #[cfg(feature = "ui-text")]
    text: Option<ApplicationUiText>,
    input: Option<ApplicationUiInput>,
    behaviors: Option<UiBehaviorRegistry>,
    custom_paint: Option<UiCustomPaintRegistry>,
    /// When set, input/render no-op while the flag is `false` (pause overlay).
    active: Option<Rc<Cell<bool>>>,
}

#[cfg(feature = "ui")]
type UiRebuildCallback =
    Box<dyn FnMut(&[UiResponse], &mut UiInputState, UiSize) -> Result<Option<UiTree>, UiError>>;

#[cfg(feature = "ui")]
enum UiResponseCallback {
    Observe(Box<dyn FnMut(&UiResponse)>),
    Rebuild(UiRebuildCallback),
    Components(components::Components),
}

#[cfg(feature = "ui")]
struct ApplicationUiInput {
    adapter: WinitUiAdapter,
    state: yuyib_ui::UiInputState,
    on_response: UiResponseCallback,
    pending_error: Option<WinitUiError>,
    pixel_remainder: f64,
    suppress_inertia: bool,
}

#[cfg(feature = "ui")]
impl ApplicationUiInput {
    fn discard_pointer_input(&mut self) {
        self.adapter.discard_pointer_input();
        self.state.clear_pointer();
        self.pixel_remainder = 0.0;
        self.suppress_inertia = false;
    }

    fn reset_pointer(&mut self, policy: UiDpiPolicy) -> Result<(), WinitUiError> {
        self.adapter = WinitUiAdapter::new(policy)?;
        self.state.clear_pointer();
        self.pixel_remainder = 0.0;
        self.suppress_inertia = false;
        Ok(())
    }

    fn buffer(
        &mut self,
        event: &WindowEvent,
        scale: UiScale,
    ) -> Result<WinitUiUpdate, WinitUiError> {
        use yuyib_platform::winit::event::{MouseScrollDelta, TouchPhase};
        self.cancel_stale_pointer(matches!(event, WindowEvent::Resized(_)));
        match event {
            WindowEvent::MouseWheel {
                phase: TouchPhase::Cancelled,
                ..
            }
            | WindowEvent::Resized(_)
            | WindowEvent::Occluded(true) => {
                self.state.stop_scroll();
                self.pixel_remainder = 0.0;
                self.suppress_inertia = self.adapter.pending_len() != 0;
                return Ok(WinitUiUpdate::Ignored);
            }
            WindowEvent::MouseWheel {
                delta: MouseScrollDelta::PixelDelta(position),
                phase,
                ..
            } => {
                // A trackpad can already deliver its own momentum. Scale its
                // physical samples once and keep subpixel contributions.
                if !position.y.is_finite() || position.y == 0.0 {
                    return Ok(WinitUiUpdate::Ignored);
                }
                if *phase == TouchPhase::Started {
                    self.pixel_remainder = 0.0;
                }
                let mut logical = *position;
                let y = position.y / scale.factor() + self.pixel_remainder;
                self.pixel_remainder = 0.0;
                if !y.is_finite() || y.abs() > f64::from(i32::MAX) {
                    return Ok(WinitUiUpdate::Ignored);
                }
                self.state.stop_scroll();
                logical.y = y.round();
                self.pixel_remainder = y - logical.y;
                let update = self
                    .adapter
                    .handle_mouse_wheel(MouseScrollDelta::PixelDelta(logical));
                // Even a subpixel sample ends wheel momentum. A preceding
                // line impulse may still be waiting in the same frame.
                self.suppress_inertia |= self.adapter.pending_len() != 0;
                return Ok(update);
            }
            WindowEvent::MouseWheel { .. }
            | WindowEvent::CursorMoved { .. }
            | WindowEvent::CursorLeft { .. }
            | WindowEvent::MouseInput { .. }
            | WindowEvent::Focused(false) => self.pixel_remainder = 0.0,
            _ => {}
        }
        self.adapter.handle_window_event(event)
    }
}

/// Private bridge that keeps high-level UI text coherent with one explicit font.
#[cfg(feature = "ui-text")]
struct ApplicationUiText {
    config: NativeUiTextConfig,
    engine: TextEngine,
    rasterizer: TextRasterizer,
    glyph_renderer: Option<TextGlyphRenderer>,
    gpu_atlas: Option<GpuGlyphAtlas>,
    /// Glyph regions already uploaded to [`Self::gpu_atlas`].
    uploaded_glyph_count: usize,
    /// Retained per-widget glyphs. Actual draw runs depend on interleaved geometry.
    batches_cache: Option<ApplicationUiTextCache>,
    tooltip_cache: Option<tooltip::CachedLine>,
}

#[cfg(feature = "ui-text")]
impl ApplicationUiText {
    fn new(config: NativeUiTextConfig) -> Result<Self, NativeUiTextInitError> {
        let engine = TextEngine::from_source(config.source.clone(), config.text_limits)
            .map_err(NativeUiTextInitError::Shape)?;
        let rasterizer = TextRasterizer::from_source(config.source.clone(), config.atlas)
            .map_err(NativeUiTextInitError::Rasterizer)?;
        Ok(Self {
            config,
            engine,
            rasterizer,
            glyph_renderer: None,
            gpu_atlas: None,
            uploaded_glyph_count: 0,
            batches_cache: None,
            tooltip_cache: None,
        })
    }

    fn invalidate_frame_caches(&mut self) {
        self.batches_cache = None;
    }

    /// `widget_box` is the full layout bounds of the widget (padding included).
    /// Wrap width is the content box after horizontal padding — callers must not
    /// pass an already-padded inner size or padding is subtracted twice.
    fn layout_options(&self, widget: &Widget, widget_box: UiSize) -> TextLayoutOptions {
        let horizontal_padding = widget
            .style()
            .padding
            .left
            .saturating_add(widget.style().padding.right);
        let width = widget_box.width.saturating_sub(horizontal_padding);
        caption::options(
            widget.caption(),
            &self.config,
            (width != 0).then(|| to_f32(width)),
        )
    }

    fn reset_gpu(&mut self) {
        self.glyph_renderer = None;
        self.gpu_atlas = None;
        self.uploaded_glyph_count = 0;
    }

    fn prepare(
        &mut self,
        frame: &RenderFrame<'_>,
        root: &Widget,
        layout: &UiLayout,
        tokens: UiTokens,
        scale: UiScale,
        overlay_quads: usize,
    ) -> Result<(), NativeUiTextError> {
        if self
            .batches_cache
            .as_ref()
            .is_none_or(|c| c.scale != scale || c.tokens != tokens)
        {
            let mut cache = ApplicationUiTextCache {
                scale,
                tokens,
                ..Default::default()
            };
            self.collect_text(root, layout, &mut cache)?;
            self.batches_cache = Some(cache);
        }
        let total = self
            .batches_cache
            .as_ref()
            .map_or(0, |cache| cache.quads)
            .saturating_add(overlay_quads);
        let limit = self.config.gpu_limits.max_quads;
        if total > limit {
            return Err(NativeUiTextError::Gpu(TextGpuRenderError::TooManyQuads {
                actual: total,
                limit,
            }));
        }
        if total == 0 {
            return Ok(());
        }
        let renderer = self
            .glyph_renderer
            .get_or_insert_with(|| TextGlyphRenderer::new_for_frame(frame));
        let atlas = self.rasterizer.atlas();
        let limits = self.config.gpu_limits;
        match &mut self.gpu_atlas {
            Some(gpu) if gpu.size() == atlas.size() => {
                if self.uploaded_glyph_count != atlas.glyph_count() {
                    renderer
                        .update_atlas(frame, gpu, atlas, limits)
                        .map_err(NativeUiTextError::Gpu)?;
                }
            }
            _ => {
                self.gpu_atlas = Some(
                    renderer
                        .upload_atlas(frame, atlas, limits)
                        .map_err(NativeUiTextError::Gpu)?,
                );
            }
        }
        self.uploaded_glyph_count = atlas.glyph_count();
        Ok(())
    }

    fn draw_run(
        &mut self,
        frame: &mut RenderFrame<'_>,
        ids: &[WidgetId],
        overlay: Option<&ApplicationUiTextBatch>,
    ) -> Result<(), NativeUiTextError> {
        let Some(cache) = &self.batches_cache else {
            return Ok(());
        };
        let mut batches = ids
            .iter()
            .filter_map(|id| cache.widgets.get(id))
            .chain(overlay)
            .filter(|text| !text.draw_list.quads().is_empty())
            .peekable();
        if batches.peek().is_none() {
            return Ok(());
        }
        let (Some(renderer), Some(atlas)) = (&mut self.glyph_renderer, &self.gpu_atlas) else {
            return Err(NativeUiTextError::Gpu(
                TextGpuRenderError::RendererStateUnavailable,
            ));
        };
        let [width, height] = frame.surface_size();
        let viewport = TextViewport::new(0, 0, width, height);
        while let Some(batch) = batches.next() {
            // A single caption can use the retained draw list directly.
            let mut glyphs = std::borrow::Cow::Borrowed(&batch.draw_list);
            while let Some(next) = batches.next_if(|next| {
                next.clip == batch.clip
                    && next.draw_list.atlas_size() == batch.draw_list.atlas_size()
            }) {
                glyphs
                    .to_mut()
                    .append(&next.draw_list)
                    .map_err(|_| NativeUiTextError::MetricsOutsideUiRange)?;
            }
            let options = TextGlyphDrawOptions::new(viewport)
                .with_limits(self.config.gpu_limits)
                .with_clip(batch.clip);
            renderer
                .draw(frame, atlas, &glyphs, options)
                .map_err(NativeUiTextError::Gpu)?;
        }
        Ok(())
    }

    fn collect_text(
        &mut self,
        widget: &Widget,
        layout: &UiLayout,
        cache: &mut ApplicationUiTextCache,
    ) -> Result<(), NativeUiTextError> {
        let bounds = layout
            .bounds(widget.id())
            .ok_or(NativeUiTextError::MetricsOutsideUiRange)?;
        if let Some(content) = widget.text()
            && layout.clip(widget.id()).is_none_or(|clip| {
                yuyib_ui_render::UiClipRect::new(clip)
                    .intersection(bounds)
                    .is_some()
            })
        {
            self.collect_widget_text(widget, layout, bounds, content, cache)?;
        }
        for child in widget.children() {
            self.collect_text(child, layout, cache)?;
        }
        Ok(())
    }

    fn collect_widget_text(
        &mut self,
        widget: &Widget,
        layout: &UiLayout,
        bounds: yuyib_ui::Rect,
        content: &str,
        cache: &mut ApplicationUiTextCache,
    ) -> Result<(), NativeUiTextError> {
        let padding = widget.style().padding;
        let padded = yuyib_ui::Rect {
            origin: yuyib_ui::Point::new(
                bounds
                    .origin
                    .x
                    .saturating_add(i32::try_from(padding.left).unwrap_or(i32::MAX)),
                bounds
                    .origin
                    .y
                    .saturating_add(i32::try_from(padding.top).unwrap_or(i32::MAX)),
            ),
            size: UiSize::new(
                bounds
                    .size
                    .width
                    .saturating_sub(padding.left.saturating_add(padding.right)),
                bounds
                    .size
                    .height
                    .saturating_sub(padding.top.saturating_add(padding.bottom)),
            ),
        };
        // Padding can consume a fixed-height box; still draw into the raw bounds
        // so captions are not silently dropped while backgrounds remain visible.
        let inner = if padded.size.width == 0 || padded.size.height == 0 {
            bounds
        } else {
            padded
        };
        if inner.size.width == 0 || inner.size.height == 0 {
            return Ok(());
        }
        let physical = cache
            .scale
            .physical_rect(inner)
            .map_err(NativeUiTextError::Ui)?;
        if physical.size.width == 0 || physical.size.height == 0 {
            return Ok(());
        }
        let mut options = self.layout_options(widget, bounds.size);
        let factor = cache.scale.factor() as f32;
        options.font_size *= factor;
        options.line_height *= factor;
        options.max_width = options.max_width.map(|_| to_f32(physical.size.width));
        let shaped = caption::shape(&mut self.engine, widget.caption(), content, options)?;
        let color = text_color(
            cache
                .tokens
                .colors
                .resolve(widget.style().foreground.unwrap_or(ColorToken::Text)),
        );
        let text_frame = self
            .rasterizer
            .rasterize(&shaped, color)
            .map_err(NativeUiTextError::Rasterize)?;
        let draw_list = text_frame
            .draw_list()
            .translated(to_f32_i32(physical.origin.x), to_f32_i32(physical.origin.y));
        let limit = self.config.gpu_limits.max_quads;
        cache.quads = cache.quads.saturating_add(draw_list.quads().len());
        if cache.quads > limit {
            return Err(NativeUiTextError::Gpu(TextGpuRenderError::TooManyQuads {
                actual: cache.quads,
                limit,
            }));
        }
        let clip = if widget.caption().is_ellipsized() {
            let Some(rect) = caption::clip(layout.clip(widget.id()), inner, cache.scale)
                .map_err(NativeUiTextError::Ui)?
            else {
                return Ok(());
            };
            Some(rect)
        } else {
            text_clip_rect(layout, widget.id(), cache.scale).map_err(NativeUiTextError::Ui)?
        };
        cache
            .widgets
            .insert(widget.id(), ApplicationUiTextBatch { clip, draw_list });
        Ok(())
    }

    /// Test/helper: shape+rasterize every caption and return total glyph quads.
    #[cfg(test)]
    fn count_text_quads(
        &mut self,
        root: &Widget,
        layout: &UiLayout,
        tokens: UiTokens,
    ) -> Result<usize, NativeUiTextError> {
        let mut cache = ApplicationUiTextCache {
            tokens,
            ..Default::default()
        };
        self.collect_text(root, layout, &mut cache)?;
        Ok(cache.quads)
    }
}

#[cfg(feature = "ui-text")]
#[derive(Default)]
struct ApplicationUiTextCache {
    scale: UiScale,
    tokens: UiTokens,
    quads: usize,
    widgets: std::collections::BTreeMap<WidgetId, ApplicationUiTextBatch>,
}

/// One glyph submission with a shared scroll viewport clip.
#[cfg(feature = "ui-text")]
#[derive(Clone, Debug)]
struct ApplicationUiTextBatch {
    clip: Option<TextClipRect>,
    draw_list: TextDrawList,
}

/// Maps retained UI scroll clip into a viewport-local glyph scissor rectangle.
#[cfg(feature = "ui-text")]
fn text_clip_rect(
    layout: &UiLayout,
    id: WidgetId,
    scale: UiScale,
) -> Result<Option<TextClipRect>, UiRenderError> {
    let Some(clip) = layout.clip(id) else {
        return Ok(None);
    };
    let rect = scale.physical_rect(clip)?;
    Ok(Some(TextClipRect::new(
        rect.origin.x,
        rect.origin.y,
        rect.size.width,
        rect.size.height,
    )))
}

#[cfg(feature = "ui-text")]
impl UiMeasurer for ApplicationUiText {
    type Error = NativeUiTextError;

    fn measure(&mut self, widget: &Widget, available: UiSize) -> Result<UiSize, Self::Error> {
        let Some(content) = widget.text() else {
            return Ok(UiSize::default());
        };
        let options = self.layout_options(widget, available);
        let shaped = caption::shape(&mut self.engine, widget.caption(), content, options)?;
        Ok(UiSize::new(
            metric_to_ui(shaped.metrics().width)?,
            metric_to_ui(shaped.metrics().height)?,
        ))
    }
}

#[cfg(feature = "ui-text")]
fn text_color(color: UiColor) -> TextColor {
    TextColor {
        red: f32::from(color.red) / f32::from(u8::MAX),
        green: f32::from(color.green) / f32::from(u8::MAX),
        blue: f32::from(color.blue) / f32::from(u8::MAX),
        alpha: f32::from(color.alpha) / f32::from(u8::MAX),
    }
}

/// Hover and pressed colours share the same clipping, DPI and geometry limits
/// as fills and the final keyboard focus outline.
#[cfg(feature = "ui-text")]
fn interaction_overlays(
    input: &UiInputState,
    layout: &UiLayout,
    list: &mut UiPaintList,
) -> Result<(), UiRenderError> {
    for (widget, color) in [
        (input.hovered(), UiColor::rgba(255, 255, 255, 24)),
        (input.pressed(), UiColor::rgba(0, 0, 0, 56)),
    ] {
        if let Some(widget) = widget
            && let Some(bounds) = layout.bounds(widget)
        {
            list.push_overlay(UiRectangle {
                widget,
                bounds,
                color,
                clip: layout.clip(widget).map(yuyib_ui_render::UiClipRect::new),
            })?;
        }
    }
    Ok(())
}

#[cfg(feature = "ui-text")]
fn metric_to_ui(value: f32) -> Result<u32, NativeUiTextError> {
    if !value.is_finite() || value < 0.0 || value > to_f32(u32::MAX) {
        return Err(NativeUiTextError::MetricsOutsideUiRange);
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "range is checked before converting the non-negative finite metric"
    )]
    Ok(value.ceil() as u32)
}

#[cfg(feature = "ui-text")]
#[allow(
    clippy::cast_precision_loss,
    reason = "UI coordinates are bounded by u32 pixels"
)]
fn to_f32(value: u32) -> f32 {
    value as f32
}

#[cfg(feature = "ui-text")]
#[allow(
    clippy::cast_precision_loss,
    reason = "UI coordinates are bounded by i32 pixels"
)]
fn to_f32_i32(value: i32) -> f32 {
    value as f32
}

#[cfg(feature = "ui")]
fn measure_ui(
    tree: &UiTree,
    size: UiSize,
    state: &UiInputState,
    #[cfg(feature = "ui-text")] text: Option<&mut ApplicationUiText>,
) -> Result<UiLayout, ApplicationUiError> {
    #[cfg(feature = "ui-text")]
    if let Some(text) = text {
        return layout_with_measurer_and_input_state(tree, size, text, state)
            .map_err(ApplicationUiError::TextLayout);
    }
    layout_with_input_state(tree, size, state).map_err(ApplicationUiError::Layout)
}

#[cfg(feature = "ui")]
impl ApplicationUi {
    /// Creates optional UI lifecycle state from a validated retained tree.
    #[must_use]
    pub fn new(tree: UiTree) -> Self {
        Self {
            tree,
            tokens: UiTokens::default(),
            limits: UiRenderLimits::default(),
            visuals: UiVisualStyle::default(),
            layout: None,
            #[cfg(all(windows, feature = "windows-accessibility"))]
            tree_revision: 0,
            renderer: None,
            images: None,
            scale: UiScale::default(),
            scroll_inertia: None,
            #[cfg(feature = "ui-text")]
            text: None,
            input: None,
            behaviors: None,
            custom_paint: None,
            active: None,
        }
    }

    /// Enables textured widgets. A missing visible key is an explicit render
    /// error. Without this opt-in, existing background-only placeholders remain
    /// supported. Keep a clone of the registry for live replacements.
    #[must_use]
    pub fn with_images(mut self, images: UiImages) -> Self {
        self.images = Some(images);
        self
    }

    /// The active CPU image registry, if textured painting is enabled.
    #[must_use]
    pub fn images(&self) -> Option<&UiImages> {
        self.images.as_ref()
    }

    /// Drops resident textures without discarding decoded sources.
    pub fn invalidate_images(&mut self) {
        if let Some(renderer) = &mut self.renderer {
            renderer.invalidate_images();
        }
    }

    /// Sets the logical-to-physical scale when no input adapter is installed.
    /// A Winit adapter's explicit DPI policy takes precedence.
    #[must_use]
    pub fn with_scale(mut self, scale: UiScale) -> Self {
        self.scale = scale;
        self
    }

    /// Effective scale for layout, painting and pointer coordinates.
    #[must_use]
    pub fn scale(&self) -> UiScale {
        match self.input.as_ref().map(|input| input.adapter.dpi_policy()) {
            Some(UiDpiPolicy::PhysicalPixels) => UiScale::default(),
            Some(UiDpiPolicy::LogicalPixels { scale_factor }) => {
                UiScale::new(scale_factor).expect("WinitUiAdapter validated the scale")
            }
            None => self.scale,
        }
    }

    /// Synchronizes a manually hosted logical-pixel adapter, including
    /// before the first event. Pass [`WindowEventContext::scale_factor`]
    /// when composing UI in a custom render callback. [`Application::ui`]
    /// layers do this automatically. A change drops stale pointer events
    /// and requests fresh layout. Physical-pixel and absent adapters ignore it.
    ///
    /// # Errors
    ///
    /// A logical-pixel adapter rejects a non-finite or non-positive scale.
    pub fn change_scale(&mut self, scale_factor: f64) -> Result<bool, WinitUiError> {
        let Some(input) = &mut self.input else {
            return Ok(false);
        };
        let UiDpiPolicy::LogicalPixels { scale_factor: old } = input.adapter.dpi_policy() else {
            return Ok(false);
        };
        if old == scale_factor {
            return Ok(false);
        }
        // Pending pointer positions belong to the old coordinate space.
        input.reset_pointer(UiDpiPolicy::LogicalPixels { scale_factor })?;
        self.layout = None;
        Ok(true)
    }

    /// Replaces resolved native UI colour and spacing tokens.
    #[must_use]
    pub const fn tokens(mut self, tokens: UiTokens) -> Self {
        self.tokens = tokens;
        self
    }

    /// Replaces the bounded rectangle-fill upload limit.
    #[must_use]
    pub const fn render_limits(mut self, limits: UiRenderLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Sets rectangle chrome (borders, focus outline, scroll thumb).
    ///
    /// This is the high-level escape hatch into [`UiVisualStyle`]. For a full
    /// custom paint pass, call [`Self::extract_draw_list`] and feed a host-owned
    /// [`UiRenderer`]. Event hooks remain frame-boundary [`UiResponse`] values
    /// from [`Self::with_winit_input`] — there is no DOM-style listener registry.
    #[must_use]
    pub const fn with_visual_style(mut self, visuals: UiVisualStyle) -> Self {
        self.visuals = visuals;
        self
    }

    /// Attaches detailed behaviour callbacks for [`Widget::custom`] elements.
    ///
    /// The registry runs before the ordinary `with_winit_input` response
    /// callback, so a custom behaviour can update shared state that a generic
    /// response observer immediately reads. The retained tree remains plain
    /// data and can still be cloned, validated or serialised independently.
    #[must_use]
    pub fn with_behaviors(mut self, behaviors: UiBehaviorRegistry) -> Self {
        self.behaviors = Some(behaviors);
        self
    }

    /// Attaches application-defined paint callbacks for [`Widget::custom`].
    ///
    /// Callbacks receive current layout/input state and append bounded
    /// rectangle primitives in retained-tree order. This is the high-level
    /// native equivalent of a panel `Paint` method; custom textures or GPU
    /// pipelines still belong in an explicit lower-level render pass.
    #[must_use]
    pub fn with_custom_paint(mut self, custom_paint: UiCustomPaintRegistry) -> Self {
        self.custom_paint = Some(custom_paint);
        self
    }

    /// Returns the configured visual style.
    #[must_use]
    pub const fn visual_style(&self) -> UiVisualStyle {
        self.visuals
    }

    /// Replaces visual style after construction.
    pub fn set_visual_style(&mut self, visuals: UiVisualStyle) {
        self.visuals = visuals;
    }

    /// Replaces the retained tree and invalidates the layout cache.
    ///
    /// Clears pointer/drag input state so hover/press cannot leak across trees
    /// (used by dialogue overlays that rebuild per node). Keyboard focus is
    /// also cleared. A layer created by [`Self::from_components`] detaches
    /// its bindings so that a reused ID cannot invoke an old command.
    pub fn replace_tree(&mut self, tree: UiTree) {
        self.install_tree(tree);
        self.suspend_input();
        if let Some(input) = &mut self.input {
            if matches!(input.on_response, UiResponseCallback::Components(_)) {
                input.on_response = UiResponseCallback::Observe(Box::new(|_| {}));
                input.state = UiInputState::default();
                input.state.set_scroll_inertia(self.scroll_inertia);
            } else {
                input.state.clear();
            }
        }
    }

    fn install_tree(&mut self, tree: UiTree) {
        self.tree = tree;
        self.layout = None;
        #[cfg(all(windows, feature = "windows-accessibility"))]
        {
            self.tree_revision = self.tree_revision.wrapping_add(1);
        }
        #[cfg(feature = "ui-text")]
        if let Some(text) = &mut self.text {
            text.invalidate_frame_caches();
        }
    }

    /// Подключает готовое нативное рисование подписей и текста кнопок.
    ///
    /// Этот путь владеет формированием текста, атласом глифов и GPU-проходом,
    /// но шрифт приложение всё равно передаёт явно через
    /// [`NativeUiTextConfig`]. При первом кадре измеряются все подписи и
    /// кнопки с `Auto` размером.
    ///
    /// # Errors
    ///
    /// Возвращает ошибку, если из переданного шрифта нельзя создать
    /// совместимое состояние формирования текста и rasterizer.
    #[cfg(feature = "ui-text")]
    pub fn with_text(mut self, config: NativeUiTextConfig) -> Result<Self, NativeUiTextInitError> {
        self.text = Some(ApplicationUiText::new(config)?);
        self.layout = None;
        Ok(self)
    }

    /// Enables bounded wheel momentum with [`Self::with_winit_input`].
    /// Native pixel deltas remain immediate to avoid double trackpad inertia.
    #[must_use]
    pub fn with_scroll_inertia(mut self, policy: UiScrollInertia) -> Self {
        self.set_scroll_inertia(Some(policy));
        self
    }

    /// Changes the policy or stops and disables momentum with `None`.
    pub fn set_scroll_inertia(&mut self, policy: Option<UiScrollInertia>) {
        self.scroll_inertia = policy;
        if let Some(input) = &mut self.input {
            input.state.set_scroll_inertia(policy);
        }
    }

    /// Live retained state for hosts that own the input and redraw loop.
    #[must_use]
    pub fn input_state(&self) -> Option<&UiInputState> {
        self.input.as_ref().map(|input| &input.state)
    }

    /// Cancel capture, hover and scrolling, including all pending pointer
    /// events. Keeps keyboard focus, queued keys and the adapter's last
    /// cursor position so a fresh click works without a preceding move.
    ///
    /// Use when the host cancels an interaction, for example on Escape.
    /// Clear any gesture stored by a custom control at the same time.
    pub fn discard_pointer_input(&mut self) {
        if let Some(input) = &mut self.input {
            input.discard_pointer_input();
        }
    }

    /// Stops the current wheel continuation without moving the viewport.
    pub fn stop_scroll(&mut self) {
        if let Some(input) = &mut self.input {
            input.state.stop_scroll();
            input.suppress_inertia = input.adapter.pending_len() != 0;
        }
    }

    fn suspend_input(&mut self) {
        if let Some(input) = &mut self.input {
            input
                .reset_pointer(input.adapter.dpi_policy())
                .expect("validated Winit DPI policy");
        }
    }

    /// Integrates a caller-configured Winit UI adapter and response callback.
    ///
    /// [`Application`] routes each [`WindowEvent`] to `adapter` after the
    /// application's optional [`Application::on_window_event`] observer. At
    /// the next render frame, buffered input is applied in arrival order before
    /// `on_render`; each resulting [`UiResponse`] is synchronously passed to
    /// `on_response`, then this retained UI is rendered as the final overlay.
    ///
    /// Construct `adapter` with the [`yuyib_input::UiDpiPolicy`] matching this
    /// UI's layout viewport. The callback intentionally receives only a shared
    /// response reference: it cannot borrow window or GPU internals.
    #[must_use]
    pub fn with_winit_input(
        self,
        adapter: WinitUiAdapter,
        on_response: impl FnMut(&UiResponse) + 'static,
    ) -> Self {
        self.with_input_callback(adapter, UiResponseCallback::Observe(Box::new(on_response)))
    }

    /// Routes input through the ordinary response path and lets the model
    /// replace its retained tree. Use the same handler for Winit and UI
    /// Automation. Resolve [`yuyib_ui::components::ActionMap`] against the
    /// current tree. Return `Some` after a change, e.g. [`yuyib_ui::UiAction::Toggled`].
    ///
    /// Each nonempty batch comes from one tree. Resolve all events against
    /// its bindings before replacing them. The callback also receives the
    /// live input state and logical viewport used by layout. Return a new
    /// tree after scrolling a virtual list so the next rows are mounted
    /// before painting. Scrolling preserves momentum and the focused row key.
    #[must_use]
    pub fn with_rebuilding_input(
        self,
        adapter: WinitUiAdapter,
        on_batch: impl FnMut(
            &[UiResponse],
            &mut UiInputState,
            UiSize,
        ) -> Result<Option<UiTree>, UiError>
        + 'static,
    ) -> Self {
        self.with_input_callback(adapter, UiResponseCallback::Rebuild(Box::new(on_batch)))
    }

    fn with_input_callback(
        mut self,
        adapter: WinitUiAdapter,
        on_response: UiResponseCallback,
    ) -> Self {
        let mut state = UiInputState::default();
        state.set_scroll_inertia(self.scroll_inertia);
        self.input = Some(ApplicationUiInput {
            adapter,
            state,
            on_response,
            pending_error: None,
            pixel_remainder: 0.0,
            suppress_inertia: false,
        });
        self
    }

    /// Gates input and overlay drawing behind a shared boolean.
    ///
    /// When the cell is `false`, [`Application`] skips UI input emission and
    /// the final UI render pass (useful for pause overlays that should only
    /// appear while paused). Defaults to always-active when unset.
    #[must_use]
    pub fn with_active_flag(mut self, active: Rc<Cell<bool>>) -> Self {
        self.active = Some(active);
        self
    }

    /// Returns whether this UI is currently allowed to consume input / draw.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.active.as_ref().is_none_or(|flag| flag.get())
    }

    /// Returns the retained UI tree.
    #[must_use]
    pub const fn tree(&self) -> &UiTree {
        &self.tree
    }

    /// Returns the current cached layout, if one has been requested.
    #[must_use]
    pub fn cached_layout(&self) -> Option<&UiLayout> {
        self.layout.as_ref().map(|(_, _, layout)| layout)
    }

    /// Computes or reuses a layout for an explicit presentation size.
    ///
    /// This CPU-only method is useful for hosts that want to inspect layout
    /// before a native application starts.
    ///
    /// Layout is rebuilt when the presentation size changes or when scroll
    /// offsets change. Hover/press/focus alone do not invalidate the cache —
    /// they only affect overlay draws.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationUiError`] when the retained layout constraints are
    /// invalid.
    pub fn layout_for(&mut self, size: UiSize) -> Result<&UiLayout, ApplicationUiError> {
        self.refresh_components(size)?;
        let scroll_key = self
            .input
            .as_ref()
            .map_or(0, |input| input.state.scroll_layout_fingerprint());
        let should_rebuild = self
            .layout
            .as_ref()
            .is_none_or(|(cached_size, cached_scroll, _)| {
                *cached_size != size || *cached_scroll != scroll_key
            });
        if should_rebuild {
            if self.layout.as_ref().is_some_and(|(old, _, _)| *old != size) {
                self.stop_scroll();
            }
            let default_input = yuyib_ui::UiInputState::default();
            let input_state = self
                .input
                .as_ref()
                .map_or(&default_input, |input| &input.state);
            let layout = measure_ui(
                &self.tree,
                size,
                input_state,
                #[cfg(feature = "ui-text")]
                self.text.as_mut(),
            )?;
            self.layout = Some((size, scroll_key, layout));
            #[cfg(feature = "ui-text")]
            if let Some(text) = &mut self.text {
                text.invalidate_frame_caches();
            }
        }
        self.layout
            .as_ref()
            .map(|(_, _, layout)| layout)
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)
    }

    /// CPU-only: count glyph quads that the text pass would submit for `size`.
    ///
    /// Used by tests to catch silent caption drops (padding-eaten boxes, empty
    /// scroll clips) without opening a window.
    ///
    /// # Errors
    ///
    /// Returns layout or text-prep failures.
    #[cfg(all(test, feature = "ui-text"))]
    fn test_text_quad_count(&mut self, size: UiSize) -> Result<usize, ApplicationUiError> {
        self.layout_for(size)?;
        let layout = self
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?
            .clone();
        let tokens = self.tokens;
        let root = self.tree.root().clone();
        let text = self
            .text
            .as_mut()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        text.count_text_quads(&root, &layout, tokens)
            .map_err(ApplicationUiError::TextRender)
    }

    fn initialize(
        &mut self,
        renderer: &Renderer,
        scale_factor: f64,
    ) -> Result<(), ApplicationUiError> {
        self.change_scale(scale_factor)
            .map_err(ApplicationUiError::Input)?;
        self.renderer = Some(UiRenderer::new(renderer));
        #[cfg(feature = "ui-text")]
        if let Some(text) = &mut self.text {
            text.reset_gpu();
        }
        Ok(())
    }

    /// Buffers one Winit event. Returns whether to request a frame.
    /// [`Application`] calls this automatically for its attached overlay.
    #[must_use]
    pub fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        if let WindowEvent::ScaleFactorChanged { scale_factor, .. } = event {
            return match self.change_scale(*scale_factor) {
                Ok(changed) => changed,
                Err(error) => {
                    if let Some(input) = &mut self.input {
                        input.pending_error = Some(error);
                    }
                    true
                }
            };
        }
        if !self.is_active() {
            self.suspend_input();
            return false;
        }
        let scale = self.scale();
        let Some(input) = &mut self.input else {
            return false;
        };
        match input.buffer(event, scale) {
            Ok(WinitUiUpdate::Buffered | WinitUiUpdate::FocusLost) => true,
            Ok(WinitUiUpdate::Ignored | WinitUiUpdate::ModifiersChanged) => false,
            Err(error) => {
                input.pending_error = Some(error);
                true
            }
        }
    }

    /// Flushes buffered events once per frame before rendering. Pass physical
    /// surface dimensions and the time since the preceding frame. Returns
    /// `true` while momentum requires another redraw. A fresh wheel impulse
    /// never consumes elapsed time from an idle window.
    ///
    /// # Errors
    ///
    /// Propagates invalid input, scale and layout errors.
    pub fn update_input(
        &mut self,
        size: UiSize,
        elapsed: std::time::Duration,
    ) -> Result<bool, ApplicationUiError> {
        if !self.is_active() {
            self.suspend_input();
            return Ok(false);
        }
        if let Some(input) = &mut self.input
            && let Some(error) = input.pending_error.take()
        {
            return Err(ApplicationUiError::Input(error));
        }
        let size = self.scale().logical_size(size)?;
        self.layout_for(size)?;
        if self.components().is_some() {
            self.flush_component_input(size, elapsed)?;
            self.layout_for(size)?;
            return Ok(self.is_active()
                && self
                    .input_state()
                    .is_some_and(|state| state.scroll_inertia_target().is_some()));
        }
        let Self {
            tree,
            layout,
            input,
            ..
        } = self;
        let Some(input) = input else {
            return Ok(false);
        };
        let layout = layout
            .as_ref()
            .map(|(_, _, layout)| layout)
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        let mut responses = input
            .adapter
            .emit_frame(tree, layout, &mut input.state)
            .map_err(ApplicationUiError::Input)?;
        if std::mem::take(&mut input.suppress_inertia) {
            input.state.stop_scroll();
        }
        if input.state.scroll_inertia_target().is_some()
            && !responses
                .iter()
                .flat_map(UiResponse::actions)
                .any(|a| matches!(a, UiAction::Scrolled(_)))
        {
            let response = advance_scroll(tree, layout, &mut input.state, elapsed)
                .map_err(ApplicationUiError::Layout)?;
            if !response.actions().is_empty() {
                responses.push(response);
            }
        }
        self.dispatch_responses(&responses, size)?;
        self.layout_for(size)?;
        Ok(self.is_active()
            && self
                .input_state()
                .is_some_and(|state| state.scroll_inertia_target().is_some()))
    }

    fn dispatch_responses(
        &mut self,
        responses: &[UiResponse],
        size: UiSize,
    ) -> Result<(), ApplicationUiError> {
        let Some(input) = &mut self.input else {
            return Ok(());
        };
        for response in responses {
            if let Some(behaviors) = self.behaviors.as_mut() {
                behaviors.dispatch(response);
            }
            if let UiResponseCallback::Observe(callback) = &mut input.on_response {
                callback(response);
            }
        }
        if matches!(input.on_response, UiResponseCallback::Components(_)) {
            for response in responses {
                self.apply_component_response(response, size)?;
            }
            return Ok(());
        }
        if !responses.is_empty()
            && let UiResponseCallback::Rebuild(callback) = &mut input.on_response
            && let Some(tree) =
                callback(responses, &mut input.state, size).map_err(ApplicationUiError::Layout)?
        {
            let mut actions = responses.iter().flat_map(UiResponse::actions);
            let scrolling = actions.clone().any(|a| matches!(a, UiAction::Scrolled(_)))
                && !actions.any(|a| {
                    matches!(
                        a,
                        UiAction::Clicked(_) | UiAction::Activated(_) | UiAction::Toggled(_, _)
                    )
                });
            self.install_tree(tree);
            self.layout_for(size)?;
            // An offscreen virtual row can return with the same focus key.
            // Only a model change retires missing controls and stops motion.
            if !scrolling
                && let (Some(input), Some((_, _, layout))) = (&mut self.input, &self.layout)
            {
                input.state.stop_scroll();
                input.state.reconcile(layout);
            }
        }
        Ok(())
    }

    /// Draws the same overlay used by [`Application`] to a full surface or
    /// headless frame. A different device or format recreates GPU resources.
    /// No window or file access is required for a decoded image registry.
    ///
    /// # Errors
    ///
    /// Propagates layout, missing texture, budget, publication and text errors.
    /// Use the low-level renderer for a sub-viewport.
    pub fn render_to_frame(
        &mut self,
        frame: &mut RenderFrame<'_>,
    ) -> Result<UiPaintStats, ApplicationUiError> {
        self.render_inner(
            frame,
            #[cfg(feature = "ui-text")]
            None,
        )
    }

    fn render_inner(
        &mut self,
        frame: &mut RenderFrame<'_>,
        #[cfg(feature = "ui-text")] tooltip: Option<tooltip::Overlay<'_>>,
    ) -> Result<UiPaintStats, ApplicationUiError> {
        if !self.is_active() {
            self.suspend_input();
            return Ok(UiPaintStats::default());
        }
        if frame.draw_size() != frame.surface_size() {
            return Err(ApplicationUiError::Render(
                UiRenderError::IncompatibleTarget,
            ));
        }
        let [width, height] = frame.surface_size();
        let scale = self.scale();
        let logical = scale.logical_size(UiSize::new(width, height))?;
        self.layout_for(logical)?;
        if self
            .renderer
            .as_ref()
            .is_none_or(|renderer| !renderer.matches_frame(frame))
        {
            self.renderer = Some(UiRenderer::new_for_frame(frame));
            #[cfg(feature = "ui-text")]
            if let Some(text) = &mut self.text {
                text.reset_gpu();
            }
        }
        let renderer = self
            .renderer
            .as_mut()
            .ok_or(ApplicationUiError::NotInitialized)?;
        let (_, _, layout) = self
            .layout
            .as_ref()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        let default_input = UiInputState::default();
        let input = self
            .input
            .as_ref()
            .map_or(&default_input, |value| &value.state);
        let visuals = self
            .input
            .as_ref()
            .map_or(UiVisualStyle::none(), |_| self.visuals);
        let options = UiInputRenderOptions::new(input)
            .with_limits(self.limits)
            .with_visuals(visuals);
        let list = UiPaintList::extract(
            self.tree.root(),
            layout,
            self.tokens,
            options,
            self.custom_paint.as_mut(),
        )?;
        #[cfg(feature = "ui-text")]
        if let Some(text) = &mut self.text {
            let mut list = list;
            // A tint is already part of the button's background. A second
            // overlay would wash out text and charge the rectangle budget twice.
            if visuals.control_tints().is_none() {
                interaction_overlays(input, layout, &mut list)?;
            }
            let overlay = tooltip
                .map(|tip| text.place_tooltip(tip, logical, scale))
                .transpose()
                .map_err(ApplicationUiError::TextRender)?
                .flatten();
            if let Some((fill, _)) = &overlay {
                list.push_overlay(*fill)?;
            }
            let batch = overlay.as_ref().map(|(_, glyphs)| glyphs);
            let quads = batch.map_or(0, |glyphs| glyphs.draw_list.quads().len());
            text.prepare(frame, self.tree.root(), layout, self.tokens, scale, quads)
                .map_err(ApplicationUiError::TextRender)?;
            let stats = renderer.draw_paint_list_with_text(
                frame,
                &list,
                self.images.as_ref(),
                scale,
                |frame, ids| {
                    text.draw_run(frame, ids, None)
                        .map_err(ApplicationUiError::TextRender)
                },
            )?;
            if batch.is_some() {
                text.draw_run(frame, &[], batch)
                    .map_err(ApplicationUiError::TextRender)?;
            }
            return Ok(stats);
        }
        Ok(renderer.draw_paint_list(frame, &list, self.images.as_ref(), scale)?)
    }

    /// CPU extract of the current overlay as a [`UiDrawList`] (no GPU).
    ///
    /// Layouts for `size` first. When Winit input is attached, uses the retained
    /// [`UiInputState`] and [`Self::visual_style`]. Hosts can then draw with a
    /// custom [`UiRenderer`] / pass order. When [`Self::with_custom_paint`] is
    /// configured, its callbacks are included in the returned retained order.
    ///
    /// # Errors
    ///
    /// Returns layout or extract failures.
    pub fn extract_draw_list(&mut self, size: UiSize) -> Result<UiDrawList, ApplicationUiError> {
        self.layout_for(size)?;
        let layout = self
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?
            .clone();
        if let Some(custom_paint) = self.custom_paint.as_mut() {
            let default_input = UiInputState::default();
            let input = self
                .input
                .as_ref()
                .map_or(&default_input, |value| &value.state);
            let visuals = if self.input.is_some() {
                self.visuals
            } else {
                UiVisualStyle::none()
            };
            return extract_draw_list_with_input_and_custom_paint(
                self.tree.root(),
                &layout,
                self.tokens,
                input,
                visuals,
                custom_paint,
                self.limits,
            )
            .map_err(ApplicationUiError::Render);
        }
        if let Some(input) = &self.input {
            extract_draw_list_with_input(
                self.tree.root(),
                &layout,
                self.tokens,
                &input.state,
                self.visuals,
                self.limits,
            )
            .map_err(ApplicationUiError::Render)
        } else {
            extract_draw_list(self.tree.root(), &layout, self.tokens, self.limits)
                .map_err(ApplicationUiError::Render)
        }
    }

    /// CPU extract of [`yuyib_ui::WidgetKind::Image`] quads (no GPU).
    ///
    /// Layouts for the logical `size` first. The list includes both the
    /// clipped and original rectangles for UV-correct custom passes.
    ///
    /// # Errors
    ///
    /// Returns layout or extract failures.
    pub fn extract_image_draw_list(
        &mut self,
        size: UiSize,
    ) -> Result<UiImageDrawList, ApplicationUiError> {
        self.layout_for(size)?;
        let layout = self
            .cached_layout()
            .ok_or(ApplicationUiError::LayoutCacheUnavailable)?;
        extract_image_draw_list(self.tree.root(), layout, self.limits)
            .map_err(ApplicationUiError::Render)
    }
}

/// Builds a fullscreen dim + centred pause panel (title + resume hint).
///
/// Intended for [`ApplicationUi::with_active_flag`]: show only while paused.
///
/// # Errors
///
/// Returns [`UiError`] when widget IDs collide (should not happen for this fixed tree).
#[cfg(feature = "ui")]
pub fn pause_overlay_tree(
    title: impl Into<String>,
    resume_hint: impl Into<String>,
) -> Result<UiTree, UiError> {
    let dim =
        WidgetStyle::default().with_background(ColorToken::Custom(UiColor::rgba(4, 8, 18, 160)));
    let panel = WidgetStyle::default()
        .with_background(ColorToken::Custom(UiColor::rgb(18, 28, 48)))
        .with_padding(Insets::all(24))
        .with_gap(12);
    let title_style = WidgetStyle::default()
        .with_foreground(ColorToken::Text)
        .with_padding(Insets::all(4));
    let hint_style = WidgetStyle::default()
        .with_foreground(ColorToken::Custom(UiColor::rgb(160, 180, 210)))
        .with_padding(Insets::all(4));

    UiBuilder::new(WidgetId::from_key("pause-root"), LayoutKind::Absolute)
        .child(
            Widget::container(WidgetId::from_key("pause-dim"), LayoutKind::Absolute)
                .with_constraints(
                    LayoutConstraints::auto()
                        .with_width(Dimension::Fill)
                        .with_height(Dimension::Fill)
                        .with_absolute_position(Point::new(0, 0)),
                )
                .with_style(dim),
        )
        .child(
            Widget::container(WidgetId::from_key("pause-panel"), LayoutKind::Column)
                .with_constraints(
                    LayoutConstraints::auto()
                        .with_width(Dimension::Points(420))
                        .with_height(Dimension::Points(140))
                        .with_absolute_position(Point::new(270, 200)),
                )
                .with_style(panel)
                .with_children(vec![
                    Widget::label(WidgetId::from_key("pause-title"), title).with_style(title_style),
                    Widget::label(WidgetId::from_key("pause-hint"), resume_hint)
                        .with_style(hint_style),
                ]),
        )
        .build()
}

/// Widget key for the Continue button on terminal dialogue nodes.
#[cfg(feature = "ui")]
pub const DIALOGUE_CONTINUE_WIDGET_KEY: &str = "dlg-continue";

/// Plain UI payload for [`dialogue_overlay_tree`].
///
/// Kept renderer/gameplay-agnostic so `yuyib-app` does not depend on
/// `yuyib-gameplay`. Hosts map `yuyib_gameplay::DialoguePresentation` into
/// this struct (see the `dialogue_choice_flow` example).
#[cfg(feature = "ui")]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DialogueOverlayContent {
    /// Optional speaker line above the body.
    pub speaker: Option<String>,
    /// Main dialogue body.
    pub body: String,
    /// Visible choices as `(stable_key, label)`. Prefer
    /// `DialogueChoiceId::widget_key()` for keys.
    pub choices: Vec<(String, String)>,
    /// When true and `choices` is empty, emit a Continue button.
    pub show_continue: bool,
}

#[cfg(feature = "ui")]
impl DialogueOverlayContent {
    /// Creates body-only content with an automatic Continue affordance.
    #[must_use]
    pub fn line(body: impl Into<String>) -> Self {
        Self {
            speaker: None,
            body: body.into(),
            choices: Vec::new(),
            show_continue: true,
        }
    }

    /// Sets the speaker line.
    #[must_use]
    pub fn with_speaker(mut self, speaker: impl Into<String>) -> Self {
        self.speaker = Some(speaker.into());
        self
    }

    /// Replaces choices (disables Continue when non-empty).
    #[must_use]
    pub fn with_choices(mut self, choices: Vec<(String, String)>) -> Self {
        self.show_continue = choices.is_empty();
        self.choices = choices;
        self
    }
}

/// Builds a dimmed fullscreen dialogue panel (speaker, body, choice buttons).
///
/// Intended for [`ApplicationUi::with_active_flag`] + [`ApplicationUi::replace_tree`]
/// while a dialogue session is active. Choice widget ids are
/// `WidgetId::from_key(stable_key)`. Continue uses [`DIALOGUE_CONTINUE_WIDGET_KEY`].
///
/// LL escape: host may ignore this helper and feed a custom [`UiTree`] /
/// `extract_draw_list` path.
///
/// # Errors
///
/// Returns [`UiError`] when widget IDs collide.
#[cfg(feature = "ui")]
pub fn dialogue_overlay_tree(content: &DialogueOverlayContent) -> Result<UiTree, UiError> {
    let dim =
        WidgetStyle::default().with_background(ColorToken::Custom(UiColor::rgba(4, 8, 18, 180)));
    let panel = WidgetStyle::default()
        .with_background(ColorToken::Custom(UiColor::rgb(18, 28, 48)))
        .with_padding(Insets::all(20))
        .with_gap(10);
    let speaker_style = WidgetStyle::default()
        .with_foreground(ColorToken::Custom(UiColor::rgb(250, 204, 21)))
        .with_padding(Insets::all(4));
    let body_style = WidgetStyle::default()
        .with_foreground(ColorToken::Text)
        .with_padding(Insets::all(4));
    let choice_style = WidgetStyle::default()
        .with_background(ColorToken::Accent)
        .with_padding(Insets::all(8))
        .with_min_size(yuyib_ui::Size::new(200, 32));

    let mut children = Vec::new();
    if let Some(speaker) = &content.speaker {
        children.push(
            Widget::label(WidgetId::from_key("dlg-speaker"), speaker.clone())
                .with_style(speaker_style),
        );
    }
    children.push(
        Widget::label(WidgetId::from_key("dlg-body"), content.body.clone()).with_style(body_style),
    );
    for (key, label) in &content.choices {
        children.push(
            Widget::button(WidgetId::from_key(key), label.clone())
                .with_constraints(
                    LayoutConstraints::auto()
                        .with_width(Dimension::Fill)
                        .with_height(Dimension::Points(36)),
                )
                .with_style(choice_style),
        );
    }
    if content.show_continue && content.choices.is_empty() {
        children.push(
            Widget::button(
                WidgetId::from_key(DIALOGUE_CONTINUE_WIDGET_KEY),
                "Продолжить",
            )
            .with_constraints(
                LayoutConstraints::auto()
                    .with_width(Dimension::Fill)
                    .with_height(Dimension::Points(36)),
            )
            .with_style(choice_style),
        );
    }

    let panel_height = 120_u32
        .saturating_add(u32::try_from(children.len().saturating_mul(40)).unwrap_or(u32::MAX))
        .min(520);

    UiBuilder::new(WidgetId::from_key("dlg-root"), LayoutKind::Absolute)
        .child(
            Widget::container(WidgetId::from_key("dlg-dim"), LayoutKind::Absolute)
                .with_constraints(
                    LayoutConstraints::auto()
                        .with_width(Dimension::Fill)
                        .with_height(Dimension::Fill)
                        .with_absolute_position(Point::new(0, 0)),
                )
                .with_style(dim),
        )
        .child(
            Widget::container(WidgetId::from_key("dlg-panel"), LayoutKind::Column)
                .with_constraints(
                    LayoutConstraints::auto()
                        .with_width(Dimension::Points(560))
                        .with_height(Dimension::Points(panel_height))
                        .with_absolute_position(Point::new(200, 160)),
                )
                .with_style(panel)
                .with_children(children),
        )
        .build()
}

/// Failure while an [`ApplicationUi`] lifecycle phase is active.
#[cfg(feature = "ui")]
#[derive(Debug)]
pub enum ApplicationUiError {
    /// Render lifecycle ran before the application created its WGPU backend.
    NotInitialized,
    /// Retained UI layout failed.
    Layout(UiError),
    /// Text-aware intrinsic measurement failed.
    #[cfg(feature = "ui-text")]
    TextLayout(LayoutWithMeasureError<NativeUiTextError>),
    /// Layout completed without producing the required cache entry.
    ///
    /// This signals an internal lifecycle invariant failure and is retained as
    /// an error instead of allowing the high-level API to panic.
    LayoutCacheUnavailable,
    /// Winit event conversion or retained UI input dispatch failed.
    Input(WinitUiError),
    /// Geometry, image publication or WGPU recording failed.
    Render(UiRenderError),
    /// Native text rasterization or its ordered UI pass failed.
    #[cfg(feature = "ui-text")]
    TextRender(NativeUiTextError),
    /// The requested Windows UI Automation provider could not run.
    #[cfg(all(windows, feature = "windows-accessibility"))]
    TextAccess(WindowsTextError),
}

#[cfg(feature = "ui")]
impl From<UiRenderError> for ApplicationUiError {
    fn from(error: UiRenderError) -> Self {
        Self::Render(error)
    }
}

#[cfg(feature = "ui")]
impl fmt::Display for ApplicationUiError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotInitialized => {
                formatter.write_str("application UI renderer is not initialized")
            }
            Self::Layout(source) => write!(formatter, "application UI layout failed: {source}"),
            #[cfg(feature = "ui-text")]
            Self::TextLayout(source) => {
                write!(formatter, "application UI text layout failed: {source}")
            }
            Self::LayoutCacheUnavailable => {
                formatter.write_str("application UI layout cache is unavailable")
            }
            Self::Input(source) => write!(formatter, "application UI input failed: {source}"),
            Self::Render(source) => write!(formatter, "application UI render failed: {source}"),
            #[cfg(feature = "ui-text")]
            Self::TextRender(source) => {
                write!(formatter, "application UI text render failed: {source}")
            }
            #[cfg(all(windows, feature = "windows-accessibility"))]
            Self::TextAccess(source) => source.fmt(formatter),
        }
    }
}

#[cfg(feature = "ui")]
impl Error for ApplicationUiError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Layout(source) => Some(source),
            #[cfg(feature = "ui-text")]
            Self::TextLayout(source) => Some(source),
            Self::Input(source) => Some(source),
            Self::Render(source) => Some(source),
            #[cfg(feature = "ui-text")]
            Self::TextRender(source) => Some(source),
            #[cfg(all(windows, feature = "windows-accessibility"))]
            Self::TextAccess(source) => Some(source),
            Self::NotInitialized | Self::LayoutCacheUnavailable => None,
        }
    }
}

/// High-level configuration and entry point for a native Windows application.
pub struct Application {
    window: WindowConfig,
    renderer_options: RendererOptions,
    clear_color: ClearColor,
    color_post_process: Option<ColorPostProcess>,
    render_loop: RenderLoop,
    redraw_timer: Option<RedrawTimer>,
    cursor_control: CursorControl,
    on_frame: Option<FrameCallback>,
    on_window_event: Option<WindowEventCallback>,
    on_device_event: Option<DeviceEventCallback>,
    render_graph: Option<RenderGraph>,
    views: Option<Box<dyn views::LayerHost>>,
    on_render: Option<RenderCallback>,
    #[cfg(feature = "webview")]
    webview: Option<ApplicationWebView>,
    #[cfg(feature = "ui")]
    ui: Option<Box<dyn ApplicationUiLayer>>,
}

impl Application {
    /// Creates a 1280×720 resizable application with an on-demand render loop.
    #[must_use]
    pub fn new() -> Self {
        Self {
            window: WindowConfig::default(),
            renderer_options: RendererOptions::default(),
            clear_color: ClearColor::default(),
            color_post_process: None,
            render_loop: RenderLoop::default(),
            redraw_timer: None,
            cursor_control: CursorControl::Released,
            on_frame: None,
            on_window_event: None,
            on_device_event: None,
            render_graph: None,
            views: None,
            on_render: None,
            #[cfg(feature = "webview")]
            webview: None,
            #[cfg(feature = "ui")]
            ui: None,
        }
    }

    /// Replaces the native window configuration.
    #[must_use]
    pub fn window(mut self, config: WindowConfig) -> Self {
        self.window = config;
        self
    }

    /// Configures the native renderer before any pipelines are created.
    /// By default the surface uses the adapter's preferred format.
    #[must_use]
    pub fn renderer_options(mut self, options: RendererOptions) -> Self {
        self.renderer_options = options;
        self
    }

    /// Sets the color written by the foundation render pass.
    #[must_use]
    pub fn clear_color(mut self, color: ClearColor) -> Self {
        self.clear_color = color;
        self
    }

    /// Enables renderer-owned HDR exposure and display tone mapping.
    ///
    /// This is opt-in so existing applications retain byte-for-byte rendering
    /// policy. Pass [`ColorPostProcess::filmic`] for the recommended real-time
    /// 3D starting point.
    #[must_use]
    pub fn color_post_process(mut self, config: ColorPostProcess) -> Self {
        self.color_post_process = Some(config);
        self
    }

    /// Selects on-demand or continuous rendering.
    #[must_use]
    pub fn render_loop(mut self, render_loop: RenderLoop) -> Self {
        self.render_loop = render_loop;
        self
    }

    /// Attach a one-shot redraw deadline. Keep a clone of the timer to
    /// schedule or cancel a wake from an application callback. This is
    /// useful for delayed UI in [`RenderLoop::OnDemand`].
    #[must_use]
    pub fn redraw_timer(mut self, timer: RedrawTimer) -> Self {
        self.redraw_timer = Some(timer);
        self
    }

    /// Sets the initial cursor behaviour after the native window is created.
    ///
    /// This is normally paired with a 3D controller. Runtime changes remain
    /// available through [`WindowEventContext::set_cursor_control`] in either
    /// native-event callback.
    #[must_use]
    pub fn cursor_control(mut self, control: CursorControl) -> Self {
        self.cursor_control = control;
        self
    }

    /// Registers one callback that runs before each foundation render pass.
    #[must_use]
    pub fn on_frame(mut self, callback: impl FnMut(&mut FrameContext<'_>) + 'static) -> Self {
        self.on_frame = Some(Box::new(callback));
        self
    }

    /// Registers one native-event observer that runs before built-in handling.
    ///
    /// The callback receives the original [`WindowEvent`] by shared reference
    /// and a restricted [`WindowEventContext`]. It may buffer input such as
    /// `WinitUiAdapter::handle_window_event`, request a redraw,
    /// or request exit, but cannot access a mutable window, renderer, surface,
    /// or Winit event loop. If it requests exit, built-in processing for that
    /// event is skipped and the application exits after the callback returns.
    /// [`WindowEvent::CloseRequested`] exits by default, even if a redraw was
    /// requested. Call [`WindowEventContext::prevent_close`] to defer that
    /// close and redraw the window instead.
    #[must_use]
    pub fn on_window_event(
        mut self,
        callback: impl FnMut(&WindowEvent, &mut WindowEventContext) + 'static,
    ) -> Self {
        self.on_window_event = Some(Box::new(callback));
        self
    }

    /// Registers a low-level native device-event observer.
    ///
    /// Unlike [`Self::on_window_event`], this receives relative mouse motion
    /// while a cursor is locked, including motion that has no useful absolute
    /// client position. It is intended for cameras, raw input and similar
    /// game controls. The callback can request cursor changes, redraw or exit
    /// through the same restricted [`WindowEventContext`].
    #[must_use]
    pub fn on_device_event(
        mut self,
        callback: impl FnMut(&DeviceEvent, &mut WindowEventContext) + 'static,
    ) -> Self {
        self.on_device_event = Some(Box::new(callback));
        self
    }

    /// Registers one GPU callback that runs after the foundation clear pass.
    ///
    /// The callback receives the exclusive [`RenderFrame`] for the current
    /// presentation texture. It can record one or more WGPU passes through
    /// [`RenderFrame::with_surface_pass`]; the first custom pass normally uses
    /// [`yuyib_render::wgpu::LoadOp::Load`] to compose over the configured
    /// clear color. The renderer retains texture acquisition, submission and
    /// presentation, so a callback cannot accidentally present twice or retain
    /// a surface texture beyond this frame.
    ///
    /// `on_frame` is still invoked first and retains its lifecycle-only
    /// semantics. If it requests exit, no GPU frame is acquired and this
    /// callback does not run.
    #[must_use]
    pub fn on_render(
        mut self,
        callback: impl for<'frame> FnMut(&mut RenderFrame<'frame>) + 'static,
    ) -> Self {
        self.on_render = Some(Box::new(callback));
        self
    }

    /// Installs a declared render graph before the low-level render callback.
    ///
    /// The graph executes after the foundation clear and before `on_render` and
    /// native UI. Standard phases, dependencies, resource access and per-pass
    /// CPU recording time remain observable through the graph API.
    #[must_use]
    pub fn render_graph(mut self, graph: RenderGraph) -> Self {
        self.render_graph = Some(graph);
        self
    }

    /// Registers one optional `WebView2` child for the application's client area.
    ///
    /// Available with the `webview` feature. `builder` can be a prepared
    /// [`WebViewBuilder`] or [`ApplicationWebView`]. The host is created only
    /// during `resumed`, on the thread that created the native window. Its
    /// child bounds follow the complete client area through resize and DPI
    /// changes, and it hides while the parent is occluded.
    ///
    /// This does not relax `yuyib-webview` page, navigation, IPC, or script
    /// policies. The child is a native overlay rather than a GPU render layer,
    /// so it visually composes above `on_render` and optional retained UI.
    /// When configured through
    /// [`ApplicationWebView::with_event_queue`], bounded page events queued by
    /// a UI-thread callback wake the event loop automatically and are dispatched
    /// in FIFO order before the next redraw's GPU frame.
    #[cfg(feature = "webview")]
    #[must_use]
    pub fn webview(mut self, builder: impl Into<ApplicationWebView>) -> Self {
        self.webview = Some(builder.into());
        self
    }

    /// Registers optional retained native UI as the final foreground phase.
    ///
    /// Available with the `ui` Cargo feature. During each successfully
    /// acquired frame, `on_render` runs first and this UI pass runs second with
    /// the same exclusive [`RenderFrame`]. This explicit phase ordering avoids
    /// hidden window or renderer ownership while ensuring UI overlays game and
    /// application rendering.
    #[cfg(feature = "ui")]
    #[must_use]
    pub fn ui(mut self, ui: ApplicationUi) -> Self {
        self.ui = Some(Box::new(ui));
        self
    }

    /// Creates the window, initialises the GPU surface and enters the event loop.
    ///
    /// # Errors
    ///
    /// Returns [`ApplicationError`] if Winit, native window creation, WGPU
    /// initialisation, surface validation or surface lifetime fails.
    pub fn run(self) -> Result<(), ApplicationError> {
        let event_loop = EventLoop::new().map_err(ApplicationError::EventLoop)?;
        #[cfg(feature = "webview")]
        if let Some(webview) = &self.webview {
            webview.install_event_loop_proxy(event_loop.create_proxy());
        }
        let mut host = ApplicationHost::new(self);
        let event_loop_result = event_loop.run_app(&mut host);
        #[cfg(feature = "webview")]
        host.close_webview();
        event_loop_result.map_err(ApplicationError::EventLoop)?;
        host.failure.map_or(Ok(()), Err)
    }
}

impl Default for Application {
    fn default() -> Self {
        Self::new()
    }
}

/// Failure that prevents a high-level application from running correctly.
#[derive(Debug)]
#[non_exhaustive]
pub enum ApplicationError {
    /// A startup policy was rejected before the native event loop started.
    Configuration(Box<dyn Error + Send + Sync>),
    /// Winit failed to initialise or drive the native event loop.
    EventLoop(EventLoopError),
    /// The native window could not be created.
    Window(OsError),
    /// The GPU surface, adapter or device could not be initialised.
    Renderer(RendererInitError),
    /// WGPU rejected the active surface configuration.
    SurfaceValidation(SurfaceValidationError),
    /// A requested cursor grab or release was rejected by the platform.
    CursorControl(CursorControlError),
    /// A declared render-graph pass failed while recording the frame.
    RenderGraph(RenderGraphExecutionError),
    /// Ordered view extraction or drawing failed.
    Views(ViewError),
    /// The WGPU surface was lost; automatic device recovery is not available yet.
    SurfaceLost,
    /// Optional `WebView2` child creation, resize, or visibility update failed.
    #[cfg(feature = "webview")]
    WebView(ApplicationWebViewError),
    /// Optional retained native UI failed during layout, upload, or recording.
    #[cfg(feature = "ui")]
    Ui(ApplicationUiError),
    /// Application-specific simulation or drawing in a custom UI layer failed.
    #[cfg(feature = "ui")]
    UiLayer(Box<dyn Error + Send + Sync>),
}

impl fmt::Display for ApplicationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Configuration(error) => {
                write!(formatter, "invalid application configuration: {error}")
            }
            Self::EventLoop(error) => write!(formatter, "native event-loop failure: {error}"),
            Self::Window(error) => write!(formatter, "native window creation failed: {error}"),
            Self::Renderer(error) => write!(formatter, "renderer initialisation failed: {error}"),
            Self::SurfaceValidation(error) => {
                write!(formatter, "surface validation failed: {error}")
            }
            Self::CursorControl(error) => write!(formatter, "cursor control failed: {error}"),
            Self::RenderGraph(error) => write!(formatter, "render graph failed: {error}"),
            Self::Views(error) => write!(formatter, "view composition failed: {error}"),
            Self::SurfaceLost => formatter.write_str("GPU surface was lost"),
            #[cfg(feature = "webview")]
            Self::WebView(error) => write!(formatter, "WebView lifecycle failed: {error}"),
            #[cfg(feature = "ui")]
            Self::Ui(error) => write!(formatter, "native UI lifecycle failed: {error}"),
            #[cfg(feature = "ui")]
            Self::UiLayer(error) => write!(formatter, "custom UI layer failed: {error}"),
        }
    }
}

impl Error for ApplicationError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Configuration(error) => Some(error.as_ref()),
            Self::EventLoop(error) => Some(error),
            Self::Window(error) => Some(error),
            Self::Renderer(error) => Some(error),
            Self::SurfaceValidation(error) => Some(error),
            Self::CursorControl(error) => Some(error),
            Self::RenderGraph(error) => Some(error),
            Self::Views(error) => Some(error),
            Self::SurfaceLost => None,
            #[cfg(feature = "webview")]
            Self::WebView(error) => Some(error),
            #[cfg(feature = "ui")]
            Self::Ui(error) => Some(error),
            #[cfg(feature = "ui")]
            Self::UiLayer(error) => Some(error.as_ref()),
        }
    }
}

struct ApplicationHost {
    application: Application,
    runtime: Runtime,
    redraw: redraw::RedrawSchedule,
    scale_factor: Option<f64>,
    // Declared before `window` so unexpected host drop tears down WebView2 first.
    #[cfg(feature = "webview")]
    webview: Option<LiveApplicationWebView>,
    window: Option<Window>,
    renderer: Option<Renderer>,
    failure: Option<ApplicationError>,
}

impl ApplicationHost {
    fn new(application: Application) -> Self {
        Self {
            redraw: redraw::RedrawSchedule::new(application.render_loop),
            application,
            runtime: Runtime::new(),
            scale_factor: None,
            #[cfg(feature = "webview")]
            webview: None,
            window: None,
            renderer: None,
            failure: None,
        }
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: ApplicationError) {
        #[cfg(feature = "webview")]
        {
            self.close_webview();
        }
        self.failure = Some(error);
        event_loop.exit();
    }

    #[cfg(feature = "webview")]
    fn close_webview(&mut self) {
        if let Some(webview) = self.webview.take() {
            webview.close_events();
        }
        if let Some(configuration) = &self.application.webview {
            configuration.close_events();
        }
    }

    fn dispatch_window_event_hook(&mut self, event: &WindowEvent) -> WindowEventContext {
        if let WindowEvent::ScaleFactorChanged { scale_factor, .. } = event {
            self.scale_factor = Some(*scale_factor);
        }
        let mut context = WindowEventContext {
            scale_factor: self.scale_factor,
            ..Default::default()
        };
        if let Some(callback) = &mut self.application.on_window_event {
            callback(event, &mut context);
        }
        context
    }

    fn dispatch_device_event_hook(&mut self, event: &DeviceEvent) -> WindowEventContext {
        let mut context = WindowEventContext {
            scale_factor: self.scale_factor,
            ..Default::default()
        };
        if let Some(callback) = &mut self.application.on_device_event {
            callback(event, &mut context);
        }
        context
    }

    fn apply_title(&mut self, context: &mut WindowEventContext) {
        if let Some(title) = context.title.take()
            && self.application.window.title != title
        {
            if let Some(window) = &self.window {
                window.raw().set_title(&title);
            }
            self.application.window.title = title;
        }
    }

    fn apply_window_requests(
        &mut self,
        event_loop: &ActiveEventLoop,
        context: &mut WindowEventContext,
    ) -> bool {
        self.apply_title(context);
        self.apply_cursor_control(event_loop, context.requested_cursor_control())
    }

    fn apply_cursor_control(
        &mut self,
        event_loop: &ActiveEventLoop,
        control: Option<CursorControl>,
    ) -> bool {
        let Some(control) = control else {
            return true;
        };
        // Runtime requests are desired state, not one-shot native calls. The
        // OS may drop an active grab while the window is inactive, so the
        // latest request must remain available for focus restoration.
        self.application.cursor_control = control;
        let Some(window) = &self.window else {
            return true;
        };
        if let Err(error) = window.set_cursor_control(control) {
            self.fail(event_loop, ApplicationError::CursorControl(error));
            return false;
        }
        true
    }
}

fn cursor_control_to_restore_on_focus_gain(
    event: &WindowEvent,
    requested: Option<CursorControl>,
    desired: CursorControl,
) -> Option<CursorControl> {
    (matches!(event, WindowEvent::Focused(true)) && requested.is_none()).then_some(desired)
}

impl ApplicationHost {
    fn can_schedule(&self, exiting: bool) -> bool {
        !exiting && self.failure.is_none()
    }

    fn next_wake(&mut self, now: std::time::Instant, exiting: bool) -> Option<(ControlFlow, bool)> {
        if !self.can_schedule(exiting) {
            return None;
        }
        let wake = self
            .application
            .redraw_timer
            .as_ref()
            .map_or((ControlFlow::Wait, false), |timer| timer.prepare_wait(now));
        #[cfg(feature = "ui")]
        let wake = match &mut self.application.ui {
            Some(layer) if self.window.is_some() => layer.poll_input(now).schedule(now, wake),
            _ => wake,
        };
        Some(self.redraw.schedule(now, wake))
    }

    // A retry only needs a new surface texture. Advance the lifecycle once
    // per logical frame, including when a fresh input supersedes a retry.
    fn prepare_frame(
        &mut self,
        prepared: Option<std::time::Duration>,
    ) -> (std::time::Duration, Option<CursorControl>) {
        if let Some(delta) = prepared {
            return (delta, None);
        }
        let frame = self.runtime.begin_frame();
        let mut cursor_control = None;
        if let Some(callback) = &mut self.application.on_frame {
            callback(&mut FrameContext {
                frame,
                runtime: &mut self.runtime,
                cursor_control: &mut cursor_control,
            });
        }
        (frame.delta, cursor_control)
    }

    fn resume_with(
        &mut self,
        event_loop: &ActiveEventLoop,
        create: fn(&ActiveEventLoop, &WindowConfig) -> Result<Window, OsError>,
    ) {
        if !self.can_schedule(event_loop.exiting()) {
            return;
        }
        if let Some(window) = &self.window {
            // Resume can precede the restore resize event. The retained
            // renderer must see a drawable extent before the next redraw.
            if let Some(renderer) = &mut self.renderer
                && renderer.state() == yuyib_render::RendererState::Minimized
            {
                let size = window.physical_size();
                if size.width != 0 && size.height != 0 {
                    renderer.resize(size.width, size.height);
                    self.redraw.set_minimized(false);
                    if self.redraw.drawable() {
                        window.request_redraw();
                    }
                }
            }
            return;
        }
        let window = match create(event_loop, &self.application.window) {
            Ok(window) => window,
            Err(error) => {
                self.fail(event_loop, ApplicationError::Window(error));
                return;
            }
        };
        let mut renderer =
            match Renderer::new_with_options(&window, self.application.renderer_options) {
                Ok(renderer) => renderer,
                Err(error) => {
                    self.fail(event_loop, ApplicationError::Renderer(error));
                    return;
                }
            };
        renderer.set_color_post_process(self.application.color_post_process);

        if let Err(error) = window.set_cursor_control(self.application.cursor_control) {
            self.fail(event_loop, ApplicationError::CursorControl(error));
            return;
        }

        #[cfg(feature = "webview")]
        let webview = match self.application.webview.take() {
            Some(configuration) => match configuration.build(&window) {
                Ok(webview) => Some(webview),
                Err(error) => {
                    self.fail(event_loop, ApplicationError::WebView(error));
                    return;
                }
            },
            None => None,
        };

        #[cfg(feature = "ui")]
        if let Some(ui) = self.application.retained_ui_mut()
            && let Err(error) = ui.initialize(&renderer, window.raw().scale_factor())
        {
            self.fail(event_loop, ApplicationError::Ui(error));
            return;
        }

        self.redraw
            .set_minimized(renderer.state() == yuyib_render::RendererState::Minimized);
        if self.redraw.drawable() {
            window.request_redraw();
        }
        #[cfg(feature = "webview")]
        {
            self.webview = webview;
        }
        self.scale_factor = Some(window.raw().scale_factor());
        self.window = Some(window);
        self.renderer = Some(renderer);
    }
}

impl ApplicationHandler for ApplicationHost {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        self.resume_with(event_loop, Window::create);
    }

    #[allow(clippy::too_many_lines)] // Event lifecycle branches remain adjacent for ordering review.
    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _window_id: WindowId,
        event: WindowEvent,
    ) {
        if !self.can_schedule(event_loop.exiting()) {
            return;
        }
        let paint = matches!(event, WindowEvent::RedrawRequested) && self.redraw.drawable();
        let prepared = if paint {
            self.redraw.begin(
                std::time::Instant::now(),
                self.application.redraw_timer.as_ref(),
            )
        } else {
            None
        };
        let mut context = self.dispatch_window_event_hook(&event);
        if !self.apply_window_requests(event_loop, &mut context) {
            return;
        }
        // The initial grab is requested immediately after window creation,
        // before Windows necessarily grants focus. Windows also releases
        // ClipCursor when activation is lost. Reapplying the remembered
        // desired state on focus gain closes both gaps. An explicit request
        // from the event callback already applied the correct state above.
        if let Some(control) = cursor_control_to_restore_on_focus_gain(
            &event,
            context.requested_cursor_control(),
            self.application.cursor_control,
        ) && !self.apply_cursor_control(event_loop, Some(control))
        {
            return;
        }
        #[cfg(feature = "ui")]
        if !context.exit_requested()
            && let Some(ui) = &mut self.application.ui
            && ui.window_event(&event)
        {
            context.request_redraw();
        }
        context.resolve_close(&event);
        if context.exit_requested() {
            #[cfg(feature = "webview")]
            self.close_webview();
            event_loop.exit();
            return;
        }
        let mut restored = false;
        match event {
            WindowEvent::Resized(size) => {
                #[cfg(feature = "webview")]
                {
                    let webview_result = self.webview.as_ref().map(|webview| {
                        webview.resize(
                            size,
                            self.window
                                .as_ref()
                                .map_or(1.0, |window| window.raw().scale_factor()),
                        )
                    });
                    if let Some(Err(error)) = webview_result {
                        self.fail(event_loop, ApplicationError::WebView(error));
                        return;
                    }
                }
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(size.width, size.height);
                }
                restored = self
                    .redraw
                    .set_minimized(size.width == 0 || size.height == 0);
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => {
                #[cfg(not(feature = "webview"))]
                let _ = scale_factor;
                #[cfg(feature = "webview")]
                {
                    let webview_result =
                        self.webview
                            .as_ref()
                            .zip(self.window.as_ref())
                            .map(|(webview, window)| {
                                webview.resize(window.physical_size(), scale_factor)
                            });
                    if let Some(Err(error)) = webview_result {
                        self.fail(event_loop, ApplicationError::WebView(error));
                        return;
                    }
                }
            }
            WindowEvent::Occluded(occluded) => {
                restored = self.redraw.set_occluded(occluded);
                #[cfg(feature = "webview")]
                {
                    let webview_result = self
                        .webview
                        .as_ref()
                        .map(|webview| webview.set_occluded(occluded));
                    if let Some(Err(error)) = webview_result {
                        self.fail(event_loop, ApplicationError::WebView(error));
                        return;
                    }
                }
            }
            WindowEvent::RedrawRequested if paint => {
                let (ui_elapsed, frame_cursor_control) = self.prepare_frame(prepared);
                if !self.apply_cursor_control(event_loop, frame_cursor_control) {
                    return;
                }
                if self.runtime.exit_requested() {
                    #[cfg(feature = "webview")]
                    self.close_webview();
                    event_loop.exit();
                    return;
                }
                #[cfg(feature = "webview")]
                {
                    let webview_result = self
                        .webview
                        .as_ref()
                        .map(LiveApplicationWebView::flush_events);
                    if let Some(Err(error)) = webview_result {
                        self.fail(event_loop, ApplicationError::WebView(error));
                        return;
                    }
                }
                let Some(renderer) = &mut self.renderer else {
                    return;
                };
                let render_graph = &mut self.application.render_graph;
                let views = &mut self.application.views;
                let mut view_error = None;
                let on_render = &mut self.application.on_render;
                let mut render_graph_error = None;
                #[cfg(feature = "ui")]
                let ui = &mut self.application.ui;
                #[cfg(feature = "ui")]
                let mut ui_error = None;
                let render_result = renderer.render_frame(self.application.clear_color, |frame| {
                    #[cfg(feature = "ui")]
                    if let Some(ui) = ui {
                        let [width, height] = frame.surface_size();
                        match ui.update_ui(UiSize::new(width, height), ui_elapsed) {
                            Ok(true) => context.request_redraw(),
                            Ok(false) => {}
                            Err(error) => {
                                ui_error = Some(error);
                                return;
                            }
                        }
                    }
                    if let Some(stack) = views
                        && let Err(error) = stack.prepare(frame.viewport())
                    {
                        view_error = Some(error);
                        return;
                    }
                    if let Some(graph) = render_graph {
                        match graph.execute(frame) {
                            Ok(execution) => {
                                if std::env::var_os("YUYIB_RENDER_GRAPH_TIMINGS").is_some() {
                                    for timing in &execution.timings {
                                        eprintln!(
                                            "yuyib render-graph: phase={:?} label={} cpu_us={}",
                                            timing.phase,
                                            timing.label,
                                            timing.cpu_duration.as_micros()
                                        );
                                    }
                                }
                            }
                            Err(error) => {
                                render_graph_error = Some(error);
                                return;
                            }
                        }
                    }
                    if let Some(stack) = views {
                        match stack.draw(frame) {
                            Ok(true) => context.request_redraw(),
                            Ok(false) => {}
                            Err(error) => {
                                view_error = Some(error);
                                return;
                            }
                        }
                    }
                    if let Some(callback) = on_render {
                        callback(frame);
                    }
                    #[cfg(feature = "ui")]
                    if let Some(ui) = ui
                        && let Err(error) = ui.draw_ui(frame)
                    {
                        ui_error = Some(error);
                    }
                });
                if let Some(error) = view_error {
                    self.fail(event_loop, ApplicationError::Views(error));
                    return;
                }
                if let Some(error) = render_graph_error {
                    self.fail(event_loop, ApplicationError::RenderGraph(error));
                    return;
                }
                #[cfg(feature = "ui")]
                if let Some(error) = ui_error {
                    self.fail(event_loop, error);
                    return;
                }
                match render_result {
                    Ok(RenderStatus::SurfaceLost) => {
                        self.fail(event_loop, ApplicationError::SurfaceLost);
                    }
                    Ok(status) => {
                        if self.redraw.finish(
                            status,
                            std::time::Instant::now(),
                            ui_elapsed,
                            context.redraw_requested(),
                        ) && let Some(window) = &self.window
                        {
                            window.request_redraw();
                        }
                    }
                    Err(error) => self.fail(event_loop, ApplicationError::SurfaceValidation(error)),
                }
                return;
            }
            _ => {}
        }
        if ((context.redraw_requested() && self.redraw.request()) || restored)
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }

    fn device_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if !self.can_schedule(event_loop.exiting()) {
            return;
        }
        let mut context = self.dispatch_device_event_hook(&event);
        if !self.apply_window_requests(event_loop, &mut context) {
            return;
        }
        if context.exit_requested() {
            #[cfg(feature = "webview")]
            self.close_webview();
            event_loop.exit();
            return;
        }
        if context.redraw_requested()
            && self.redraw.request()
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let Some((mode, due)) = self.next_wake(std::time::Instant::now(), event_loop.exiting())
        else {
            return;
        };
        event_loop.set_control_flow(mode);
        if due && let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, (): ()) {
        if self.can_schedule(event_loop.exiting())
            && self.redraw.request()
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "ui-text")]
    use super::NativeUiTextConfig;
    use super::{Application, ApplicationHost, CursorControl, RenderLoop};
    #[cfg(feature = "ui")]
    use super::{ApplicationUi, UiVisualStyle, pause_overlay_tree};
    #[cfg(feature = "webview")]
    use super::{
        ApplicationWebView, ApplicationWebViewCommandError, ApplicationWebViewError,
        ApplicationWebViewEventQueue, ApplicationWebViewQueueConfigError, webview_client_bounds,
    };
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    #[cfg(feature = "ui")]
    use std::{cell::RefCell, rc::Rc};
    #[cfg(feature = "ui")]
    use yuyib_input::{UiDpiPolicy, WinitUiAdapter, WinitUiUpdate};
    #[cfg(feature = "webview")]
    use yuyib_platform::winit::dpi::PhysicalSize;
    use yuyib_platform::winit::event::{DeviceEvent, WindowEvent};
    #[cfg(feature = "ui")]
    use yuyib_platform::winit::{
        event::ElementState,
        keyboard::{KeyCode, PhysicalKey},
    };
    #[cfg(feature = "ui-text")]
    use yuyib_ui::{
        Color as UiColor, ColorToken, Dimension, Insets, LayoutConstraints, UiInputState, UiTree,
        WidgetStyle, layout_with_input_state,
    };
    #[cfg(feature = "ui")]
    use yuyib_ui::{LayoutKind, Size, UiAction, UiBuilder, Widget, WidgetId};
    #[cfg(feature = "ui-text")]
    use yuyib_ui_text::FontSource;
    #[cfg(feature = "ui-text")]
    use yuyib_ui_text_render::TextClipRect;
    #[cfg(feature = "webview")]
    use yuyib_webview::{BridgeLimits, EndpointName, PageEvent, PageSessionId, WebViewBuilder};

    #[test]
    fn application_defaults_to_an_on_demand_render_loop() {
        let application = Application::new();
        assert_eq!(
            application.renderer_options,
            yuyib_render::RendererOptions::default()
        );
        assert_eq!(application.render_loop, RenderLoop::OnDemand);
        assert_eq!(application.color_post_process, None);
    }

    #[test]
    fn application_retains_the_requested_presentation_format() {
        let options = yuyib_render::RendererOptions {
            surface_format: yuyib_render::SurfaceColorFormat::Unorm8,
            ..Default::default()
        };
        assert_eq!(
            Application::new()
                .renderer_options(options)
                .renderer_options,
            options
        );
    }

    #[test]
    fn application_accepts_opt_in_filmic_post_processing() {
        let config = yuyib_render::ColorPostProcess::filmic();
        let application = Application::new().color_post_process(config);

        assert_eq!(application.color_post_process, Some(config));
    }

    #[test]
    fn application_accepts_a_render_callback_for_each_render_frame_lifetime() {
        let application = Application::new().on_render(|frame| {
            let _surface_size = frame.surface_size();
        });

        assert!(application.on_render.is_some());
    }

    #[test]
    fn frame_context_can_request_cursor_control_after_async_state_change() {
        let mut runtime = yuyib_core::Runtime::new();
        let frame = runtime.begin_frame();
        let mut cursor_control = None;
        let mut context = super::FrameContext {
            frame,
            runtime: &mut runtime,
            cursor_control: &mut cursor_control,
        };

        context.set_cursor_control(CursorControl::LockedHidden);

        assert_eq!(cursor_control, Some(CursorControl::LockedHidden));
    }

    #[test]
    fn title_requests_persist_without_a_window_and_reject_control_characters() {
        let app = Application::new().on_window_event(|_, ctx| {
            assert!(ctx.set_title("First"));
            assert!(ctx.set_title("Этаж 2"));
            assert!(!ctx.set_title("Other\0title"));
            assert!(!ctx.set_title("Other\ntitle"));
        });
        let mut host = ApplicationHost::new(app);
        let mut ctx = host.dispatch_window_event_hook(&WindowEvent::RedrawRequested);
        assert_eq!(ctx.title.as_deref(), Some("Этаж 2"));
        host.apply_title(&mut ctx);
        assert!(ctx.title.is_none());
        assert_eq!(host.application.window.title, "Этаж 2");
        assert!(!ctx.redraw_requested());
        let mut device = super::WindowEventContext::default();
        assert!(device.set_title(""));
        host.apply_title(&mut device);
        assert_eq!(host.application.window.title, "");
    }

    #[test]
    fn prevent_close_requests_one_frame_and_expires_before_the_next_close() {
        let mut dirty = true;
        let app = Application::new().on_window_event(move |_, context| {
            if dirty {
                dirty = false;
                context.prevent_close();
            }
        });
        let mut host = ApplicationHost::new(app);
        let close = WindowEvent::CloseRequested;
        let mut first = host.dispatch_window_event_hook(&close);
        first.resolve_close(&close);
        assert!(!first.exit_requested());
        assert!(first.redraw_requested());

        let mut second = host.dispatch_window_event_hook(&close);
        second.resolve_close(&close);
        assert!(second.exit_requested());
        assert!(!second.redraw_requested());
    }

    #[test]
    fn prevent_close_ignores_other_events_and_redraw_alone_does_not_veto_close() {
        let app = Application::new()
            .on_window_event(|event, context| match event {
                WindowEvent::CloseRequested => context.request_redraw(),
                _ => context.prevent_close(),
            })
            .on_device_event(|_, context| context.prevent_close());
        let mut host = ApplicationHost::new(app);
        let paint = WindowEvent::RedrawRequested;
        let mut context = host.dispatch_window_event_hook(&paint);
        context.resolve_close(&paint);
        assert!(!context.exit_requested());
        assert!(!context.redraw_requested());
        let device = host.dispatch_device_event_hook(&DeviceEvent::Added);
        assert!(!device.exit_requested());
        assert!(!device.redraw_requested());

        let close = WindowEvent::CloseRequested;
        let mut context = host.dispatch_window_event_hook(&close);
        context.resolve_close(&close);
        assert!(context.exit_requested());
    }

    #[test]
    fn prevent_close_never_overrides_an_explicit_exit() {
        for exit_first in [false, true] {
            let app = Application::new().on_window_event(move |_, context| {
                if exit_first {
                    context.request_exit();
                    context.prevent_close();
                } else {
                    context.prevent_close();
                    context.request_exit();
                }
            });
            let mut host = ApplicationHost::new(app);
            let close = WindowEvent::CloseRequested;
            let mut context = host.dispatch_window_event_hook(&close);
            context.resolve_close(&close);
            assert!(context.exit_requested());
            assert!(!context.redraw_requested());
        }
    }

    #[test]
    fn window_event_hook_observes_event_and_returns_explicit_requests() {
        let calls = Arc::new(AtomicUsize::new(0));
        let callback_calls = Arc::clone(&calls);
        let application = Application::new().on_window_event(move |event, context| {
            assert!(matches!(event, WindowEvent::RedrawRequested));
            callback_calls.fetch_add(1, Ordering::Relaxed);
            context.request_redraw();
        });
        let mut host = ApplicationHost::new(application);

        assert!(
            super::WindowEventContext::default()
                .scale_factor()
                .is_none()
        );
        host.scale_factor = Some(1.5);
        let context = host.dispatch_window_event_hook(&WindowEvent::RedrawRequested);
        assert_eq!(context.scale_factor(), Some(1.5));
        assert_eq!(
            host.dispatch_device_event_hook(&DeviceEvent::Added)
                .scale_factor(),
            Some(1.5)
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
        assert!(!context.exit_requested());
        assert!(context.redraw_requested());
    }

    #[test]
    fn device_event_hook_can_request_cursor_control() {
        let application = Application::new()
            .cursor_control(CursorControl::LockedHidden)
            .on_device_event(|event, context| {
                assert!(matches!(event, DeviceEvent::Added));
                context.set_cursor_control(CursorControl::Released);
            });
        let mut host = ApplicationHost::new(application);

        let context = host.dispatch_device_event_hook(&DeviceEvent::Added);
        assert_eq!(
            context.requested_cursor_control(),
            Some(CursorControl::Released)
        );
        assert_eq!(host.application.cursor_control, CursorControl::LockedHidden);
    }

    #[test]
    fn focus_gain_restores_desired_cursor_control_without_overriding_a_callback() {
        assert_eq!(
            super::cursor_control_to_restore_on_focus_gain(
                &WindowEvent::Focused(true),
                None,
                CursorControl::LockedHidden,
            ),
            Some(CursorControl::LockedHidden)
        );
        assert_eq!(
            super::cursor_control_to_restore_on_focus_gain(
                &WindowEvent::Focused(true),
                Some(CursorControl::Released),
                CursorControl::LockedHidden,
            ),
            None
        );
        assert_eq!(
            super::cursor_control_to_restore_on_focus_gain(
                &WindowEvent::Focused(false),
                None,
                CursorControl::LockedHidden,
            ),
            None
        );
    }

    #[cfg(feature = "webview")]
    #[test]
    fn webview_configuration_uses_full_client_bounds_and_validates_scale() {
        let bounds =
            webview_client_bounds(PhysicalSize::new(800, 450), 2.0).expect("valid client bounds");
        assert!((bounds.x() - 0.0).abs() < f64::EPSILON);
        assert!((bounds.y() - 0.0).abs() < f64::EPSILON);
        assert!((bounds.width() - 400.0).abs() < f64::EPSILON);
        assert!((bounds.height() - 225.0).abs() < f64::EPSILON);
        assert!(matches!(
            webview_client_bounds(PhysicalSize::new(800, 450), f64::NAN),
            Err(ApplicationWebViewError::InvalidScaleFactor(scale_factor)) if scale_factor.is_nan()
        ));

        let configuration = ApplicationWebView::new(WebViewBuilder::new()).with_visible(false);
        assert!(!configuration.visible);
        let application = Application::new().webview(configuration);
        assert!(application.webview.is_some());
    }

    #[cfg(feature = "webview")]
    fn page_session(value: &str) -> PageSessionId {
        PageSessionId::parse(value).expect("test session must be valid")
    }

    #[cfg(feature = "webview")]
    fn page_event(session: PageSessionId, event: &str) -> PageEvent {
        let limits = BridgeLimits::default();
        PageEvent::from_typed(
            limits.protocol_version(),
            session,
            EndpointName::parse(event).expect("test event name must be valid"),
            event,
            limits,
        )
        .expect("test event must be valid")
    }

    #[cfg(feature = "webview")]
    #[test]
    fn webview_event_queue_reports_lifecycle_states_without_native_host() {
        let queue = ApplicationWebViewEventQueue::new(2);
        let session = page_session("1234567890abcdef1234567890abcdef");

        assert_eq!(
            queue.page_session(),
            Err(ApplicationWebViewCommandError::NotReady)
        );
        assert_eq!(
            queue.enqueue(page_event(session, "demo.pending")),
            Err(ApplicationWebViewCommandError::NotReady)
        );

        queue.ready(session);
        assert_eq!(queue.page_session(), Ok(session));

        queue.close();
        assert_eq!(
            queue.page_session(),
            Err(ApplicationWebViewCommandError::Closed)
        );
        assert_eq!(
            queue.enqueue(page_event(session, "demo.closed")),
            Err(ApplicationWebViewCommandError::Closed)
        );

        let no_bridge = ApplicationWebViewEventQueue::new(1);
        no_bridge.no_local_bridge();
        assert_eq!(
            no_bridge.page_session(),
            Err(ApplicationWebViewCommandError::NoLocalBridge)
        );
        assert_eq!(
            no_bridge.enqueue(page_event(session, "demo.no_bridge")),
            Err(ApplicationWebViewCommandError::NoLocalBridge)
        );
    }

    #[cfg(feature = "webview")]
    #[test]
    fn webview_event_queue_preserves_fifo_and_rejects_stale_or_full_commands() {
        let queue = ApplicationWebViewEventQueue::new(2);
        let session = page_session("1234567890abcdef1234567890abcdef");
        let stale = page_session("1234567890abcdef1234567890abcdee");
        let first = page_event(session, "demo.first");
        let second = page_event(session, "demo.second");
        queue.ready(session);

        assert_eq!(
            queue.enqueue(page_event(stale, "demo.stale")),
            Err(ApplicationWebViewCommandError::StaleSession {
                expected: session,
                actual: stale,
            })
        );
        queue.enqueue(first.clone()).expect("first event must fit");
        queue
            .enqueue(second.clone())
            .expect("second event must fit");
        assert_eq!(
            queue.enqueue(page_event(session, "demo.full")),
            Err(ApplicationWebViewCommandError::Full { capacity: 2 })
        );
        assert_eq!(queue.dequeue(), Some(first));
        assert_eq!(queue.dequeue(), Some(second));
        assert_eq!(queue.dequeue(), None);
    }

    #[cfg(feature = "webview")]
    #[test]
    fn webview_event_queue_configuration_rejects_invalid_capacity_and_duplicates() {
        assert!(matches!(
            ApplicationWebView::new(WebViewBuilder::new()).with_event_queue(0),
            Err(ApplicationWebViewQueueConfigError::ZeroCapacity)
        ));

        let (configuration, _) = ApplicationWebView::new(WebViewBuilder::new())
            .with_event_queue(1)
            .expect("positive event queue capacity must be accepted");
        assert!(matches!(
            configuration.with_event_queue(1),
            Err(ApplicationWebViewQueueConfigError::AlreadyConfigured)
        ));
    }

    #[cfg(feature = "ui")]
    #[test]
    fn optional_ui_caches_layout_and_can_be_registered() {
        let tree = UiBuilder::new(WidgetId::from_key("application-root"), LayoutKind::Column)
            .build()
            .expect("test tree must be valid");
        let mut ui = ApplicationUi::new(tree);

        let first_layout = std::ptr::from_ref(
            ui.layout_for(Size::new(640, 360))
                .expect("layout must be valid"),
        );
        let second_layout = std::ptr::from_ref(
            ui.layout_for(Size::new(640, 360))
                .expect("cached layout must be valid"),
        );
        assert_eq!(first_layout, second_layout);
        assert!(ui.cached_layout().is_some());

        let application = Application::new().ui(ui);
        assert!(application.ui.is_some());
    }

    #[cfg(feature = "ui")]
    #[test]
    fn optional_ui_active_flag_gates_is_active() {
        use std::cell::Cell;

        let tree = pause_overlay_tree("Paused", "Esc").expect("pause tree");
        let active = Rc::new(Cell::new(false));
        let ui = ApplicationUi::new(tree).with_active_flag(Rc::clone(&active));
        assert!(!ui.is_active());
        active.set(true);
        assert!(ui.is_active());
    }

    #[cfg(feature = "ui")]
    #[test]
    fn application_ui_visual_style_escape_and_extract() {
        let tree = pause_overlay_tree("Paused", "Esc").expect("pause tree");
        let style = UiVisualStyle::default().with_focus_outline(None);
        let mut ui = ApplicationUi::new(tree).with_visual_style(style);
        assert_eq!(ui.visual_style(), style);
        let list = ui.extract_draw_list(Size::new(640, 360)).expect("extract");
        assert!(!list.is_empty());
    }

    #[cfg(feature = "ui")]
    #[test]
    fn application_ui_extracts_image_quads() {
        use yuyib_ui::UiImageId;

        let icon = UiImageId::new(42);
        let tree = UiBuilder::new(WidgetId::from_key("root"), LayoutKind::Row)
            .child(Widget::image(WidgetId::from_key("icon"), icon))
            .build()
            .expect("tree");
        let mut ui = ApplicationUi::new(tree);
        let list = ui
            .extract_image_draw_list(Size::new(100, 40))
            .expect("images");
        assert_eq!(list.quads().len(), 1);
        assert_eq!(list.quads()[0].image, icon);
        assert_eq!(list.quads()[0].bounds.size, Size::new(24, 24));
    }

    #[cfg(feature = "ui")]
    #[test]
    fn dialogue_overlay_tree_and_replace_tree() {
        use super::{DialogueOverlayContent, dialogue_overlay_tree};

        let content = DialogueOverlayContent::line("Hello")
            .with_speaker("NPC")
            .with_choices(vec![("dlg-choice:yes".into(), "Yes".into())]);
        let tree = dialogue_overlay_tree(&content).expect("dialogue tree");
        let mut ui = ApplicationUi::new(tree);
        assert!(!ui.tree().root().children().is_empty());
        let next = dialogue_overlay_tree(&DialogueOverlayContent::line("Bye")).expect("next");
        ui.replace_tree(next);
        assert!(ui.cached_layout().is_none());
    }

    #[cfg(feature = "ui")]
    #[test]
    fn optional_ui_emits_buffered_input_before_render_and_clears_on_focus_loss() {
        let button = WidgetId::from_key("action");
        let tree = UiBuilder::new(WidgetId::from_key("input-root"), LayoutKind::Column)
            .child(Widget::button(button, "Action"))
            .build()
            .expect("test tree must be valid");
        let received = Rc::new(RefCell::new(Vec::new()));
        let callback_received = Rc::clone(&received);
        let adapter = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).expect("valid DPI policy");
        let mut ui = ApplicationUi::new(tree).with_winit_input(adapter, move |response| {
            callback_received
                .borrow_mut()
                .extend_from_slice(response.actions());
        });

        let input = ui.input.as_mut().expect("registered input");
        assert_eq!(
            input
                .adapter
                .handle_key_code(PhysicalKey::Code(KeyCode::Tab), ElementState::Pressed),
            WinitUiUpdate::Buffered
        );
        ui.update_input(Size::new(320, 180), std::time::Duration::ZERO)
            .expect("input frame must succeed");
        assert_eq!(received.borrow().as_slice(), &[UiAction::Focused(button)]);
        assert_eq!(
            ui.input.as_ref().expect("registered input").state.focused(),
            Some(button)
        );

        assert!(ui.handle_window_event(&WindowEvent::Focused(false)));
        ui.update_input(Size::new(320, 180), std::time::Duration::ZERO)
            .expect("focus-loss frame must succeed");
        assert_eq!(
            ui.input.as_ref().expect("registered input").state.focused(),
            None
        );
    }

    #[cfg(feature = "ui-text")]
    fn scroll_text_tree() -> UiTree {
        UiBuilder::new(WidgetId::from_key("root"), LayoutKind::Column)
            .child(
                Widget::label(WidgetId::from_key("outside"), "outside")
                    .with_constraints(LayoutConstraints::auto().with_height(Dimension::Points(20))),
            )
            .child(
                Widget::scroll_view(WidgetId::from_key("scroll"))
                    .with_constraints(
                        LayoutConstraints::auto()
                            .with_width(Dimension::Points(100))
                            .with_height(Dimension::Points(40)),
                    )
                    .with_children(vec![
                        Widget::container(WidgetId::from_key("content"), LayoutKind::Column)
                            .with_constraints(
                                LayoutConstraints::auto().with_height(Dimension::Points(120)),
                            )
                            .with_children(vec![
                                Widget::label(WidgetId::from_key("inside"), "inside")
                                    .with_constraints(
                                        LayoutConstraints::auto()
                                            .with_height(Dimension::Points(32)),
                                    ),
                            ]),
                    ]),
            )
            .build()
            .expect("scroll text tree")
    }

    #[cfg(feature = "ui-text")]
    #[test]
    fn scroll_view_text_clip_matches_viewport_and_skips_siblings() {
        let tree = scroll_text_tree();
        let layout = layout_with_input_state(&tree, Size::new(100, 100), &UiInputState::default())
            .expect("layout");
        let scroll = layout
            .bounds(WidgetId::from_key("scroll"))
            .expect("scroll bounds");
        assert_eq!(
            super::text_clip_rect(
                &layout,
                WidgetId::from_key("inside"),
                super::UiScale::default()
            )
            .unwrap(),
            Some(TextClipRect::new(
                scroll.origin.x,
                scroll.origin.y,
                scroll.size.width,
                scroll.size.height,
            ))
        );
        assert_eq!(
            super::text_clip_rect(
                &layout,
                WidgetId::from_key("outside"),
                super::UiScale::default()
            )
            .unwrap(),
            None
        );
    }

    #[cfg(feature = "ui-text")]
    #[test]
    fn nested_scroll_text_clip_intersects_parent_and_child_viewports() {
        let tree = UiBuilder::new(WidgetId::from_key("root"), LayoutKind::Column)
            .child(
                Widget::scroll_view(WidgetId::from_key("outer"))
                    .with_constraints(
                        LayoutConstraints::auto()
                            .with_width(Dimension::Points(100))
                            .with_height(Dimension::Points(60)),
                    )
                    .with_children(vec![
                        Widget::container(WidgetId::from_key("outer-content"), LayoutKind::Column)
                            .with_constraints(
                                LayoutConstraints::auto()
                                    .with_width(Dimension::Points(100))
                                    .with_height(Dimension::Points(120)),
                            )
                            .with_children(vec![
                                Widget::scroll_view(WidgetId::from_key("inner"))
                                    .with_constraints(
                                        LayoutConstraints::auto()
                                            .with_width(Dimension::Points(100))
                                            .with_height(Dimension::Points(40)),
                                    )
                                    .with_children(vec![
                                        Widget::container(
                                            WidgetId::from_key("inner-content"),
                                            LayoutKind::Column,
                                        )
                                        .with_constraints(
                                            LayoutConstraints::auto()
                                                .with_width(Dimension::Points(100))
                                                .with_height(Dimension::Points(80)),
                                        )
                                        .with_children(
                                            vec![
                                                Widget::label(
                                                    WidgetId::from_key("nested"),
                                                    "nested",
                                                )
                                                .with_constraints(
                                                    LayoutConstraints::auto()
                                                        .with_width(Dimension::Points(100))
                                                        .with_height(Dimension::Points(24)),
                                                ),
                                            ],
                                        ),
                                    ]),
                            ]),
                    ]),
            )
            .build()
            .expect("nested scroll tree");
        let layout = layout_with_input_state(&tree, Size::new(100, 100), &UiInputState::default())
            .expect("layout");
        let inner = layout
            .bounds(WidgetId::from_key("inner"))
            .expect("inner bounds");
        let outer_clip = layout
            .clip(WidgetId::from_key("outer"))
            .expect("outer clip");
        assert_eq!(
            super::text_clip_rect(
                &layout,
                WidgetId::from_key("nested"),
                super::UiScale::default()
            )
            .unwrap(),
            Some(TextClipRect::new(
                inner.origin.x,
                inner.origin.y,
                inner.size.width,
                inner.size.height,
            ))
        );
        assert_eq!(
            layout.clip(WidgetId::from_key("nested")),
            layout.clip(WidgetId::from_key("inner"))
        );
        assert_eq!(outer_clip.size, Size::new(100, 60));
        assert!(inner.size.width > 0 && inner.size.height > 0);
        assert!(
            layout
                .clip(WidgetId::from_key("nested"))
                .is_some_and(|clip| {
                    clip.origin.x >= outer_clip.origin.x
                        && clip.origin.y >= outer_clip.origin.y
                        && clip.origin.x + i32::try_from(clip.size.width).unwrap_or(i32::MAX)
                            <= outer_clip.origin.x
                                + i32::try_from(outer_clip.size.width).unwrap_or(i32::MAX)
                        && clip.origin.y + i32::try_from(clip.size.height).unwrap_or(i32::MAX)
                            <= outer_clip.origin.y
                                + i32::try_from(outer_clip.size.height).unwrap_or(i32::MAX)
                })
        );
    }

    #[cfg(feature = "ui-text")]
    #[test]
    fn gallery_like_headers_and_scroll_emit_glyph_quads() {
        const FONT: &str = r"C:\Windows\Fonts\segoeui.ttf";
        if !std::path::Path::new(FONT).is_file() {
            return;
        }

        let title = WidgetStyle::default()
            .with_background(ColorToken::Custom(UiColor::rgb(27, 44, 79)))
            .with_foreground(ColorToken::Text)
            .with_padding(Insets::all(12))
            .with_min_size(Size::new(0, 22));
        let note = WidgetStyle::default()
            .with_background(ColorToken::Custom(UiColor::rgb(24, 39, 65)))
            .with_foreground(ColorToken::Text)
            .with_padding(Insets::all(8))
            .with_min_size(Size::new(0, 22));

        let tree = UiBuilder::new(WidgetId::from_key("root"), LayoutKind::Column)
            .child(
                Widget::label(
                    WidgetId::from_key("gallery-title"),
                    "Yuyib native UI — текущая галерея возможностей",
                )
                .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill))
                .with_style(title),
            )
            .child(
                Widget::label(
                    WidgetId::from_key("gallery-status"),
                    "ApplicationUi + visual_style + text + Winit",
                )
                .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill))
                .with_style(note),
            )
            .child(
                Widget::scroll_view(WidgetId::from_key("gallery-buttons"))
                    .with_constraints(
                        LayoutConstraints::auto()
                            .with_width(Dimension::Fill)
                            .with_height(Dimension::Fill),
                    )
                    .with_children(vec![
                        Widget::container(
                            WidgetId::from_key("gallery-buttons-content"),
                            LayoutKind::Column,
                        )
                        .with_constraints(
                            LayoutConstraints::auto()
                                .with_width(Dimension::Fill)
                                .with_height(Dimension::Points(400)),
                        )
                        .with_style(
                            WidgetStyle::default()
                                .with_padding(Insets::all(8))
                                .with_gap(6),
                        )
                        .with_children(vec![
                            Widget::label(
                                WidgetId::from_key("buttons-title"),
                                "Кнопки и ScrollView",
                            )
                            .with_style(note),
                            Widget::button(WidgetId::from_key("button-play"), "Запустить")
                                .with_constraints(
                                    LayoutConstraints::auto().with_width(Dimension::Fill),
                                ),
                            Widget::label(
                                WidgetId::from_key("diagnostic-row-0"),
                                "Диагностика #00: bounded retained UI scroll row",
                            )
                            .with_constraints(LayoutConstraints::auto().with_width(Dimension::Fill))
                            .with_style(
                                WidgetStyle::default()
                                    .with_background(ColorToken::SurfaceMuted)
                                    .with_foreground(ColorToken::Text)
                                    .with_padding(Insets::all(6))
                                    .with_min_size(Size::new(0, 28)),
                            ),
                        ]),
                    ]),
            )
            .build()
            .expect("gallery-like tree");

        let mut ui = ApplicationUi::new(tree)
            .with_text(NativeUiTextConfig::new(FontSource::file(FONT)))
            .expect("text config");

        let layout = ui.layout_for(Size::new(1280, 760)).expect("layout").clone();
        let title_bounds = layout
            .bounds(WidgetId::from_key("gallery-title"))
            .expect("title bounds");
        let status_bounds = layout
            .bounds(WidgetId::from_key("gallery-status"))
            .expect("status bounds");
        let row_bounds = layout
            .bounds(WidgetId::from_key("diagnostic-row-0"))
            .expect("row bounds");
        assert!(
            title_bounds.size.height >= 22,
            "title height collapsed: {title_bounds:?}"
        );
        assert!(
            status_bounds.size.height >= 22,
            "status height collapsed: {status_bounds:?}"
        );
        assert!(
            row_bounds.size.height >= 28,
            "diagnostic row height collapsed: {row_bounds:?}"
        );
        assert!(
            layout
                .clip(WidgetId::from_key("diagnostic-row-0"))
                .is_some_and(|clip| clip.size.width > 0 && clip.size.height > 0),
            "scroll clip must be non-empty for left-column captions"
        );

        let quads = ui
            .test_text_quad_count(Size::new(1280, 760))
            .expect("text quads");
        assert!(
            quads > 40,
            "expected captions for headers + scroll labels, got {quads} quads"
        );
    }

    #[cfg(feature = "ui-text")]
    #[test]
    fn application_ui_text_pass_is_visible_on_offscreen_target() {
        const FONT: &str = r"C:\Windows\Fonts\segoeui.ttf";
        if !std::path::Path::new(FONT).is_file() {
            return;
        }

        let tree = UiBuilder::new(WidgetId::from_key("root"), LayoutKind::Column)
            .child(
                Widget::button(WidgetId::from_key("play"), "Запустить")
                    .with_constraints(
                        LayoutConstraints::auto()
                            .with_width(Dimension::Points(220))
                            .with_height(Dimension::Points(48)),
                    )
                    .with_style(
                        WidgetStyle::default()
                            .with_background(ColorToken::Custom(UiColor::rgb(20, 20, 20)))
                            .with_foreground(ColorToken::Custom(UiColor::rgb(255, 255, 255)))
                            .with_padding(Insets::all(8)),
                    ),
            )
            .build()
            .expect("tree");

        let mut ui = ApplicationUi::new(tree)
            .with_text(NativeUiTextConfig::new(FontSource::file(FONT)))
            .expect("text");

        let mut gpu = yuyib_render::OffscreenRenderer::new(320, 120).expect("gpu");
        let clear = yuyib_render::ClearColor::linear(0.0, 0.0, 0.0, 1.0);
        let capture = gpu
            .render_and_capture_rgba8(clear, |frame| {
                ui.render_to_frame(frame).expect("render ui+text");
            })
            .expect("capture");

        let mut bright = 0_u32;
        for pixel in capture.pixels().as_chunks::<4>().0 {
            // Glyphs are white; button fill is near-black. Count near-white texels.
            if pixel[0] > 200 && pixel[1] > 200 && pixel[2] > 200 {
                bright += 1;
            }
        }
        assert!(
            bright > 30,
            "ApplicationUi text pass produced no visible glyphs (bright={bright})"
        );
    }
}

#[cfg(all(test, feature = "ui"))]
mod textured_ui_tests {
    use super::*;
    use yuyib_platform::winit::event::{MouseScrollDelta, TouchPhase};
    use yuyib_platform::winit::{
        dpi::PhysicalPosition,
        event::{ElementState, MouseButton},
    };
    use yuyib_render::{CapturedFrameRgba8, OffscreenRenderer};
    use yuyib_ui::UiImageId;

    const ICON: UiImageId = UiImageId::new(1);
    const BLACK: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 1.0);

    fn id(name: &str) -> WidgetId {
        WidgetId::from_key(name)
    }

    fn bounds(x: i32, width: u32) -> LayoutConstraints {
        LayoutConstraints::auto()
            .with_width(Dimension::Points(width))
            .with_height(Dimension::Points(32))
            .with_absolute_position(Point::new(x, 0))
    }

    fn icon_tree() -> UiTree {
        UiBuilder::new(id("root"), LayoutKind::Absolute)
            .child(
                Widget::image(id("icon"), ICON)
                    .with_constraints(bounds(8, 24))
                    .with_style(
                        WidgetStyle::default()
                            .with_background(ColorToken::Custom(UiColor::rgb(10, 20, 30))),
                    ),
            )
            .build()
            .unwrap()
    }

    fn capture(
        gpu: &mut OffscreenRenderer,
        ui: &mut ApplicationUi,
        uploads: usize,
    ) -> CapturedFrameRgba8 {
        gpu.render_and_capture_rgba8(BLACK, |frame| {
            let stats = ui.render_to_frame(frame).unwrap();
            assert_eq!(stats.uploads, uploads);
        })
        .unwrap()
    }

    fn pointer(x: f64, y: f64) -> WindowEvent {
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(x, y),
        }
    }

    fn button(state: ElementState) -> WindowEvent {
        WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        }
    }

    const VIEW: UiSize = UiSize::new(64, 64);
    const STEP: std::time::Duration = std::time::Duration::from_millis(90);

    fn scrolling_tree() -> UiTree {
        let size = |h| {
            LayoutConstraints::auto()
                .with_width(Dimension::Fill)
                .with_height(Dimension::Points(h))
        };
        let content = Widget::container(id("page"), LayoutKind::Column)
            .with_constraints(size(256))
            .with_children(vec![
                Widget::image(id("gradient"), ICON).with_constraints(size(256)),
            ]);
        UiBuilder::new(id("root"), LayoutKind::Column)
            .child(
                Widget::scroll_view(id("scroll"))
                    .with_constraints(size(64))
                    .with_children(vec![content]),
            )
            .build()
            .unwrap()
    }

    fn wheel(delta: MouseScrollDelta) -> WindowEvent {
        WindowEvent::MouseWheel {
            device_id: DeviceId::dummy(),
            delta,
            phase: TouchPhase::Moved,
        }
    }

    fn down() -> WindowEvent {
        wheel(MouseScrollDelta::LineDelta(0.0, -1.0))
    }

    fn scrolling_ui() -> ApplicationUi {
        ApplicationUi::new(scrolling_tree())
            .with_winit_input(
                WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap(),
                |_| {},
            )
            .with_scroll_inertia(UiScrollInertia::default())
    }

    fn offset(ui: &ApplicationUi) -> u32 {
        ui.input_state().unwrap().scroll_offset(id("scroll"))
    }

    #[test]
    fn winit_scroll_only_requests_subsequent_frames_during_continuation() {
        let events = Rc::new(Cell::new(0));
        let seen = Rc::clone(&events);
        let mut ui = ApplicationUi::new(scrolling_tree())
            .with_scroll_inertia(UiScrollInertia::default())
            .with_winit_input(
                WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap(),
                move |r| {
                    if r.actions() == [UiAction::Scrolled(id("scroll"))] {
                        seen.set(seen.get() + 1);
                    }
                },
            );
        assert!(!ui.handle_window_event(&down()));
        assert!(ui.handle_window_event(&pointer(4.0, 12.0)));
        assert!(ui.handle_window_event(&down()));
        assert!(ui.update_input(VIEW, std::time::Duration::MAX).unwrap());
        assert_eq!((offset(&ui), events.get()), (24, 1));
        assert!(ui.handle_window_event(&pointer(5.0, 12.0)));
        assert!(ui.update_input(VIEW, STEP).unwrap());
        assert_eq!((offset(&ui), events.get()), (42, 2));
        assert_eq!(
            ui.cached_layout()
                .unwrap()
                .bounds(id("gradient"))
                .unwrap()
                .origin
                .y,
            -42
        );
        assert!(!ui.update_input(VIEW, STEP).unwrap());
        assert!(!ui.update_input(VIEW, STEP).unwrap());
        assert_eq!((offset(&ui), events.get()), (48, 3));
        ui.set_scroll_inertia(None);
        assert!(ui.handle_window_event(&down()));
        assert!(!ui.update_input(VIEW, STEP).unwrap());
        assert_eq!(offset(&ui), 72);
        assert!(ui.handle_window_event(&pointer(65.0, 12.0)));
        assert!(ui.handle_window_event(&down()));
        assert!(!ui.update_input(VIEW, STEP).unwrap());
        assert_eq!(offset(&ui), 72);
    }

    #[test]
    fn winit_pixel_scroll_is_logical_and_does_not_double_native_momentum() {
        let mut ui = ApplicationUi::new(scrolling_tree())
            .with_winit_input(
                WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 2.0 }).unwrap(),
                |_| {},
            )
            .with_scroll_inertia(UiScrollInertia::default());
        let size = UiSize::new(128, 128);
        assert!(ui.handle_window_event(&pointer(16.0, 16.0)));
        let pixels = |amount| {
            wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
                0.0, amount,
            )))
        };
        assert!(ui.handle_window_event(&pixels(-20.0)));
        assert!(!ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 10);
        assert!(!ui.handle_window_event(&pixels(-0.8)));
        assert!(ui.handle_window_event(&pixels(-0.8)));
        assert!(!ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 11);
        assert!(!ui.handle_window_event(&pixels(f64::NAN)));
        assert!(ui.handle_window_event(&down()));
        assert!(ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 35);
        assert!(ui.handle_window_event(&pixels(8.0)));
        assert!(!ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 31);
        assert!(ui.handle_window_event(&pixels(-4.0)));
        assert!(ui.handle_window_event(&down()));
        assert!(!ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 57);
        assert!(ui.handle_window_event(&down()));
        assert!(ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 81);
    }

    #[test]
    fn a_fractional_trackpad_sample_cancels_a_buffered_wheel_step() {
        let mut ui = ApplicationUi::new(scrolling_tree())
            .with_winit_input(
                WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 2.0 }).unwrap(),
                |_| {},
            )
            .with_scroll_inertia(UiScrollInertia::default());
        let size = UiSize::new(128, 128);
        let fractional = wheel(MouseScrollDelta::PixelDelta(PhysicalPosition::new(
            0.0, -0.8,
        )));
        assert!(ui.handle_window_event(&pointer(16.0, 16.0)));
        assert!(ui.handle_window_event(&down()));
        assert!(!ui.handle_window_event(&fractional));
        assert!(!ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 24);
        assert!(!ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 24);
        // Keep the 0.4 logical pixels for the next trackpad event.
        assert!(ui.handle_window_event(&fractional));
        assert!(!ui.update_input(size, STEP).unwrap());
        assert_eq!(offset(&ui), 25);
        assert!(ui.handle_window_event(&down()));
        assert!(ui.update_input(size, STEP).unwrap());
    }

    #[test]
    fn winit_cancellation_resize_focus_and_overlay_deactivation_stop_motion() {
        for stop in 0..8 {
            let active = Rc::new(Cell::new(true));
            let mut ui = scrolling_ui().with_active_flag(Rc::clone(&active));
            assert!(ui.handle_window_event(&pointer(8.0, 8.0)));
            assert!(ui.handle_window_event(&down()));
            assert!(ui.update_input(VIEW, STEP).unwrap());
            match stop {
                0 => assert!(ui.handle_window_event(&WindowEvent::Focused(false))),
                1 => active.set(false),
                2 => ui.replace_tree(scrolling_tree()),
                3 => ui.stop_scroll(),
                4 => {
                    let event = WindowEvent::MouseWheel {
                        device_id: DeviceId::dummy(),
                        delta: MouseScrollDelta::LineDelta(0.0, -1.0),
                        phase: TouchPhase::Cancelled,
                    };
                    assert!(!ui.handle_window_event(&event));
                }
                5 => {
                    assert!(ui.handle_window_event(&pointer(62.0, 10.0)));
                    assert!(ui.handle_window_event(&button(ElementState::Pressed)));
                }
                6 => assert!(!ui.handle_window_event(&WindowEvent::Occluded(true))),
                _ => assert!(!ui.update_input(UiSize::new(72, 64), STEP).unwrap()),
            }
            assert!(!ui.update_input(VIEW, STEP).unwrap());
            assert_eq!(offset(&ui), 24, "case {stop}");
            assert_eq!(ui.input_state().unwrap().scroll_inertia_target(), None);
            if stop == 5 {
                assert_eq!(
                    ui.input_state().unwrap().scroll_dragging(),
                    Some(id("scroll"))
                );
            }
            active.set(true);
            assert!(!ui.update_input(VIEW, STEP).unwrap());
            assert_eq!(offset(&ui), 24);
        }
    }

    #[test]
    #[ignore = "requires a Vulkan or DX12 adapter"]
    fn winit_inertia_scrolls_the_same_gpu_texture_without_reuploading() {
        let images = UiImages::default();
        let pixels: Vec<u8> = (0..=u8::MAX).flat_map(|y| [y, 70, 80, 255]).collect();
        images
            .insert_rgba8(ICON, UiSize::new(1, 256), &pixels)
            .unwrap();
        let mut ui = scrolling_ui().with_images(images);
        let mut gpu = OffscreenRenderer::new(64, 64).unwrap();
        assert!(ui.handle_window_event(&pointer(8.0, 8.0)));
        assert!(ui.handle_window_event(&down()));
        for (uploads, distance, redraw) in [(1, 24, true), (0, 42, true), (0, 48, false)] {
            assert_eq!(ui.update_input(VIEW, STEP).unwrap(), redraw);
            let image = capture(&mut gpu, &mut ui, uploads);
            for y in 0..64 {
                let i = (y * 64 + 8) * 4;
                assert_eq!(&image.pixels()[i..i + 4], [distance + y as u8, 70, 80, 255]);
            }
        }
    }

    #[test]
    fn dpi_changes_relayout_and_drop_stale_pointer_events_without_losing_focus() {
        let tree = UiBuilder::new(id("root"), LayoutKind::Absolute)
            .child(Widget::button(id("tool"), "Open").with_constraints(bounds(8, 24)))
            .build()
            .unwrap();
        let adapter =
            WinitUiAdapter::new(UiDpiPolicy::LogicalPixels { scale_factor: 2.0 }).unwrap();
        let mut ui = ApplicationUi::new(tree).with_winit_input(adapter, |_| {});
        let screen = UiSize::new(160, 80);
        use yuyib_platform::winit::keyboard::{KeyCode, PhysicalKey};
        assert_eq!(
            ui.input
                .as_mut()
                .unwrap()
                .adapter
                .handle_key_code(PhysicalKey::Code(KeyCode::Tab), ElementState::Pressed),
            WinitUiUpdate::Buffered
        );
        assert!(ui.handle_window_event(&pointer(48.0, 24.0)));
        assert!(ui.handle_window_event(&button(ElementState::Pressed)));
        ui.update_input(screen, std::time::Duration::ZERO).unwrap();
        assert_eq!(
            ui.cached_layout().unwrap().bounds(id("root")).unwrap().size,
            UiSize::new(80, 40)
        );
        assert_eq!(ui.input.as_ref().unwrap().state.pressed(), Some(id("tool")));
        assert_eq!(ui.input.as_ref().unwrap().state.focused(), Some(id("tool")));
        assert!(ui.handle_window_event(&button(ElementState::Released)));
        assert!(ui.change_scale(1.25).unwrap());
        assert!(!ui.change_scale(1.25).unwrap());
        assert!(ui.change_scale(0.0).is_err());
        assert!(ui.cached_layout().is_none());
        ui.update_input(screen, std::time::Duration::ZERO).unwrap();
        let state = &ui.input.as_ref().unwrap().state;
        assert_eq!(state.focused(), Some(id("tool")));
        assert_eq!(state.pressed(), None);
        assert_eq!(state.hovered(), None);
        assert_eq!(
            ui.cached_layout().unwrap().bounds(id("root")).unwrap().size,
            UiSize::new(128, 64)
        );
        assert!(ui.handle_window_event(&pointer(48.0, 24.0)));
        ui.update_input(screen, std::time::Duration::ZERO).unwrap();
        assert_eq!(ui.input.as_ref().unwrap().state.hovered(), None);
    }

    #[test]
    #[ignore = "requires a Vulkan or DX12 adapter"]
    fn application_reuses_sources_across_dpi_devices_and_invalidations() {
        let mut gpu = OffscreenRenderer::new(80, 64).unwrap();
        let mut ui = ApplicationUi::new(icon_tree()).with_scale(UiScale::new(2.0).unwrap());
        let background = capture(&mut gpu, &mut ui, 0);
        assert_eq!(&background.pixels()[16 * 4..17 * 4], &[10, 20, 30, 255]);
        let images = UiImages::default();
        ui = ui.with_images(images.clone());
        gpu.render_frame(BLACK, |frame| {
            assert!(matches!(
                ui.render_to_frame(frame),
                Err(ApplicationUiError::Render(UiRenderError::Image(
                    UiImageError::Missing(ICON)
                )))
            ));
        });
        images
            .insert_rgba8(ICON, UiSize::new(1, 1), &[3, 121, 242, 255])
            .unwrap();
        let first = capture(&mut gpu, &mut ui, 1);
        for (index, &pixel) in first.pixels().as_chunks::<4>().0.iter().enumerate() {
            let expected = if (16..64).contains(&(index % 80)) {
                [3, 121, 242, 255]
            } else {
                [0, 0, 0, 255]
            };
            assert_eq!(pixel, expected);
        }
        assert!(first == capture(&mut gpu, &mut ui, 0));
        ui.invalidate_images();
        assert!(first == capture(&mut gpu, &mut ui, 1));
        let mut other = OffscreenRenderer::new(80, 64).unwrap();
        assert!(first == capture(&mut other, &mut ui, 1));
        images
            .insert_rgba8(ICON, UiSize::new(1, 1), &[7, 8, 9, 255])
            .unwrap();
        ui = ui.with_scale(UiScale::new(1.25).unwrap());
        let changed = capture(&mut other, &mut ui, 1);
        assert_eq!(&changed.pixels()[10 * 4..11 * 4], &[7, 8, 9, 255]);
        assert_eq!(&changed.pixels()[40 * 4..41 * 4], &[0, 0, 0, 255]);
        assert_eq!(ui.images().unwrap().len(), 1);
    }

    #[cfg(all(feature = "ui-text", target_os = "windows"))]
    #[test]
    #[ignore = "requires a Vulkan or DX12 adapter and Segoe UI"]
    fn glyph_runs_obey_icon_occlusion_in_both_directions_at_fractional_dpi() {
        let font = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap())
            .join("Fonts")
            .join("segoeui.ttf");
        let text = |name, x| {
            Widget::label(id(name), "Folder")
                .with_constraints(bounds(x, 96))
                .with_style(
                    WidgetStyle::default()
                        .with_foreground(ColorToken::Custom(UiColor::rgb(255, 255, 255))),
                )
        };
        let icon = |name, x| Widget::image(id(name), ICON).with_constraints(bounds(x, 96));
        let tree = UiBuilder::new(id("root"), LayoutKind::Absolute)
            .child(text("below", 0))
            .child(icon("cover", 0))
            .child(icon("underlay", 96))
            .child(text("above", 96))
            .build()
            .unwrap();
        let images = UiImages::default();
        images
            .insert_rgba8(ICON, UiSize::new(1, 1), &[32, 64, 96, 255])
            .unwrap();
        let mut ui = ApplicationUi::new(tree)
            .with_images(images)
            .with_scale(UiScale::new(1.5).unwrap())
            .with_text(NativeUiTextConfig::new(FontSource::file(font)))
            .unwrap();
        let mut gpu = OffscreenRenderer::new(288, 48).unwrap();
        let first = capture(&mut gpu, &mut ui, 1);
        let mut bright = 0;
        for (index, &pixel) in first.pixels().as_chunks::<4>().0.iter().enumerate() {
            if index % 288 < 144 {
                assert_eq!(pixel, [32, 64, 96, 255]);
            } else if pixel[0] > 200 {
                bright += 1;
            }
        }
        assert!(bright > 60);
        assert!(first == capture(&mut gpu, &mut ui, 0));
    }
}
