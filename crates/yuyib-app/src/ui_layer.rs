use std::time::{Duration, Instant};
use yuyib_platform::winit::event_loop::ControlFlow;

use super::{Application, ApplicationError, ApplicationUi, RenderFrame, UiSize, WindowEvent};

/// Input that cannot wake Winit directly, such as a polled gamepad.
/// The default requests neither a frame nor a wakeup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiPoll {
    /// Ask for one frame to consume fresh input.
    pub redraw: bool,
    /// Wake the event loop for another input poll, without drawing a frame.
    /// Choose a future instant. Past deadlines are ignored to prevent a busy loop.
    pub next: Option<Instant>,
}

impl UiPoll {
    pub(super) fn schedule(
        self,
        now: Instant,
        (timer, due): (ControlFlow, bool),
    ) -> (ControlFlow, bool) {
        let mode = match (timer, self.next.filter(|&when| when > now)) {
            (ControlFlow::WaitUntil(at), Some(next)) => ControlFlow::WaitUntil(at.min(next)),
            (ControlFlow::Wait, Some(next)) => ControlFlow::WaitUntil(next),
            _ => timer,
        };
        (mode, due || self.redraw)
    }
}

/// A scene and its retained foreground controls under one window lifecycle.
///
/// Use [`Application::ui`] for an ordinary self-contained overlay. Implement
/// this trait to route a gesture between the scene and a widget, advance a
/// simulation after input, or draw a custom tooltip. The host initializes
/// the retained UI at the window's DPI and exposes that same UI to the
/// optional Windows accessibility provider. There is no second input queue.
///
/// Keep one [`ApplicationUi`] for the lifetime of the layer. Replace its tree
/// or request a component refresh when content changes. An assistive action
/// may run outside a redraw, so control callbacks should update the model
/// without borrowing the layer or drawing a frame.
pub trait ApplicationUiLayer {
    /// Returns the UI used for display, input and accessibility snapshots.
    fn ui(&self) -> &ApplicationUi;

    /// Returns the same retained UI for initialization and action dispatch.
    fn ui_mut(&mut self) -> &mut ApplicationUi;

    /// Runs after the application's native event observer. Return `true`
    /// to request a frame. Forward events to [`ApplicationUi::handle_window_event`]
    /// exactly once, including DPI and focus changes. A consumed game gesture
    /// can skip the UI queue.
    fn window_event(&mut self, event: &WindowEvent) -> bool {
        self.ui_mut().handle_window_event(event)
    }

    /// Called on the window thread before sleeping. This can run much more
    /// often than a frame. Check your deadline before polling an external
    /// input source, buffer any commands, and apply them in [`Self::update_ui`].
    /// Return [`UiPoll::default`] to stop polling on focus loss. The host
    /// also honours earlier [`crate::RedrawTimer`] deadlines.
    fn poll_input(&mut self, _now: Instant) -> UiPoll {
        UiPoll::default()
    }

    /// Runs once per acquired frame before render graphs, views and
    /// [`Application::on_render`]. The size is physical. Return `true` for
    /// another frame while motion continues, even with an on-demand loop.
    ///
    /// # Errors
    /// Forward input and layout errors from [`ApplicationUi::update_input`].
    /// Custom simulation failures can use [`ApplicationError::UiLayer`].
    fn update_ui(&mut self, size: UiSize, delta: Duration) -> Result<bool, ApplicationError> {
        self.ui_mut()
            .update_input(size, delta)
            .map_err(ApplicationError::Ui)
    }

    /// Records the final pass after [`Application::on_render`]. An override
    /// owns this pass, including the call to [`ApplicationUi::render_to_frame`]
    /// or the text-enabled tooltip variant.
    ///
    /// # Errors
    /// Return the drawing error to stop the window and preserve the cause.
    fn draw_ui(&mut self, frame: &mut RenderFrame<'_>) -> Result<(), ApplicationError> {
        self.ui_mut()
            .render_to_frame(frame)
            .map(|_| ())
            .map_err(ApplicationError::Ui)
    }
}

impl ApplicationUiLayer for ApplicationUi {
    fn ui(&self) -> &ApplicationUi {
        self
    }

    fn ui_mut(&mut self) -> &mut ApplicationUi {
        self
    }
}

impl Application {
    /// Mounts a custom [`ApplicationUiLayer`] as the final foreground pass.
    /// Replaces any previous [`Self::ui`] or layer. Both support Windows UI
    /// Automation with the `windows-accessibility` feature.
    #[must_use]
    pub fn ui_layer(mut self, layer: impl ApplicationUiLayer + 'static) -> Self {
        self.ui = Some(Box::new(layer));
        self
    }

    #[cfg(all(windows, feature = "windows-accessibility"))]
    pub(super) fn retained_ui(&self) -> Option<&ApplicationUi> {
        self.ui.as_ref().map(|layer| layer.ui())
    }

    pub(super) fn retained_ui_mut(&mut self) -> Option<&mut ApplicationUi> {
        self.ui.as_mut().map(|layer| layer.ui_mut())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yuyib_ui::{
        WidgetId,
        components::{button, column},
    };

    struct Scene(ApplicationUi);

    impl ApplicationUiLayer for Scene {
        fn ui(&self) -> &ApplicationUi {
            &self.0
        }

        fn ui_mut(&mut self) -> &mut ApplicationUi {
            &mut self.0
        }

        fn update_ui(&mut self, size: UiSize, delta: Duration) -> Result<bool, ApplicationError> {
            self.0
                .update_input(size, delta)
                .map_err(ApplicationError::Ui)?;
            Ok(delta < Duration::from_secs(1))
        }
    }

    fn controls(id: u64) -> ApplicationUi {
        let (tree, _) = column(WidgetId::new(0))
            .child(button(WidgetId::new(id), "Остров", ()))
            .build()
            .unwrap();
        ApplicationUi::new(tree)
    }

    #[test]
    fn polling_never_consumes_or_postpones_an_unrelated_redraw_deadline() {
        let now = Instant::now();
        let soon = now + Duration::from_millis(16);
        let later = now + Duration::from_millis(600);
        let redraw = crate::RedrawTimer::default();
        redraw.set_deadline(Some(later));
        let wait =
            |now, next, draw| UiPoll { next, redraw: draw }.schedule(now, redraw.prepare_wait(now));
        assert_eq!(
            wait(now, Some(soon), false),
            (ControlFlow::WaitUntil(soon), false)
        );
        assert_eq!(redraw.deadline(), Some(later));
        assert_eq!(
            wait(soon, None, true),
            (ControlFlow::WaitUntil(later), true)
        );
        assert_eq!(
            wait(now, Some(later + Duration::from_secs(1)), false),
            (ControlFlow::WaitUntil(later), false)
        );
        assert_eq!(
            wait(later, Some(later + Duration::from_secs(1)), false),
            (ControlFlow::WaitUntil(later + Duration::from_secs(1)), true)
        );
        assert_eq!(redraw.deadline(), None);
        assert_eq!(wait(later, None, false), (ControlFlow::Wait, false));
        assert_eq!(wait(later, Some(soon), false), (ControlFlow::Wait, false));
    }

    #[test]
    fn host_observes_the_same_layout_and_redraw_as_the_scene() {
        let mut app = Application::new().ui_layer(Scene(controls(2)));
        let size = UiSize::new(288, 180);
        let layer = app.ui.as_mut().unwrap();
        assert!(!layer.window_event(&WindowEvent::Focused(false)));
        assert!(layer.update_ui(size, Duration::ZERO).unwrap());
        assert!(!layer.update_ui(size, Duration::MAX).unwrap());
        let shown = layer.ui().cached_layout().unwrap().bounds(WidgetId::new(2));
        assert!(shown.is_some());
        let live = app.retained_ui_mut().unwrap();
        assert_eq!(
            live.cached_layout().unwrap().bounds(WidgetId::new(2)),
            shown
        );

        let mut app = app.ui(controls(3));
        assert!(
            !app.ui
                .as_mut()
                .unwrap()
                .update_ui(size, Duration::ZERO)
                .unwrap()
        );
        let layout = app.retained_ui_mut().unwrap().cached_layout().unwrap();
        assert!(layout.bounds(WidgetId::new(2)).is_none());
        assert_eq!(layout.bounds(WidgetId::new(3)), shown);
    }
}
