use std::ops::Range;

use cosmic_text::LayoutRun;

use super::{PositionedLine, ShapedText, TextAlignment, TextLayoutOptions};

pub mod accessibility;

#[cfg(test)]
mod tests;

/// At a shared byte boundary, `Before` follows the preceding cluster and
/// `After` precedes the following cluster in logical text order.
pub use cosmic_text::Affinity as TextAffinity;

/// One insertion point in a translated text layout.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextCaret {
    /// UTF-8 byte offset in the original text.
    pub byte_index: usize,
    /// Side of a soft wrap or change of writing direction.
    pub affinity: TextAffinity,
    /// Visual line index in [`ShapedText::lines`].
    pub line_index: usize,
    /// Horizontal caret position in logical pixels.
    pub x: f32,
    /// Top of the visual line in logical pixels.
    pub top: f32,
    /// Height of the visual line in logical pixels.
    pub height: f32,
}

/// Pointer result, including the nearest insertion point for drag selection.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextHit {
    /// Insertion point at the nearest cluster edge. A split cluster can
    /// start or end on another visual line.
    pub caret: TextCaret,
    /// True within the line height and horizontal advance of a cluster.
    pub inside: bool,
}

/// A contiguous visual span of a logical selection, in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SelectionRect {
    /// Visual line index in [`ShapedText::lines`].
    pub line_index: usize,
    /// Left edge, including the layout origin.
    pub x: f32,
    /// Top edge, including the layout origin.
    pub top: f32,
    /// Horizontal extent of selected clusters.
    pub width: f32,
    /// Height of the visual line.
    pub height: f32,
}

/// Borrowed geometry at the same origin as the rendered glyphs.
#[derive(Clone, Copy, Debug)]
pub struct TextLayout<'a> {
    text: &'a ShapedText,
    editing: Option<&'a [usize]>,
    x: f32,
    y: f32,
}

impl ShapedText {
    /// Places the measured text at a logical pixel origin without copying glyphs.
    /// Returns `None` if either coordinate is non-finite.
    #[must_use]
    pub fn layout_at(&self, x: f32, y: f32) -> Option<TextLayout<'_>> {
        (x.is_finite() && y.is_finite()).then_some(TextLayout {
            text: self,
            editing: None,
            x,
            y,
        })
    }
}

// Preserve only the information lost when converting a run to renderer glyphs.
// A mixed line needs the embedding direction of each cluster, even a lone RTL letter.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct LineMap {
    bytes: Range<usize>,
    empty_x: f32,
    cluster_rtl: Vec<bool>,
}

impl LineMap {
    pub(super) fn new(run: &LayoutRun<'_>, offset: usize, options: TextLayoutOptions) -> Self {
        let Some(first) = run.glyphs.first() else {
            let width = options.max_width.unwrap_or_default();
            let empty_x = match options.alignment {
                TextAlignment::Center => width / 2.0,
                TextAlignment::Right | TextAlignment::End => width,
                TextAlignment::Left | TextAlignment::Justified => 0.0,
            };
            return Self {
                bytes: offset..offset,
                empty_x,
                cluster_rtl: Vec::new(),
            };
        };
        let mut bytes = first.start..first.end;
        let mut cluster_rtl = Vec::new();
        for (index, group) in run
            .glyphs
            .chunk_by(|a, b| a.start == b.start && a.end == b.end)
            .enumerate()
        {
            let glyph = &group[0];
            bytes.start = bytes.start.min(glyph.start);
            bytes.end = bytes.end.max(glyph.end);
            // Ordinary single-direction labels need no direction table.
            if glyph.level.is_rtl() != run.rtl {
                cluster_rtl.resize(index, run.rtl);
                cluster_rtl.push(!run.rtl);
            }
        }
        Self {
            bytes: offset + bytes.start..offset + bytes.end,
            empty_x: 0.0,
            cluster_rtl,
        }
    }

    fn clusters<'a>(
        &'a self,
        line: &'a PositionedLine,
        editing: Option<&'a [usize]>,
    ) -> impl Iterator<Item = Cluster> {
        let mut parts = line
            .glyphs
            .chunk_by(|a, b| a.text_range == b.text_range)
            .enumerate()
            .map(|(index, group)| {
                let mut left = group[0].x;
                let mut right = left;
                for glyph in group {
                    let end = glyph.x + glyph.advance;
                    left = left.min(glyph.x).min(end);
                    right = right.max(glyph.x).max(end);
                }
                Cluster {
                    bytes: group[0].text_range.clone(),
                    left,
                    right,
                    rtl: self.cluster_rtl.get(index).copied().unwrap_or(line.rtl),
                }
            })
            .flat_map(move |cluster| cluster.stops(editing))
            .peekable();
        std::iter::from_fn(move || {
            let mut cluster = parts.next()?;
            // A font can shape one grapheme as several distinct clusters.
            if editing.is_some() {
                while let Some(part) = parts.next_if(|item| item.bytes == cluster.bytes) {
                    cluster.left = cluster.left.min(part.left);
                    cluster.right = cluster.right.max(part.right);
                }
            }
            Some(cluster)
        })
    }
}

#[derive(Clone)]
struct Cluster {
    bytes: Range<usize>,
    left: f32,
    right: f32,
    rtl: bool,
}

impl Cluster {
    // Like cosmic-text, approximate interior ligature stops by dividing its
    // advance among graphemes. A renderer-only layout keeps the original cluster.
    fn stops(self, editing: Option<&[usize]>) -> impl Iterator<Item = Self> {
        let parts = editing.and_then(|stops| {
            let first = stops
                .partition_point(|&i| i <= self.bytes.start)
                .checked_sub(1)?;
            let last = stops.partition_point(|&i| i < self.bytes.end);
            stops.get(first..=last).filter(|slice| slice.len() >= 2)
        });
        let count = parts.map_or(1, |slice| slice.len() - 1);
        (0..count).map(move |i| {
            let Some(stops) = parts else {
                return self.clone();
            };
            let part = if self.rtl { count - i - 1 } else { i };
            let edge = |n: usize| self.left + (self.right - self.left) * (n as f32 / count as f32);
            Self {
                bytes: stops[i]..stops[i + 1],
                left: edge(part),
                right: edge(part + 1),
                rtl: self.rtl,
            }
        })
    }

    fn edge(&self, affinity: TextAffinity) -> (usize, f32) {
        let end = affinity.before();
        let byte = if end {
            self.bytes.end
        } else {
            self.bytes.start
        };
        let x = if end != self.rtl {
            self.right
        } else {
            self.left
        };
        (byte, x)
    }
}

impl<'a> TextLayout<'a> {
    pub(crate) fn for_editor(mut self, stops: &'a [usize]) -> Self {
        self.editing = Some(stops);
        self
    }

    pub(crate) fn adjacent_line(&self, mut index: usize, forward: bool) -> Option<&PositionedLine> {
        loop {
            index = if forward {
                index + 1
            } else {
                index.checked_sub(1)?
            };
            let line = self.text.lines.get(index)?;
            // Extremely narrow wrapping may put only the zero-width mark
            // of the previous row's cluster on a row of its own.
            if line.glyphs.is_empty()
                || line.width > 0.0
                || index == 0
                || self.text.line_maps[index].bytes.start
                    >= self.text.line_maps[index - 1].bytes.end
            {
                return Some(line);
            }
        }
    }

    pub(crate) fn horizontal(&self, caret: TextCaret, right: bool) -> Option<TextCaret> {
        let index = caret.line_index;
        let line = &self.text.lines[index];
        let mut target: Option<TextCaret> = None;
        for cluster in self.text.line_maps[index].clusters(line, self.editing) {
            if cluster.left == cluster.right && line.width > 0.0 {
                continue;
            }
            let affinity = TextAffinity::from_before(right != cluster.rtl);
            let (byte, x) = cluster.edge(affinity);
            let next = self.position(index, byte, affinity, x);
            if (right && next.x > caret.x && target.is_none_or(|t| next.x < t.x))
                || (!right && next.x < caret.x && target.is_none_or(|t| next.x > t.x))
            {
                target = Some(next);
            }
        }
        if target.is_some() {
            return target;
        }
        let first = right != line.rtl;
        let next = self.adjacent_line(index, first)?;
        self.hit_test(
            if first != next.rtl {
                f32::MIN
            } else {
                f32::MAX
            },
            self.y + next.top,
        )
        .map(|h| h.caret)
    }

    fn position(
        &self,
        line_index: usize,
        byte_index: usize,
        affinity: TextAffinity,
        x: f32,
    ) -> TextCaret {
        let line = &self.text.lines[line_index];
        TextCaret {
            byte_index,
            affinity,
            line_index,
            x: self.x + x,
            top: self.y + line.top,
            height: line.height,
        }
    }

    /// Resolves an original UTF-8 byte offset to a visual caret.
    ///
    /// Uses the only available side at a hard line break or text endpoint.
    /// Returns `None` without a measured boundary, including offsets inside
    /// a cluster, a trimmed space sequence or a two-byte line ending.
    #[must_use]
    pub fn caret(&self, byte_index: usize, affinity: TextAffinity) -> Option<TextCaret> {
        let mut before = None;
        let mut after = None;
        for (index, map) in self.text.line_maps.iter().enumerate() {
            if byte_index < map.bytes.start || byte_index > map.bytes.end {
                continue;
            }
            let line = &self.text.lines[index];
            if line.glyphs.is_empty() {
                return Some(self.position(index, byte_index, TextAffinity::After, map.empty_x));
            }
            // Glyph wrapping can split one cluster across runs. Keep its first
            // start and last visible end, ignoring a detached zero-width mark.
            for cluster in map.clusters(line, self.editing) {
                if byte_index == cluster.bytes.start && after.is_none() {
                    let (_, x) = cluster.edge(TextAffinity::After);
                    after = Some(self.position(index, byte_index, TextAffinity::After, x));
                    if affinity.after() {
                        return after;
                    }
                }
                if byte_index == cluster.bytes.end
                    && (before.is_none() || cluster.left != cluster.right)
                {
                    let (_, x) = cluster.edge(TextAffinity::Before);
                    before = Some(self.position(index, byte_index, TextAffinity::Before, x));
                }
            }
        }
        before.or(after)
    }

    /// Maps a pointer in logical pixels to the closest visual caret.
    ///
    /// Outside the text, clamps to a line and cluster edge with `inside = false`.
    /// An empty line has a caret but no hit area. Returns `None` for non-finite
    /// coordinates or a missing layout. The caller applies any viewport clip.
    #[must_use]
    pub fn hit_test(&self, x: f32, y: f32) -> Option<TextHit> {
        if !x.is_finite() || !y.is_finite() {
            return None;
        }
        let lines = &self.text.lines;
        let index = lines
            .partition_point(|line| self.y + line.top <= y)
            .saturating_sub(1);
        let line = lines.get(index)?;
        let map = &self.text.line_maps[index];
        let top = self.y + line.top;
        let mut nearest: Option<TextCaret> = None;
        let mut inside = false;
        for cluster in map.clusters(line, self.editing) {
            if cluster.left == cluster.right && line.width > 0.0 {
                continue;
            }
            let left = self.x + cluster.left;
            let right = self.x + cluster.right;
            let on_right = x >= left.midpoint(right);
            let affinity = TextAffinity::from_before(on_right != cluster.rtl);
            let (byte, edge) = cluster.edge(affinity);
            let caret = self.position(index, byte, affinity, edge);
            if x >= left && x < right {
                inside = y >= top && y < top + line.height;
                nearest = Some(caret);
                break;
            }
            if nearest.is_none_or(|old| {
                let midpoint = old.x.midpoint(caret.x);
                (caret.x > old.x && x >= midpoint) || (caret.x < old.x && x < midpoint)
            }) {
                nearest = Some(caret);
            }
        }
        let mut caret = nearest.unwrap_or_else(|| {
            self.position(index, map.bytes.start, TextAffinity::After, map.empty_x)
        });
        let maps = &self.text.line_maps;
        if caret.byte_index < map.bytes.start
            || caret.byte_index > map.bytes.end
            || (index > 0 && maps[index - 1].bytes.end > map.bytes.start)
            || maps
                .get(index + 1)
                .is_some_and(|next| next.bytes.start < map.bytes.end)
        {
            caret = self.caret(caret.byte_index, caret.affinity)?;
        }
        Some(TextHit { caret, inside })
    }

    /// Returns contiguous painted spans in visual line order.
    ///
    /// The half-open UTF-8 range selects every shaped cluster it intersects.
    /// Empty or reversed ranges, line breaks and zero-width clusters add no area.
    /// Mixed writing directions may produce multiple rectangles on one line.
    #[must_use]
    pub fn selection_rects(&self, range: Range<usize>) -> Vec<SelectionRect> {
        let mut rects = Vec::new();
        if range.is_empty() {
            return rects;
        }
        for (index, map) in self.text.line_maps.iter().enumerate() {
            if range.end <= map.bytes.start || map.bytes.end <= range.start {
                continue;
            }
            let line = &self.text.lines[index];
            let mut span: Option<(f32, f32)> = None;
            let rect = |(left, right)| SelectionRect {
                line_index: index,
                x: self.x + left,
                top: self.y + line.top,
                width: right - left,
                height: line.height,
            };
            for cluster in map.clusters(line, self.editing) {
                if cluster.left == cluster.right {
                    continue;
                }
                if cluster.bytes.start < range.end && range.start < cluster.bytes.end {
                    span = Some(match span {
                        Some((left, right)) => (left.min(cluster.left), right.max(cluster.right)),
                        None => (cluster.left, cluster.right),
                    });
                } else if let Some(bounds) = span.take() {
                    rects.push(rect(bounds));
                }
            }
            if let Some(bounds) = span {
                rects.push(rect(bounds));
            }
        }
        rects
    }
}
