use super::*;
use crate::{
    UiCustomPaintRegistry, UiInputRenderOptions, UiPaintList, UiRenderError, UiRenderLimits,
    UiScale, UiVisualStyle,
};
use yuyib_ui::{
    Dimension, KeyboardInput, LayoutConstraints, LayoutKind, PointerInput, UiBuilder, UiInputState,
    UiLayout, UiTokens, UiTree, Widget, WidgetId, handle_input, handle_keyboard_input, layout,
};

const ID: WidgetId = WidgetId::new(4);
const BOUNDS: Rect = rect(13, 8, 113, 24);

const fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        origin: Point::new(x, y),
        size: Size::new(width, height),
    }
}

fn slider_at(value: u32) -> Slider {
    let mut slider = Slider::new(ID, 100).unwrap();
    slider.set_value(value);
    slider
}

fn scene(widget: Widget, bounds: Rect) -> (UiTree, UiLayout) {
    let tree = UiBuilder::new(WidgetId::new(1), LayoutKind::Absolute)
        .child(
            widget.with_constraints(
                LayoutConstraints::auto()
                    .with_absolute_position(bounds.origin)
                    .with_width(Dimension::Points(bounds.size.width))
                    .with_height(Dimension::Points(bounds.size.height)),
            ),
        )
        .build()
        .unwrap();
    let layout = layout(&tree, Size::new(240, 80)).unwrap();
    assert_eq!(layout.bounds(ID), Some(bounds));
    (tree, layout)
}

fn extract(
    widget: Widget,
    bounds: Rect,
    options: UiInputRenderOptions<'_>,
    painter: impl for<'a> FnMut(UiCustomPaintContext<'a>, &mut UiPaintCanvas) + 'static,
) -> Result<UiPaintList, UiRenderError> {
    let (tree, layout) = scene(widget, bounds);
    let mut painters = UiCustomPaintRegistry::default();
    painters.on_paint(ID, painter);
    UiPaintList::extract(
        tree.root(),
        &layout,
        UiTokens::default(),
        options,
        Some(&mut painters),
    )
}

fn standard(slider: &Slider, bounds: Rect, options: UiInputRenderOptions<'_>) -> UiPaintList {
    let model = slider.clone();
    extract(slider.widget(), bounds, options, move |ctx, canvas| {
        let projection = UiSliderStyle::default().paint(&model, ctx, canvas);
        assert_eq!(projection, model.projection(bounds));
    })
    .unwrap()
}

fn color_at(list: &UiPaintList, pixel: Point) -> Color {
    list.rectangles()
        .rectangles()
        .iter()
        .rev()
        .find(|r| r.bounds.contains(pixel))
        .unwrap()
        .color
}

#[test]
fn track_segments_share_the_input_position_at_each_scale_and_at_the_limits() {
    let input = UiInputState::default();
    let style = UiSliderStyle::default();
    let bounds = rect(-19, 3, 113, 24);
    for value in [0, 25, 50, 100] {
        let slider = slider_at(value);
        let projection = slider.projection(bounds).unwrap();
        let list = standard(&slider, bounds, UiInputRenderOptions::new(&input));
        let parts = list.rectangles().rectangles();
        assert!(parts.iter().all(|r| r.clip.is_none()));
        let filled = parts.iter().find(|r| r.color == style.filled);
        let empty = parts.iter().find(|r| r.color == style.track);
        assert_eq!(filled.is_some(), value != 0);
        assert_eq!(empty.is_some(), value != 100);
        assert_eq!(color_at(&list, projection.handle()), style.handle);
        for factor in [1.25, 2.0, 1.5, 1.0, 1.25] {
            let scale = UiScale::new(factor).unwrap();
            let outer = UiClipRect::new(scale.physical_rect(bounds).unwrap());
            for part in parts {
                let pixels = scale.physical_rect(part.bounds).unwrap();
                assert_eq!(outer.intersection(pixels), Some(pixels));
            }
            if let (Some(left), Some(right)) = (filled, empty) {
                assert_eq!(right.bounds.origin.x, projection.handle().x);
                let a = scale.physical_rect(left.bounds).unwrap();
                let b = scale.physical_rect(right.bounds).unwrap();
                assert_eq!(a.origin.x + to_i32(a.size.width), b.origin.x);
            } else {
                assert_eq!(parts[0].bounds.size.width, projection.track().size.width);
            }
        }
    }
}

#[test]
fn hover_capture_and_disabled_states_resolve_on_the_handle() {
    let style = UiSliderStyle::default();
    let mut slider = slider_at(50);
    let centre = slider.projection(BOUNDS).unwrap().handle();
    let (tree, layout) = scene(slider.widget(), BOUNDS);
    let mut input = UiInputState::default();
    handle_input(&tree, &layout, &mut input, PointerInput::Move(centre)).unwrap();
    let hovered = standard(&slider, BOUNDS, UiInputRenderOptions::new(&input));
    assert_eq!(color_at(&hovered, centre), style.hover);
    for event in [
        PointerInput::PrimaryDown(centre),
        PointerInput::Move(Point::new(210, 70)),
    ] {
        handle_input(&tree, &layout, &mut input, event).unwrap();
    }
    assert_eq!(input.hovered(), None);
    assert_eq!(input.pressed(), Some(ID));
    let options = UiInputRenderOptions::new(&input);
    assert_eq!(
        color_at(&standard(&slider, BOUNDS, options), centre),
        style.active
    );

    // Either side may have been disabled while the old press is still retained.
    let model = slider.clone();
    let disabled = extract(
        slider.widget().with_enabled(false),
        BOUNDS,
        options,
        move |ctx, canvas| {
            style.paint(&model, ctx, canvas).unwrap();
        },
    )
    .unwrap();
    assert_eq!(color_at(&disabled, centre), style.disabled);
    slider.set_enabled(false);
    let disabled = standard(&slider, BOUNDS, options);
    assert_eq!(color_at(&disabled, centre), style.disabled);
    assert_eq!(
        color_at(&disabled, Point::new(26, centre.y)),
        style.disabled
    );
}

#[test]
fn keyboard_accent_stays_on_the_handle_and_widget_outline_is_emitted_once() {
    let style = UiSliderStyle::default();
    let slider = slider_at(50);
    let (tree, layout) = scene(slider.widget(), BOUNDS);
    let mut input = UiInputState::default();
    handle_keyboard_input(&tree, &layout, &mut input, KeyboardInput::Tab).unwrap();
    assert_eq!(input.focused(), Some(ID));
    let options = UiInputRenderOptions::new(&input);
    let plain = standard(&slider, BOUNDS, options.with_visuals(UiVisualStyle::none()));
    let with_outline = standard(&slider, BOUNDS, options);
    let parts = plain.rectangles().rectangles();
    let handle = UiClipRect::new(slider.projection(BOUNDS).unwrap().handle_bounds());
    assert!(parts.iter().any(|r| r.color == style.focus));
    for part in parts
        .iter()
        .filter(|r| r.color != style.track && r.color != style.filled)
    {
        assert_eq!(handle.intersection(part.bounds), Some(part.bounds));
    }
    let decorated = with_outline.rectangles().rectangles();
    assert_eq!(&decorated[..parts.len()], parts);
    assert_eq!(decorated.len(), parts.len() + 4);
}

#[test]
fn custom_track_is_clipped_before_the_handle_and_preserves_the_next_paint_clip() {
    let slider = slider_at(50);
    let expected = slider.projection(BOUNDS).unwrap();
    let style = UiSliderStyle::default();
    let input = UiInputState::default();
    let pass = UiClipRect::new(rect(0, 15, 80, 11));
    let track = Color::rgb(248, 152, 108);
    let label = Color::rgb(229, 229, 240);
    let list = extract(
        slider.widget(),
        BOUNDS,
        UiInputRenderOptions::new(&input).with_clip(Some(pass)),
        move |ctx, canvas| {
            let projection = style.paint_with_track(&slider, ctx, canvas, |p, canvas| {
                assert_eq!(p, expected);
                canvas.rectangle(rect(-100, -100, 400, 400), track);
            });
            assert_eq!(projection, Some(expected));
            canvas.rectangle(rect(0, 15, 4, 8), label);
        },
    )
    .unwrap();
    let parts = list.rectangles().rectangles();
    assert_eq!(parts[0].bounds, pass.intersection(BOUNDS).unwrap());
    assert_eq!(parts.iter().filter(|r| r.color == track).count(), 1);
    assert!(
        !parts
            .iter()
            .any(|r| r.color == style.filled || r.color == style.track)
    );
    assert_eq!(color_at(&list, expected.handle()), style.handle);
    assert_eq!(color_at(&list, Point::new(63, 20)), style.outline);
    assert_eq!(color_at(&list, Point::new(0, 15)), label);
    assert_eq!(parts.last().unwrap().clip, Some(pass));
}

#[test]
fn short_tracks_retain_the_centre_pixel_without_spilling_or_empty_rectangles() {
    let input = UiInputState::default();
    for width in 2..=15 {
        for height in [1, 2, 3, 5, 12, 13] {
            for value in [0, 50, 100] {
                let slider = slider_at(value);
                let bounds = rect(9, 6, width, height);
                let projection = slider.projection(bounds).unwrap();
                let list = standard(&slider, bounds, UiInputRenderOptions::new(&input));
                assert_eq!(
                    color_at(&list, projection.handle()),
                    UiSliderStyle::default().handle
                );
                let clip = UiClipRect::new(bounds);
                for part in list.rectangles().rectangles() {
                    assert_eq!(clip.intersection(part.bounds), Some(part.bounds));
                }
            }
        }
    }
}

#[test]
fn invisible_sliders_skip_the_track_and_clipped_fragments_respect_the_budget() {
    let input = UiInputState::default();
    let style = UiSliderStyle::default();
    let options = UiInputRenderOptions::new(&input).with_limits(UiRenderLimits {
        max_rectangles: 1,
        ..UiRenderLimits::default()
    });
    let outside = UiClipRect::new(rect(0, 0, 3, 3));
    for (bounds, clip) in [(rect(1, 1, 1, 5), None), (BOUNDS, Some(outside))] {
        let slider = slider_at(50);
        let list = extract(
            slider.widget(),
            bounds,
            options.with_clip(clip),
            move |ctx, canvas| {
                assert_eq!(
                    style.paint_with_track(&slider, ctx, canvas, |_, _| panic!("hidden")),
                    None
                );
            },
        )
        .unwrap();
        assert!(list.rectangles().is_empty());
    }
    let slider = slider_at(50);
    let narrow = UiClipRect::new(rect(21, 20, 3, 1));
    let list = standard(&slider, BOUNDS, options.with_clip(Some(narrow)));
    let parts = list.rectangles().rectangles();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].bounds, narrow.bounds());
    assert_eq!(parts[0].color, style.filled);
    let overflow = extract(slider.widget(), BOUNDS, options, move |ctx, canvas| {
        style.paint(&slider, ctx, canvas).unwrap();
    });
    assert!(matches!(
        overflow,
        Err(UiRenderError::TooManyRectangles { limit: 1, .. })
    ));
}
