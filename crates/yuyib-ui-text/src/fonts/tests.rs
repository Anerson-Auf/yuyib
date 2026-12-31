use super::*;

#[test]
fn aggregate_budgets_are_checked_before_face_parsing() {
    assert!(matches!(FontSet::new([], 42), Err(TextError::EmptyFontSet)));
    assert!(matches!(
        FontSet::new([FontSource::bytes(vec![])], 0),
        Err(TextError::InvalidLimit("max_font_bytes"))
    ));
    assert!(matches!(
        FontSet::new(
            [FontSource::bytes(vec![0; 7]), FontSource::bytes(vec![0; 4])],
            10
        ),
        Err(TextError::FontTooLarge {
            actual: 11,
            limit: 10
        })
    ));
    let mut ttc = b"ttcf\0\x01\0\0".to_vec();
    ttc.extend_from_slice(&32_u32.to_be_bytes());
    assert!(matches!(
        FontSet::new([FontSource::bytes(vec![1]), FontSource::bytes(ttc)], 13),
        Err(TextError::FontFaceLimit {
            actual: 33,
            limit: 32
        })
    ));
    let too_many = std::iter::repeat_with(|| FontSource::bytes(vec![1]));
    assert!(matches!(
        FontSet::new(too_many, 4096),
        Err(TextError::FontFaceLimit {
            actual: 33,
            limit: 32
        })
    ));
    let extreme = b"ttcf\0\x01\0\0\xff\xff\xff\xff".to_vec();
    assert!(matches!(
        FontSet::new([FontSource::bytes(extreme)], 12),
        Err(TextError::FontFaceLimit { actual, limit: 32 }) if actual == u32::MAX as usize
    ));
    for broken in [
        Vec::new(),
        b"ttcf".to_vec(),
        vec![1; 3],
        b"ttcf\0\x01\0\0\0\0\0\0".to_vec(),
    ] {
        assert!(matches!(
            FontSet::new([FontSource::bytes(broken)], 4096),
            Err(TextError::InvalidFontFace {
                source_index: 0,
                face_index: 0
            })
        ));
    }
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::{
        TextAffinity, TextEditLimits, TextEditor, TextEngine, TextLayoutOptions, TextLimits,
        TextSelection, TextWrap,
    };

    fn path(file: &str) -> std::path::PathBuf {
        let root = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap());
        root.join("Fonts").join(file)
    }

    fn explicit(file: &str) -> FontSource {
        FontSource::file(path(file))
    }

    fn set(names: &[&str]) -> FontSet {
        FontSet::new(
            names.iter().map(|name| explicit(name)),
            TextLimits::default().max_font_bytes,
        )
        .unwrap()
    }

    fn engine(set: &FontSet) -> TextEngine {
        TextEngine::from_source(FontSource::Set(set.clone()), TextLimits::default()).unwrap()
    }

    #[test]
    #[ignore = "requires Windows Consolas, Arial and Cambria"]
    fn collections_duplicates_and_order_have_stable_global_indices() {
        let fonts = set(&[
            "consola.ttf",
            "consola.ttf",
            "arialbd.ttf",
            "arial.ttf",
            "cambria.ttc",
        ]);
        let mut engine = engine(&fonts);
        assert!(fonts.faces().len() >= 6);
        for (i, face) in fonts.faces().iter().enumerate() {
            assert_eq!(face.family, engine.font_families()[i]);
            assert_eq!(face.source_index, i.min(4));
            assert_eq!(face.face_index as usize, i.saturating_sub(4));
        }
        assert_eq!(fonts.faces()[0].family, fonts.faces()[1].family);
        assert_eq!(fonts.faces()[2].family, fonts.faces()[3].family);
        let shaped = engine.shape("AЖא", TextLayoutOptions::default()).unwrap();
        assert_eq!(shaped.font_set(), Some(&fonts));
        let glyphs = &shaped.lines()[0].glyphs;
        assert_eq!(glyphs.len(), 3);
        assert_eq!(glyphs[0].font_index, 0);
        assert_eq!(glyphs[1].font_index, 0);
        assert_eq!(glyphs[2].font_index, 2);
        let mut bold =
            TextEngine::from_source(explicit("arialbd.ttf"), TextLimits::default()).unwrap();
        let same = bold.shape("א", TextLayoutOptions::default()).unwrap();
        assert_eq!(glyphs[2].glyph_id, same.lines()[0].glyphs[0].glyph_id);
        assert_eq!(
            glyphs[2].advance.to_bits(),
            same.lines()[0].glyphs[0].advance.to_bits()
        );
    }

    #[test]
    #[ignore = "requires Windows Consolas and Arial"]
    fn full_cluster_or_exact_logical_utf8_error_with_bidi_and_line_endings() {
        let fonts = set(&["consola.ttf", "arial.ttf"]);
        let mut engine = engine(&fonts);
        let label = "слой е\u{301}\nא\u{5b7}ב 7";
        let mut field = TextEditor::new(label, TextEditLimits::default()).unwrap();
        field.set_focused(true);
        let options = TextLayoutOptions::default();
        let shaped = engine.shape(field.display_text(), options).unwrap();
        let start = label.find('א').unwrap();
        let end = start + "א\u{5b7}".len();
        let line = &shaped.lines()[1];
        assert!(line.rtl);
        assert!(line.glyphs.iter().any(|g| g.font_index == 1));
        for g in &line.glyphs {
            assert_ne!(g.glyph_id, 0);
            if g.text_range.contains(&start) {
                assert_eq!(g.text_range, start..end);
                assert_eq!(g.font_index, 1);
            }
        }
        let layout = field.layout_at(&shaped, 13.0, 41.0).unwrap();
        let right = layout.caret(start, TextAffinity::After).unwrap();
        let left = layout.caret(end, TextAffinity::Before).unwrap();
        assert!(right.x > left.x);
        assert!(layout.caret(start + 2, TextAffinity::After).is_none());
        assert_eq!(layout.selection_rects(start..end).len(), 1);
        let hit = layout.hit_test(left.x + 0.1, left.top + 2.0).unwrap();
        assert_eq!(hit.caret.byte_index, end);
        field
            .select(TextSelection::caret(end, TextAffinity::Before))
            .unwrap();
        field.backspace().unwrap();
        assert_eq!(field.text(), label.replace("א\u{5b7}", ""));
        assert!(field.undo());
        assert_eq!(field.text(), label);
        let broken = format!("начало\r\n{label}\n\rЖ\u{10ffff}\u{301}");
        let at = broken.find('\u{10ffff}').unwrap();
        let err = engine.shape(&broken, options).unwrap_err();
        assert!(matches!(
            &err,
            TextError::MissingGlyph { text_range, face_count: 2 } if *text_range == (at..broken.len())
        ));
        assert!(err.to_string().contains(&format!("{at}..{}", broken.len())));
        assert_eq!(engine.shape(label, options).unwrap(), shaped);
    }

    #[test]
    #[ignore = "requires Windows Consolas and Arial"]
    fn a_missing_mark_moves_the_base_and_mark_together() {
        let fonts = set(&["consola.ttf", "arial.ttf"]);
        let mut mixed = engine(&fonts);
        let label = "XА\u{5b7}Y";
        let start = 1;
        let end = label.len() - 1;
        let field = TextEditor::new(label, TextEditLimits::default()).unwrap();
        let layout = mixed.shape(label, TextLayoutOptions::default()).unwrap();
        let glyphs = &layout.lines()[0].glyphs;
        assert!(glyphs.len() >= 3);
        for g in glyphs {
            let inside = (start..end).contains(&g.text_range.start);
            assert_eq!(g.font_index, u32::from(inside));
        }
        let view = field.layout_at(&layout, 0.0, 0.0).unwrap();
        assert_eq!(view.selection_rects(start..end).len(), 1);
        assert!(view.caret(start + 2, TextAffinity::After).is_none());
        let mut single = engine(&set(&["consola.ttf"]));
        assert!(matches!(
            single.shape(label, TextLayoutOptions::default()),
            Err(TextError::MissingGlyph { text_range, face_count: 1 }) if text_range == (start..end)
        ));
    }

    #[test]
    #[ignore = "requires Windows Consolas, Arial and Segoe UI Emoji"]
    fn joined_emoji_and_bidi_survive_wrapping_and_preedit() {
        let fonts = set(&["consola.ttf", "arial.ttf", "seguiemj.ttf"]);
        let mut engine = engine(&fonts);
        let mut field = TextEditor::new("Aאב ", TextEditLimits::default()).unwrap();
        field.set_focused(true);
        let start = field.text().len();
        let emoji = "👩\u{200d}🚀";
        field.set_preedit(emoji, Some((0, emoji.len()))).unwrap();
        let end = field.display_text().len();
        let options = TextLayoutOptions {
            max_width: Some(38.0),
            ..TextLayoutOptions::default()
        };
        let layout = engine.shape(field.display_text(), options).unwrap();
        assert!(layout.lines().len() >= 2);
        let glyphs = layout.lines().iter().flat_map(|line| &line.glyphs);
        let mut seen = [false; 3];
        for glyph in glyphs {
            seen[glyph.font_index as usize] = true;
            if glyph.text_range.start >= start {
                assert_eq!(glyph.font_index, 2);
                assert_ne!(glyph.glyph_id, 0);
            }
        }
        assert_eq!(seen, [true; 3]);
        let view = field.layout_at(&layout, 8.0, 16.0).unwrap();
        assert_eq!(view.selection_rects(start..end).len(), 1);
        assert!(
            view.caret(start + '👩'.len_utf8(), TextAffinity::After)
                .is_none()
        );
        field.cancel_preedit();
        assert_eq!(field.display_text(), "Aאב ");
        assert!(engine.shape(field.display_text(), options).is_ok());
    }

    #[test]
    #[ignore = "requires Consolas, Arial and a multi-glyph family in Segoe UI Emoji"]
    fn narrow_bidi_wrap_never_loses_or_splits_a_multi_glyph_cluster() {
        let fonts = set(&["consola.ttf", "arial.ttf", "seguiemj.ttf"]);
        let mut engine = engine(&fonts);
        let family = "👨\u{200d}👩\u{200d}👧";
        for (prefix, suffix) in [("A", "B"), ("אA", "Bב"), ("ABCD", "XYZ")] {
            let label = format!("{prefix}{family}{suffix}\nЖ");
            let field = TextEditor::new(&label, TextEditLimits::default()).unwrap();
            let range = prefix.len()..prefix.len() + family.len();
            let reference = engine.shape(&label, TextLayoutOptions::default()).unwrap();
            let cluster = |text: &crate::ShapedText| {
                text.lines()
                    .iter()
                    .flat_map(|line| &line.glyphs)
                    .filter(|g| g.text_range == range)
                    .map(|g| (g.font_index, g.glyph_id, g.advance.to_bits()))
                    .collect::<Vec<_>>()
            };
            let expected = cluster(&reference);
            assert!(
                expected.len() > 1,
                "the font must exercise a multi-glyph cluster"
            );
            assert!(
                expected
                    .iter()
                    .all(|(index, id, _)| *index == 2 && *id != 0)
            );
            for wrap in [TextWrap::Glyph, TextWrap::WordOrGlyph] {
                for width in [0.5, 11.0, 22.0] {
                    let options = TextLayoutOptions {
                        wrap,
                        max_width: Some(width),
                        ..TextLayoutOptions::default()
                    };
                    let layout = engine.shape(&label, options).unwrap();
                    assert_eq!(cluster(&layout), expected);
                    assert_eq!(
                        layout.metrics().glyph_count,
                        reference.metrics().glyph_count
                    );
                    let view = field.layout_at(&layout, 11.0, 21.0).unwrap();
                    assert_eq!(view.selection_rects(range.clone()).len(), 1);
                    assert!(
                        view.caret(range.start + '👨'.len_utf8(), TextAffinity::After)
                            .is_none()
                    );
                    let final_line = layout.lines().last().unwrap();
                    assert_eq!(final_line.source_line, 1);
                    assert_eq!(
                        final_line.glyphs[0].text_range,
                        label.len() - 'Ж'.len_utf8()..label.len()
                    );
                    for pair in layout.lines().windows(2) {
                        assert_eq!(
                            (pair[0].top + pair[0].height).to_bits(),
                            pair[1].top.to_bits()
                        );
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "requires Windows Cambria"]
    fn broken_collection_preserves_the_original_face_number() {
        let mut bytes = std::fs::read(path("cambria.ttc")).unwrap();
        assert_eq!(&bytes[..4], b"ttcf");
        let budget = bytes.len();
        let source = FontSource::bytes(bytes.clone());
        let fonts = FontSet::new([source], budget).unwrap();
        assert!(fonts.faces().len() >= 2);
        for i in [0_u32, 1] {
            let offset = 12 + i as usize * 4;
            let original = bytes[offset..offset + 4].to_vec();
            bytes[offset..offset + 4].fill(0xff);
            assert!(matches!(
                FontSet::new([FontSource::bytes(bytes.clone())], budget),
                Err(TextError::InvalidFontFace { source_index: 0, face_index }) if face_index == i
            ));
            bytes[offset..offset + 4].copy_from_slice(&original);
        }
    }

    #[test]
    #[ignore = "requires Windows Consolas and Arial"]
    fn last_slot_is_reachable_and_repeated_files_count_towards_both_budgets() {
        let sources = || {
            std::iter::repeat_with(|| explicit("consola.ttf"))
                .take(MAX_FONT_FACES - 1)
                .chain([explicit("arial.ttf")])
        };
        let limit = TextLimits::default().max_font_bytes;
        let fonts = FontSet::new(sources(), limit).unwrap();
        let last = MAX_FONT_FACES - 1;
        assert_eq!(fonts.faces().len(), MAX_FONT_FACES);
        assert_ne!(fonts.faces()[0].font_key(), fonts.faces()[1].font_key());
        let mut engine = engine(&fonts);
        let layout = engine.shape("Aא", TextLayoutOptions::default()).unwrap();
        assert_eq!(layout.lines()[0].glyphs[1].font_index as usize, last);
        assert!(matches!(
            engine.shape("\u{10ffff}", TextLayoutOptions::default()),
            Err(TextError::MissingGlyph {
                face_count: MAX_FONT_FACES,
                ..
            })
        ));
        let total = fonts.byte_len();
        assert!(matches!(
            FontSet::new(sources(), total - 1),
            Err(TextError::FontTooLarge { actual, limit }) if actual == total && limit == total - 1
        ));
        assert!(matches!(
            FontSet::new(sources().chain([FontSource::file("")]), limit),
            Err(TextError::FontFaceLimit {
                actual: 33,
                limit: 32
            })
        ));
    }

    #[test]
    #[ignore = "requires Windows Consolas and Arial"]
    fn failed_layout_budget_checks_leave_the_next_request_usable() {
        let fonts = set(&["consola.ttf", "arial.ttf"]);
        let limits = TextLimits {
            max_text_bytes: 4,
            max_lines: 1,
            max_glyphs: 1,
            ..TextLimits::default()
        };
        let mut engine = TextEngine::from_source(FontSource::Set(fonts), limits).unwrap();
        let options = TextLayoutOptions::default();
        assert!(matches!(
            engine.shape("A\u{10ffff}", options),
            Err(TextError::TextTooLarge {
                actual: 5,
                limit: 4
            })
        ));
        assert!(matches!(
            engine.shape("A\nא", options),
            Err(TextError::TooManyLines { limit: 1 })
        ));
        assert!(matches!(
            engine.shape("Aא", options),
            Err(TextError::TooManyGlyphs { limit: 1 })
        ));
        let layout = engine.shape("א", options).unwrap();
        assert_eq!(layout.lines()[0].glyphs[0].font_index, 1);
    }

    #[test]
    #[ignore = "requires Windows Consolas and Arial"]
    fn single_font_compatibility_and_limits_of_a_prepared_set() {
        let mut legacy =
            TextEngine::from_source(explicit("consola.ttf"), TextLimits::default()).unwrap();
        let missing = legacy
            .shape("\u{10ffff}", TextLayoutOptions::default())
            .unwrap();
        assert!(missing.font_set().is_none());
        assert_eq!(missing.lines()[0].glyphs[0].glyph_id, 0);
        let fonts = set(&["consola.ttf", "arial.ttf"]);
        let size = fonts.byte_len();
        let source = FontSource::Set(fonts.clone());
        let small = TextLimits {
            max_font_bytes: size - 1,
            ..TextLimits::default()
        };
        assert!(matches!(
            TextEngine::from_source(source.clone(), small),
            Err(TextError::FontTooLarge { actual, limit }) if actual == size && limit == size - 1
        ));
        assert!(matches!(
            FontSet::new([source], size),
            Err(TextError::NestedFontSet { source_index: 0 })
        ));
        assert!(matches!(
            FontSet::new([explicit("arial.ttf"), FontSource::bytes(vec![0])], size),
            Err(TextError::InvalidFontFace {
                source_index: 1,
                face_index: 0
            })
        ));
        let mut strict = engine(&fonts);
        assert_eq!(
            strict
                .shape("", TextLayoutOptions::default())
                .unwrap()
                .metrics()
                .glyph_count,
            0
        );
        assert_eq!(
            strict
                .shape("A\tБ", TextLayoutOptions::default())
                .unwrap()
                .metrics()
                .glyph_count,
            3
        );
    }
}
