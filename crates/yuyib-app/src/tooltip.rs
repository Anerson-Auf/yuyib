//! Paint a borrowed caption or a short list above the final UI layer.

use super::{
    ApplicationUi, ApplicationUiError, ApplicationUiText, ApplicationUiTextBatch,
    NativeUiTextError, RenderFrame, TextDrawList, TextError, TextGpuRenderError, UiPaintStats,
    UiRectangle, UiScale, caption, metric_to_ui, text_color, to_f32, to_f32_i32,
};
use std::ops::RangeInclusive;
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
    /// The first LF or CRLF separates the title from optional detail.
    /// Both rows ellipsize independently. Further breaks flatten to spaces.
    /// Empty rows are skipped and the title takes priority in short viewports.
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
        self.render_inner(frame, Some(tooltip.into()))
    }

    /// Like [`Self::render_with_tooltip`], but gives each non-empty line
    /// of the caption its own ellipsized row. At most eight rows are shown,
    /// subject to the available height and the configured text limits.
    /// Use for a short ordered list, e.g. arrival times at waypoints.
    ///
    /// # Errors
    ///
    /// Returns the same errors as [`Self::render_with_tooltip`].
    pub fn render_with_tooltip_lines(
        &mut self,
        frame: &mut RenderFrame<'_>,
        tooltip: NativeUiTooltip<'_>,
    ) -> Result<UiPaintStats, ApplicationUiError> {
        self.render_inner(
            frame,
            Some(Overlay {
                tip: tooltip,
                list: true,
            }),
        )
    }
}

#[derive(Clone, Copy)]
pub(super) struct Overlay<'a> {
    tip: NativeUiTooltip<'a>,
    list: bool,
}

impl<'a> From<NativeUiTooltip<'a>> for Overlay<'a> {
    fn from(tip: NativeUiTooltip<'a>) -> Self {
        Self { tip, list: false }
    }
}

// One entry and one atlas-backed draw list for both rows. A moving anchor,
// new background or resize within the same height range needs no shaping.
pub(super) struct CachedLine {
    list: bool,
    content: String,
    color: Color,
    width: u32,
    heights: RangeInclusive<u32>,
    scale: UiScale,
    size: Size,
    glyphs: TextDrawList,
}

impl ApplicationUiText {
    fn shape_tooltip(
        &mut self,
        Overlay { tip, list }: Overlay<'_>,
        available: Size,
        scale: UiScale,
    ) -> Result<CachedLine, NativeUiTextError> {
        let (title, detail) = tip
            .text
            .split_once('\n')
            .map_or((tip.text, ""), |(title, detail)| {
                (title.strip_suffix('\r').unwrap_or(title), detail)
            });
        let style = CaptionStyle::default().ellipsized();
        let factor = scale.factor() as f32;
        let width = to_f32(available.width) * factor;
        let mut options = caption::options(style, &self.config, Some(width));
        options.font_size *= factor;
        options.line_height *= factor;
        let limits = self.config.text_limits;
        let mut heights = 0..=u32::MAX;
        let mut size = Size::default();
        let mut glyphs = TextDrawList::default();
        let mut glyph_count = 0_usize;
        let mut top = 0.0_f32;
        // The default title/detail split retains the historical behaviour:
        // line breaks after the first one are collapsed by the shaper.
        let rows = [title, detail]
            .into_iter()
            .filter(|_| !list)
            .chain(list.then_some(tip.text).into_iter().flat_map(str::lines))
            .filter(|row| !row.trim().is_empty())
            .take(limits.max_lines.min(8));
        for row in rows {
            // Never shape a hidden row. Keep the lower cache threshold for
            // the rows already present when the next one does not fit.
            if !glyphs.quads().is_empty() {
                let both = metric_to_ui((top + options.line_height) / factor)?;
                if both > available.height {
                    heights = size.height..=both - 1;
                    break;
                }
            }
            let shaped = caption::shape(&mut self.engine, style, row, options)?;
            let metrics = shaped.metrics();
            // Some widths cannot accommodate even the ellipsis.
            if metrics.width <= 0.0 || metrics.width > width {
                break;
            }
            // Round the combined bottom edge once at fractional DPI.
            let bottom = metric_to_ui((top + metrics.height) / factor)?;
            if bottom > available.height {
                heights = size.height..=bottom - 1;
                break;
            }
            glyph_count = glyph_count.saturating_add(metrics.glyph_count);
            if glyph_count > limits.max_glyphs {
                return Err(NativeUiTextError::Shape(TextError::TooManyGlyphs {
                    limit: limits.max_glyphs,
                }));
            }
            let paint = self
                .rasterizer
                .rasterize(&shaped, text_color(tip.foreground))
                .map_err(NativeUiTextError::Rasterize)?;
            let line = paint.draw_list();
            if line.quads().is_empty() {
                break;
            }
            let actual = glyphs.quads().len().saturating_add(line.quads().len());
            let limit = self.config.gpu_limits.max_quads;
            if actual > limit {
                return Err(NativeUiTextError::Gpu(TextGpuRenderError::TooManyQuads {
                    actual,
                    limit,
                }));
            }
            if glyphs.quads().is_empty() {
                glyphs = line.clone();
            } else {
                heights = bottom..=u32::MAX;
                glyphs
                    .append(&line.translated(0.0, top.round()))
                    .map_err(|_| NativeUiTextError::MetricsOutsideUiRange)?;
            }
            top += metrics.height;
            size.width = size
                .width
                .max(metric_to_ui(metrics.width / factor)?.min(available.width));
            size.height = bottom;
        }
        Ok(CachedLine {
            list,
            content: tip.text.to_owned(),
            color: tip.foreground,
            width: available.width,
            heights,
            scale,
            size,
            glyphs,
        })
    }

    pub(super) fn place_tooltip<'a>(
        &mut self,
        overlay: impl Into<Overlay<'a>>,
        viewport: Size,
        scale: UiScale,
    ) -> Result<Option<(UiRectangle, ApplicationUiTextBatch)>, NativeUiTextError> {
        let overlay = overlay.into();
        let Overlay { tip, list } = overlay;
        let space = tip.placement.max_size(viewport);
        let pad = tip.padding;
        let px = pad.left.saturating_add(pad.right);
        let py = pad.top.saturating_add(pad.bottom);
        if tip.text.is_empty() || space.width <= px || space.height <= py {
            return Ok(None);
        }
        // Check the whole input, including separators and any hidden detail,
        // before comparing, splitting, scanning whitespace or copying it.
        let limit = self.config.text_limits.max_text_bytes;
        let available = Size::new(space.width - px, space.height - py);
        let cached = tip.text.len() <= limit
            && self.tooltip_cache.as_ref().is_some_and(|line| {
                line.list == list
                    && line.width == available.width
                    && line.heights.contains(&available.height)
                    && line.scale == scale
                    && line.color == tip.foreground
                    && line.content == tip.text
            });
        if !cached {
            // A cache hit needs only the final placement check below.
            if tip
                .placement
                .place(tip.anchor, Size::new(1, 1), viewport)
                .is_none()
            {
                return Ok(None);
            }
            if tip.text.len() > limit {
                return Err(NativeUiTextError::Shape(TextError::TextTooLarge {
                    actual: tip.text.len(),
                    limit,
                }));
            }
            self.tooltip_cache = Some(self.shape_tooltip(overlay, available, scale)?);
        }
        let Some(line) = &self.tooltip_cache else {
            return Ok(None);
        };
        if line.glyphs.quads().is_empty() || line.size.height > available.height {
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
