use super::*;
use yuyib_ui_text::{TextEngine, TextLayoutOptions, TextLimits};

fn font(file: &str) -> FontSource {
    let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap()).join("Fonts");
    FontSource::file(dir.join(file))
}

fn config() -> GlyphAtlasConfig {
    GlyphAtlasConfig {
        width: 256,
        height: 128,
        ..GlyphAtlasConfig::default()
    }
}

fn ordered(files: &[&str]) -> FontSource {
    FontSource::Set(
        FontSet::new(files.iter().map(|file| font(file)), config().max_font_bytes).unwrap(),
    )
}

fn shape(source: FontSource, text: &str) -> ShapedText {
    TextEngine::from_source(source, TextLimits::default())
        .unwrap()
        .shape(text, TextLayoutOptions::default())
        .unwrap()
}

fn raster(source: FontSource, text: &str) -> (ShapedText, TextAtlasFrame, TextRasterizer) {
    let layout = shape(source.clone(), text);
    let mut rasterizer = TextRasterizer::from_source(source, config()).unwrap();
    let frame = rasterizer.rasterize(&layout, TextColor::white()).unwrap();
    (layout, frame, rasterizer)
}

#[test]
#[ignore = "requires Windows Consolas, Arial and Arial Bold"]
fn duplicate_families_rasterize_the_chosen_weight_and_keep_joined_runs() {
    let label = "العربية";
    let source = ordered(&["consola.ttf", "arialbd.ttf", "arial.ttf"]);
    let (layout, frame, mut rasterizer) = raster(source.clone(), label);
    let (reference, expected, single) = raster(font("arialbd.ttf"), label);
    assert_eq!(layout.metrics(), reference.metrics());
    let run = &layout.lines()[0];
    assert!(run.rtl);
    assert!(
        run.glyphs
            .iter()
            .all(|g| g.font_index == 1 && g.glyph_id != 0)
    );
    assert!(frame.glyphs_added > 0);
    assert_eq!(frame.draw_list(), expected.draw_list());
    assert!(rasterizer.atlas().pixels() == single.atlas().pixels());
    let (_, _, regular) = raster(ordered(&["consola.ttf", "arial.ttf", "arialbd.ttf"]), label);
    assert!(rasterizer.atlas().pixels() != regular.atlas().pixels());
    let cached = rasterizer
        .rasterize(&shape(source, label), TextColor::white())
        .unwrap();
    assert_eq!(cached.glyphs_added, 0);
    assert_eq!(cached.draw_list(), frame.draw_list());
}

#[test]
#[ignore = "requires Windows Consolas, Cambria and Cambria Math"]
fn collection_index_is_local_even_after_another_source() {
    // This Windows collection maps script small L in Cambria Math only.
    let math = "\u{1d4c1}";
    let (only, first, rasterizer) = raster(ordered(&["cambria.ttc"]), math);
    let (combined, second, mixed) = raster(ordered(&["consola.ttf", "cambria.ttc"]), math);
    assert_eq!(only.lines()[0].glyphs[0].font_index, 1);
    assert_eq!(combined.lines()[0].glyphs[0].font_index, 2);
    assert!(first.glyphs_added > 0);
    assert_eq!(first.draw_list(), second.draw_list());
    assert!(rasterizer.atlas().pixels() == mixed.atlas().pixels());
}

#[test]
#[ignore = "requires Windows Consolas and Arial"]
fn reject_other_sets_and_mixed_modes_before_inserting_any_glyphs() {
    let source = ordered(&["consola.ttf", "arial.ttf"]);
    let layout = shape(source.clone(), "Aאב");
    let size = layout.font_set().unwrap().byte_len();
    let small = GlyphAtlasConfig {
        max_font_bytes: size - 1,
        ..config()
    };
    assert!(matches!(
        TextRasterizer::from_source(source.clone(), small),
        Err(TextRenderError::FontTooLarge { actual, limit }) if actual == size && limit == size - 1
    ));
    let mut renderer = TextRasterizer::from_source(source, config()).unwrap();
    let original = renderer.rasterize(&layout, TextColor::white()).unwrap();
    let count = renderer.atlas().glyph_count();
    let snapshot = renderer.atlas().pixels().to_vec();
    for other in [
        ordered(&["consola.ttf", "arial.ttf"]),
        ordered(&["arial.ttf", "consola.ttf"]),
        font("consola.ttf"),
    ] {
        let wrong = shape(other, "X");
        assert!(matches!(
            renderer.rasterize(&wrong, TextColor::white()),
            Err(TextRenderError::FontSetMismatch)
        ));
        assert_eq!(renderer.atlas().glyph_count(), count);
        assert!(renderer.atlas().pixels() == snapshot);
    }
    let retry = renderer.rasterize(&layout, TextColor::white()).unwrap();
    assert_eq!(retry.glyphs_added, 0);
    assert_eq!(retry.draw_list(), original.draw_list());
    let mut single = TextRasterizer::from_source(font("consola.ttf"), config()).unwrap();
    assert!(matches!(
        single.rasterize(&layout, TextColor::white()),
        Err(TextRenderError::FontSetMismatch)
    ));
    assert_eq!(single.atlas().glyph_count(), 0);
}
