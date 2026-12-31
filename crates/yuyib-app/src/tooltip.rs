//! Paint a borrowed, single-line tooltip in the final UI layer.

use super::{
    ApplicationUi, ApplicationUiError, ApplicationUiText, ApplicationUiTextBatch,
    NativeUiTextError, RenderFrame, TextDrawList, UiPaintStats, UiRectangle, UiScale, caption,
    metric_to_ui, text_color, to_f32, to_f32_i32,
};
use yuyib_ui::{
    CaptionStyle, Color, Insets, Point, Rect, Size, WidgetId, components::TooltipPlacement,
};

#[cfg(all(test, windows))]
mod tests;

/// Paint-only content for [`ApplicationUi::render_with_tooltip`]. The host
/// controls timing with [`yuyib_ui::components::Tooltip`] and supplies the
/// current visible anchor. The ID is only for paint attribution. World
/// objects and retained widgets may use the same path.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeUiTooltip<'a> {
    /// Stable target, never added to input or the focus order.
    pub target: WidgetId,
    /// Visible portion of the target in logical UI coordinates.
    pub anchor: Rect,
    /// A single line. Excess text is ellipsized inside the available width.
    pub text: &'a str,
    /// Preferred gap and reserved viewport margins.
    pub placement: TooltipPlacement,
    /// Space between the caption and its background.
    pub padding: Insets,
    /// Caption colour.
    pub foreground: Color,
    /// Foreground layer fill, drawn above the focus ring.
    pub background: Color,
}

impl<'a> NativeUiTooltip<'a> {
    /// Creates a dark tooltip using the active UI font and text metrics.
    #[must_use]
    pub fn new(target: WidgetId, anchor: Rect, text: &'a str) -> Self {
        Self {
            target,
            anchor,
            text,
            placement: TooltipPlacement::default(),
            padding: Insets {
                left: 10,
                right: 10,
                top: 5,
                bottom: 5,
            },
            foreground: Color::rgb(240, 246, 248),
            background: Color::rgb(16, 29, 43),
        }
    }
}

impl ApplicationUi {
    /// Like [`Self::render_to_frame`], with a passive caption above all controls.
    /// Call the ordinary method on frames without a tooltip. The caption
    /// shares the UI's glyph atlas, clip rules and frame budgets. It does not
    /// rebuild the input tree. Empty or offscreen tips, and tips without a
    /// [configured font](Self::with_text), draw nothing extra.
    ///
    /// # Errors
    ///
    /// Returns the same layout, text and rendering errors as [`Self::render_to_frame`].
    pub fn render_with_tooltip(
        &mut self,
        frame: &mut RenderFrame<'_>,
        tooltip: NativeUiTooltip<'_>,
    ) -> Result<UiPaintStats, ApplicationUiError> {
        self.render_inner(frame, Some(tooltip))
    }
}

// One line, independent of anchor and background. Following a moving object
// or changing the focus ring never requires a second font or another shape.
pub(super) struct CachedLine {
    content: String,
    color: Color,
    width: u32,
    scale: UiScale,
    size: Size,
    glyphs: TextDrawList,
}

impl ApplicationUiText {
    pub(super) fn place_tooltip(
        &mut self,
        tip: NativeUiTooltip<'_>,
        viewport: Size,
        scale: UiScale,
    ) -> Result<Option<(UiRectangle, ApplicationUiTextBatch)>, NativeUiTextError> {
        let space = tip.placement.max_size(viewport);
        let pad = tip.padding;
        let px = pad.left.saturating_add(pad.right);
        let py = pad.top.saturating_add(pad.bottom);
        if tip.text.is_empty()
            || space.width <= px
            || space.height <= py
            || tip
                .placement
                .place(tip.anchor, Size::new(1, 1), viewport)
                .is_none()
        {
            return Ok(None);
        }
        let width = space.width - px;
        if self.tooltip_cache.as_ref().is_none_or(|line| {
            line.content != tip.text
                || line.width != width
                || line.scale != scale
                || line.color != tip.foreground
        }) {
            // Some rasterizers emit an empty quad even for a space. Keep the
            // byte check before scanning caller-owned strings for whitespace.
            if tip.text.len() <= self.config.text_limits.max_text_bytes
                && tip.text.trim().is_empty()
            {
                return Ok(None);
            }
            let style = CaptionStyle::default().ellipsized();
            let factor = scale.factor() as f32;
            let mut options = caption::options(style, &self.config, Some(to_f32(width) * factor));
            options.font_size *= factor;
            options.line_height *= factor;
            let line = caption::shape(&mut self.engine, style, tip.text, options)?;
            let metrics = line.metrics();
            let size = Size::new(
                metric_to_ui(metrics.width / factor)?.min(width),
                metric_to_ui(metrics.height / factor)?,
            );
            let paint = self
                .rasterizer
                .rasterize(&line, text_color(tip.foreground))
                .map_err(NativeUiTextError::Rasterize)?;
            self.tooltip_cache = Some(CachedLine {
                content: tip.text.to_owned(),
                color: tip.foreground,
                width,
                scale,
                size,
                glyphs: paint.draw_list().clone(),
            });
        }
        let Some(line) = &self.tooltip_cache else {
            return Ok(None);
        };
        if line.glyphs.quads().is_empty() || line.size.height > space.height - py {
            return Ok(None);
        }
        let desired = Size::new(line.size.width + px, line.size.height + py);
        let Some(bounds) = tip.placement.place(tip.anchor, desired, viewport) else {
            return Ok(None);
        };
        // The fit above bounds both offsets and dimensions by i32::MAX.
        let content = Rect {
            origin: Point::new(
                bounds.origin.x + pad.left as i32,
                bounds.origin.y + pad.top as i32,
            ),
            size: line.size,
        };
        let physical = scale
            .physical_rect(content)
            .map_err(NativeUiTextError::Ui)?;
        if physical.size.width == 0 || physical.size.height == 0 {
            return Ok(None);
        }
        let origin = physical.origin;
        let overlay = ApplicationUiTextBatch {
            clip: Some(super::TextClipRect::new(
                origin.x,
                origin.y,
                physical.size.width,
                physical.size.height,
            )),
            draw_list: line
                .glyphs
                .translated(to_f32_i32(origin.x), to_f32_i32(origin.y)),
        };
        Ok(Some((
            UiRectangle {
                widget: tip.target,
                bounds,
                color: tip.background,
                clip: None,
            },
            overlay,
        )))
    }
}
