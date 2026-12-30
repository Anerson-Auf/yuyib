use super::*;
use std::io;
use yuyib_render::{ClearColor, OffscreenRenderer};

struct Probe {
    log: Rc<RefCell<Vec<(u32, RenderViewport)>>>,
    fail: bool,
}

impl ViewLayer<u32> for Probe {
    type Snapshot = u32;
    type Error = io::Error;
    fn extract(&mut self, value: &mut u32, _: RenderViewport) -> io::Result<u32> {
        if *value == 0 {
            return Err(io::Error::other("missing source"));
        }
        Ok(*value)
    }
    fn draw(&mut self, frame: &mut RenderFrame<'_>, value: u32) -> io::Result<()> {
        self.log.borrow_mut().push((value, frame.viewport()));
        if self.fail {
            Err(io::Error::other("draw stopped"))
        } else {
            Ok(())
        }
    }
}

fn probe() -> Probe {
    Probe {
        log: Rc::default(),
        fail: false,
    }
}

#[test]
fn odd_and_single_pixel_splits_have_no_gaps_or_double_hits() {
    for width in [1, 2, 3, 5, 101, 1024, 1921, 4095] {
        let parent = RenderViewport::new(31, 7, width, 16).unwrap();
        for boundary in [1, 3333, 5000, 6667, 9999] {
            let a = ViewRect::from_edges(0, 0, boundary, 10_000)
                .unwrap()
                .resolve(parent);
            let b = ViewRect::from_edges(boundary, 0, 10_000, 10_000)
                .unwrap()
                .resolve(parent);
            for x in 31..31 + width {
                let hits = [a, b]
                    .into_iter()
                    .flatten()
                    .filter(|v| v.local_position(f64::from(x), 8.).is_some())
                    .count();
                assert_eq!(hits, 1, "x={x} width={width}");
            }
        }
    }
}

#[test]
fn route_reverse_paint_order_with_hidden_and_click_through_overlays() {
    let mut stack = ViewLayers::default();
    let base = stack.add("world", ViewRect::FULL, probe()).unwrap();
    let panel = stack
        .add(
            "map",
            ViewRect::from_edges(5000, 0, 10_000, 5000).unwrap(),
            probe(),
        )
        .unwrap();
    let ui = stack.layout().clone();
    let full = RenderViewport::new(3, 5, 100, 120).unwrap();
    let hit = |p| ui.hit_test(full, p).map(|(h, xy)| (h.name(), xy));
    assert_eq!(hit([53., 5.]), Some(("map", [0., 0.])));
    assert_eq!(hit([53., 65.]), Some(("world", [50., 60.])));
    assert!(hit([103., 5.]).is_none());
    assert!(hit([f64::NAN, 9.]).is_none());
    panel.set_interactive(false);
    assert_eq!(hit([53., 5.]), Some(("world", [50., 0.])));
    panel.set_interactive(true);
    panel.set_rect(ViewRect::FULL);
    assert_eq!(hit([3., 124.]), Some(("map", [0., 119.])));
    panel.set_visible(false);
    base.set_visible(false);
    assert!(hit([60., 10.]).is_none());
}

#[test]
fn invalid_registration_is_atomic_and_does_not_invalidate_a_prepared_view() {
    let mut stack = ViewLayers::default();
    for edges in [
        [0, 0, 0, 10],
        [3, 0, 1, 7],
        [0, 0, 12, 10_001],
        [1, 2, 6, 2],
    ] {
        let [l, t, r, b] = edges;
        assert!(ViewRect::from_edges(l, t, r, b).is_err());
    }
    stack.add("main", ViewRect::FULL, probe()).unwrap();
    let parent = RenderViewport::new(0, 0, 5, 5).unwrap();
    stack.prepare(&mut 12, parent).unwrap();
    for key in ["main", "", "  ", "x\ny", &"x".repeat(129)] {
        assert!(matches!(
            stack.add(key, ViewRect::FULL, probe()),
            Err(ViewError::InvalidName)
        ));
    }
    assert_eq!(stack.prepared, Some(parent));
    for n in 1..MAX_VIEWS {
        stack.add(n.to_string(), ViewRect::FULL, probe()).unwrap();
    }
    assert!(stack.prepared.is_none());
    assert!(matches!(
        stack.add("extra", ViewRect::FULL, probe()),
        Err(ViewError::Limit)
    ));
    assert_eq!(stack.layout().views().count(), MAX_VIEWS);
}

#[test]
fn failed_extraction_cancels_previously_prepared_data_and_preserves_cause() {
    let parent = RenderViewport::new(0, 0, 4, 7).unwrap();
    let mut stack = ViewLayers::default();
    let h = stack.add("scene", ViewRect::FULL, probe()).unwrap();
    stack.prepare(&mut 8, parent).unwrap();
    let error = stack.prepare(&mut 0, parent).unwrap_err();
    assert!(matches!(&error, ViewError::Extract(name, _) if name == "scene"));
    assert_eq!(error.source().unwrap().to_string(), "missing source");
    assert!(stack.prepared.is_none() && stack.active.is_empty());
    h.set_visible(false);
    stack.prepare(&mut 0, parent).unwrap();
    assert_eq!(stack.prepared, Some(parent));
    assert!(stack.active.is_empty());
}

#[test]
fn application_borrows_projected_source_only_during_extraction() {
    let source = Rc::new(RefCell::new((123, false)));
    let mut stack = ViewLayers::default();
    stack.add("scene", ViewRect::FULL, probe()).unwrap();
    let mut application =
        crate::Application::new().view_layers_with(source.clone(), stack, |state| &mut state.0);
    let views = application.views.as_mut().unwrap();
    let rect = RenderViewport::new(0, 0, 99, 58).unwrap();
    let read = source.borrow();
    assert!(matches!(
        views.prepare(rect),
        Err(ViewError::SourceBorrowed)
    ));
    drop(read);
    views.prepare(rect).unwrap();
    source.borrow_mut().0 = 0;
    assert!(matches!(views.prepare(rect), Err(ViewError::Extract(..))));
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn draw_consumes_one_snapshot_and_restores_parent_on_error() {
    let mut gpu = OffscreenRenderer::new(71, 41).unwrap();
    let mut stack = ViewLayers::default();
    let layer = probe();
    let log = Rc::clone(&layer.log);
    let handle = stack
        .add(
            "left",
            ViewRect::from_edges(0, 0, 5000, 10_000).unwrap(),
            layer,
        )
        .unwrap();
    let mut bad = probe();
    bad.fail = true;
    let bad = stack.add("bad", ViewRect::FULL, bad).unwrap();
    bad.set_visible(false);
    let last = probe();
    let last_log = Rc::clone(&last.log);
    stack.add("last", ViewRect::FULL, last).unwrap();
    gpu.render_frame(ClearColor::default(), |frame| {
        let parent = frame.viewport();
        let other = RenderViewport::new(1, 2, 10, 10).unwrap();
        stack.prepare(&mut 6, other).unwrap();
        assert!(matches!(stack.draw(frame), Err(ViewError::StaleFrame)));
        let mut state = 23;
        stack.prepare(&mut state, parent).unwrap();
        handle.set_rect(ViewRect::FULL);
        state = 77;
        stack.draw(frame).unwrap();
        assert_eq!(
            log.borrow()[0],
            (23, RenderViewport::new(0, 0, 36, 41).unwrap())
        );
        assert!(matches!(stack.draw(frame), Err(ViewError::StaleFrame)));
        bad.set_visible(true);
        bad.set_rect(ViewRect::from_edges(100, 100, 8000, 8000).unwrap());
        stack.prepare(&mut state, parent).unwrap();
        assert!(matches!(stack.draw(frame), Err(ViewError::Draw(name, _)) if name == "bad"));
        assert_eq!(log.borrow()[1], (77, parent));
        assert_eq!(frame.viewport(), parent);
        assert_eq!(last_log.borrow().len(), 1);
        assert!(matches!(stack.draw(frame), Err(ViewError::StaleFrame)));
    });
}
