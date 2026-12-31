use super::{bounds, font_source, press};
use crate::{
    ApplicationUi, NativeTextInput, NativeUiTextConfig, NativeUiTextError, TextInputResponse,
};
use yuyib_platform::winit::keyboard::KeyCode;
use yuyib_render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer};
use yuyib_ui::{Dimension, LayoutConstraints, LayoutKind, UiBuilder, UiTree, Widget, WidgetId};
use yuyib_ui_text::TextEditor;
use yuyib_ui_text_render::{AtlasUpload, GlyphAtlasConfig, TextGpuRenderError, TextRenderError};

const CLEAR: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
const BYTES: usize = 256 * 128 * 4;

fn config(max_glyphs: usize) -> NativeUiTextConfig {
    NativeUiTextConfig::new(font_source()).with_atlas(GlyphAtlasConfig {
        width: 256,
        height: 128,
        max_glyphs,
        ..Default::default()
    })
}

fn capture(host: &mut OffscreenRenderer, field: &mut NativeTextInput) -> CapturedFrameRgba8 {
    host.render_and_capture_rgba8(CLEAR, |frame| field.draw(frame).unwrap())
        .unwrap()
}

#[test]
#[ignore = "requires Windows, Segoe UI and a WGPU adapter"]
fn editing_retries_glyphs_cached_before_a_failed_raster_and_gpu_update() {
    let editor = TextEditor::new("A", Default::default()).unwrap();
    let mut field = NativeTextInput::new(editor, config(2), bounds()).unwrap();
    field.set_focused(true);
    let mut host = OffscreenRenderer::new(320, 120).unwrap();
    let before = capture(&mut host, &mut field);
    assert_eq!(field.text.uploaded_glyph_count, 1);
    assert!(matches!(
        field.replace_selection("ЖЯ"),
        TextInputResponse::Updated
    ));
    host.render_frame(CLEAR, |frame| {
        assert!(matches!(
            field.draw(frame),
            Err(NativeUiTextError::Rasterize(
                TextRenderError::GlyphCacheFull { limit: 2 }
            ))
        ));
    });
    // The failed edit cached Ж. The next rasterization adds no new bitmap.
    assert_eq!(field.text.rasterizer.atlas().glyph_count(), 2);
    assert_eq!(field.text.uploaded_glyph_count, 1);
    assert!(matches!(
        press(&mut field, KeyCode::Backspace, None),
        TextInputResponse::Updated
    ));
    assert_eq!(field.editor().text(), "AЖ");
    field.text.config.gpu_limits.max_atlas_bytes = BYTES - 1;
    host.render_frame(CLEAR, |frame| {
        assert!(matches!(
            field.draw(frame),
            Err(NativeUiTextError::Gpu(TextGpuRenderError::AtlasTooLarge {
                actual: BYTES,
                ..
            }))
        ));
    });
    assert_eq!(field.text.uploaded_glyph_count, 1);
    assert_eq!(
        field.text.gpu_atlas.as_ref().unwrap().last_upload(),
        AtlasUpload::Full { bytes: BYTES }
    );
    field.text.config.gpu_limits.max_atlas_bytes = BYTES;
    let after = capture(&mut host, &mut field);
    assert_eq!(field.text.uploaded_glyph_count, 2);
    let upload = field.text.gpu_atlas.as_ref().unwrap().last_upload();
    assert!(
        matches!(upload, AtlasUpload::Partial { writes: 1, bytes } if (1..BYTES).contains(&bytes))
    );
    assert!(after.pixels() != before.pixels());
    field.text.reset_gpu();
    assert!(capture(&mut host, &mut field).pixels() == after.pixels());
    assert_eq!(
        field.text.gpu_atlas.as_ref().unwrap().last_upload(),
        AtlasUpload::Full { bytes: BYTES }
    );
}

fn panel(label: &str) -> UiTree {
    UiBuilder::new(WidgetId::new(1), LayoutKind::Column)
        .child(
            Widget::button(WidgetId::new(2), label).with_constraints(
                LayoutConstraints::auto()
                    .with_width(Dimension::Points(200))
                    .with_height(Dimension::Points(48)),
            ),
        )
        .build()
        .unwrap()
}

#[test]
#[ignore = "requires Windows, Segoe UI and a WGPU adapter"]
fn retained_panel_uses_incremental_uploads_across_tree_rebuilds() {
    let mut ui = ApplicationUi::new(panel("Слой"))
        .with_text(config(32))
        .unwrap();
    let mut host = OffscreenRenderer::new(320, 120).unwrap();
    let mut paint = |ui: &mut ApplicationUi| {
        let image = host
            .render_and_capture_rgba8(CLEAR, |frame| {
                ui.render_to_frame(frame).unwrap();
            })
            .unwrap();
        let texture = ui.text.as_ref().unwrap().gpu_atlas.as_ref().unwrap();
        (image, texture.last_upload())
    };
    let (first, upload) = paint(&mut ui);
    assert_eq!(upload, AtlasUpload::Full { bytes: BYTES });
    ui.replace_tree(panel("Слой 7"));
    let (changed, upload) = paint(&mut ui);
    assert!(
        matches!(upload, AtlasUpload::Partial { writes: 1, bytes } if (1..BYTES).contains(&bytes))
    );
    assert!(first.pixels() != changed.pixels());
    ui.text.as_mut().unwrap().reset_gpu();
    let (reference, upload) = paint(&mut ui);
    assert_eq!(upload, AtlasUpload::Full { bytes: BYTES });
    assert!(reference.pixels() == changed.pixels());
}
