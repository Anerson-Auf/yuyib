//! Keep a multi-glyph cluster on one row when the backend wraps by glyph.

use cosmic_text::{Buffer, LayoutLine, LayoutRun, ShapeGlyph, ShapeWord, Wrap};

use crate::{TextError, TextLayoutOptions, TextWrap};

pub(crate) fn visit_runs(
    buffer: &Buffer,
    options: TextLayoutOptions,
    mut visit: impl FnMut(LayoutRun<'_>) -> Result<(), TextError>,
) -> Result<(), TextError> {
    let Some(width) = options
        .max_width
        .filter(|_| matches!(options.wrap, TextWrap::Glyph | TextWrap::WordOrGlyph))
    else {
        return buffer.layout_runs().try_for_each(visit);
    };

    let mut runs = buffer.layout_runs().peekable();
    let mut previous = None;
    let mut shift = 0.0;
    while let Some(mut run) = runs.next() {
        let line = run.line_i;
        if previous.replace(line) != Some(line)
            && let Some(rows) = reflow(buffer, line, options, width)
        {
            let mut top = run.line_top + shift;
            for row in &rows {
                let height = row.line_height_opt.unwrap_or(options.line_height);
                let leading = height - (row.max_ascent + row.max_descent);
                visit(LayoutRun {
                    glyphs: &row.glyphs,
                    decorations: &row.decorations,
                    line_top: top,
                    line_y: top + leading / 2.0 + row.max_ascent,
                    line_height: height,
                    line_w: row.w,
                    ..run
                })?;
                top += height;
            }
            while let Some(next) = runs.next_if(|next| next.line_i == line) {
                run = next;
            }
            shift = top - (run.line_top + run.line_height);
        } else {
            run.line_top += shift;
            run.line_y += shift;
            visit(run)?;
        }
    }
    Ok(())
}

fn reflow(
    buffer: &Buffer,
    line: usize,
    options: TextLayoutOptions,
    width: f32,
) -> Option<Vec<LayoutLine>> {
    let paragraph = &buffer.lines[line];
    if paragraph.layout_opt()?.len() < 2 {
        return None;
    }
    let shape = paragraph.shape_opt()?;
    let can_break = |word: &ShapeWord| {
        !word.blank && (options.wrap == TextWrap::Glyph || word.width(options.font_size) > width)
    };
    let same_cluster = |a: &ShapeGlyph, b: &ShapeGlyph| a.start == b.start && a.end == b.end;
    // Inspect the original shape. In a reversed bidi span a broken cluster
    // may lose a glyph, so checking adjacent output rows alone is insufficient.
    if !shape.spans.iter().flat_map(|span| &span.words).any(|word| {
        can_break(word)
            && word
                .glyphs
                .windows(2)
                .any(|pair| same_cluster(&pair[0], &pair[1]))
    }) {
        return None;
    }

    // Reuse the shaped paragraph and its bidi levels. Treat indivisible
    // clusters as words only where glyph wrapping would be allowed.
    let mut shape = shape.clone();
    for span in &mut shape.spans {
        for word in std::mem::take(&mut span.words) {
            if !can_break(&word) {
                span.words.push(word);
                continue;
            }
            for cluster in word.glyphs.chunk_by(same_cluster) {
                span.words.push(ShapeWord {
                    blank: false,
                    glyphs: cluster.to_vec(),
                });
            }
        }
    }
    Some(shape.layout(
        options.font_size,
        Some(width),
        Wrap::Word,
        Some(options.alignment.into()),
        buffer.monospace_width(),
        buffer.hinting(),
    ))
}
