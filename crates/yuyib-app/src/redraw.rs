//! One-shot scheduling for an otherwise idle native window.

use super::RenderLoop;
use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};
use yuyib_platform::winit::event_loop::ControlFlow;
use yuyib_render::RenderStatus;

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

/// On-demand acquisition retries belong to the surface, independently of
/// the application's timer. A blocked window always gets one paint on restore.
#[derive(Default)]
pub(super) struct RedrawSchedule {
    policy: RenderLoop,
    minimized: bool,
    occluded: bool,
    retry_at: Option<Instant>,
    backoff: Duration,
    // The lifecycle callback already ran. Only UI/render still need this delta.
    prepared: Option<Duration>,
    // A native paint observer can ask for a following frame before acquisition.
    follow_up: bool,
}

impl RedrawSchedule {
    const FIRST: Duration = Duration::from_millis(16);
    const MAX: Duration = Duration::from_millis(250);

    pub(super) fn new(policy: RenderLoop) -> Self {
        Self {
            policy,
            ..Self::default()
        }
    }

    pub(super) fn drawable(&self) -> bool {
        self.policy == RenderLoop::Continuous || !(self.minimized || self.occluded)
    }

    // A restore can race a delayed acquire, including a backend-only occlusion.
    // The immediate native paint takes over the retry, keeping its prepared frame.
    fn restored(&mut self, was_drawable: bool) -> bool {
        if self.drawable() && (!was_drawable || self.retry_at.is_some()) {
            self.retry_at = None;
            return true;
        }
        false
    }

    pub(super) fn set_minimized(&mut self, minimized: bool) -> bool {
        let was_drawable = self.drawable();
        self.minimized = minimized;
        self.restored(was_drawable)
    }

    pub(super) fn set_occluded(&mut self, occluded: bool) -> bool {
        let was_drawable = self.drawable();
        self.occluded = occluded;
        self.restored(was_drawable)
    }

    /// Fresh input supersedes a pending paint, even before its retry deadline.
    pub(super) fn request(&mut self) -> bool {
        self.prepared = None;
        self.retry_at = None;
        self.follow_up = false;
        self.drawable()
    }

    /// A native paint can satisfy a due timer before `about_to_wait`.
    pub(super) fn begin(&mut self, now: Instant, timer: Option<&RedrawTimer>) -> Option<Duration> {
        self.retry_at = None;
        if timer.is_some_and(|timer| timer.take_due(now)) {
            self.prepared = None;
            self.follow_up = false;
        }
        self.prepared.take()
    }

    /// Returns whether another native paint should be requested immediately.
    pub(super) fn finish(
        &mut self,
        status: RenderStatus,
        now: Instant,
        delta: Duration,
        requested: bool,
    ) -> bool {
        if self.policy == RenderLoop::Continuous {
            return requested
                || matches!(
                    status,
                    RenderStatus::Reconfigured | RenderStatus::SurfaceRecreated
                );
        }
        self.follow_up |= requested;
        match status {
            RenderStatus::Presented => {
                self.backoff = Duration::ZERO;
                std::mem::take(&mut self.follow_up) && self.drawable()
            }
            RenderStatus::SkippedTimeout | RenderStatus::SkippedOccluded => {
                self.prepared = Some(delta);
                self.backoff = if status == RenderStatus::SkippedOccluded {
                    // Some platforms never send a corresponding native Occluded event.
                    Self::MAX
                } else {
                    (self.backoff * 2).clamp(Self::FIRST, Self::MAX)
                };
                self.retry_at = Some(now + self.backoff);
                false
            }
            RenderStatus::SkippedMinimized => {
                self.minimized = true;
                self.prepared = Some(delta);
                false
            }
            RenderStatus::Reconfigured | RenderStatus::SurfaceRecreated => {
                self.prepared = Some(delta);
                self.drawable()
            }
            _ => false,
        }
    }

    pub(super) fn schedule(
        &mut self,
        now: Instant,
        (mode, due): (ControlFlow, bool),
    ) -> (ControlFlow, bool) {
        if self.policy == RenderLoop::Continuous {
            return (mode, true);
        }
        if due {
            return (mode, self.request());
        }
        let Some(at) = self.retry_at.filter(|_| self.drawable()) else {
            return (mode, false);
        };
        if at <= now {
            self.retry_at = None;
            return (mode, true);
        }
        let wake = match mode {
            ControlFlow::Wait => ControlFlow::WaitUntil(at),
            ControlFlow::WaitUntil(other) => ControlFlow::WaitUntil(at.min(other)),
            _ => mode,
        };
        (wake, false)
    }
}

#[cfg(test)]
mod retry_tests;

#[cfg(test)]
mod tests {
    use super::*;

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
