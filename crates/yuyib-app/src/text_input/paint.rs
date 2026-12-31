use yuyib_render::RenderFrame;
use yuyib_ui::{Color, Point, Rect, Size, WidgetId};
use yuyib_ui_render::{UiClipRect, UiRectangle, UiRenderer};
use yuyib_ui_text::{SelectionRect, TextCaret};
use yuyib_ui_text_render::{TextClipRect, TextGlyphDrawOptions, TextGlyphRenderer, TextViewport};

use super::{CARET_WIDTH, NativeTextInput, inset};
use crate::{NativeUiTextError, text_color};

const FIELD: WidgetId = WidgetId::new(0x5445_5854_4649_454C);

fn rect(bounds: Rect, color: Color, clip: Option<UiClipRect>) -> UiRectangle {
    UiRectangle {
        widget: FIELD,
        bounds,
        color,
        clip,
    }
}

fn pixels(span: SelectionRect) -> Rect {
    Rect {
        origin: Point::new(span.x.floor() as i32, span.top.floor() as i32),
        size: Size::new(
            ((span.x + span.width).ceil() - span.x.floor()) as u32,
            span.height.ceil() as u32,
        ),
    }
}

fn caret_rect(caret: TextCaret) -> Rect {
    Rect {
        origin: Point::new(caret.x.round() as i32, caret.top.round() as i32),
        size: Size::new(CARET_WIDTH, caret.height.ceil() as u32),
    }
}

impl NativeTextInput {
    /// Physical caret area for a host's IME candidate popup. The IME may hide
    /// the caret while composing, in which case the end of the preview anchors it.
    #[must_use]
    pub fn ime_area(&self) -> Option<Rect> {
        self.ime_area_with_clip(self.content())
    }

    /// Returns only the visible portion of the IME area inside a host clip.
    #[must_use]
    pub fn ime_area_with_clip(&self, clip: Rect) -> Option<Rect> {
        if !self.editor.is_focused() {
            return None;
        }
        let caret = caret_rect(self.scroll_target()?);
        super::accessibility::clipped_area(caret, self.content(), clip)
    }

    fn backgrounds(&self) -> Vec<UiRectangle> {
        let palette = self.tokens.colors;
        let border = if self.editor.is_focused() {
            palette.accent
        } else {
            palette.surface_muted
        };
        let mut rects = vec![
            rect(self.bounds, border, None),
            rect(inset(self.bounds, CARET_WIDTH), palette.surface, None),
        ];
        let layout = self.layout();
        let clip = Some(UiClipRect::new(self.content()));
        if let Some(selection) = self.editor.display_selection() {
            let fill = Color {
                alpha: 110,
                ..palette.accent
            };
            for span in layout.selection_rects(selection.range()) {
                rects.push(rect(pixels(span), fill, clip));
            }
        }
        if let Some(marked) = self.editor.marked_range() {
            for span in layout.selection_rects(marked) {
                let mut underline = pixels(span);
                underline.origin.y = (span.top + span.height - 2.0).floor() as i32;
                underline.size.height = 2;
                rects.push(rect(underline, palette.accent, clip));
            }
        }
        rects
    }

    /// Draws the field background, clipped selection, preedit underline, glyphs
    /// and caret on a frame owned by the application. Font loading is done at creation.
    /// Changing the GPU device or format recreates only the GPU resources.
    ///
    /// # Errors
    /// Returns CPU atlas, rectangle pass or glyph rendering failures.
    pub fn draw(&mut self, frame: &mut RenderFrame<'_>) -> Result<(), NativeUiTextError> {
        let content = self.content();
        let backgrounds = self.backgrounds();
        let origin = self.origin();
        let caret = self.caret().map(caret_rect);
        if self
            .rectangles
            .as_ref()
            .is_some_and(|renderer| !renderer.matches_frame(frame))
        {
            self.rectangles = None;
            self.text.reset_gpu();
        }
        let renderer = self
            .rectangles
            .get_or_insert_with(|| UiRenderer::new_for_frame(frame));
        renderer
            .draw_rectangles(frame, &backgrounds)
            .map_err(NativeUiTextError::Ui)?;
        if content.size.width == 0 || content.size.height == 0 {
            return Ok(());
        }

        let text = &mut self.text;
        // Moving the selection or redrawing a static field needs no new quads.
        let list = match &self.glyphs {
            Some((offset, list)) if *offset == origin => list,
            _ => {
                let glyphs = text
                    .rasterizer
                    .rasterize(&self.shaped, text_color(self.tokens.colors.text))
                    .map_err(NativeUiTextError::Rasterize)?;
                let list = glyphs.draw_list().translated(origin[0], origin[1]);
                &self.glyphs.insert((origin, list)).1
            }
        };
        if !list.quads().is_empty() {
            let glyph_renderer = text
                .glyph_renderer
                .get_or_insert_with(|| TextGlyphRenderer::new_for_frame(frame));
            let atlas = text.rasterizer.atlas();
            let limits = text.config.gpu_limits;
            let gpu = match &mut text.gpu_atlas {
                Some(gpu) => {
                    if atlas.glyph_count() != text.uploaded_glyph_count {
                        glyph_renderer
                            .update_atlas(frame, gpu, atlas, limits)
                            .map_err(NativeUiTextError::Gpu)?;
                    }
                    gpu
                }
                None => text.gpu_atlas.insert(
                    glyph_renderer
                        .upload_atlas(frame, atlas, limits)
                        .map_err(NativeUiTextError::Gpu)?,
                ),
            };
            text.uploaded_glyph_count = atlas.glyph_count();
            let [w, h] = frame.surface_size();
            let clip = TextClipRect::new(
                content.origin.x,
                content.origin.y,
                content.size.width,
                content.size.height,
            );
            let options = TextGlyphDrawOptions::new(TextViewport::new(0, 0, w, h))
                .with_clip(Some(clip))
                .with_limits(limits);
            glyph_renderer
                .draw(frame, gpu, list, options)
                .map_err(NativeUiTextError::Gpu)?;
        }
        if let Some(bounds) = caret {
            let bar = rect(
                bounds,
                self.tokens.colors.text,
                Some(UiClipRect::new(content)),
            );
            renderer
                .draw_rectangles(frame, &[bar])
                .map_err(NativeUiTextError::Ui)?;
        }
        Ok(())
    }
}
