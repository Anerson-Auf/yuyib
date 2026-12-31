//! One-shot scheduling for an otherwise idle native window.

use std::{cell::Cell, rc::Rc, time::Instant};
use yuyib_platform::winit::event_loop::ControlFlow;

/// One shared, single-shot deadline for [`crate::Application::redraw_timer`].
/// Clones point to the same timer on the UI thread. Set it in an input,
/// frame or render callback. The host can then sleep until a tooltip,
/// caret, notification or other delayed visual actually needs a frame.
///
/// For multiple controls, pass the earliest pending deadline and update it
/// after each frame. This timer does not start a thread or advance a clock.
#[derive(Clone, Debug, Default)]
pub struct RedrawTimer(Rc<Cell<Option<Instant>>>);

impl RedrawTimer {
    /// Replace the previous deadline. Pass `None` to cancel. A deadline
    /// that is already due requests a single redraw before the next wait.
    pub fn set_deadline(&self, deadline: Option<Instant>) {
        self.0.set(deadline);
    }

    /// The pending deadline, if it has not been consumed or cancelled.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.0.get()
    }

    pub(super) fn take_due(&self, now: Instant) -> bool {
        if self.deadline().is_some_and(|at| at <= now) {
            self.0.set(None);
            return true;
        }
        false
    }

    pub(super) fn prepare_wait(&self, now: Instant) -> (ControlFlow, bool) {
        let due = self.take_due(now);
        let mode = self
            .deadline()
            .map_or(ControlFlow::Wait, ControlFlow::WaitUntil);
        (mode, due)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn unrelated_early_wakes_rearming_and_cancellation_keep_a_single_deadline() {
        let timer = RedrawTimer::default();
        let other = timer.clone();
        let now = Instant::now();
        let first = now + Duration::from_millis(100);
        let second = first + Duration::from_millis(150);
        assert_eq!(timer.prepare_wait(now), (ControlFlow::Wait, false));
        other.set_deadline(Some(first));
        assert_eq!(
            timer.prepare_wait(now),
            (ControlFlow::WaitUntil(first), false)
        );
        assert!(!timer.take_due(now));
        timer.set_deadline(Some(second));
        assert_eq!(
            other.prepare_wait(first),
            (ControlFlow::WaitUntil(second), false)
        );
        assert_eq!(timer.prepare_wait(second), (ControlFlow::Wait, true));
        assert_eq!(other.prepare_wait(second), (ControlFlow::Wait, false));
        timer.set_deadline(Some(second));
        other.set_deadline(None);
        assert!(!timer.take_due(second));
        timer.set_deadline(Some(first));
        assert!(other.take_due(second));
        assert_eq!(timer.prepare_wait(second), (ControlFlow::Wait, false));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires a Windows event loop"]
    fn hidden_window_wakes_at_the_deadline_and_returns_to_wait() {
        use crate::{Application, ApplicationHost};
        use yuyib_platform::{
            Window, WindowConfig,
            winit::{
                application::ApplicationHandler,
                event::WindowEvent,
                event_loop::{ActiveEventLoop, EventLoop},
                platform::{
                    pump_events::EventLoopExtPumpEvents, windows::EventLoopBuilderExtWindows,
                },
                window::WindowId,
            },
        };

        struct Probe {
            host: ApplicationHost,
            timer: RedrawTimer,
            deadline: Option<Instant>,
            slept: bool,
            fired: bool,
        }

        impl ApplicationHandler for Probe {
            fn resumed(&mut self, events: &ActiveEventLoop) {
                if self.host.window.is_none() {
                    self.host.window =
                        Some(Window::create_hidden(events, &WindowConfig::default()).unwrap());
                    self.deadline = Some(Instant::now() + Duration::from_millis(100));
                    self.timer.set_deadline(self.deadline);
                }
            }

            fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}

            fn about_to_wait(&mut self, events: &ActiveEventLoop) {
                self.host.about_to_wait(events);
                let deadline = self.deadline.unwrap();
                if self.timer.deadline().is_some() {
                    assert_eq!(events.control_flow(), ControlFlow::WaitUntil(deadline));
                    self.slept = true;
                } else {
                    assert!(Instant::now() >= deadline);
                    assert_eq!(events.control_flow(), ControlFlow::Wait);
                    self.fired = true;
                }
            }
        }

        let timer = RedrawTimer::default();
        let mut probe = Probe {
            host: ApplicationHost::new(Application::new().redraw_timer(timer.clone())),
            timer,
            deadline: None,
            slept: false,
            fired: false,
        };
        let mut events = EventLoop::builder().with_any_thread(true).build().unwrap();
        // A hidden HWND may never get a paint message. In particular winit
        // can still enter Wait after exit() in about_to_wait on Windows.
        // Bound each pump independently of the deadline we are testing.
        let timeout = Instant::now() + Duration::from_secs(3);
        while !probe.fired && Instant::now() < timeout {
            events.pump_app_events(
                Some(timeout.saturating_duration_since(Instant::now())),
                &mut probe,
            );
        }
        assert!(
            Instant::now() < timeout,
            "timed out waiting for a one-shot redraw"
        );
        assert!(probe.slept && probe.fired);
    }
}
