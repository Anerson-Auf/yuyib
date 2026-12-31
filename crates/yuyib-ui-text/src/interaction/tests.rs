use super::*;
use crate::{PositionedGlyph, TextMetrics};
use TextAffinity::{After, Before};

// Deterministic placements also cover hosts without a test font.
pub(super) fn measured(rows: &[&[(Range<usize>, f32, bool)]]) -> ShapedText {
    let mut lines = Vec::new();
    let mut line_maps = Vec::new();
    let mut metrics = TextMetrics {
        width: 0.0,
        height: 0.0,
        line_count: rows.len(),
        glyph_count: 0,
        font_size: 16.0,
        line_height: 20.0,
    };
    for row in rows {
        let mut x = 0.0;
        let mut glyphs = Vec::new();
        let mut cluster_rtl = Vec::new();
        for (text_range, advance, rtl) in *row {
            if glyphs
                .last()
                .is_none_or(|g: &PositionedGlyph| g.text_range != *text_range)
            {
                cluster_rtl.push(*rtl);
            }
            glyphs.push(PositionedGlyph {
                font_index: 0,
                glyph_id: 1,
                text_range: text_range.clone(),
                x,
                y: metrics.height + 16.0,
                advance: *advance,
                x_offset: 0.0,
                y_offset: 0.0,
                font_size: metrics.font_size,
            });
            x += advance;
        }
        let start = row.iter().map(|g| g.0.start).min().unwrap_or(0);
        let end = row.iter().map(|g| g.0.end).max().unwrap_or(0);
        line_maps.push(LineMap {
            bytes: start..end,
            empty_x: 0.0,
            cluster_rtl,
        });
        metrics.glyph_count += glyphs.len();
        lines.push(PositionedLine {
            source_line: 0,
            rtl: false,
            top: metrics.height,
            baseline: metrics.height + 16.0,
            height: metrics.line_height,
            width: x,
            glyphs,
        });
        metrics.width = metrics.width.max(x);
        metrics.height += metrics.line_height;
    }
    ShapedText {
        font_set: None,
        source_len: line_maps.iter().map(|m| m.bytes.end).max().unwrap_or(0),
        metrics,
        lines,
        line_maps,
    }
}

#[test]
fn empty_line_accepts_a_caret_but_has_no_hit_area() {
    let text = measured(&[&[]]);
    assert!(text.layout_at(f32::NAN, 1.0).is_none());
    let layout = text.layout_at(12.0, -4.0).unwrap();
    let caret = layout.caret(0, After).unwrap();
    assert_eq!((caret.x, caret.top, caret.height), (12.0, -4.0, 20.0));
    assert_eq!(
        layout.hit_test(55.0, 2.0),
        Some(TextHit {
            caret,
            inside: false
        })
    );
    assert!(layout.hit_test(1.0, f32::INFINITY).is_none());
    assert!(layout.caret(1, Before).is_none());
    assert!(layout.selection_rects(0..1).is_empty());
}

#[test]
fn translated_soft_wrap_keeps_both_carets_and_line_bounds() {
    // "ёж" wrapped between the two Cyrillic letters.
    let text = measured(&[&[(0..2, 8.0, false)], &[(2..4, 12.0, false)]]);
    let layout = text.layout_at(-3.0, 5.0).unwrap();
    let end = layout.caret(2, Before).unwrap();
    let start = layout.caret(2, After).unwrap();
    assert_eq!((end.line_index, end.x, end.top), (0, 5.0, 5.0));
    assert_eq!((start.line_index, start.x, start.top), (1, -3.0, 25.0));
    assert_eq!(layout.hit_test(4.0, 24.9).unwrap().caret, end);
    assert_eq!(
        layout.hit_test(-3.0, 25.0),
        Some(TextHit {
            caret: start,
            inside: true
        })
    );
    assert_eq!(
        layout.hit_test(8.0, 4.0),
        Some(TextHit {
            caret: end,
            inside: false
        })
    );
    assert!(!layout.hit_test(8.0, 45.0).unwrap().inside);
    assert!(!layout.hit_test(9.0, 30.0).unwrap().inside);
    assert_eq!(
        layout.selection_rects(0..4),
        [
            SelectionRect {
                line_index: 0,
                x: -3.0,
                top: 5.0,
                width: 8.0,
                height: 20.0
            },
            SelectionRect {
                line_index: 1,
                x: -3.0,
                top: 25.0,
                width: 12.0,
                height: 20.0
            }
        ]
    );
}

#[test]
fn repeated_glyph_range_is_one_cluster_for_all_queries() {
    let text = measured(&[&[(0..4, 3.0, false), (0..4, 7.0, false), (4..6, 8.0, false)]]);
    let layout = text.layout_at(0.0, 0.0).unwrap();
    for byte in [1, 2, 3, 5, usize::MAX] {
        assert!(layout.caret(byte, After).is_none());
    }
    assert_eq!(layout.hit_test(4.0, 0.0).unwrap().caret.byte_index, 0);
    assert_eq!(layout.hit_test(5.0, 0.0).unwrap().caret.byte_index, 4);
    assert_eq!(layout.caret(4, Before).unwrap().x, 10.0);
    assert_eq!(layout.selection_rects(2..3)[0].width, 10.0);
    assert_eq!(layout.selection_rects(0..6)[0].width, 18.0);
    assert!(layout.selection_rects(2..2).is_empty());
    assert!(
        layout
            .selection_rects(Range { start: 4, end: 2 })
            .is_empty()
    );
}

#[test]
fn a_cluster_split_by_narrow_wrapping_has_only_two_caret_stops() {
    let text = measured(&[
        &[(0..11, 6.0, false)],
        &[(0..11, 6.0, false)],
        &[(0..11, 6.0, false), (11..12, 4.0, false)],
    ]);
    let layout = text.layout_at(0.0, 0.0).unwrap();
    let first = layout.caret(0, After).unwrap();
    let last = layout.caret(11, Before).unwrap();
    assert_eq!((first.line_index, last.line_index), (0, 2));
    assert_eq!(layout.caret(0, Before), Some(first));
    for y in [5.0, 25.0, 45.0] {
        assert_eq!(layout.hit_test(1.0, y).unwrap().caret, first);
        assert_eq!(layout.hit_test(5.0, y).unwrap().caret, last);
    }
    assert_eq!(layout.selection_rects(0..11).len(), 3);

    let mark = measured(&[&[(0..4, 9.0, false)], &[(0..4, 0.0, false)]]);
    let layout = mark.layout_at(0.0, 0.0).unwrap();
    assert_eq!(layout.caret(4, Before).unwrap().line_index, 0);
    assert_eq!(layout.selection_rects(0..4).len(), 1);
}

#[test]
fn editing_can_select_a_grapheme_inside_a_ligature() {
    let text = measured(&[&[(0..3, 12.0, false)]]);
    assert!(text.layout_at(0.0, 0.0).unwrap().caret(1, After).is_none());
    let field = crate::TextEditor::new("ffi", Default::default()).unwrap();
    let layout = field.layout_at(&text, 0.0, 0.0).unwrap();
    assert_eq!(layout.caret(1, After).unwrap().x, 4.0);
    assert_eq!(layout.hit_test(7.5, 1.0).unwrap().caret.byte_index, 2);
    assert_eq!(layout.selection_rects(1..2)[0].width, 4.0);
}

#[test]
fn editing_joins_clusters_inside_one_grapheme_even_across_rows() {
    use crate::{TextEditor, TextMovement};
    for text in [
        measured(&[&[(0..6, 8.0, false), (6..9, 8.0, false)]]),
        measured(&[&[(0..6, 8.0, false)], &[(6..9, 8.0, false)]]),
    ] {
        let mut editor = TextEditor::new("प्र", Default::default()).unwrap();
        editor.set_focused(true);
        let layout = editor.layout_at(&text, 0.0, 0.0).unwrap();
        assert!(layout.caret(6, After).is_none());
        for line in text.lines() {
            for x in [0.0, 5.0, 9.0, 16.0] {
                let hit = layout.hit_test(x, line.top).unwrap().caret;
                assert!(matches!(hit.byte_index, 0 | 9));
                assert_eq!(layout.caret(hit.byte_index, hit.affinity), Some(hit));
            }
        }
        editor
            .move_cursor(TextMovement::Left, false, &text)
            .unwrap();
        assert_eq!(editor.selection().head, 0);
        editor
            .move_cursor(TextMovement::Right, false, &text)
            .unwrap();
        assert_eq!(editor.selection().head, 9);
    }
}

#[test]
fn arrow_keys_skip_wrapped_zero_width_marks() {
    use crate::{TextEditor, TextMovement};
    for own_row in [true, false] {
        let text = if own_row {
            measured(&[
                &[(0..4, 8.0, false)],
                &[(0..4, 0.0, false)],
                &[(4..5, 6.0, false)],
            ])
        } else {
            measured(&[
                &[(0..4, 8.0, false)],
                &[(0..4, 0.0, false), (4..5, 6.0, false)],
            ])
        };
        let mut editor = TextEditor::new("е\u{301}x", Default::default()).unwrap();
        editor.set_focused(true);
        editor
            .move_cursor(TextMovement::StartOfText, false, &text)
            .unwrap();
        for expected in [4, 4, 5] {
            editor
                .move_cursor(TextMovement::Right, false, &text)
                .unwrap();
            assert_eq!(editor.selection().head, expected);
        }
        for expected in [4, 4, 0] {
            editor
                .move_cursor(TextMovement::Left, false, &text)
                .unwrap();
            assert_eq!(editor.selection().head, expected);
        }
        editor
            .move_cursor(TextMovement::Down, false, &text)
            .unwrap();
        assert_eq!(editor.selection().head, 4);
    }
}

#[test]
fn mixed_direction_preserves_disjoint_visual_spans() {
    // "aאבb" in left-to-right visual coordinates.
    let text = measured(&[&[
        (0..1, 10.0, false),
        (3..5, 10.0, true),
        (1..3, 10.0, true),
        (5..6, 10.0, false),
    ]]);
    let layout = text.layout_at(2.0, 0.0).unwrap();
    assert_eq!(layout.hit_test(f32::MAX, 7.0).unwrap().caret.byte_index, 6);
    assert_eq!(layout.caret(1, Before).unwrap().x, 12.0);
    assert_eq!(layout.caret(1, After).unwrap().x, 32.0);
    assert_eq!(layout.hit_test(23.0, 7.0).unwrap().caret.byte_index, 3);
    assert_eq!(
        layout.hit_test(31.0, 7.0).unwrap().caret,
        layout.caret(1, After).unwrap()
    );
    let spans = layout.selection_rects(0..3);
    assert_eq!(spans.len(), 2);
    assert_eq!((spans[0].x, spans[0].width), (2.0, 10.0));
    assert_eq!((spans[1].x, spans[1].width), (22.0, 10.0));
}

#[cfg(windows)]
mod shaping {
    use super::*;
    use crate::{FontSource, TextEngine, TextLimits, TextWrap};

    fn engine() -> TextEngine {
        let font = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap())
            .join("Fonts")
            .join("segoeui.ttf");
        TextEngine::from_source(FontSource::file(font), TextLimits::default()).unwrap()
    }

    #[test]
    fn hard_breaks_preserve_empty_rows_and_absolute_bytes() {
        let mut engine = engine();
        let options = TextLayoutOptions {
            max_width: Some(100.0),
            alignment: TextAlignment::Center,
            ..Default::default()
        };
        let empty = engine.shape("", options).unwrap();
        assert_eq!(
            empty
                .layout_at(3.0, 0.0)
                .unwrap()
                .caret(0, After)
                .unwrap()
                .x,
            53.0
        );
        let text = engine.shape("ё\r\n\rж\n\r", options).unwrap();
        let layout = text.layout_at(3.0, -15.0).unwrap();
        assert_eq!(text.lines().len(), 4);
        assert_eq!(text.lines()[2].glyphs[0].text_range, 5..7);
        for (index, byte) in [0, 4, 5, 9].into_iter().enumerate() {
            let caret = layout.caret(byte, After).unwrap();
            assert_eq!(caret.line_index, index);
            assert_eq!(
                layout
                    .hit_test(caret.x, caret.top)
                    .unwrap()
                    .caret
                    .byte_index,
                byte
            );
        }
        assert!(layout.caret(3, Before).is_none());
        assert!(layout.caret(8, After).is_none());
        assert!(layout.selection_rects(2..5).is_empty());
        assert_eq!(layout.selection_rects(0..9).len(), 2);
    }

    #[test]
    fn actual_glyph_and_word_wrapping_keep_the_original_bytes() {
        let mut engine = engine();
        let width = engine
            .shape("Ж", Default::default())
            .unwrap()
            .metrics()
            .width;
        for (wrap, input, next) in [(TextWrap::Glyph, "ЖЖ", 2), (TextWrap::Word, "Ж Ж", 3)] {
            let text = engine
                .shape(
                    input,
                    TextLayoutOptions {
                        max_width: Some(width + 1.0),
                        wrap,
                        ..Default::default()
                    },
                )
                .unwrap();
            let layout = text.layout_at(0.0, 0.0).unwrap();
            assert_eq!(text.lines().len(), 2);
            assert_eq!(layout.caret(2, Before).unwrap().line_index, 0);
            let start = layout.caret(next, After).unwrap();
            assert_eq!(start.line_index, 1);
            assert_eq!(layout.hit_test(start.x, start.top).unwrap().caret, start);
            assert_eq!(layout.selection_rects(0..input.len()).len(), 2);
        }
    }

    #[test]
    fn combining_marks_and_bidi_round_trip_through_shaping() {
        let mut engine = engine();
        for input in ["и\u{306}я", "אד", "aאבb", "aאb", "אבxyג"] {
            let text = engine.shape(input, Default::default()).unwrap();
            let layout = text.layout_at(11.0, 17.0).unwrap();
            if input.starts_with('и') {
                assert!(layout.caret(2, After).is_none());
            }
            if input == "aאבb" {
                assert_eq!(layout.selection_rects(0..3).len(), 2);
            }
            if input == "aאb" {
                assert!(layout.caret(1, After).unwrap().x > layout.caret(3, Before).unwrap().x);
            }
            if input == "אד" {
                assert!(
                    layout.caret(0, After).unwrap().x
                        > layout.caret(input.len(), Before).unwrap().x
                );
            }
            for glyph in &text.lines()[0].glyphs {
                let x = 11.0 + glyph.x + glyph.advance * 0.25;
                let hit = layout.hit_test(x, 18.0).unwrap();
                assert!(input.is_char_boundary(hit.caret.byte_index));
                assert_eq!(
                    layout.caret(hit.caret.byte_index, hit.caret.affinity),
                    Some(hit.caret)
                );
            }
        }
    }
}
