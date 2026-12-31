use super::*;
use yuyib_platform::winit::event_loop::ControlFlow::{Wait, WaitUntil};
use yuyib_render::RenderStatus::{
    Presented, Reconfigured, SkippedMinimized, SkippedOccluded, SkippedTimeout, SurfaceRecreated,
};

const IDLE: (ControlFlow, bool) = (Wait, false);
const DELTA: Duration = Duration::from_millis(9);

fn after_timeout(now: Instant) -> RedrawSchedule {
    let mut draw = RedrawSchedule::new(RenderLoop::OnDemand);
    assert!(draw.request());
    assert_eq!(draw.begin(now, None), None);
    assert!(!draw.finish(SkippedTimeout, now, DELTA, false));
    draw
}

#[test]
fn one_dirty_frame_retries_once_without_replaying_the_lifecycle_callback() {
    let calls = Rc::new(Cell::new(0_u64));
    let count = calls.clone();
    let app = crate::Application::new().on_frame(move |ctx| {
        assert_eq!(ctx.frame().index, count.get());
        count.set(count.get() + 1);
    });
    let mut host = crate::ApplicationHost::new(app);
    let now = Instant::now();
    assert!(host.redraw.request());
    let prepared = host.redraw.begin(now, None);
    let (delta, _) = host.prepare_frame(prepared);
    assert!(!host.redraw.finish(SkippedTimeout, now, delta, false));
    let at = now + Duration::from_millis(16);
    assert_eq!(host.next_wake(now, false), Some((WaitUntil(at), false)));
    assert_eq!(
        host.next_wake(now + DELTA, false),
        Some((WaitUntil(at), false))
    );
    assert_eq!(host.next_wake(at, false), Some((Wait, true)));
    assert_eq!(host.next_wake(at, false), Some(IDLE));
    let prepared = host.redraw.begin(at, None);
    assert_eq!(host.prepare_frame(prepared).0, delta);
    assert_eq!(calls.get(), 1);
    assert!(!host.redraw.finish(Presented, at, delta, false));
    assert_eq!(host.next_wake(at, false), Some(IDLE));
}

#[test]
fn exit_and_surface_failure_stop_pending_redraws_without_touching_the_user_timer() {
    let now = Instant::now();
    let timer = RedrawTimer::default();
    let mut host =
        crate::ApplicationHost::new(crate::Application::new().redraw_timer(timer.clone()));
    host.redraw = after_timeout(now);
    let later = now + Duration::from_secs(1);
    timer.set_deadline(Some(later));
    assert_eq!(host.next_wake(later, true), None);
    host.failure = Some(crate::ApplicationError::SurfaceLost);
    assert_eq!(host.next_wake(later, false), None);
    assert_eq!(timer.deadline(), Some(later));
}

#[test]
fn repeated_timeouts_back_off_and_present_preserves_the_next_view_request() {
    let mut now = Instant::now();
    let mut draw = RedrawSchedule::default();
    for ms in [16, 32, 64, 128, 250, 250, 250] {
        let next = now + Duration::from_millis(ms);
        assert!(!draw.finish(SkippedTimeout, now, DELTA, false));
        assert_eq!(draw.schedule(now, IDLE), (WaitUntil(next), false));
        now = next;
        assert_eq!(draw.schedule(now, IDLE), (Wait, true));
        assert_eq!(draw.begin(now, None), Some(DELTA));
    }
    assert!(draw.finish(Presented, now, DELTA, true));
    assert_eq!(draw.schedule(now, IDLE), IDLE);
    assert_eq!(draw.begin(now, None), None);
    assert!(!draw.finish(SkippedTimeout, now, DELTA, false));
    assert_eq!(
        draw.schedule(now, IDLE),
        (WaitUntil(now + Duration::from_millis(16)), false)
    );
}

#[test]
fn paint_hook_requests_another_frame_only_after_a_successful_present() {
    let now = Instant::now();
    let mut draw = RedrawSchedule::default();
    assert!(!draw.finish(SkippedTimeout, now, DELTA, true));
    let retry = now + Duration::from_millis(16);
    assert_eq!(draw.schedule(now, IDLE), (WaitUntil(retry), false));
    assert_eq!(draw.schedule(retry, IDLE), (Wait, true));
    assert_eq!(draw.begin(retry, None), Some(DELTA));
    assert!(draw.finish(Presented, retry, DELTA, false));
    assert_eq!(draw.begin(retry, None), None);
    assert!(!draw.finish(Presented, retry, DELTA, false));
    assert_eq!(draw.schedule(retry, IDLE), IDLE);
}

#[test]
fn earlier_timer_starts_a_fresh_frame_and_a_later_timer_survives_retry() {
    let now = Instant::now();
    let soon = now + Duration::from_millis(4);
    let later = now + Duration::from_millis(100);
    let timer = RedrawTimer::default();
    timer.set_deadline(Some(soon));
    let mut draw = after_timeout(now);
    assert_eq!(
        draw.schedule(now, timer.prepare_wait(now)),
        (WaitUntil(soon), false)
    );
    assert_eq!(timer.deadline(), Some(soon));
    assert_eq!(draw.schedule(soon, timer.prepare_wait(soon)), (Wait, true));
    assert_eq!(draw.begin(soon, Some(&timer)), None);
    timer.set_deadline(Some(later));
    assert!(!draw.finish(SkippedTimeout, soon, DELTA, false));
    let retry = soon + Duration::from_millis(32);
    assert_eq!(
        draw.schedule(soon, timer.prepare_wait(soon)),
        (WaitUntil(retry), false)
    );
    assert_eq!(
        draw.schedule(retry, timer.prepare_wait(retry)),
        (WaitUntil(later), true)
    );
    assert_eq!(draw.begin(retry, Some(&timer)), Some(DELTA));
    assert!(!draw.finish(Presented, retry, DELTA, false));
    assert_eq!(timer.deadline(), Some(later));
    assert_eq!(
        draw.schedule(retry, timer.prepare_wait(retry)),
        (WaitUntil(later), false)
    );
    assert_eq!(
        draw.schedule(later, timer.prepare_wait(later)),
        (Wait, true)
    );
    assert_eq!(draw.schedule(later, timer.prepare_wait(later)), IDLE);
}

#[test]
fn native_paint_consumes_a_due_timer_before_timeout_but_input_can_preempt_retry() {
    let now = Instant::now();
    let timer = RedrawTimer::default();
    timer.set_deadline(Some(now));
    let mut draw = RedrawSchedule::default();
    assert_eq!(draw.begin(now, Some(&timer)), None);
    assert_eq!(timer.deadline(), None);
    assert!(!draw.finish(SkippedTimeout, now, DELTA, false));
    assert_eq!(
        draw.schedule(now, timer.prepare_wait(now)),
        (WaitUntil(now + Duration::from_millis(16)), false)
    );
    assert!(draw.request());
    assert_eq!(draw.begin(now + DELTA, Some(&timer)), None);
    assert!(!draw.finish(Presented, now + DELTA, DELTA, false));
    assert_eq!(draw.schedule(now + Duration::from_secs(1), IDLE), IDLE);
}

#[test]
fn zero_extent_parks_retry_until_restore_and_reconfiguration() {
    let now = Instant::now();
    let mut draw = after_timeout(now);
    assert!(!draw.set_minimized(true));
    let later = now + Duration::from_secs(1);
    assert_eq!(draw.schedule(later, IDLE), IDLE);
    assert!(draw.set_minimized(false));
    assert!(!draw.set_minimized(false));
    assert_eq!(draw.schedule(later, IDLE), IDLE);
    for status in [Reconfigured, SurfaceRecreated] {
        assert_eq!(draw.begin(later, None), Some(DELTA));
        assert!(draw.finish(status, later, DELTA, false));
        assert_eq!(draw.schedule(later, IDLE), IDLE);
    }
    assert_eq!(draw.begin(later, None), Some(DELTA));
    assert!(!draw.finish(Presented, later, DELTA, false));
    assert_eq!(draw.schedule(later, IDLE), IDLE);
}

#[test]
fn occlusion_falls_back_to_a_slow_retry_until_native_visibility_is_known() {
    let now = Instant::now();
    let mut draw = RedrawSchedule::default();
    assert!(!draw.finish(SkippedOccluded, now, DELTA, false));
    let retry = now + Duration::from_millis(250);
    assert_eq!(draw.schedule(now, IDLE), (WaitUntil(retry), false));
    assert_eq!(draw.schedule(retry, IDLE), (Wait, true));
    assert_eq!(draw.begin(retry, None), Some(DELTA));
    assert!(!draw.finish(SkippedOccluded, retry, DELTA, false));
    assert!(!draw.set_occluded(true));
    let restored = retry + Duration::from_secs(1);
    assert_eq!(draw.schedule(restored, IDLE), IDLE);
    assert!(draw.set_occluded(false));
    assert!(!draw.set_occluded(false));
    assert_eq!(draw.schedule(restored, IDLE), IDLE);
    assert_eq!(draw.begin(restored, None), Some(DELTA));
    assert!(!draw.finish(Presented, restored, DELTA, false));
}

#[test]
fn restoring_only_one_of_two_visibility_constraints_cannot_resume_drawing() {
    let now = Instant::now();
    let mut draw = RedrawSchedule::default();
    assert!(!draw.finish(SkippedMinimized, now, DELTA, false));
    assert!(!draw.set_occluded(true));
    assert!(!draw.set_minimized(false));
    assert!(!draw.request());
    assert_eq!(draw.schedule(now, (Wait, true)), IDLE);
    assert!(draw.set_occluded(false));
    assert_eq!(draw.begin(now, None), None);
}

#[cfg(feature = "ui")]
#[test]
fn poll_wakes_independently_and_fresh_input_keeps_the_user_timer() {
    let now = Instant::now();
    let mut draw = after_timeout(now);
    let timer = RedrawTimer::default();
    let later = now + Duration::from_secs(1);
    timer.set_deadline(Some(later));
    let poll = crate::UiPoll {
        next: Some(now + DELTA),
        redraw: false,
    };
    let wake = poll.schedule(now, timer.prepare_wait(now));
    assert_eq!(draw.schedule(now, wake), (WaitUntil(now + DELTA), false));
    let soon = now + DELTA;
    let input = crate::UiPoll {
        next: None,
        redraw: true,
    };
    let wake = input.schedule(soon, timer.prepare_wait(soon));
    assert_eq!(draw.schedule(soon, wake), (WaitUntil(later), true));
    assert_eq!(draw.begin(soon, Some(&timer)), None);
    assert!(!draw.finish(Presented, soon, DELTA, false));
    assert_eq!(
        draw.schedule(soon, timer.prepare_wait(soon)),
        (WaitUntil(later), false)
    );
}

#[test]
fn continuous_keeps_its_normal_cadence_without_a_retry_deadline() {
    let now = Instant::now();
    let mut draw = RedrawSchedule::new(RenderLoop::Continuous);
    let wake = WaitUntil(now + Duration::from_secs(1));
    for status in [SkippedTimeout, SkippedOccluded, SkippedMinimized, Presented] {
        assert_eq!(draw.begin(now, None), None);
        assert!(!draw.finish(status, now, DELTA, false));
        assert_eq!(draw.schedule(now, (wake, false)), (wake, true));
    }
    assert!(draw.finish(Reconfigured, now, DELTA, false));
    assert!(draw.finish(SurfaceRecreated, now, DELTA, false));
}
