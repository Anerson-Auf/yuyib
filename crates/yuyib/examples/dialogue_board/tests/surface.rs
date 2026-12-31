//! Run explicitly with an adapter. Optional captures contain only this UI.
use super::*;
use yuyib::render::OffscreenRenderer;
fn capture(e: &mut Editor, target: &mut OffscreenRenderer, name: &str) {
    tick(e, e.surface);
    let image = target
        .render_and_capture_rgba8(BACKGROUND, |frame| e.draw(frame).unwrap())
        .unwrap();
    let pixels = image.pixels().as_chunks::<4>().0;
    assert!(
        pixels.iter().any(|c| c[1] > 200 && c[2] > 150),
        "{name}: no highlights"
    );
    #[cfg(feature = "two-d-runtime")]
    if let Some(dir) = std::env::var_os("YUYIB_BOARD_CAPTURE") {
        let path = std::path::PathBuf::from(dir).join(format!("{name}.png"));
        yuyib::image::write_png_rgba8(path, image.width(), image.height(), image.pixels()).unwrap();
    }
}

#[test]
#[ignore = "needs a DX12 or Vulkan adapter"]
fn interactive_story_and_draft_surfaces() {
    let mut e = app(panels::SIZE);
    let mut target = OffscreenRenderer::new(panels::SIZE.width, panels::SIZE.height).unwrap();
    capture(&mut e, &mut target, "board");
    let plus =
        e.ui.cached_layout()
            .unwrap()
            .bounds(WidgetId::new(41))
            .unwrap();
    pointer(&mut e, center(plus));
    tick(&mut e, panels::SIZE);
    e.tips.update(
        &e.ui,
        false,
        std::time::Instant::now() + Duration::from_secs(2),
    );
    assert!(e.tips.visible().is_some());
    capture(&mut e, &mut target, "hint");
    button(&mut e, 14);
    button(&mut e, 100);
    button(&mut e, 101);
    button(&mut e, 100);
    capture(&mut e, &mut target, "preview");
    button(&mut e, 14);
    button(&mut e, 200);
    capture(&mut e, &mut target, "answer");
    button(&mut e, 66);
    capture(&mut e, &mut target, "condition");
    act(&mut e, Action::Cancel);
    button(&mut e, 63);
    capture(&mut e, &mut target, "link");
    act(&mut e, Action::Cancel);
    act(&mut e, Action::Cancel);
    button(&mut e, 23);
    capture(&mut e, &mut target, "text");
    button(&mut e, 51);
    button(&mut e, 11);
    capture(&mut e, &mut target, "search");
}

#[test]
#[ignore = "needs a DX12 or Vulkan adapter"]
fn responsive_graph_and_inspector() {
    for (name, [w, h]) in [
        ("minimum", [272, 400]),
        ("narrow", [320, 568]),
        ("mobile", [375, 812]),
        ("tablet", [730, 650]),
        ("low", [910, 420]),
        ("compact", [1024, 640]),
    ] {
        let size = Size::new(w, h);
        let mut e = app(size);
        let mut target = OffscreenRenderer::new(w, h).unwrap();
        capture(&mut e, &mut target, name);
        if w == 320 {
            act(&mut e, Action::Preview);
            capture(&mut e, &mut target, "mobile-play");
            act(&mut e, Action::Cancel);
            act(&mut e, Action::Write(Field::NewNode(None)));
            capture(&mut e, &mut target, "mobile-write");
            assert!(!e.state.borrow_mut().b.try_close());
            capture(&mut e, &mut target, "mobile-confirm");
            act(&mut e, Action::Cancel);
            act(&mut e, Action::Cancel);
            act(&mut e, Action::Write(Field::NewChoice));
            e.state
                .borrow_mut()
                .active
                .as_mut()
                .unwrap()
                .input
                .replace_selection(&"Ы".repeat(256));
            act(&mut e, Action::Accept);
            act(&mut e, Action::Cancel);
            act(&mut e, Action::Page(1));
            capture(&mut e, &mut target, "mobile-long");
        }
        if w == 1024 {
            act(&mut e, Action::Zoom(1));
            act(&mut e, Action::Zoom(1));
            capture(&mut e, &mut target, "zoom");
        }
    }
}
