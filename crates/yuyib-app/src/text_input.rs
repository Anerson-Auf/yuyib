//! Optional Winit bridge for native text fields, in physical client pixels.

use std::{mem, sync::Arc};

use yuyib_input::{KeyStroke, TextKeyFilter};
use yuyib_platform::winit::{
    event::{ElementState, Ime, MouseButton, WindowEvent},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
};
use yuyib_ui::{Point, Rect, Size, UiTokens};
use yuyib_ui_render::UiRenderer;
use yuyib_ui_text::{
    ShapedText, TextCaret, TextEditError, TextEditor, TextEngine, TextError, TextLayout,
    TextLayoutOptions, TextMovement, TextWrap,
    clipboard::{ClipboardAction, ClipboardError, TextClipboard},
};
use yuyib_ui_text_render::TextDrawList;

use super::{ApplicationUiText, NativeUiTextConfig, NativeUiTextInitError, to_f32, to_f32_i32};

mod accessibility;
mod clipboard;
mod host;
pub use host::NativeTextOverlay;
#[cfg(all(windows, feature = "windows-accessibility"))]
pub use host::{NativeTextGroup, TextFieldState, TextGroupError};
mod paint;
#[cfg(all(test, windows))]
mod tests;

/// Result of routing a Winit event to a [`NativeTextInput`].
#[derive(Debug)]
pub enum TextInputResponse {
    /// The field did not consume the event.
    Ignored,
    /// The value, selection, focus or preview may have changed.
    Updated,
    /// Copy exported the selection without editing it. Cut and paste return `Updated`.
    Copied,
    /// The transfer failed before the field changed.
    ClipboardRejected(ClipboardError),
    /// The user accepted the value with Enter (single line) or Ctrl+Enter.
    Submitted,
    /// Escape restored the value from the start of the editing session.
    Cancelled,
    /// Focus left the field, retaining committed edits.
    Blurred,
    /// The model refused the edit without changing the displayed value.
    Rejected(TextEditError),
    /// The candidate could not be measured within the configured layout budgets.
    LayoutRejected(TextError),
}

/// An editable field using one measurement for hit testing, selection and paint.
///
/// [`crate::Application::run_with_text_input`] wires up focus, IME placement
/// and drawing. Lower-level hosts may route events and draw the field directly.
/// All bounds, pointer coordinates and font metrics use physical client pixels.
/// Copy, cut and paste require an explicit [`Self::set_clipboard`] adapter.
pub struct NativeTextInput {
    editor: TextEditor,
    text: ApplicationUiText,
    shaped: ShapedText,
    glyphs: Option<([f32; 2], TextDrawList)>,
    bounds: Rect,
    tokens: UiTokens,
    scroll: [f32; 2],
    pointer: Option<Point>,
    dragging: bool,
    window_focused: bool,
    modifiers: ModifiersState,
    keys: TextKeyFilter,
    clipboard: Option<Arc<dyn TextClipboard>>,
    export_allowed: bool,
    transfer_key: Option<KeyCode>,
    #[cfg(all(windows, feature = "windows-accessibility"))]
    access_check: Option<Result<(), yuyib_ui_text::accessibility::AccessError>>,
    ime_requested: bool,
    ime_enabled: bool,
    reset_ime: bool,
    rectangles: Option<UiRenderer>,
}

const CARET_WIDTH: u32 = 2;

fn inset(rect: Rect, padding: u32) -> Rect {
    let offset = i32::try_from(padding).unwrap_or(i32::MAX);
    let total = padding.saturating_mul(2);
    Rect {
        origin: Point::new(
            rect.origin.x.saturating_add(offset),
            rect.origin.y.saturating_add(offset),
        ),
        size: Size::new(
            rect.size.width.saturating_sub(total),
            rect.size.height.saturating_sub(total),
        ),
    }
}

fn measure(
    engine: &mut TextEngine,
    editor: &TextEditor,
    content: Rect,
    font_size: f32,
    line_height: f32,
    reflow: bool,
) -> Result<ShapedText, TextError> {
    let multiline = editor.limits().max_lines > 1;
    let width = content.size.width.saturating_sub(CARET_WIDTH).max(1);
    let options = TextLayoutOptions {
        font_size,
        line_height,
        max_width: multiline.then(|| to_f32(width)),
        wrap: if multiline {
            TextWrap::Glyph
        } else {
            TextWrap::None
        },
        ..Default::default()
    };
    // Both blur and Escape must remain possible after a resize. A short
    // preview can fit a width at which the committed text would be rejected.
    if reflow {
        if editor.text() != editor.display_text() {
            engine.shape(editor.text(), options)?;
        }
        if let Some(original) = editor.original_text()
            && original != editor.text()
            && original != editor.display_text()
        {
            engine.shape(original, options)?;
        }
    }
    engine.shape(editor.display_text(), options)
}

impl NativeTextInput {
    /// Prepares the explicit font, atlas and initial measurement before drawing.
    ///
    /// # Errors
    /// Returns the font, rasterizer or initial measurement error.
    pub fn new(
        editor: TextEditor,
        config: NativeUiTextConfig,
        bounds: Rect,
    ) -> Result<Self, NativeUiTextInitError> {
        let tokens = UiTokens::default();
        let mut text = ApplicationUiText::new(config)?;
        let shaped = measure(
            &mut text.engine,
            &editor,
            inset(bounds, tokens.spacing.medium),
            text.config.font_size,
            text.config.line_height,
            true,
        )
        .map_err(NativeUiTextInitError::Shape)?;
        let mut input = Self {
            editor,
            text,
            shaped,
            glyphs: None,
            bounds,
            tokens,
            scroll: [0.0; 2],
            pointer: None,
            dragging: false,
            window_focused: true,
            modifiers: ModifiersState::empty(),
            keys: TextKeyFilter::default(),
            clipboard: None,
            export_allowed: true,
            transfer_key: None,
            #[cfg(all(windows, feature = "windows-accessibility"))]
            access_check: None,
            ime_requested: false,
            ime_enabled: false,
            reset_ime: false,
            rectangles: None,
        };
        input.reveal_caret();
        Ok(input)
    }

    /// The current committed and composing text, selection and focus.
    #[must_use]
    pub const fn editor(&self) -> &TextEditor {
        &self.editor
    }

    /// Reflows an existing field. Failed measurements retain the previous bounds.
    ///
    /// # Errors
    /// Returns a shaping error when the new width exceeds the visual line budget.
    pub fn set_bounds(&mut self, bounds: Rect) -> Result<(), TextError> {
        if bounds.size.width != self.bounds.size.width {
            return self.reflow(
                self.text.config.font_size,
                self.text.config.line_height,
                bounds,
            );
        }
        if bounds != self.bounds {
            self.bounds = bounds;
            self.reveal_caret();
        }
        Ok(())
    }

    /// Updates font metrics and bounds together, in physical client pixels.
    ///
    /// Use this when the window changes scale. The editing session, selection,
    /// undo/redo history, IME preview and clipboard adapter are preserved.
    /// Existing scroll offsets are adjusted only to fit the new layout and
    /// keep the caret or IME anchor in view. Identical inputs are a no-op.
    ///
    /// # Errors
    /// Returns a shaping error for invalid metrics or if the displayed,
    /// committed or original text exceeds the layout limits. On error the
    /// previous metrics, bounds and layout remain in effect.
    pub fn set_metrics_and_bounds(
        &mut self,
        font_size: f32,
        line_height: f32,
        bounds: Rect,
    ) -> Result<(), TextError> {
        let config = &self.text.config;
        if font_size.to_bits() == config.font_size.to_bits()
            && line_height.to_bits() == config.line_height.to_bits()
        {
            return self.set_bounds(bounds);
        }
        self.reflow(font_size, line_height, bounds)
    }

    fn reflow(&mut self, font_size: f32, line_height: f32, bounds: Rect) -> Result<(), TextError> {
        let shaped = measure(
            &mut self.text.engine,
            &self.editor,
            inset(bounds, self.tokens.spacing.medium),
            font_size,
            line_height,
            true,
        )?;
        self.text.config.font_size = font_size;
        self.text.config.line_height = line_height;
        self.shaped = shaped;
        self.glyphs = None;
        self.bounds = bounds;
        self.reveal_caret();
        Ok(())
    }

    fn content(&self) -> Rect {
        inset(self.bounds, self.tokens.spacing.medium)
    }

    fn origin(&self) -> [f32; 2] {
        let p = self.content().origin;
        [
            to_f32_i32(p.x) - self.scroll[0],
            to_f32_i32(p.y) - self.scroll[1],
        ]
    }

    fn layout(&self) -> TextLayout<'_> {
        let [x, y] = self.origin();
        self.editor
            .layout_at(&self.shaped, x, y)
            .expect("finite text origin")
    }

    /// Returns the visible caret, including padding and scroll offsets.
    #[must_use]
    pub fn caret(&self) -> Option<TextCaret> {
        let selection = self.editor.display_selection()?;
        self.layout().caret(selection.head, selection.affinity)
    }

    fn scroll_target(&self) -> Option<TextCaret> {
        let selection = self
            .editor
            .ime_anchor()
            .unwrap_or_else(|| self.editor.selection());
        self.layout().caret(selection.head, selection.affinity)
    }

    fn reveal_caret(&mut self) {
        let Some(caret) = self.scroll_target() else {
            return;
        };
        let content = self.content();
        let width = to_f32(content.size.width.saturating_sub(CARET_WIDTH));
        let height = (to_f32(content.size.height) - caret.height).max(0.0);
        let x = caret.x - to_f32_i32(content.origin.x);
        let y = caret.top - to_f32_i32(content.origin.y);
        let metrics = self.shaped.metrics();
        self.scroll[0] =
            (self.scroll[0] + x - x.clamp(0.0, width)).clamp(0.0, (metrics.width - width).max(0.0));
        self.scroll[1] = (self.scroll[1] + y - y.clamp(0.0, height))
            .clamp(0.0, (metrics.height - to_f32(content.size.height)).max(0.0));
    }

    // Stage edits against shared immutable history. A rejected wrap cannot
    // leave the caret indexing a different string from the one on screen.
    fn apply(
        &mut self,
        change: impl FnOnce(&mut TextEditor) -> Result<(), TextEditError>,
    ) -> TextInputResponse {
        let mut next = self.editor.clone();
        if let Err(error) = change(&mut next) {
            return TextInputResponse::Rejected(error);
        }
        self.commit(next)
    }

    fn commit(&mut self, next: TextEditor) -> TextInputResponse {
        self.commit_after(next, |_| Ok(()))
    }

    // Measure and validate the entire edit before a cut publishes the selection.
    // After publication only infallible state changes remain.
    fn commit_after(
        &mut self,
        next: TextEditor,
        publish: impl FnOnce(&Self) -> Result<(), ClipboardError>,
    ) -> TextInputResponse {
        let shaped = if next.display_text() == self.editor.display_text() {
            None
        } else {
            #[cfg(all(windows, feature = "windows-accessibility"))]
            if let Some(check) = &mut self.access_check {
                *check = next.check_accessible_graphemes();
                if check.is_err() {
                    return TextInputResponse::Ignored;
                }
            }
            let content = self.content();
            match measure(
                &mut self.text.engine,
                &next,
                content,
                self.text.config.font_size,
                self.text.config.line_height,
                false,
            ) {
                Ok(shaped) => Some(shaped),
                Err(error) => return TextInputResponse::LayoutRejected(error),
            }
        };
        if let Err(error) = publish(self) {
            return TextInputResponse::ClipboardRejected(error);
        }
        if let Some(shaped) = shaped {
            self.shaped = shaped;
            self.glyphs = None;
        }
        self.editor = next;
        self.reveal_caret();
        TextInputResponse::Updated
    }

    /// Commits supplied text, including IME output. An empty string deletes
    /// the selection. For clipboard requests use [`Self::clipboard_action`]
    /// so empty input and an active composition leave the field alone.
    pub fn replace_selection(&mut self, text: &str) -> TextInputResponse {
        self.apply(|editor| editor.replace_selection(text))
    }

    /// Grants or releases text focus. Focus loss discards uncommitted IME text.
    pub fn set_focused(&mut self, focused: bool) -> TextInputResponse {
        if !focused {
            self.dragging = false;
            self.ime_enabled = false;
        }
        if self.editor.is_focused() == focused || !self.window_focused && focused {
            return TextInputResponse::Ignored;
        }
        self.keys.reset();
        let result = self.apply(|editor| {
            editor.set_focused(focused);
            Ok(())
        });
        if !focused && matches!(result, TextInputResponse::Updated) {
            TextInputResponse::Blurred
        } else {
            result
        }
    }

    fn select_pointer(&mut self, point: Point, extend: bool) -> TextInputResponse {
        let Some(hit) = self
            .layout()
            .hit_test(to_f32_i32(point.x), to_f32_i32(point.y))
        else {
            return TextInputResponse::Ignored;
        };
        if let Err(error) = self.editor.select_to(hit.caret, extend) {
            return TextInputResponse::Rejected(error);
        }
        self.reveal_caret();
        TextInputResponse::Updated
    }

    fn press(&mut self) -> TextInputResponse {
        let Some(point) = self.pointer else {
            return TextInputResponse::Ignored;
        };
        if !self.bounds.contains(point) {
            return self.set_focused(false);
        }
        if self.editor.marked_range().is_some() {
            let response = self.interrupt_preedit();
            if !matches!(response, TextInputResponse::Updated) {
                return response;
            }
        }
        self.set_focused(true);
        self.dragging = true;
        self.select_pointer(point, self.modifiers.shift_key())
    }

    /// Routes input synchronously. Synthetic presses, key releases and text
    /// outside the focused field never insert characters.
    pub fn handle_window_event(&mut self, event: &WindowEvent) -> TextInputResponse {
        use TextInputResponse::Ignored;
        if let Some(key) = KeyStroke::from_window_event(event) {
            return self.route_stroke(key).0;
        }
        match event {
            WindowEvent::Focused(focused) => {
                self.keys.reset();
                self.window_focused = *focused;
                if !focused {
                    self.pointer = None;
                    self.modifiers = ModifiersState::empty();
                    return self.set_focused(false);
                }
            }
            _ if !self.window_focused => {}
            WindowEvent::ModifiersChanged(mods) => self.modifiers = mods.state(),
            WindowEvent::CursorMoved { position, .. } => {
                if !position.x.is_finite() || !position.y.is_finite() {
                    self.pointer = None;
                    return Ignored;
                }
                let point = Point::new(position.x.floor() as i32, position.y.floor() as i32);
                self.pointer = Some(point);
                if self.dragging {
                    return self.select_pointer(point, true);
                }
            }
            WindowEvent::CursorLeft { .. } => self.pointer = None,
            WindowEvent::MouseInput {
                button: MouseButton::Left,
                state,
                ..
            } => {
                if state.is_pressed() {
                    return self.press();
                }
                if mem::take(&mut self.dragging) {
                    return TextInputResponse::Updated;
                }
            }
            WindowEvent::Ime(ime) if self.editor.is_focused() => {
                self.keys.reset();
                match ime {
                    Ime::Enabled => self.ime_enabled = true,
                    Ime::Disabled => {
                        self.ime_enabled = false;
                        return self.cancel_preedit();
                    }
                    Ime::Preedit(text, cursor) if self.ime_enabled => {
                        self.dragging = false;
                        return self.apply(|editor| editor.set_preedit(text, *cursor));
                    }
                    Ime::Commit(text) if self.ime_enabled => {
                        if text.is_empty() {
                            return self.cancel_preedit();
                        }
                        return self.replace_selection(text);
                    }
                    _ => {}
                }
            }
            _ => {}
        }
        Ignored
    }

    fn cancel_preedit(&mut self) -> TextInputResponse {
        if self.editor.marked_range().is_none() {
            return TextInputResponse::Ignored;
        }
        self.apply(|editor| {
            editor.cancel_preedit();
            Ok(())
        })
    }

    fn interrupt_preedit(&mut self) -> TextInputResponse {
        self.ime_enabled = false;
        self.reset_ime = true;
        self.cancel_preedit()
    }

    /// Routes a single non-repeating key transition. Shortcuts use physical
    /// keys so Ctrl+Z works with a Cyrillic layout. Printable text comes from
    /// `KeyEvent::text`, including dead-key results and `AltGr`. Use
    /// [`Self::handle_window_event`] for Winit repeat and synthetic flags.
    pub fn handle_key(
        &mut self,
        key: PhysicalKey,
        state: ElementState,
        text: Option<&str>,
    ) -> TextInputResponse {
        self.route_stroke(KeyStroke {
            key,
            state,
            text,
            repeat: false,
            synthetic: false,
        })
        .0
    }

    fn handle_filtered_stroke(&mut self, stroke: KeyStroke<'_>) -> TextInputResponse {
        use KeyCode::{Backspace, Delete, Enter, Escape, KeyA, KeyY, KeyZ, NumpadEnter, Tab};
        use TextInputResponse::{Cancelled, Ignored, Rejected, Submitted, Updated};
        if !self.window_focused || !stroke.state.is_pressed() || stroke.synthetic {
            return Ignored;
        }
        let code = match stroke.key {
            PhysicalKey::Code(code) => Some(code),
            PhysicalKey::Unidentified(_) => None,
        };
        let action = clipboard::shortcut(code, self.modifiers);
        // Shift+Delete is a plain key to the shared repeat filter. Releasing
        // Shift while holding Delete must not delete the next grapheme.
        if stroke.repeat && (action.is_some() || code.is_some() && self.transfer_key == code) {
            return Ignored;
        }
        if action.is_some() || self.transfer_key == code {
            self.transfer_key = action.and(code);
        }
        let shift = self.modifiers.shift_key();
        let alt = self.modifiers.alt_key();
        let shortcut = !alt && (self.modifiers.control_key() || self.modifiers.super_key());
        if self.editor.marked_range().is_some() {
            if code == Some(Escape) {
                return self.interrupt_preedit();
            }
            return Ignored;
        }
        if code == Some(Tab) && !shortcut && !alt {
            return self.set_focused(!self.editor.is_focused());
        }
        if !self.editor.is_focused() {
            return Ignored;
        }
        if let Some(action) = action {
            return self.clipboard_action(action);
        }
        if let Some(movement) = movement(code, shortcut) {
            return match self.editor.move_cursor(movement, shift, &self.shaped) {
                Ok(()) => {
                    self.reveal_caret();
                    Updated
                }
                Err(error) => Rejected(error),
            };
        }
        match code {
            Some(Escape) => {
                let response = self.apply(|editor| {
                    editor.cancel_edit();
                    Ok(())
                });
                if !matches!(response, Updated) {
                    return response;
                }
                self.dragging = false;
                self.ime_enabled = false;
                Cancelled
            }
            Some(Enter | NumpadEnter) if shortcut || self.editor.limits().max_lines == 1 => {
                self.set_focused(false);
                Submitted
            }
            Some(Enter | NumpadEnter) => self.replace_selection("\n"),
            Some(Backspace) => self.apply(TextEditor::backspace),
            Some(Delete) if !shift && !alt && !self.modifiers.super_key() => {
                self.apply(TextEditor::delete_forward)
            }
            Some(KeyA) if shortcut => self.apply(TextEditor::select_all),
            Some(KeyZ) if shortcut && !shift => self.apply(|editor| {
                editor.undo();
                Ok(())
            }),
            Some(KeyY | KeyZ) if shortcut => self.apply(|editor| {
                editor.redo();
                Ok(())
            }),
            _ if shortcut || alt && !self.modifiers.control_key() => Ignored,
            _ => match stroke.text {
                Some(input) if !input.is_empty() && !input.chars().any(char::is_control) => {
                    self.replace_selection(input)
                }
                _ => Ignored,
            },
        }
    }
}

fn movement(code: Option<KeyCode>, shortcut: bool) -> Option<TextMovement> {
    use KeyCode::*;
    Some(match code? {
        ArrowLeft if shortcut => TextMovement::PreviousWord,
        ArrowRight if shortcut => TextMovement::NextWord,
        ArrowLeft => TextMovement::Left,
        ArrowRight => TextMovement::Right,
        ArrowUp => TextMovement::Up,
        ArrowDown => TextMovement::Down,
        Home if shortcut => TextMovement::StartOfText,
        End if shortcut => TextMovement::EndOfText,
        Home => TextMovement::Home,
        End => TextMovement::End,
        _ => return None,
    })
}
