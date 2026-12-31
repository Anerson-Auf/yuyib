use super::*;

fn list(max_images: usize, scale_clip: Rect) -> Result<UiPaintList, UiRenderError> {
    let custom = id("map");
    let tree = UiBuilder::new(id("root"), LayoutKind::Absolute)
        .child(Widget::image(id("other"), SECOND).with_constraints(at(0, 0, 3, 3)))
        .child(Widget::custom(custom, LayoutKind::Absolute).with_constraints(at(4, 2, 12, 10)))
        .build()
        .unwrap();
    let input = UiInputState::default();
    let layout = layout_with_input_state(&tree, Size::new(24, 16), &input).unwrap();
    let mut painters = UiCustomPaintRegistry::default();
    painters.on_paint(custom, |_, canvas| {
        canvas.fill(Color::rgb(7, 8, 9));
        // Left quarter falls outside the custom widget. The top and
        // bottom gutters should still expose the background.
        canvas.image(rect(0, 4, 16, 6), ICON);
        canvas.rectangle(rect(9, 4, 2, 6), Color::rgb(255, 123, 31));
        canvas.image(rect(10, 6, 2, 2), SECOND);
        canvas.image(rect(16, 3, 5, 4), UiImageId::new(999));
    });
    let options = UiInputRenderOptions::new(&input)
        .with_limits(UiRenderLimits {
            max_images,
            max_rectangles: 2,
        })
        .with_clip(Some(UiClipRect::new(scale_clip)));
    UiPaintList::extract(
        tree.root(),
        &layout,
        UiTokens::default(),
        options,
        Some(&mut painters),
    )
}

#[test]
fn images_share_tree_budget_and_keep_original_uv_bounds() {
    let bounds = rect(0, 0, 24, 16);
    assert!(matches!(
        list(2, bounds),
        Err(UiRenderError::TooManyImages {
            actual: 3,
            limit: 2
        })
    ));
    let full = list(3, bounds).unwrap();
    let cropped = list(2, rect(7, 1, 7, 9)).unwrap();
    assert_eq!(full.images().quads().len(), 3);
    assert_eq!(full.images().quads()[1].bounds, rect(4, 4, 12, 6));
    assert_eq!(cropped.images().quads()[0].bounds, rect(7, 4, 7, 6));
    assert_eq!(cropped.images().original_bounds(0), Some(rect(0, 4, 16, 6)));
    assert_eq!(cropped.images().quads()[0].widget, id("map"));
    assert_eq!(cropped.images().quads()[1].image, SECOND);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_draws_cropped_map_between_background_and_marker_at_fractional_dpi() {
    let list = list(3, rect(0, 0, 24, 16)).unwrap();
    let images = UiImages::default();
    let texels: Vec<_> = (0..4).flat_map(|x| source(x, 0)).collect();
    images.insert_rgba8(ICON, Size::new(4, 1), &texels).unwrap();
    images
        .insert_rgba8(SECOND, Size::new(1, 1), &[21, 222, 140, 255])
        .unwrap();
    let mut gpu = OffscreenRenderer::new(36, 24).unwrap();
    let frame = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            let mut renderer = UiRenderer::new_for_frame(frame);
            let stats = renderer
                .draw_paint_list(frame, &list, &images, UiScale::new(1.5).unwrap())
                .unwrap();
            assert_eq!((stats.images, stats.uploads), (3, 2));
        })
        .unwrap();
    assert_eq!(pixel(&frame, 5, 7), [0, 0, 0, 255]);
    assert_eq!(pixel(&frame, 7, 5), [7, 8, 9, 255]);
    assert_eq!(pixel(&frame, 7, 7), source(1, 0));
    assert_eq!(pixel(&frame, 14, 10), [255, 123, 31, 255]);
    assert_eq!(pixel(&frame, 15, 10), [21, 222, 140, 255]);
    assert_eq!(pixel(&frame, 23, 9), source(3, 0));
    assert_eq!(pixel(&frame, 24, 9), [0, 0, 0, 255]);
}
