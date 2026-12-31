use super::*;
use crate::{
    FontSource, LayoutKind, NativeUiTextConfig, TextGlyphRenderLimits, TextGpuRenderError,
    UiBuilder,
};
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_ui::{ColorToken, Widget, WidgetStyle};

fn font() -> NativeUiTextConfig {
    NativeUiTextConfig::new(FontSource::file(
        std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts/segoeui.ttf"),
    ))
}

fn tip(text: &str) -> NativeUiTooltip<'_> {
    NativeUiTooltip::new(
        WidgetId::new(1),
        Rect {
            origin: Point::new(196, 128),
            size: Size::new(10, 10),
        },
        text,
    )
}

#[test]
fn long_tooltip_fits_top_and_bottom_at_fractional_dpi_without_rebuilding_glyphs() {
    let mut text = ApplicationUiText::new(font()).unwrap();
    let scale = UiScale::new(1.25).unwrap();
    let view = Size::new(207, 135);
    let mut tip = tip("Первый маяк\nу очень длинной скалистой набережной");
    let (a, lower) = text.place_tooltip(tip, view, scale).unwrap().unwrap();
    let old_text = text.tooltip_cache.as_ref().unwrap().content.as_ptr();
    tip.anchor.origin = Point::new(-2, 0);
    let (b, upper) = text.place_tooltip(tip, view, scale).unwrap().unwrap();
    assert_eq!(
        text.tooltip_cache.as_ref().unwrap().content.as_ptr(),
        old_text
    );
    assert_eq!(a.bounds.size, b.bounds.size);
    assert!(a.bounds.origin.y > b.bounds.origin.y);
    assert!(!upper.draw_list.quads().is_empty());
    assert!(upper.draw_list.quads().len() < 36);
    assert_eq!(lower.draw_list.quads().len(), upper.draw_list.quads().len());
    for (fill, batch) in [(a, lower), (b, upper)] {
        let r = fill.bounds;
        assert!(r.origin.x >= 8 && r.origin.y >= 8);
        assert!(r.origin.x as u32 + r.size.width <= view.width - 8);
        assert!(r.origin.y as u32 + r.size.height <= view.height - 8);
        let clip = batch.clip.unwrap();
        let physical = scale.physical_rect(r).unwrap();
        assert!(clip.x > physical.origin.x && clip.y > physical.origin.y);
        assert!(clip.x as u32 + clip.width < physical.origin.x as u32 + physical.size.width);
        assert!(clip.y as u32 + clip.height < physical.origin.y as u32 + physical.size.height);
    }
}

#[test]
fn no_blank_boxes_or_hidden_targets_even_with_extreme_insets() {
    let mut text = ApplicationUiText::new(font()).unwrap();
    let scale = UiScale::default();
    let view = Size::new(240, 150);
    let mut sample = tip("  ");
    assert!(text.place_tooltip(sample, view, scale).unwrap().is_none());
    sample.text = "";
    assert!(text.place_tooltip(sample, view, scale).unwrap().is_none());
    sample.text = "Остров";
    sample.anchor.origin.y = 151;
    assert!(text.place_tooltip(sample, view, scale).unwrap().is_none());
    sample.anchor.origin.y = 0;
    assert!(
        text.place_tooltip(sample, Size::new(240, 30), scale)
            .unwrap()
            .is_none()
    );
    sample.padding = Insets::all(u32::MAX);
    assert!(text.place_tooltip(sample, view, scale).unwrap().is_none());
}

#[test]
#[ignore = "requires a GPU and Windows fonts"]
fn tooltip_uses_one_atlas_and_shared_quad_limit_above_an_existing_caption() {
    let tree = UiBuilder::new(WidgetId::new(0), LayoutKind::Column)
        .child(Widget::button(WidgetId::new(1), "A").with_style(
            WidgetStyle::default().with_background(ColorToken::Custom(Color::rgb(190, 0, 0))),
        ))
        .build()
        .unwrap();
    let mut ui = ApplicationUi::new(tree.clone()).with_text(font()).unwrap();
    let mut gpu = OffscreenRenderer::new(240, 150).unwrap();
    let clear = ClearColor::linear(0.1, 0.1, 0.1, 1.);
    let mut layer = tip("Маяк");
    layer.anchor.origin = Point::new(3, 5);
    layer.background = Color::rgb(12, 27, 38);
    let capture = gpu
        .render_and_capture_rgba8(clear, |frame| {
            ui.render_with_tooltip(frame, layer).unwrap();
        })
        .unwrap();
    let mut bright = 0;
    let mut dark = 0;
    for row in capture.pixels().chunks_exact(240 * 4).skip(19).take(30) {
        for p in row.chunks_exact(4).skip(8).take(48) {
            bright += usize::from(p[0] > 170 && p[1] > 170);
            dark += usize::from(p == [12, 27, 38, 255]);
        }
    }
    assert!(
        bright > 12 && dark > 500,
        "glyph pixels={bright}, fill={dark}"
    );
    let text = ui.text.as_ref().unwrap();
    assert_eq!(text.batches_cache.as_ref().unwrap().widgets.len(), 1);
    assert!(text.gpu_atlas.is_some());
    let mut limited = ApplicationUi::new(tree)
        .with_text(font().with_gpu_limits(TextGlyphRenderLimits {
            max_quads: 1,
            ..Default::default()
        }))
        .unwrap();
    gpu.render_and_capture_rgba8(clear, |frame| {
        assert!(matches!(
            limited.render_with_tooltip(frame, tip("B")),
            Err(ApplicationUiError::TextRender(NativeUiTextError::Gpu(
                TextGpuRenderError::TooManyQuads {
                    actual: 2,
                    limit: 1
                }
            )))
        ));
        limited.render_to_frame(frame).unwrap();
    })
    .unwrap();
}
