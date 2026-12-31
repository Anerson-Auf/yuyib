//! Resolve retained captions identically for measurement and GPU preparation.

use super::{NativeUiTextConfig, NativeUiTextError, TextClipRect, UiRenderError, UiScale};
use yuyib_ui::{CaptionAlign, CaptionStyle, Rect};
use yuyib_ui_render::UiClipRect;
use yuyib_ui_text::{ShapedText, TextAlignment, TextEngine, TextLayoutOptions};

pub(super) fn options(
    caption: CaptionStyle,
    config: &NativeUiTextConfig,
    max_width: Option<f32>,
) -> TextLayoutOptions {
    let [font_size, line_height] = caption
        .metrics()
        .map_or([config.font_size, config.line_height], |pair| {
            pair.map(f32::from)
        });
    TextLayoutOptions {
        font_size,
        line_height,
        max_width,
        alignment: match caption.alignment() {
            CaptionAlign::Left => TextAlignment::Left,
            CaptionAlign::Center => TextAlignment::Center,
            CaptionAlign::Right => TextAlignment::Right,
            CaptionAlign::End => TextAlignment::End,
        },
        ..Default::default()
    }
}

pub(super) fn shape(
    engine: &mut TextEngine,
    caption: CaptionStyle,
    text: &str,
    options: TextLayoutOptions,
) -> Result<ShapedText, NativeUiTextError> {
    if caption.is_ellipsized() {
        engine.shape_ellipsized(text, options)
    } else {
        engine.shape(text, options)
    }
    .map_err(NativeUiTextError::Shape)
}

pub(super) fn clip(
    parent: Option<Rect>,
    content: Rect,
    scale: UiScale,
) -> Result<Option<TextClipRect>, UiRenderError> {
    let area = match parent {
        Some(view) => UiClipRect::new(view).intersection(content),
        None => Some(content),
    };
    let Some(bounds) = area else { return Ok(None) };
    let Rect { origin, size } = scale.physical_rect(bounds)?;
    Ok((size.width > 0 && size.height > 0)
        .then(|| TextClipRect::new(origin.x, origin.y, size.width, size.height)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use yuyib_ui::{Point, Size, Widget, WidgetId};

    #[test]
    fn caption_keeps_semantic_text_and_scales_the_intersection_only_once() {
        assert!(CaptionStyle::new(0, 12).is_none());
        assert!(CaptionStyle::new(9, 0).is_none());
        let title = CaptionStyle::new(20, 28)
            .unwrap()
            .with_alignment(CaptionAlign::Center)
            .ellipsized();
        let name = "Крайне длинная подпись";
        let button = Widget::button(WidgetId::new(1), name).with_caption(title);
        assert_eq!(button.text(), Some(name));
        assert_eq!(button.caption(), title);
        let scale = UiScale::new(1.5).unwrap();
        let row = Rect {
            origin: Point::new(-4, 8),
            size: Size::new(40, 24),
        };
        let view = Rect {
            origin: Point::new(2, 0),
            size: Size::new(44, 20),
        };
        assert_eq!(
            clip(Some(view), row, scale).unwrap(),
            Some(TextClipRect::new(3, 12, 51, 18))
        );
        let away = Rect {
            origin: Point::new(37, 0),
            ..view
        };
        assert_eq!(clip(Some(away), row, scale).unwrap(), None);
    }

    #[cfg(windows)]
    #[test]
    fn caption_measurement_and_single_line_shaping_share_metrics_and_budget() {
        use super::super::{ApplicationUiText, UiMeasurer};
        use yuyib_ui_text::{FontSet, FontSource, TextError, TextLimits};
        let dir = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts");
        let set = FontSet::new(
            [FontSource::file(dir.join("segoeui.ttf"))],
            TextLimits::default().max_font_bytes,
        )
        .unwrap();
        let config = NativeUiTextConfig::new(FontSource::Set(set))
            .with_metrics(12., 16.)
            .with_text_limits(TextLimits {
                max_text_bytes: 256,
                ..Default::default()
            });
        let mut text = ApplicationUiText::new(config).unwrap();
        let style = CaptionStyle::new(20, 28)
            .unwrap()
            .with_alignment(CaptionAlign::Center)
            .ellipsized();
        let name = "Очень длинная\r\nподпись с ударе\u{301}нием";
        let title = Widget::label(WidgetId::new(1), name).with_caption(style);
        let width = Size::new(120, 120);
        let height = text.measure(&title, width).unwrap().height;
        assert_eq!(height, 28);
        let normal = Widget::label(WidgetId::new(2), name);
        assert!(text.measure(&normal, width).unwrap().height > height);

        let options = text.layout_options(&title, width);
        let line = shape(&mut text.engine, style, name, options).unwrap();
        assert_eq!(line.metrics().line_count, 1);
        assert!(line.metrics().width <= 120.);
        let dots = text.engine.shape("…", options).unwrap().lines()[0].glyphs[0].glyph_id;
        assert!(line.lines()[0].glyphs.iter().any(|g| g.glyph_id == dots));
        for glyph in &line.lines()[0].glyphs {
            assert!(name.get(glyph.text_range.clone()).is_some());
        }
        let short = shape(&mut text.engine, style, "Я", options).unwrap();
        assert!(short.lines()[0].glyphs[0].x > 40.);
        assert!(matches!(
            text.engine.shape_ellipsized(&"А".repeat(129), options),
            Err(TextError::TextTooLarge {
                actual: 258,
                limit: 256
            })
        ));
    }
}
