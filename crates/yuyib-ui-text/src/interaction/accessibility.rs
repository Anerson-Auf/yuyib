//! Editable fields for AccessKit consumers. Each editor owns its text.
//!
//! Build a [`TextSnapshot`] on the UI thread after focus, layout, scroll or text
//! changes. Resolve an action against the snapshot that produced it. A snapshot
//! keeps the display string and grapheme stops, never the undo history.
//! See `native-text-layout.md` for host wiring and the Windows example.

use std::{error::Error, fmt, ops::Range, sync::Arc};

pub use accesskit;
use accesskit::{
    Action, ActionData, ActionRequest, Node, NodeId, Rect, Role, TextPosition, TreeId, TreeInfo,
    TreeUpdate,
};

use super::{TextAffinity, TextLayout};
use crate::{TextEditError, TextEditor, TextSelection};

mod runs;
mod window;
pub use window::{FieldIdentity, MAX_WINDOW_CONTROLS, MAX_WINDOW_FIELDS, WindowSnapshot};
#[cfg(test)]
mod tests;
#[cfg(all(windows, feature = "windows-accessibility"))]
pub mod windows;

const ROOT: NodeId = NodeId(1);
/// Stable identifier of the editable node in this single-field tree.
pub const FIELD: NodeId = NodeId(2);
#[cfg(test)]
const FIRST_RUN: u64 = FIELD.0 + 1;

/// Reasons why a field cannot be exposed or an external request cannot be applied.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AccessError {
    /// The label is empty or contains an embedded NUL.
    InvalidLabel,
    /// The clip or scale cannot represent finite physical coordinates.
    InvalidGeometry,
    /// The supplied layout does not describe the current display value.
    InvalidLayout,
    /// AccessKit encodes each grapheme's UTF-8 length in one byte.
    GraphemeTooLong,
    /// The editor or window changed after the request was generated.
    StaleSnapshot,
    /// The request addresses a different tree or control.
    WrongTarget,
    /// The action or its payload is not supported by this target.
    UnsupportedAction,
    /// An offset splits a grapheme or lies outside the specified text run.
    InvalidPosition,
    /// The IME owns the selection until commit, cancellation or blur.
    Composing,
    /// The text model rejected the operation.
    Edit(TextEditError),
}

impl fmt::Display for AccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidLabel => "an accessible element needs a nonempty label without NUL",
            Self::InvalidGeometry => "invalid accessibility clip or pixel scale",
            Self::InvalidLayout => "layout does not match the edited text",
            Self::GraphemeTooLong => "a grapheme exceeds the 255-byte AccessKit limit",
            Self::StaleSnapshot => "the accessibility snapshot is stale",
            Self::WrongTarget => "invalid accessibility target",
            Self::UnsupportedAction => "invalid accessibility action or payload",
            Self::InvalidPosition => "invalid text run or grapheme boundary",
            Self::Composing => "the IME is composing text",
            Self::Edit(error) => return error.fmt(f),
        })
    }
}

impl Error for AccessError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Edit(error) => Some(error),
            _ => None,
        }
    }
}

/// Immutable display state for one control. Geometry is clipped and expressed
/// in physical client pixels. UTF-16 indices refer to the displayed LF text.
pub struct TextSnapshot {
    tree: TreeUpdate,
    stops: Arc<[usize]>,
    runs: Vec<Range<usize>>,
    selection: Option<TextSelection>,
    marked: Option<Range<usize>>,
    caret: Option<Rect>,
    highlight: Vec<Rect>,
    max_bytes: usize,
    input_epoch: u64,
}

impl TextEditor {
    /// Checks the current display value against AccessKit's one-byte
    /// UTF-8 length for each grapheme, without reshaping or building a tree.
    ///
    /// # Errors
    /// Returns [`AccessError::GraphemeTooLong`] if a cluster exceeds 255 bytes.
    pub fn check_accessible_graphemes(&self) -> Result<(), AccessError> {
        if self
            .display_stops()
            .windows(2)
            .any(|w| w[1] - w[0] > usize::from(u8::MAX))
        {
            return Err(AccessError::GraphemeTooLong);
        }
        Ok(())
    }

    /// Exposes a measured [`Self::display_text`] as one editable AccessKit tree.
    ///
    /// Pass a layout produced by [`Self::layout_at`] from a fresh measurement of
    /// the displayed text. A stale measurement of equal byte length cannot be
    /// distinguished from the current one. The clip and layout use the same
    /// coordinates. `scale` converts them to physical client pixels.
    /// Use `1.0` for a layout already measured in physical pixels.
    ///
    /// # Errors
    /// Rejects invalid labels, non-finite geometry, a mismatched measurement
    /// and graphemes too long to represent without splitting.
    pub fn access_snapshot(
        &self,
        label: &str,
        layout: TextLayout<'_>,
        clip: Rect,
        scale: f64,
    ) -> Result<TextSnapshot, AccessError> {
        self.build_snapshot(label, layout, clip, scale, None)
    }

    fn build_snapshot(
        &self,
        label: &str,
        layout: TextLayout<'_>,
        clip: Rect,
        scale: f64,
        identity: Option<FieldIdentity<'_>>,
    ) -> Result<TextSnapshot, AccessError> {
        if label.trim().is_empty() || label.contains('\0') {
            return Err(AccessError::InvalidLabel);
        }
        let stops = self.display_stops();
        if layout.text.source_len != self.display_text().len()
            || !layout
                .editing
                .is_some_and(|s| std::ptr::eq(s, stops.as_ref()))
        {
            return Err(AccessError::InvalidLayout);
        }
        let geometry = runs::Geometry::new(clip, scale)?;
        let text = self.display_text();
        let selection = self.display_selection();
        let mut field = Node::new(if self.limits().max_lines == 1 {
            Role::TextInput
        } else {
            Role::MultilineTextInput
        });
        field.set_label(label);
        field.set_value(text);
        field.set_bounds(geometry.clip);
        field.set_clips_children();
        field.add_action(Action::Focus);
        if self.is_focused() {
            field.add_action(Action::Blur);
        }
        if self.marked_range().is_some() {
            field.set_read_only();
        } else if self.is_focused() {
            field.add_action(Action::SetValue);
            field.add_action(Action::SetTextSelection);
            field.add_action(Action::ReplaceSelectedText);
        }
        let id = match identity {
            Some(identity) => identity.identify(&mut field, self.is_focused(), stops.len())?,
            None => FIELD,
        };
        let mut root = Node::new(Role::Window);
        root.set_children([id]);
        let mut nodes = vec![(ROOT, root), (id, field)];
        let runs = geometry.append_runs(text, stops, layout, &mut nodes)?;
        let focus = if self.is_focused() { id } else { ROOT };
        let mut snapshot = TextSnapshot {
            tree: TreeUpdate {
                nodes,
                tree: Some(TreeInfo::new(ROOT)),
                tree_id: TreeId::ROOT,
                focus,
            },
            stops: Arc::clone(stops),
            runs,
            selection,
            marked: self.marked_range(),
            caret: None,
            highlight: Vec::new(),
            max_bytes: self.limits().max_bytes,
            input_epoch: self.input_epoch,
        };
        if let Some(selected) = selection {
            let positions = snapshot.positions(selected)?;
            snapshot.tree.nodes[1].1.set_text_selection(positions);
            snapshot.caret = geometry.caret(layout, selected)?;
            snapshot.highlight = geometry.highlight(layout, selected.range())?;
        }
        Ok(snapshot)
    }
}

impl TextSnapshot {
    /// The editable node, distinct from its window root and text runs.
    #[must_use]
    pub fn field_node(&self) -> NodeId {
        self.tree.nodes[1].0
    }

    /// The full tree for activation or a subsequent update.
    #[must_use]
    pub const fn tree(&self) -> &TreeUpdate {
        &self.tree
    }

    /// The value visible to assistive technology, including any IME preview.
    #[must_use]
    pub fn text(&self) -> &str {
        self.tree.nodes[1].1.value().expect("field value")
    }

    /// Maximum bytes accepted in a single replacement before text validation.
    #[must_use]
    pub const fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    /// The visible caret, unless clipped, unfocused or hidden by the IME.
    #[must_use]
    pub const fn caret(&self) -> Option<Rect> {
        self.caret
    }

    /// Clipped selection rectangles. A bidirectional line may yield several.
    #[must_use]
    pub fn selection_rects(&self) -> &[Rect] {
        &self.highlight
    }

    /// Directional anchor and active end in UTF-16 code units.
    #[must_use]
    pub fn selection_utf16(&self) -> Option<(usize, usize)> {
        self.selection
            .map(|s| (self.utf16(s.anchor), self.utf16(s.head)))
    }

    /// The provisional text span in UTF-16 code units, even with a hidden cursor.
    #[must_use]
    pub fn composition_utf16(&self) -> Option<Range<usize>> {
        self.marked
            .as_ref()
            .map(|r| self.utf16(r.start)..self.utf16(r.end))
    }

    fn utf16(&self, byte: usize) -> usize {
        self.text()[..byte].encode_utf16().count()
    }

    fn byte(&self, offset: usize) -> Result<usize, AccessError> {
        let mut remaining = offset;
        for (byte, ch) in self.text().char_indices() {
            if remaining == 0 {
                return Ok(byte);
            }
            remaining = remaining
                .checked_sub(ch.len_utf16())
                .ok_or(AccessError::InvalidPosition)?;
        }
        (remaining == 0)
            .then_some(self.text().len())
            .ok_or(AccessError::InvalidPosition)
    }

    fn position(&self, byte: usize, affinity: TextAffinity) -> Result<TextPosition, AccessError> {
        let i = self
            .stops
            .binary_search(&byte)
            .map_err(|_| AccessError::InvalidPosition)?;
        let mut run = self.runs.partition_point(|r| r.start <= i) - 1;
        if affinity.before()
            && run > 0
            && self.runs[run].start == i
            && !self.text()[..byte].ends_with('\n')
        {
            run -= 1;
        }
        Ok(TextPosition {
            node: NodeId(self.field_node().0 + 1 + run as u64),
            character_index: i - self.runs[run].start,
        })
    }

    fn positions(&self, s: TextSelection) -> Result<accesskit::TextSelection, AccessError> {
        let focus = self.position(s.head, s.affinity)?;
        let anchor = if s.head == s.anchor {
            focus
        } else {
            self.position(s.anchor, TextAffinity::from_before(s.anchor > s.head))?
        };
        Ok(accesskit::TextSelection { anchor, focus })
    }

    fn resolve(&self, p: TextPosition) -> Result<usize, AccessError> {
        let run = p
            .node
            .0
            .checked_sub(self.field_node().0 + 1)
            .and_then(|i| usize::try_from(i).ok())
            .and_then(|i| self.runs.get(i))
            .ok_or(AccessError::InvalidPosition)?;
        if p.character_index > run.len() {
            return Err(AccessError::InvalidPosition);
        }
        Ok(self.stops[run.start + p.character_index])
    }

    /// Converts Windows UTF-16 endpoints to a directional AccessKit request.
    ///
    /// # Errors
    /// Rejects positions outside the display value or inside a surrogate pair
    /// or extended grapheme cluster. No offset is silently rounded.
    pub fn select_utf16(
        &self,
        anchor: usize,
        head: usize,
        affinity: TextAffinity,
    ) -> Result<ActionRequest, AccessError> {
        let selection = self.positions(TextSelection {
            anchor: self.byte(anchor)?,
            head: self.byte(head)?,
            affinity,
        })?;
        Ok(ActionRequest {
            action: Action::SetTextSelection,
            target_tree: TreeId::ROOT,
            target_node: self.field_node(),
            data: Some(ActionData::SetTextSelection(selection)),
        })
    }

    /// Applies a request to the focused model on its owning thread.
    /// After success, measure the new display value and publish a fresh snapshot.
    ///
    /// # Errors
    /// Rejects stale snapshots, invalid targets, offsets and payloads, and edits
    /// during composition. Blur cancels only the uncommitted preview.
    pub fn apply(
        &self,
        editor: &mut TextEditor,
        request: &ActionRequest,
    ) -> Result<(), AccessError> {
        *editor = self.prepare(editor, request)?;
        Ok(())
    }

    /// Stages an action for a host that must check reflow or rendering limits
    /// before replacing the current editor. Unchanged history buffers are shared.
    ///
    /// # Errors
    /// Checks the same constraints as [`Self::apply`]. Invalid edits leave the
    /// source value and history intact.
    pub fn prepare(
        &self,
        editor: &TextEditor,
        request: &ActionRequest,
    ) -> Result<TextEditor, AccessError> {
        if request.target_tree != TreeId::ROOT || request.target_node != self.field_node() {
            return Err(AccessError::WrongTarget);
        }
        if self.tree.nodes[1].1.is_disabled() {
            return Err(AccessError::Edit(TextEditError::Unfocused));
        }
        if !Arc::ptr_eq(&self.stops, editor.display_stops())
            || self.input_epoch != editor.input_epoch
            || self.selection != editor.display_selection()
            || (self.tree.focus == self.field_node()) != editor.is_focused()
        {
            return Err(AccessError::StaleSnapshot);
        }
        let mut editor = editor.clone();
        match (request.action, &request.data) {
            (Action::Focus, None) => editor.set_focused(true),
            (Action::Blur, None) => editor.set_focused(false),
            _ if self.marked.is_some() => return Err(AccessError::Composing),
            (Action::SetTextSelection, Some(ActionData::SetTextSelection(s))) => {
                editor
                    .select(TextSelection {
                        anchor: self.resolve(s.anchor)?,
                        head: self.resolve(s.focus)?,
                        affinity: TextAffinity::from_before(s.focus.character_index != 0),
                    })
                    .map_err(AccessError::Edit)?;
            }
            (Action::ReplaceSelectedText, Some(ActionData::Value(text))) => {
                editor.replace_selection(text).map_err(AccessError::Edit)?;
            }
            (Action::SetValue, Some(ActionData::Value(text))) => {
                editor.replace_all(text).map_err(AccessError::Edit)?;
            }
            _ => return Err(AccessError::UnsupportedAction),
        }
        editor.check_accessible_graphemes()?;
        Ok(editor)
    }
}
