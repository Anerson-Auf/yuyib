use std::{borrow::Cow, collections::VecDeque, error::Error, fmt, mem, ops::Range, sync::Arc};

use cosmic_text::{LineEnding, LineIter};
use unicode_segmentation::UnicodeSegmentation;

use crate::{ShapedText, TextAffinity, TextCaret, TextLayout};

mod navigation;
pub use navigation::TextMovement;

#[cfg(test)]
mod tests;

/// Independent budgets for one editable value, its preview and history.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextEditLimits {
    /// Maximum UTF-8 bytes per input and resulting value, including preedit.
    pub max_bytes: usize,
    /// Maximum logical lines, including a final empty line. Use 1 for a single line.
    pub max_lines: usize,
    /// Maximum snapshots across undo and redo together. Zero disables history.
    pub max_history: usize,
}

impl Default for TextEditLimits {
    fn default() -> Self {
        Self {
            max_bytes: 16 * 1024,
            max_lines: 256,
            max_history: 64,
        }
    }
}

/// Byte offsets in LF-normalized UTF-8. The head moves while extending a selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextSelection {
    /// Fixed end of the selection.
    pub anchor: usize,
    /// Active caret or moving end of the selection.
    pub head: usize,
    /// Preferred side of a soft wrap or change of writing direction.
    pub affinity: TextAffinity,
}

impl TextSelection {
    /// Returns a collapsed selection.
    #[must_use]
    pub const fn caret(byte: usize, affinity: TextAffinity) -> Self {
        Self {
            anchor: byte,
            head: byte,
            affinity,
        }
    }

    /// Returns the selected bytes in ascending order, also for backward drags.
    #[must_use]
    pub fn range(self) -> Range<usize> {
        self.anchor.min(self.head)..self.head.max(self.anchor)
    }
}

/// A rejected edit leaves the committed value, selection and history unchanged.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextEditError {
    /// The byte or line budget was zero.
    InvalidLimit,
    /// The field does not own keyboard focus.
    Unfocused,
    /// A supplied offset is outside the value or splits a grapheme.
    InvalidSelection,
    /// A preedit cursor does not address UTF-8 boundaries in the preview.
    InvalidPreeditCursor,
    /// A control character other than a tab or line break was supplied.
    ControlCharacter,
    /// The input or resulting value would exceed the UTF-8 budget.
    TooManyBytes,
    /// The resulting value would exceed the logical line budget.
    TooManyLines,
}

impl fmt::Display for TextEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLimit => "text byte and line limits must be positive",
            Self::Unfocused => "the text field has no focus",
            Self::InvalidSelection => "selection must end at grapheme boundaries",
            Self::InvalidPreeditCursor => "invalid UTF-8 preedit cursor",
            Self::ControlCharacter => "unsupported text control character",
            Self::TooManyBytes => "text byte limit exceeded",
            Self::TooManyLines => "text line limit exceeded",
        })
    }
}

impl Error for TextEditError {}

#[derive(Clone)]
struct Value {
    text: Arc<str>,
    selection: TextSelection,
}

#[derive(Clone)]
struct Preedit {
    display: Arc<str>,
    stops: Arc<[usize]>,
    marked: Range<usize>,
    cursor: Option<TextSelection>,
}

/// Renderer-independent field state. Focus starts a cancellable editing session.
///
/// Only committed edits enter history. A snapshot holds at most `max_bytes`
/// bytes of text. The focused value and IME preview each use at most one more
/// such buffer. All public selection offsets refer to [`Self::text`] unless
/// explicitly documented as display offsets.
#[derive(Clone)]
pub struct TextEditor {
    limits: TextEditLimits,
    value: Value,
    // Keep an index for the active text only, not for each undo snapshot.
    stops: Arc<[usize]>,
    // A queued request must not cross a focus or IME session, even if the
    // committed text and both selection endpoints happen to be unchanged.
    pub(crate) input_epoch: u64,
    on_focus: Option<Value>,
    edited_since_focus: bool,
    preedit: Option<Preedit>,
    undo: VecDeque<Value>,
    redo: Vec<Value>,
    preferred_x: Option<f32>,
}

impl TextEditor {
    /// Creates an unfocused field with the caret at the end. CR, CRLF and LFCR
    /// are normalized to LF, as they are for later committed replacements.
    ///
    /// # Errors
    /// Rejects invalid limits, unsupported controls or an oversized value.
    pub fn new(text: &str, limits: TextEditLimits) -> Result<Self, TextEditError> {
        if limits.max_bytes == 0 || limits.max_lines == 0 {
            return Err(TextEditError::InvalidLimit);
        }
        let text = normalize(text, limits.max_bytes)?;
        validate(&text, limits)?;
        let selection = TextSelection::caret(text.len(), TextAffinity::Before);
        Ok(Self {
            limits,
            stops: grapheme_stops(&text),
            input_epoch: 0,
            value: Value {
                text: text.into(),
                selection,
            },
            on_focus: None,
            edited_since_focus: false,
            preedit: None,
            undo: VecDeque::new(),
            redo: Vec::new(),
            preferred_x: None,
        })
    }

    /// Returns the active editing budgets.
    #[must_use]
    pub const fn limits(&self) -> TextEditLimits {
        self.limits
    }

    /// Returns the committed value, excluding the IME preview.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.value.text
    }

    /// The value that [`Self::cancel_edit`] would restore while focused.
    #[must_use]
    pub fn original_text(&self) -> Option<&str> {
        self.on_focus.as_ref().map(|value| value.text.as_ref())
    }

    /// Returns the committed selection, including its direction.
    #[must_use]
    pub const fn selection(&self) -> TextSelection {
        self.value.selection
    }

    /// Returns the text to shape and paint, including any IME preview.
    #[must_use]
    pub fn display_text(&self) -> &str {
        self.preedit
            .as_ref()
            .map_or_else(|| self.text(), |p| &p.display)
    }

    pub(crate) fn display_stops(&self) -> &Arc<[usize]> {
        self.preedit.as_ref().map_or(&self.stops, |p| &p.stops)
    }

    /// Returns the marked IME span in [`Self::display_text`].
    #[must_use]
    pub fn marked_range(&self) -> Option<Range<usize>> {
        self.preedit.as_ref().map(|p| p.marked.clone())
    }

    /// Returns the visible selection or `None` when unfocused or hidden by the IME.
    #[must_use]
    pub fn display_selection(&self) -> Option<TextSelection> {
        self.on_focus.as_ref()?;
        self.preedit
            .as_ref()
            .map_or(Some(self.selection()), |p| p.cursor)
    }

    /// Where to position the IME candidate popup. With a hidden cursor the
    /// anchor follows the grapheme containing the last preview byte, even
    /// when a combining sequence extends into the committed suffix.
    #[must_use]
    pub fn ime_anchor(&self) -> Option<TextSelection> {
        self.display_selection().or_else(|| {
            let preview = self.preedit.as_ref()?;
            Some(TextSelection::caret(
                ceil_boundary(&preview.stops, preview.marked.end),
                TextAffinity::Before,
            ))
        })
    }

    /// Whether this field owns text input.
    #[must_use]
    pub const fn is_focused(&self) -> bool {
        self.on_focus.is_some()
    }

    /// Begins a session or accepts committed text on blur. Blur drops any preview.
    pub fn set_focused(&mut self, focused: bool) {
        if self.is_focused() != focused {
            self.input_epoch = self.input_epoch.wrapping_add(1);
            self.on_focus = focused.then(|| self.value.clone());
            self.edited_since_focus = false;
            self.preedit = None;
            self.preferred_x = None;
        }
    }

    /// Restores the value and selection at focus gain, then releases focus.
    /// Discards history after edits, even if undo already restored the value.
    pub fn cancel_edit(&mut self) {
        if let Some(original) = self.on_focus.take() {
            if self.edited_since_focus || self.value.text != original.text {
                self.undo.clear();
                self.redo.clear();
            }
            self.value = original;
            self.stops = grapheme_stops(self.text());
        }
        self.preedit = None;
        self.preferred_x = None;
    }

    /// Sets both endpoints and cancels any current preview.
    ///
    /// # Errors
    /// Rejects unfocused input or endpoints outside grapheme boundaries.
    pub fn select(&mut self, selection: TextSelection) -> Result<(), TextEditError> {
        self.require_focus()?;
        if self.stops.binary_search(&selection.anchor).is_err()
            || self.stops.binary_search(&selection.head).is_err()
        {
            return Err(TextEditError::InvalidSelection);
        }
        self.preedit = None;
        self.preferred_x = None;
        self.value.selection = selection;
        Ok(())
    }

    /// Selects all committed text.
    ///
    /// # Errors
    /// Returns [`TextEditError::Unfocused`] when the field is inactive.
    pub fn select_all(&mut self) -> Result<(), TextEditError> {
        self.select(TextSelection {
            anchor: 0,
            head: self.text().len(),
            affinity: TextAffinity::Before,
        })
    }

    /// Replaces the selection in the preview only. Cursor endpoints are byte
    /// offsets relative to `text`. A caret inside a grapheme snaps to its end.
    /// A nonempty range covers the entire grapheme and retains its direction.
    /// An empty preview restores the old selection.
    ///
    /// # Errors
    /// Rejects invalid UTF-8 offsets, unsupported controls and over-budget previews.
    pub fn set_preedit(
        &mut self,
        text: &str,
        cursor: Option<(usize, usize)>,
    ) -> Result<(), TextEditError> {
        self.require_focus()?;
        if cursor.is_some_and(|(anchor, head)| {
            !text.is_char_boundary(anchor) || !text.is_char_boundary(head)
        }) {
            return Err(TextEditError::InvalidPreeditCursor);
        }
        if text.is_empty() {
            self.cancel_preedit();
            return Ok(());
        }
        let range = self.selection().range();
        let display = self.replaced(range.clone(), text)?;
        let stops = grapheme_stops(&display);
        let marked = range.start..range.start + text.len();
        let cursor = if let Some((anchor, head)) = cursor {
            let endpoint = |index, other| {
                let byte = range.start + index;
                if index < other {
                    stops[stops.partition_point(|&i| i <= byte) - 1]
                } else {
                    ceil_boundary(&stops, byte)
                }
            };
            Some(TextSelection {
                anchor: endpoint(anchor, head),
                head: endpoint(head, anchor),
                affinity: if head == 0 {
                    TextAffinity::After
                } else {
                    TextAffinity::Before
                },
            })
        } else {
            None
        };
        self.input_epoch = self.input_epoch.wrapping_add(1);
        self.preedit = Some(Preedit {
            display: display.into(),
            stops,
            marked,
            cursor,
        });
        Ok(())
    }

    /// Drops unconfirmed IME text without changing the selection or undo stack.
    pub fn cancel_preedit(&mut self) {
        self.preedit = None;
    }

    /// Inserts typed text, pastes, or commits IME output as a single undo step.
    /// An empty replacement deletes the selected range.
    ///
    /// # Errors
    /// Rejects unfocused input, unsupported controls and edits exceeding the limits.
    pub fn replace_selection(&mut self, text: &str) -> Result<(), TextEditError> {
        self.replace(self.selection().range(), text)
    }

    /// Replaces the value as one edit. Undo restores the previous selection.
    ///
    /// # Errors
    /// Applies the same input and focus checks as [`Self::replace_selection`].
    pub fn replace_all(&mut self, text: &str) -> Result<(), TextEditError> {
        self.replace(0..self.text().len(), text)
    }

    /// Deletes the selection or the preceding extended grapheme cluster.
    ///
    /// # Errors
    /// Returns [`TextEditError::Unfocused`] for an inactive field.
    pub fn backspace(&mut self) -> Result<(), TextEditError> {
        let mut range = self.selection().range();
        if range.is_empty() {
            range.start = previous(&self.stops, range.start);
        }
        self.replace(range, "")
    }

    /// Deletes the selection or the following extended grapheme cluster.
    ///
    /// # Errors
    /// Returns [`TextEditError::Unfocused`] for an inactive field.
    pub fn delete_forward(&mut self) -> Result<(), TextEditError> {
        let mut range = self.selection().range();
        if range.is_empty() {
            range.end = next(&self.stops, range.end);
        }
        self.replace(range, "")
    }

    /// Restores the previous text and directional selection. A preview is cancelled first.
    pub fn undo(&mut self) -> bool {
        if !self.is_focused() {
            return false;
        }
        if self.preedit.take().is_some() {
            return true;
        }
        let Some(old) = self.undo.pop_back() else {
            return false;
        };
        self.redo.push(mem::replace(&mut self.value, old));
        self.stops = grapheme_stops(self.text());
        self.preferred_x = None;
        true
    }

    /// Reapplies a previously undone edit while focused.
    pub fn redo(&mut self) -> bool {
        if !self.is_focused() || self.preedit.is_some() {
            return false;
        }
        let Some(new) = self.redo.pop() else {
            return false;
        };
        self.undo.push_back(mem::replace(&mut self.value, new));
        self.stops = grapheme_stops(self.text());
        self.preferred_x = None;
        true
    }

    fn require_focus(&self) -> Result<(), TextEditError> {
        self.is_focused()
            .then_some(())
            .ok_or(TextEditError::Unfocused)
    }

    fn replaced(&self, range: Range<usize>, text: &str) -> Result<String, TextEditError> {
        let retained = self.text().len() - range.len();
        if text.len() > self.limits.max_bytes - retained {
            return Err(TextEditError::TooManyBytes);
        }
        let mut result = String::with_capacity(retained + text.len());
        result.push_str(&self.text()[..range.start]);
        result.push_str(text);
        result.push_str(&self.text()[range.end..]);
        validate(&result, self.limits)?;
        Ok(result)
    }

    fn replace(&mut self, range: Range<usize>, text: &str) -> Result<(), TextEditError> {
        self.require_focus()?;
        let input = normalize(text, self.limits.max_bytes)?;
        let text = self.replaced(range.clone(), &input)?;
        // An insertion or deletion can join the two neighbouring graphemes.
        self.stops = grapheme_stops(&text);
        let head = ceil_boundary(&self.stops, range.start + input.len());
        let selection = TextSelection::caret(head, TextAffinity::Before);
        self.preedit = None;
        self.preferred_x = None;
        if text == self.text() {
            self.value.selection = selection;
            return Ok(());
        }
        let old = mem::replace(
            &mut self.value,
            Value {
                text: text.into(),
                selection,
            },
        );
        self.edited_since_focus = true;
        self.redo.clear();
        if self.limits.max_history > 0 {
            if self.undo.len() == self.limits.max_history {
                self.undo.pop_front();
            }
            self.undo.push_back(old);
        }
        Ok(())
    }
}

fn normalize(input: &str, max_bytes: usize) -> Result<Cow<'_, str>, TextEditError> {
    if input.len() > max_bytes {
        return Err(TextEditError::TooManyBytes);
    }
    if !input.contains('\r') {
        return Ok(Cow::Borrowed(input));
    }
    let mut text = String::with_capacity(input.len());
    for (range, ending) in LineIter::new(input) {
        text.push_str(&input[range]);
        if ending != LineEnding::None {
            text.push('\n');
        }
    }
    Ok(Cow::Owned(text))
}

fn validate(text: &str, limits: TextEditLimits) -> Result<(), TextEditError> {
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
    {
        return Err(TextEditError::ControlCharacter);
    }
    if text.matches('\n').count() >= limits.max_lines {
        return Err(TextEditError::TooManyLines);
    }
    Ok(())
}

fn grapheme_stops(text: &str) -> Arc<[usize]> {
    text.grapheme_indices(true)
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect()
}

fn ceil_boundary(stops: &[usize], index: usize) -> usize {
    stops[stops.partition_point(|&i| i < index)]
}

fn previous(stops: &[usize], index: usize) -> usize {
    stops[stops.partition_point(|&i| i < index).saturating_sub(1)]
}

fn next(stops: &[usize], index: usize) -> usize {
    stops
        .get(stops.partition_point(|&i| i <= index))
        .copied()
        .unwrap_or(index)
}
