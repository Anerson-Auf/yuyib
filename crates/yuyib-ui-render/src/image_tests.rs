use super::*;
mod canvas;
mod updates;
use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer, RenderViewport};
use yuyib_ui::{
    ColorToken, Dimension, LayoutConstraints, LayoutKind, Point, Rect, Size, UiBuilder, UiTree,
    WidgetStyle, handle_scroll_input, layout_with_input_state,
};

const ICON: UiImageId = UiImageId::new(1);
const SECOND: UiImageId = UiImageId::new(2);
const BLACK: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 1.0);

fn id(key: &str) -> WidgetId {
    WidgetId::from_key(key)
}

fn size(w: u32, h: u32) -> LayoutConstraints {
    LayoutConstraints::auto()
        .with_width(Dimension::Points(w))
        .with_height(Dimension::Points(h))
}

fn at(x: i32, y: i32, w: u32, h: u32) -> LayoutConstraints {
    size(w, h).with_absolute_position(Point::new(x, y))
}

fn rect(x: i32, y: i32, w: u32, h: u32) -> Rect {
    Rect {
        origin: Point::new(x, y),
        size: Size::new(w, h),
    }
}

fn pixel(frame: &CapturedFrameRgba8, x: u32, y: u32) -> [u8; 4] {
    let start = ((y * frame.width() + x) * 4) as usize;
    frame.pixels()[start..start + 4].try_into().unwrap()
}

fn source(x: u8, y: u8) -> [u8; 4] {
    [x * 50 + 10, y * 50 + 20, 200, 255]
}

fn tree_with_scroll() -> UiTree {
    let inner = Widget::scroll_view(id("inner"))
        .with_constraints(size(24, 20))
        .with_children(vec![
            Widget::container(id("inside"), LayoutKind::Column)
                .with_constraints(size(32, 40))
                .with_children(vec![
                    Widget::image(id("icon"), ICON).with_constraints(size(32, 40)),
                ]),
        ]);
    let outer = Widget::scroll_view(id("outer"))
        .with_constraints(at(4, 4, 20, 16))
        .with_children(vec![
            Widget::container(id("content"), LayoutKind::Column)
                .with_constraints(size(24, 56))
                .with_children(vec![
                    Widget::spacer(id("gap")).with_constraints(size(24, 10)),
                    inner,
                ]),
        ]);
    UiBuilder::new(id("root"), LayoutKind::Absolute)
        .child(outer)
        .build()
        .unwrap()
}

fn cropped_icons() -> UiImageDrawList {
    let tree = tree_with_scroll();
    let mut state = UiInputState::default();
    let mut layout = layout_with_input_state(&tree, Size::new(32, 32), &state).unwrap();
    for (point, delta) in [(Point::new(5, 8), -6), (Point::new(5, 12), -10)] {
        handle_scroll_input(&tree, &layout, &mut state, point, delta).unwrap();
        layout = layout_with_input_state(&tree, Size::new(32, 32), &state).unwrap();
    }
    assert_eq!(state.scroll_offset(id("outer")), 6);
    assert_eq!(state.scroll_offset(id("inner")), 10);
    let list = extract_image_draw_list_clipped(
        tree.root(),
        &layout,
        Some(UiClipRect::new(rect(8, 10, 20, 20))),
        UiRenderLimits::default(),
    )
    .unwrap();
    assert_eq!(list.original_bounds(0), Some(rect(4, -2, 32, 40)));
    assert_eq!(list.quads()[0].bounds, rect(8, 10, 16, 10));
    assert_eq!(list.original_bounds(1), None);
    list
}

#[test]
fn nested_clips_preserve_the_original_destination_and_round_shared_edges() {
    let list = cropped_icons();
    let scale = UiScale::new(1.5).unwrap();
    assert_eq!(
        scale.physical_rect(list.quads()[0].bounds).unwrap(),
        rect(12, 15, 24, 15)
    );
    assert_eq!(
        scale.logical_size(Size::new(47, 48)).unwrap(),
        Size::new(32, 32)
    );
    let fractional = UiScale::new(1.25).unwrap();
    assert_eq!(
        fractional.physical_rect(rect(2, 0, 2, 1)).unwrap(),
        rect(3, 0, 2, 1)
    );
    for factor in [f64::NAN, f64::INFINITY, 0.0, -0.5] {
        assert_eq!(UiScale::new(factor), Err(UiRenderError::InvalidScale));
    }
    assert_eq!(
        UiScale::new(f64::MIN_POSITIVE)
            .unwrap()
            .logical_size(Size::new(1, 1)),
        Err(UiRenderError::InvalidScale)
    );
}

#[test]
fn registry_validates_before_replacing_or_copying() {
    let images = UiImages::new(UiImageLimits {
        max_textures: 1,
        max_dimension: 2,
        max_bytes: 8,
        ..Default::default()
    });
    let clone = images.clone();
    let one = Size::new(1, 1);
    images.insert_rgba8(ICON, one, &[42; 4]).unwrap();
    assert!(matches!(
        clone.insert_rgba8(SECOND, one, &[0; 4]),
        Err(UiImageError::TextureLimit { limit: 1 })
    ));
    assert!(matches!(
        images.insert_rgba8(ICON, Size::new(2, 2), &[0; 16]),
        Err(UiImageError::ByteLimit { limit: 8 })
    ));
    for size in [Size::new(0, 1), Size::new(3, 1), Size::new(1, 0)] {
        assert!(matches!(
            images.insert_rgba8(ICON, size, &[]),
            Err(UiImageError::InvalidSize { .. })
        ));
    }
    let huge = UiImages::new(UiImageLimits {
        max_dimension: u32::MAX,
        ..Default::default()
    });
    assert!(matches!(
        huge.insert_rgba8(ICON, Size::new(u32::MAX, 1), &[]),
        Err(UiImageError::InvalidSize { .. })
    ));
    assert_eq!(
        clone.insert_rgba8(ICON, one, &[0; 3]),
        Err(UiImageError::InvalidLength {
            id: ICON,
            expected: 4,
            actual: 3
        })
    );
    assert_eq!((images.len(), images.bytes()), (1, 4));
    clone.insert_rgba8(ICON, Size::new(2, 1), &[0; 8]).unwrap();
    assert_eq!(images.bytes(), 8);
    assert!(images.remove(ICON));
    assert!(clone.is_empty());
    assert_eq!(clone.bytes(), 0);
    assert!(!clone.remove(ICON));
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_crops_uv_in_nested_scroll_and_a_displaced_fractional_dpi_viewport() {
    let list = cropped_icons();
    let images = UiImages::default();
    let rgba: Vec<_> = (0..4)
        .flat_map(|y| (0..4).flat_map(move |x| source(x, y)))
        .collect();
    images.insert_rgba8(ICON, Size::new(4, 4), &rgba).unwrap();
    let mut gpu = OffscreenRenderer::new(64, 64).unwrap();
    let frame = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            let viewport = RenderViewport::new(7, 5, 48, 48).unwrap();
            frame
                .with_viewport(viewport, |sub| {
                    let mut renderer = UiRenderer::new_for_frame(sub);
                    let stats = renderer
                        .draw_images(sub, &list, &images, UiScale::new(1.5).unwrap())
                        .unwrap();
                    assert_eq!(
                        (stats.images, stats.uploads, stats.uploaded_bytes),
                        (1, 1, 64)
                    );
                })
                .unwrap();
        })
        .unwrap();
    for y in 0..64 {
        for x in 0..64 {
            let expected = if (19..43).contains(&x) && (20..35).contains(&y) {
                source(((x - 13) / 12) as u8, ((y - 2) / 15) as u8)
            } else {
                [0, 0, 0, 255]
            };
            assert_eq!(pixel(&frame, x, y), expected, "pixel ({x},{y})");
        }
    }
}

fn ordered(tree: &UiTree, size: Size) -> UiPaintList {
    let input = UiInputState::default();
    let layout = layout_with_input_state(tree, size, &input).unwrap();
    UiPaintList::extract(
        tree.root(),
        &layout,
        UiTokens::default(),
        UiInputRenderOptions::new(&input),
        None,
    )
    .unwrap()
}

fn fill(name: &str, bounds: LayoutConstraints, color: Color) -> Widget {
    Widget::spacer(id(name))
        .with_constraints(bounds)
        .with_style(WidgetStyle::default().with_background(ColorToken::Custom(color)))
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_preserves_order_alpha_and_cached_pixels_across_replacements() {
    let tree = UiBuilder::new(id("root"), LayoutKind::Absolute)
        .child(fill("back", at(0, 0, 48, 24), Color::rgb(0, 0, 200)))
        .child(Widget::image(id("first"), ICON).with_constraints(at(0, 0, 32, 24)))
        .child(fill("front", at(16, 0, 16, 24), Color::rgb(0, 200, 0)))
        .child(Widget::image(id("last"), ICON).with_constraints(at(24, 0, 16, 24)))
        .child(Widget::image(id("hidden"), SECOND).with_constraints(at(60, 0, 8, 8)))
        .build()
        .unwrap();
    let list = ordered(&tree, Size::new(48, 24));
    let images = UiImages::default();
    let initial = [200, 0, 0, 128];
    let one = Size::new(1, 1);
    images.insert_rgba8(ICON, one, &initial).unwrap();
    let mut gpu = OffscreenRenderer::new(48, 24).unwrap();
    let mut renderer = None;
    let mut render = |uploads, invalidate| {
        gpu.render_and_capture_rgba8(BLACK, |frame| {
            let renderer = renderer.get_or_insert_with(|| UiRenderer::new_for_frame(frame));
            if invalidate {
                renderer.invalidate_images();
            }
            let stats = renderer
                .draw_paint_list(frame, &list, &images, UiScale::default())
                .unwrap();
            assert_eq!(
                (stats.images, stats.uploads, renderer.resident_images()),
                (2, uploads, 1)
            );
            assert_eq!(
                (stats.geometry.rectangles, stats.geometry.triangles),
                (2, 8)
            );
        })
        .unwrap()
    };
    let frame = render(1, false);
    assert_eq!(pixel(&frame, 4, 2), [100, 0, 100, 255]);
    assert_eq!(pixel(&frame, 20, 2), [0, 200, 0, 255]);
    assert_eq!(pixel(&frame, 28, 2), [100, 100, 0, 255]);
    assert_eq!(pixel(&frame, 44, 2), [0, 0, 200, 255]);
    images.insert_rgba8(ICON, one, &initial).unwrap();
    assert!(images.insert_rgba8(ICON, one, &[1; 5]).is_err());
    assert!(render(0, false) == frame);
    images.insert_rgba8(ICON, one, &[255, 0, 255, 0]).unwrap();
    assert_eq!(pixel(&render(1, false), 4, 2), [0, 0, 200, 255]);
    images.insert_rgba8(ICON, one, &[16, 96, 180, 255]).unwrap();
    assert_eq!(pixel(&render(1, false), 4, 2), [16, 96, 180, 255]);
    assert_eq!(pixel(&render(1, true), 4, 2), [16, 96, 180, 255]);
}

fn two_icons() -> UiTree {
    UiBuilder::new(id("root"), LayoutKind::Absolute)
        .child(fill("back", at(0, 0, 16, 8), Color::rgb(10, 20, 30)))
        .child(Widget::image(id("left"), ICON).with_constraints(at(0, 0, 8, 8)))
        .child(Widget::image(id("right"), SECOND).with_constraints(at(8, 0, 8, 8)))
        .build()
        .unwrap()
}

#[test]
fn paint_list_enforces_image_and_overlay_limits_after_clipping() {
    let tree = two_icons();
    let input = UiInputState::default();
    let layout = layout_with_input_state(&tree, Size::new(16, 8), &input).unwrap();
    let options = UiInputRenderOptions::new(&input).with_limits(UiRenderLimits {
        max_images: 1,
        max_rectangles: 1,
    });
    let extract = |clip| {
        UiPaintList::extract(
            tree.root(),
            &layout,
            UiTokens::default(),
            options.with_clip(clip),
            None,
        )
    };
    assert!(matches!(
        extract(None),
        Err(UiRenderError::TooManyImages {
            actual: 2,
            limit: 1
        })
    ));
    let mut list = extract(Some(UiClipRect::new(rect(0, 0, 8, 8)))).unwrap();
    assert_eq!(list.images().quads().len(), 1);
    let extra = list.rectangles().rectangles()[0];
    assert!(matches!(
        list.push_overlay(extra),
        Err(UiRenderError::TooManyRectangles {
            actual: 2,
            limit: 1
        })
    ));
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_validates_the_whole_submission_before_paint_and_accumulates_frame_budgets() {
    let tree = two_icons();
    let list = ordered(&tree, Size::new(16, 8));
    let limits = UiImageLimits {
        max_uploads_per_frame: 1,
        ..Default::default()
    };
    let images = UiImages::new(limits);
    let one = Size::new(1, 1);
    images.insert_rgba8(ICON, one, &[10, 90, 120, 255]).unwrap();
    let mut gpu = OffscreenRenderer::new(16, 8).unwrap();
    let mut renderer = None;
    let scale = UiScale::default();
    let frame = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            let painter = renderer.insert(UiRenderer::new_for_frame(frame));
            assert_eq!(
                painter.draw_paint_list(frame, &list, &images, scale),
                Err(UiImageError::Missing(SECOND).into())
            );
            images
                .insert_rgba8(SECOND, one, &[110, 70, 30, 255])
                .unwrap();
            assert_eq!(
                painter.draw_paint_list(frame, &list, &images, scale),
                Err(UiImageError::UploadLimit {
                    uploads: 2,
                    bytes: 8,
                    limits
                }
                .into())
            );
            let tiny = UiImages::new(UiImageLimits {
                max_upload_bytes_per_frame: 7,
                ..Default::default()
            });
            for id in [ICON, SECOND] {
                tiny.insert_rgba8(id, one, &[255; 4]).unwrap();
            }
            assert_eq!(
                painter.draw_images(frame, list.images(), &tiny, scale),
                Err(UiImageError::UploadLimit {
                    uploads: 2,
                    bytes: 8,
                    limits: tiny.limits()
                }
                .into())
            );
            assert_eq!(painter.resident_images(), 0);
        })
        .unwrap();
    assert!(
        frame
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .all(|p| *p == [0, 0, 0, 255])
    );
    let painter = renderer.as_mut().unwrap();
    let layout =
        layout_with_input_state(&tree, Size::new(16, 8), &UiInputState::default()).unwrap();
    let half = |x| {
        extract_image_draw_list_clipped(
            tree.root(),
            &layout,
            Some(UiClipRect::new(rect(x, 0, 8, 8))),
            UiRenderLimits::default(),
        )
        .unwrap()
    };
    let left = half(0);
    let right = half(8);
    gpu.render_frame(BLACK, |frame| {
        assert_eq!(
            painter
                .draw_images(frame, &left, &images, scale)
                .unwrap()
                .uploads,
            1
        );
        assert_eq!(
            painter
                .draw_images(frame, &left, &images, scale)
                .unwrap()
                .uploads,
            0
        );
        assert_eq!(
            painter.draw_images(frame, &right, &images, scale),
            Err(UiImageError::UploadLimit {
                uploads: 2,
                bytes: 8,
                limits
            }
            .into())
        );
    });
    let frame = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            assert_eq!(
                painter
                    .draw_paint_list(frame, &list, &images, scale)
                    .unwrap()
                    .uploads,
                1
            );
            assert_eq!(painter.resident_images(), 2);
        })
        .unwrap();
    assert_eq!(pixel(&frame, 1, 1), [10, 90, 120, 255]);
    assert_eq!(pixel(&frame, 9, 1), [110, 70, 30, 255]);
    images.remove(SECOND);
    gpu.render_frame(BLACK, |frame| {
        assert_eq!(
            painter.draw_images(frame, list.images(), &images, scale),
            Err(UiImageError::Missing(SECOND).into())
        );
        assert_eq!(painter.resident_images(), 1);
        images.clear();
        painter
            .draw_images(frame, &UiImageDrawList::default(), &images, scale)
            .unwrap();
        assert_eq!(painter.resident_images(), 0);
    });
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_respects_sampling_options_and_registry_identity() {
    let tree = UiBuilder::new(id("root"), LayoutKind::Absolute)
        .child(Widget::image(id("icon"), ICON).with_constraints(at(0, 0, 8, 4)))
        .build()
        .unwrap();
    let list = ordered(&tree, Size::new(8, 4));
    let images = UiImages::default();
    let ramp = [0, 0, 0, 255, 128, 128, 128, 255];
    let size = Size::new(2, 1);
    images.insert_rgba8(ICON, size, &ramp).unwrap();
    let mut gpu = OffscreenRenderer::new(8, 4).unwrap();
    let mut renderer = None;
    let mut draw = |sources: &UiImages| {
        gpu.render_and_capture_rgba8(BLACK, |frame| {
            let painter = renderer.get_or_insert_with(|| UiRenderer::new_for_frame(frame));
            assert_eq!(
                painter
                    .draw_images(frame, list.images(), sources, UiScale::default())
                    .unwrap()
                    .uploads,
                1
            );
        })
        .unwrap()
    };
    let nearest = draw(&images);
    assert_eq!(pixel(&nearest, 3, 2), [0, 0, 0, 255]);
    assert_eq!(pixel(&nearest, 4, 2), [128, 128, 128, 255]);
    images
        .insert_rgba8_with_options(
            ICON,
            size,
            &ramp,
            UiImageOptions {
                srgb: false,
                linear_filter: true,
            },
        )
        .unwrap();
    let filtered = draw(&images);
    assert_eq!(pixel(&filtered, 0, 2), [0, 0, 0, 255]);
    assert!(pixel(&filtered, 3, 2)[0].abs_diff(48) <= 1);
    assert_eq!(pixel(&filtered, 7, 2), [128, 128, 128, 255]);
    images
        .insert_rgba8_with_options(
            ICON,
            size,
            &ramp,
            UiImageOptions {
                srgb: true,
                linear_filter: false,
            },
        )
        .unwrap();
    let decoded = draw(&images);
    assert!(pixel(&decoded, 7, 2)[0].abs_diff(55) <= 1);
    let other = UiImages::default();
    other
        .insert_rgba8(ICON, Size::new(1, 1), &[25, 50, 75, 255])
        .unwrap();
    assert_eq!(pixel(&draw(&other), 0, 2), [25, 50, 75, 255]);
    assert!(draw(&images) == decoded);
    let mut second_device = OffscreenRenderer::new(8, 4).unwrap();
    second_device.render_frame(BLACK, |frame| {
        let painter = renderer.as_mut().unwrap();
        assert_eq!(
            painter.draw_images(frame, list.images(), &images, UiScale::default()),
            Err(UiRenderError::IncompatibleTarget)
        );
    });
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn gpu_keeps_scroll_thumb_custom_paint_and_clipped_focus_above_icons() {
    use std::{cell::Cell, rc::Rc};
    use yuyib_ui::{KeyboardInput, handle_keyboard_input};

    let content = Widget::container(id("content"), LayoutKind::Column)
        .with_constraints(size(48, 64))
        .with_children(vec![
            Widget::image(id("file"), ICON).with_constraints(size(48, 64)),
        ]);
    let tree = UiBuilder::new(id("root"), LayoutKind::Absolute)
        .child(Widget::button(id("tool"), "Open").with_constraints(at(4, 4, 40, 24)))
        .child(
            Widget::scroll_view(id("scroll"))
                .with_constraints(at(4, 4, 40, 24))
                .with_children(vec![content]),
        )
        .child(
            Widget::custom(id("badge"), LayoutKind::Absolute).with_constraints(at(20, 10, 8, 12)),
        )
        .build()
        .unwrap();
    let mut input = UiInputState::default();
    let layout = layout_with_input_state(&tree, Size::new(64, 40), &input).unwrap();
    handle_keyboard_input(&tree, &layout, &mut input, KeyboardInput::Tab).unwrap();
    assert_eq!(input.focused(), Some(id("tool")));
    let calls = Rc::new(Cell::new(0));
    let observed = Rc::clone(&calls);
    let mut paint = UiCustomPaintRegistry::default();
    paint.on_paint(id("badge"), move |_, canvas| {
        observed.set(observed.get() + 1);
        canvas.fill(Color::rgb(10, 20, 30));
    });
    let visuals = UiVisualStyle::none()
        .with_focus_outline(Some(UiBorder::new(Color::rgb(252, 180, 4), 2).unwrap()))
        .with_scroll_thumb(Some(Color::rgb(70, 80, 90)));
    let options = UiInputRenderOptions::new(&input)
        .with_visuals(visuals)
        .with_clip(Some(UiClipRect::new(rect(6, 4, 40, 27))));
    let mut list = UiPaintList::extract(
        tree.root(),
        &layout,
        UiTokens::default(),
        options,
        Some(&mut paint),
    )
    .unwrap();
    assert_eq!(calls.get(), 1);
    let count = list.rectangles().rectangles().len();
    list.push_overlay(UiRectangle {
        widget: id("outside"),
        bounds: rect(0, 0, 50, 35),
        color: Color::rgb(1, 2, 3),
        clip: Some(UiClipRect::new(rect(0, 0, 6, 40))),
    })
    .unwrap();
    assert_eq!(list.rectangles().rectangles().len(), count);
    let images = UiImages::default();
    images
        .insert_rgba8(ICON, Size::new(1, 1), &[40, 50, 60, 255])
        .unwrap();
    let mut gpu = OffscreenRenderer::new(64, 40).unwrap();
    let result = gpu
        .render_and_capture_rgba8(BLACK, |frame| {
            let painter = &mut UiRenderer::new_for_frame(frame);
            let limit = frame.device().limits().max_texture_dimension_2d;
            let oversized = Size::new(limit + 1, 1);
            let big = UiImages::new(UiImageLimits {
                max_dimension: limit + 1,
                ..Default::default()
            });
            big.insert_rgba8(ICON, oversized, &vec![0; 4 * oversized.width as usize])
                .unwrap();
            assert_eq!(
                painter.draw_images(frame, list.images(), &big, UiScale::default()),
                Err(UiImageError::InvalidSize {
                    id: ICON,
                    size: oversized,
                    limit
                }
                .into())
            );
            painter
                .draw_paint_list(frame, &list, &images, UiScale::default())
                .unwrap();
        })
        .unwrap();
    assert_eq!(calls.get(), 1);
    assert_eq!(pixel(&result, 4, 4), [0, 0, 0, 255]);
    assert_eq!(pixel(&result, 7, 4), [252, 180, 4, 255]);
    assert_eq!(pixel(&result, 10, 10), [40, 50, 60, 255]);
    assert_eq!(pixel(&result, 20, 10), [10, 20, 30, 255]);
    assert_eq!(pixel(&result, 39, 7), [70, 80, 90, 255]);
    assert_eq!(pixel(&result, 42, 7), [252, 180, 4, 255]);
    assert_eq!(pixel(&result, 32, 28), [0, 0, 0, 255]);
}
