use accesskit::{Node, NodeId, Rect, Role, TextDirection};
use unicode_segmentation::UnicodeSegmentation;

use super::{AccessError, Range, TextLayout, TextSelection};

pub(super) struct Geometry {
    pub(super) clip: Rect,
    scale: f64,
}

#[derive(Clone, Copy)]
struct Cell {
    line: usize,
    rtl: bool,
    left: f64,
    right: f64,
}

pub(super) fn valid(rect: Rect) -> bool {
    rect.x0 <= rect.x1
        && rect.y0 <= rect.y1
        && [rect.x0, rect.x1, rect.y0, rect.y1]
            .into_iter()
            .all(|v| v.abs() <= f64::from(i32::MAX))
}

impl Geometry {
    pub(super) fn new(clip: Rect, scale: f64) -> Result<Self, AccessError> {
        let clip = Rect::new(
            clip.x0 * scale,
            clip.y0 * scale,
            clip.x1 * scale,
            clip.y1 * scale,
        );
        if !scale.is_finite() || scale <= 0.0 || !valid(clip) {
            return Err(AccessError::InvalidGeometry);
        }
        Ok(Self { clip, scale })
    }

    fn clipped(&self, x: f32, top: f32, width: f32, height: f32) -> Result<Rect, AccessError> {
        let x0 = f64::from(x) * self.scale;
        let y0 = f64::from(top) * self.scale;
        let x1 = x0 + f64::from(width) * self.scale;
        let y1 = y0 + f64::from(height) * self.scale;
        if !valid(Rect::new(x0, y0, x1, y1)) {
            return Err(AccessError::InvalidGeometry);
        }
        Ok(Rect::new(
            x0.clamp(self.clip.x0, self.clip.x1),
            y0.clamp(self.clip.y0, self.clip.y1),
            x1.clamp(self.clip.x0, self.clip.x1),
            y1.clamp(self.clip.y0, self.clip.y1),
        ))
    }

    pub(super) fn caret(
        &self,
        layout: TextLayout<'_>,
        s: TextSelection,
    ) -> Result<Option<Rect>, AccessError> {
        let Some(caret) = layout.caret(s.head, s.affinity) else {
            return Ok(None);
        };
        let rect = self.clipped(caret.x, caret.top, 2.0, caret.height)?;
        Ok((!rect.is_empty()).then_some(rect))
    }

    pub(super) fn highlight(
        &self,
        layout: TextLayout<'_>,
        range: Range<usize>,
    ) -> Result<Vec<Rect>, AccessError> {
        let mut result = Vec::new();
        for span in layout.selection_rects(range) {
            let rect = self.clipped(span.x, span.top, span.width, span.height)?;
            if !rect.is_empty() {
                result.push(rect);
            }
        }
        Ok(result)
    }

    // Runs belong in document order, even when glyphs are in visual order.
    // Reuse the editor's cluster divisions instead of remeasuring each prefix.
    fn cells(&self, layout: TextLayout<'_>, stops: &[usize]) -> Result<Vec<Cell>, AccessError> {
        let maps = &layout.text.line_maps;
        if maps.is_empty() {
            return Err(AccessError::InvalidLayout);
        }
        let mut measured: Vec<Option<Cell>> = vec![None; stops.len() - 1];
        for (index, map) in maps.iter().enumerate() {
            let line = &layout.text.lines[index];
            for cluster in map.clusters(line, layout.editing) {
                let i = stops
                    .binary_search(&cluster.bytes.start)
                    .map_err(|_| AccessError::InvalidLayout)?;
                if stops.get(i + 1) != Some(&cluster.bytes.end) {
                    return Err(AccessError::InvalidLayout);
                }
                let rect = self.clipped(
                    layout.x + cluster.left,
                    layout.y + line.top,
                    cluster.right - cluster.left,
                    line.height,
                )?;
                // A zero-advance continuation on the next row must not replace the base.
                if measured[i].is_none_or(|old| old.left == old.right) {
                    measured[i] = Some(Cell {
                        line: index,
                        rtl: cluster.rtl,
                        left: rect.x0,
                        right: rect.x1,
                    });
                }
            }
        }
        let mut cells: Vec<Cell> = Vec::with_capacity(measured.len());
        for (index, cell) in measured.into_iter().enumerate() {
            if let Some(cell) = cell {
                cells.push(cell);
                continue;
            }
            // LF and spaces omitted by wrapping have zero advance.
            let row = maps
                .partition_point(|m| m.bytes.start <= stops[index])
                .saturating_sub(1);
            let line = &layout.text.lines[row];
            let trailing = cells.last().filter(|prev| prev.line == row);
            let x = match trailing {
                Some(prev) if prev.rtl => prev.left,
                Some(prev) => prev.right,
                None => {
                    self.clipped(
                        layout.x + maps[row].empty_x,
                        layout.y + line.top,
                        0.0,
                        line.height,
                    )?
                    .x0
                }
            };
            cells.push(Cell {
                line: row,
                rtl: trailing.map_or(line.rtl, |prev| prev.rtl),
                left: x,
                right: x,
            });
        }
        Ok(cells)
    }

    pub(super) fn append_runs(
        &self,
        text: &str,
        stops: &[usize],
        layout: TextLayout<'_>,
        nodes: &mut Vec<(NodeId, Node)>,
    ) -> Result<Vec<Range<usize>>, AccessError> {
        let NodeId(field) = nodes[1].0;
        let run_id = |index: usize| NodeId(field + 1 + index as u64);
        let cells = self.cells(layout, stops)?;
        let mut words = text.unicode_word_indices().map(|(i, _)| i).peekable();
        let mut ranges = Vec::new();
        let mut start = 0;
        let mut previous_line = None;
        loop {
            let mut end = start;
            let (row, rtl) = match cells.get(start) {
                Some(first) => {
                    // Word starts in AccessKit are byte-sized character indices.
                    while end < cells.len()
                        && end - start < usize::from(u8::MAX)
                        && cells[end].line == first.line
                        && cells[end].rtl == first.rtl
                    {
                        end += 1;
                    }
                    (first.line, first.rtl)
                }
                None => (layout.text.lines.len() - 1, false),
            };
            let line = &layout.text.lines[row];
            let mut bounds = self.clipped(
                layout.x + layout.text.line_maps[row].empty_x,
                layout.y + line.top,
                0.0,
                line.height,
            )?;
            if let Some(first) = cells.get(start) {
                bounds.x0 = first.left;
                bounds.x1 = first.right;
            }
            for cell in &cells[start..end] {
                bounds.x0 = bounds.x0.min(cell.left);
                bounds.x1 = bounds.x1.max(cell.right);
            }
            let mut lengths = Vec::with_capacity(end - start);
            let mut positions = Vec::with_capacity(end - start);
            let mut widths = Vec::with_capacity(end - start);
            let mut word_starts = Vec::new();
            for i in start..end {
                let cell = cells[i];
                let offset = if rtl {
                    bounds.x1 - cell.right
                } else {
                    cell.left - bounds.x0
                };
                positions.push(offset as f32);
                widths.push((cell.right - cell.left) as f32);
                lengths.push(
                    u8::try_from(stops[i + 1] - stops[i])
                        .map_err(|_| AccessError::GraphemeTooLong)?,
                );
                if words.next_if_eq(&stops[i]).is_some() {
                    word_starts.push((i - start) as u8);
                }
            }
            let id = run_id(ranges.len());
            let mut run = Node::new(Role::TextRun);
            run.set_bounds(bounds);
            run.set_text_direction(if rtl {
                TextDirection::RightToLeft
            } else {
                TextDirection::LeftToRight
            });
            run.set_value(&text[stops[start]..stops[end]]);
            run.set_character_lengths(lengths);
            run.set_character_positions(positions);
            run.set_character_widths(widths);
            run.set_word_starts(word_starts);
            if previous_line == Some(row) {
                let (previous, node) = nodes.last_mut().expect("previous run");
                node.set_next_on_line(id);
                run.set_previous_on_line(*previous);
            }
            previous_line = Some(row);
            nodes.push((id, run));
            ranges.push(start..end);
            if end == cells.len() && (start == end || !text.ends_with('\n')) {
                break;
            }
            start = end;
        }
        nodes[1]
            .1
            .set_children((0..ranges.len()).map(run_id).collect::<Vec<_>>());
        Ok(ranges)
    }
}
