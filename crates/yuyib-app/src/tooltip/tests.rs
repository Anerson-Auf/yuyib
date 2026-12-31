use super::*;
use crate::{
    FontSource, GlyphAtlasConfig, LayoutKind, NativeUiTextConfig, TextGlyphRenderLimits,
    TextLimits, UiBuilder,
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

fn top_tip(text: &str) -> NativeUiTooltip<'_> {
    let mut sample = tip(text);
    sample.anchor.origin = Point::default();
    sample
}

// Keep the extra CPU cases cheap when Windows runs them concurrently.
fn small_atlas() -> NativeUiTextConfig {
    font().with_atlas(GlyphAtlasConfig {
        width: 512,
        height: 512,
        ..Default::default()
    })
}

#[test]
fn crlf_and_blank_rows_keep_only_the_meaningful_lines() {
    let mut text = ApplicationUiText::new(small_atlas()).unwrap();
    let scale = UiScale::new(1.25).unwrap();
    let mut render = |caption: &str| {
        text.place_tooltip(tip(caption), Size::new(240, 150), scale)
            .unwrap()
            .map(|(fill, batch)| (fill.bounds, batch.draw_list))
    };
    for blank in ["\n", " \r\n\t ", "\n\r\n "] {
        assert!(render(blank).is_none());
    }
    let one = render("A").unwrap();
    for single in ["A\n", "A\r\n  ", "\nA", " \t\r\nA"] {
        assert_eq!(render(single).unwrap(), one);
    }
    let two = render("A\nA").unwrap();
    assert_eq!(render("A\r\nA").unwrap(), two);
    assert_eq!(two.0.size.width, one.0.size.width);
    assert_eq!(two.0.size.height, one.0.size.height + 20);
    assert_eq!(two.1.quads().len(), 2);
    assert_eq!(two.1.quads()[1], two.1.translated(0.0, 25.0).quads()[0]);
    assert_eq!(render("A\nB\nC").unwrap(), render("A\nB C").unwrap());
}

#[test]
fn height_threshold_restores_the_title_width_and_reuses_each_fit() {
    let mut text = ApplicationUiText::new(small_atlas()).unwrap();
    let scale = UiScale::default();
    let mut sample = top_tip("A\nWWWW");
    // At 66 units, two 20-unit rows fit exactly inside margins and padding.
    let view = |height| Size::new(240, height);
    let (full, _) = text
        .place_tooltip(sample, view(66), scale)
        .unwrap()
        .unwrap();
    assert_eq!(full.bounds.size.height, 50);
    let cached = text.tooltip_cache.as_ref().unwrap().glyphs.quads().as_ptr();
    sample.background = Color::rgb(38, 42, 59);
    sample.anchor.origin.x = 48;
    let (moved, _) = text
        .place_tooltip(sample, view(100), scale)
        .unwrap()
        .unwrap();
    assert_eq!(moved.color, sample.background);
    assert_eq!(
        text.tooltip_cache.as_ref().unwrap().glyphs.quads().as_ptr(),
        cached
    );
    let (short, title) = text
        .place_tooltip(sample, view(65), scale)
        .unwrap()
        .unwrap();
    assert_eq!(title.draw_list.quads().len(), 1);
    assert_eq!(short.bounds.size.height, 30);
    assert!(short.bounds.size.width < full.bounds.size.width);
    assert!(
        text.place_tooltip(sample, view(45), scale)
            .unwrap()
            .is_none()
    );
    let (again, _) = text
        .place_tooltip(sample, view(66), scale)
        .unwrap()
        .unwrap();
    assert_eq!(again.bounds.size, full.bounds.size);
    sample.padding.bottom += 1;
    let (_, padded) = text
        .place_tooltip(sample, view(66), scale)
        .unwrap()
        .unwrap();
    assert_eq!(padded.draw_list.quads().len(), 1);
}

#[test]
fn both_rows_use_the_single_line_shaper_at_each_width_and_dpi() {
    let mut text = ApplicationUiText::new(small_atlas()).unwrap();
    let title = "е\u{301}".repeat(64);
    let detail = "Ш".repeat(64);
    let content = format!("{title}\n{detail}");
    for (width, dpi, step) in [(132, 1.25, 25.0), (93, 1.5, 30.0)] {
        let view = Size::new(width, 120);
        let scale = UiScale::new(dpi).unwrap();
        let mut row = |s: &str| {
            text.place_tooltip(top_tip(s), view, scale)
                .unwrap()
                .unwrap();
            text.tooltip_cache.as_ref().unwrap().glyphs.clone()
        };
        let mut expected = row(&title);
        let second = row(&detail);
        assert!((1..64).contains(&expected.quads().len()));
        assert!((1..64).contains(&second.quads().len()));
        expected.append(&second.translated(0.0, step)).unwrap();
        let (fill, batch) = text
            .place_tooltip(top_tip(&content), view, scale)
            .unwrap()
            .unwrap();
        assert_eq!(text.tooltip_cache.as_ref().unwrap().glyphs, expected);
        assert!(fill.bounds.size.width <= width - 16);
        assert_eq!(
            batch.clip.unwrap().height,
            scale
                .physical_rect(Rect {
                    origin: Point::default(),
                    size: Size::new(1, 40),
                })
                .unwrap()
                .size
                .height
        );
    }
    // Just one logical unit is left for text, too little for the ellipsis.
    assert!(
        text.place_tooltip(top_tip(&content), Size::new(37, 120), UiScale::default())
            .unwrap()
            .is_none()
    );
}

#[test]
fn same_caption_rebuilds_for_scale_width_and_foreground() {
    let mut text = ApplicationUiText::new(small_atlas()).unwrap();
    let mut sample = top_tip("Залив\nПуть перекрыт");
    let wide = Size::new(300, 120);
    let scale = UiScale::new(1.5).unwrap();
    let (_, normal) = text
        .place_tooltip(sample, wide, UiScale::default())
        .unwrap()
        .unwrap();
    let (_, large) = text.place_tooltip(sample, wide, scale).unwrap().unwrap();
    assert_eq!(normal.clip.unwrap().height, 40);
    assert_eq!(large.clip.unwrap().height, 60);
    sample.foreground = Color::rgb(254, 184, 61);
    let (_, recolored) = text.place_tooltip(sample, wide, scale).unwrap().unwrap();
    assert!(
        recolored
            .draw_list
            .quads()
            .iter()
            .all(|q| q.color == text_color(sample.foreground))
    );
    let (_, narrow) = text
        .place_tooltip(sample, Size::new(88, 120), scale)
        .unwrap()
        .unwrap();
    assert!(narrow.draw_list.quads().len() < large.draw_list.quads().len());
    assert!(narrow.clip.unwrap().width <= 78);
}

#[test]
fn byte_limit_includes_separators_spaces_and_unpainted_detail() {
    let mut text = ApplicationUiText::new(small_atlas().with_text_limits(TextLimits {
        max_text_bytes: 4,
        ..Default::default()
    }))
    .unwrap();
    let scale = UiScale::default();
    let view = Size::new(240, 120);
    assert!(
        text.place_tooltip(top_tip("A\r\nB"), view, scale)
            .unwrap()
            .is_some()
    );
    for (caption, height) in [("А\nБ", 120), ("     ", 120), ("A\r\nBC", 50)] {
        assert!(matches!(
            text.place_tooltip(top_tip(caption), Size::new(240, height), scale),
            Err(NativeUiTextError::Shape(TextError::TextTooLarge {
                actual: 5,
                limit: 4
            }))
        ));
        assert_eq!(text.tooltip_cache.as_ref().unwrap().content, "A\r\nB");
    }
}

#[test]
fn rows_share_glyph_and_quad_budgets_and_skip_hidden_detail() {
    let sample = top_tip("A\nB");
    let scale = UiScale::default();
    let view = Size::new(240, 120);
    let mut text = ApplicationUiText::new(small_atlas().with_text_limits(TextLimits {
        max_glyphs: 1,
        ..Default::default()
    }))
    .unwrap();
    let (_, title) = text
        .place_tooltip(sample, Size::new(240, 50), scale)
        .unwrap()
        .unwrap();
    assert_eq!(title.draw_list.quads().len(), 1);
    assert!(matches!(
        text.place_tooltip(sample, view, scale),
        Err(NativeUiTextError::Shape(TextError::TooManyGlyphs {
            limit: 1
        }))
    ));
    let mut limited =
        ApplicationUiText::new(small_atlas().with_gpu_limits(TextGlyphRenderLimits {
            max_quads: 1,
            ..Default::default()
        }))
        .unwrap();
    assert!(matches!(
        limited.place_tooltip(sample, view, scale),
        Err(NativeUiTextError::Gpu(TextGpuRenderError::TooManyQuads {
            actual: 2,
            limit: 1
        }))
    ));
    assert!(limited.tooltip_cache.is_none());
}

#[test]
fn single_line_limit_reserves_the_row_for_the_title() {
    let mut text = ApplicationUiText::new(small_atlas().with_text_limits(TextLimits {
        max_lines: 1,
        ..Default::default()
    }))
    .unwrap();
    let scale = UiScale::default();
    let view = Size::new(240, 150);
    let (a, title) = text
        .place_tooltip(tip("Маяк"), view, scale)
        .unwrap()
        .unwrap();
    let (b, full) = text
        .place_tooltip(tip("Маяк\n25 шагов"), view, scale)
        .unwrap()
        .unwrap();
    assert_eq!(a.bounds, b.bounds);
    assert_eq!(title.draw_list, full.draw_list);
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
    layer.text = "Маяк\n25 шагов";
    let both = gpu
        .render_and_capture_rgba8(clear, |frame| {
            ui.render_with_tooltip(frame, layer).unwrap();
        })
        .unwrap();
    // The top edge is at 19 with five units of padding. Check both rows
    // separately so an off-by-one clip cannot hide the entire detail.
    for top in [24, 44] {
        let lit = both
            .pixels()
            .chunks_exact(240 * 4)
            .skip(top)
            .take(20)
            .flat_map(|row| row.chunks_exact(4).skip(18).take(48))
            .filter(|pixel| pixel[0] > 170 && pixel[1] > 170)
            .count();
        assert!(lit > 12, "missing tooltip row at {top}");
    }
    let mut two_rows = ApplicationUi::new(tree.clone())
        .with_text(small_atlas().with_gpu_limits(TextGlyphRenderLimits {
            max_quads: 2,
            ..Default::default()
        }))
        .unwrap();
    let mut limited = ApplicationUi::new(tree)
        .with_text(font().with_gpu_limits(TextGlyphRenderLimits {
            max_quads: 1,
            ..Default::default()
        }))
        .unwrap();
    gpu.render_and_capture_rgba8(clear, |frame| {
        assert!(matches!(
            two_rows.render_with_tooltip(frame, tip("B\nC")),
            Err(ApplicationUiError::TextRender(NativeUiTextError::Gpu(
                TextGpuRenderError::TooManyQuads {
                    actual: 3,
                    limit: 2
                }
            )))
        ));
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

#[test]
fn list_reuses_only_heights_with_the_same_number_of_rows() {
    let mut text = ApplicationUiText::new(small_atlas()).unwrap();
    let tip = top_tip("One\r\n \nTwo\nThree\nFour\nFive");
    let list = Overlay { tip, list: true };
    let mut height = |overlay, h| {
        text.place_tooltip(overlay, Size::new(280, h), UiScale::default())
            .unwrap()
            .map(|(panel, _)| panel.bounds.size.height)
    };
    for (available, pixels) in [
        (105, 70),
        (86, 70),
        (85, 50),
        (46, 30),
        (126, 110),
        (100, 70),
    ] {
        assert_eq!(height(list, available), Some(pixels));
    }
    assert_eq!(height(tip.into(), 126), Some(50));
    assert_eq!(height(list, 126), Some(110));
}

#[test]
fn list_caps_nonempty_rows_and_respects_the_text_limits() {
    let tip = top_tip("\n1\n2\n3\n4\n5\n6\n7\n8\n9\n10");
    for (max_lines, rows) in [(16, 8), (3, 3), (1, 1)] {
        let mut cfg = small_atlas();
        cfg.text_limits.max_lines = max_lines;
        let mut text = ApplicationUiText::new(cfg).unwrap();
        let (panel, _) = text
            .place_tooltip(
                Overlay { tip, list: true },
                Size::new(260, 440),
                UiScale::default(),
            )
            .unwrap()
            .unwrap();
        assert_eq!(panel.bounds.size.height, rows * 20 + 10);
    }
}
