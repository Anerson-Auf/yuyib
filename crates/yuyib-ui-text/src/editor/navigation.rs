use super::*;

/// Keyboard navigation. Horizontal arrows follow visual edges, words follow text order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextMovement {
    /// Move one visual position left.
    Left,
    /// Move one visual position right.
    Right,
    /// Move to the previous Unicode word start.
    PreviousWord,
    /// Move to the next Unicode word start.
    NextWord,
    /// Move to the same horizontal position one visual line above.
    Up,
    /// Move to the same horizontal position one visual line below.
    Down,
    /// Leading edge of the current visual line.
    Home,
    /// Trailing edge of the current visual line.
    End,
    /// Beginning of the field.
    StartOfText,
    /// End of the field.
    EndOfText,
}

impl TextEditor {
    /// Places a measurement of [`Self::display_text`] at the drawing origin.
    /// Unlike [`ShapedText::layout_at`], this exposes grapheme stops within
    /// ligatures. Shape again whenever display text or wrapping changes.
    #[must_use]
    pub fn layout_at<'a>(
        &'a self,
        shaped: &'a ShapedText,
        x: f32,
        y: f32,
    ) -> Option<TextLayout<'a>> {
        let stops = self.preedit.as_ref().map_or(&self.stops, |p| &p.stops);
        Some(shaped.layout_at(x, y)?.for_editor(stops))
    }

    /// Starts or extends a selection at a hit in the committed text.
    ///
    /// # Errors
    /// Rejects unfocused input or a hit that splits a grapheme.
    pub fn select_to(&mut self, hit: TextCaret, extend: bool) -> Result<(), TextEditError> {
        self.select(TextSelection {
            anchor: if extend {
                self.selection().anchor
            } else {
                hit.byte_index
            },
            head: hit.byte_index,
            affinity: hit.affinity,
        })
    }

    /// Moves the head using a current measurement. Shift-style extension keeps
    /// the anchor. Up and Down remember the requested column across short lines.
    /// During composition the IME owns arrow keys.
    ///
    /// # Errors
    /// Rejects unfocused input and invalid offsets from a stale measurement.
    pub fn move_cursor(
        &mut self,
        movement: TextMovement,
        extend: bool,
        shaped: &ShapedText,
    ) -> Result<(), TextEditError> {
        use TextMovement::*;
        self.require_focus()?;
        if self.preedit.is_some() {
            return Ok(());
        }
        let current = self.selection();
        let range = current.range();
        let head = current.head;
        let text = self.text();
        let layout = self.layout_at(shaped, 0.0, 0.0).expect("finite origin");
        let caret = layout.caret(head, current.affinity);
        let mut preferred = None;
        let mut target = match movement {
            StartOfText => TextSelection::caret(0, TextAffinity::After),
            EndOfText => TextSelection::caret(text.len(), TextAffinity::Before),
            PreviousWord => TextSelection::caret(
                text[..head]
                    .unicode_word_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i),
                TextAffinity::After,
            ),
            NextWord => TextSelection::caret(
                text.unicode_word_indices()
                    .find(|(i, _)| *i > head)
                    .map_or(text.len(), |(i, _)| i),
                TextAffinity::After,
            ),
            Left | Right if !extend && !range.is_empty() => {
                let rtl = caret.is_some_and(|c| shaped.lines()[c.line_index].rtl);
                if (movement == Right) != rtl {
                    TextSelection::caret(range.end, TextAffinity::Before)
                } else {
                    TextSelection::caret(range.start, TextAffinity::After)
                }
            }
            Left | Right => {
                if let Some(position) = caret {
                    let Some(hit) = layout.horizontal(position, movement == Right) else {
                        return Ok(());
                    };
                    TextSelection::caret(hit.byte_index, hit.affinity)
                } else if movement == Left {
                    TextSelection::caret(previous(&self.stops, head), TextAffinity::After)
                } else {
                    TextSelection::caret(next(&self.stops, head), TextAffinity::Before)
                }
            }
            Up | Down | Home | End => {
                let Some(position) = caret else { return Ok(()) };
                let index = position.line_index;
                let (line, x) = match movement {
                    Home | End => {
                        let line = &shaped.lines()[index];
                        let left = (movement == Home) != line.rtl;
                        (line, if left { f32::MIN } else { f32::MAX })
                    }
                    _ => {
                        let Some(line) = layout.adjacent_line(index, movement == Down) else {
                            return Ok(());
                        };
                        let x = self.preferred_x.unwrap_or(position.x);
                        preferred = Some(x);
                        (line, x)
                    }
                };
                let Some(hit) = layout.hit_test(x, line.top) else {
                    return Ok(());
                };
                TextSelection::caret(hit.caret.byte_index, hit.caret.affinity)
            }
        };
        if extend {
            target.anchor = current.anchor;
        }
        self.select(target)?;
        self.preferred_x = preferred;
        Ok(())
    }
}
