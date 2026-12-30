//! One synchronous keyboard path for retained UI, editable text and actions.

use winit::{
    event::{ElementState, WindowEvent},
    keyboard::{KeyCode, ModifiersState, PhysicalKey},
};
use yuyib_ui::{
    UiError,
    components::{Navigation, View, ViewState},
    handle_keyboard_input,
};

use super::WinitProfileAdapter;
use crate::WinitUiAdapter;

/// Public Winit key data for hosts that already decoded a window event.
/// The borrowed text is for editing only. Bindings use the physical key.
#[derive(Clone, Copy, Debug)]
pub struct KeyStroke<'a> {
    /// Physical position, possibly unidentified for text-only input.
    pub key: PhysicalKey,
    /// Press or release.
    pub state: ElementState,
    /// Winit's printable text, including dead-key results and AltGr.
    pub text: Option<&'a str>,
    /// Operating system key repeat.
    pub repeat: bool,
    /// A transition synthesized by the window system.
    pub synthetic: bool,
}

impl<'a> KeyStroke<'a> {
    /// Borrows a keyboard transition without copying the event's text.
    #[must_use]
    pub fn from_window_event(event: &'a WindowEvent) -> Option<Self> {
        let WindowEvent::KeyboardInput {
            event,
            is_synthetic,
            ..
        } = event
        else {
            return None;
        };
        Some(Self {
            key: event.physical_key,
            state: event.state,
            text: event.text.as_deref(),
            repeat: event.repeat,
            synthetic: *is_synthetic,
        })
    }
}

/// One editor's repeat state. Shared by the profile router and standalone
/// text hosts. It stores one physical key and never retains typed text.
#[derive(Default)]
pub struct TextKeyFilter {
    held: Option<(PhysicalKey, bool)>,
}

impl TextKeyFilter {
    /// Stop repeating after a focus change, IME notification or profile swap.
    pub fn reset(&mut self) {
        self.held = None;
    }

    /// Deliver one eligible press. Ignore releases, synthetic presses and
    /// repeats from outside this field. Tab, submission, cancellation and
    /// shortcuts are edge-triggered. Ctrl+Alt permits printable AltGr text.
    pub fn route<T: KeyboardTextInput>(
        &mut self,
        key: KeyStroke<'_>,
        modifiers: ModifiersState,
        field: &mut T,
    ) -> Option<T::Response> {
        if !key.state.is_pressed() {
            if self.held.is_some_and(|(held, _)| held == key.key) {
                self.reset();
            }
            return None;
        }
        // Releasing Alt during a shortcut must not turn its repeat into a
        // letter. AltGr may repeat, but only while the same chord is held.
        let altgr = modifiers.control_key() && modifiers.alt_key();
        let plain = !modifiers.control_key() && !modifiers.alt_key();
        let repeatable = !matches!(
            key.key,
            PhysicalKey::Code(
                KeyCode::Tab | KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Escape
            )
        ) && !modifiers.super_key()
            && (plain || altgr);
        let owner = (key.key, altgr);
        if key.synthetic || key.repeat && (!repeatable || self.held != Some(owner)) {
            return None;
        }
        let response = field.text_key(key);
        self.held = (repeatable && field.has_text_focus()).then_some(owner);
        Some(response)
    }
}

/// Bridge to the window's editor. `yuyib-app` implements this for
/// `NativeTextInput` with `ui-text`. Pass `&mut ()` for a view without an editor.
pub trait KeyboardTextInput {
    /// Original editor response, including rejected edits.
    type Response;
    /// Whether the editor owns keyboard focus, including during composition.
    fn has_text_focus(&self) -> bool;
    /// Discard preedit and relinquish focus when a popup takes over.
    fn blur_text(&mut self);
    /// Process one eligible press in the focused field.
    fn text_key(&mut self, key: KeyStroke<'_>) -> Self::Response;
    /// Process an IME, modifier or window focus notification.
    fn text_window_event(&mut self, event: &WindowEvent) -> Self::Response;
}

impl KeyboardTextInput for () {
    type Response = ();
    fn has_text_focus(&self) -> bool {
        false
    }
    fn blur_text(&mut self) {}
    fn text_key(&mut self, _: KeyStroke<'_>) {}
    fn text_window_event(&mut self, _: &WindowEvent) {}
}

/// Disposition of one event. Only [`Self::Other`] goes to another input path.
#[derive(Debug, PartialEq)]
pub enum KeyboardRoute<R> {
    /// Unrelated event, such as a pointer move or resize.
    Other,
    /// Consumed without an action, including unbound keys and blocked repeats.
    Consumed,
    /// A UI interaction or a typed command went through the retained view.
    Ui,
    /// A physical binding changed. Flush semantic values at the frame boundary.
    Profile,
    /// Editor result. Even an ignored or rejected edit owns its key.
    Text(R),
    /// Focus or modifier state was synchronized. Includes the editor response.
    State(R),
}

impl WinitProfileAdapter {
    /// Cancel profile keys on an external focus transfer. For example a
    /// standalone text host can call this on editor focus gain without a
    /// retained view. Mouse, gamepad and modifier state stay intact.
    /// [`Self::emit_frame`] reports any resulting semantic changes.
    pub fn release_keyboard(&mut self) {
        self.keyboard.release_keys();
    }

    /// Call after focus changes outside event routing (pointer, accessibility,
    /// opening or closing a panel). Losing keyboard ownership releases its
    /// bindings at the next [`Self::emit_frame`], preserving other devices.
    pub fn sync_keyboard_focus<V: View>(
        &mut self,
        view: &ViewState<V>,
        field: &mut impl KeyboardTextInput,
    ) {
        let modal = view.open_menu().is_some();
        if modal && field.has_text_focus() {
            field.blur_text();
        }
        if !field.has_text_focus() {
            self.text_keys.reset();
        }
        if modal || field.has_text_focus() || view.active().input().focused().is_some() {
            self.release_keyboard();
        }
    }

    /// Route once, in arrival order, before [`Self::emit_frame`]. Pass the
    /// existing view's shortcut resolver. It may inspect the focused row and
    /// return a typed [`View::Action`] to dispatch. Only [`KeyboardRoute::Other`]
    /// can be forwarded to the pointer path. Do not replay handled events
    /// through [`Self::handle_window_event`] or another keyboard adapter.
    ///
    /// # Errors
    /// Returns the original UI validation or rebuild error. A rejected UI
    /// command never falls through to the profile.
    pub fn route_keyboard_event<V: View, T: KeyboardTextInput>(
        &mut self,
        event: &WindowEvent,
        view: &mut ViewState<V>,
        field: &mut T,
        shortcut: impl FnOnce(&ViewState<V>, KeyCode, ModifiersState) -> Option<V::Action>,
    ) -> Result<KeyboardRoute<T::Response>, UiError> {
        if let Some(key) = KeyStroke::from_window_event(event) {
            return self.route_key(key, view, field, shortcut);
        }
        match event {
            WindowEvent::Focused(_) | WindowEvent::ModifiersChanged(_) => {
                self.handle_window_event(event);
                let response = field.text_window_event(event);
                if matches!(event, WindowEvent::Focused(false)) {
                    view.route::<UiError>(|_, _, input| {
                        input.clear();
                        Ok(Vec::new())
                    })?;
                }
                self.sync_keyboard_focus(view, field);
                Ok(KeyboardRoute::State(response))
            }
            WindowEvent::Ime(_) => {
                self.sync_keyboard_focus(view, field);
                self.text_keys.reset();
                if self.focused && field.has_text_focus() && view.open_menu().is_none() {
                    Ok(KeyboardRoute::Text(field.text_window_event(event)))
                } else {
                    Ok(KeyboardRoute::Consumed)
                }
            }
            _ => Ok(KeyboardRoute::Other),
        }
    }

    /// Routes a decoded key. Popup navigation takes precedence over the field,
    /// then focused controls, view shortcuts and finally profile bindings.
    /// Ctrl, Alt and Super chords never fall back to a bare key binding.
    /// Use [`Self::route_keyboard_event`] for modifiers, IME and focus as well.
    ///
    /// # Errors
    /// Propagates [`UiError`] from interaction, navigation or command dispatch.
    pub fn route_key<V: View, T: KeyboardTextInput>(
        &mut self,
        key: KeyStroke<'_>,
        view: &mut ViewState<V>,
        field: &mut T,
        shortcut: impl FnOnce(&ViewState<V>, KeyCode, ModifiersState) -> Option<V::Action>,
    ) -> Result<KeyboardRoute<T::Response>, UiError> {
        use KeyboardRoute::{Consumed, Profile, Text, Ui};
        self.sync_keyboard_focus(view, field);
        if !self.focused {
            return Ok(Consumed);
        }
        let modal = view.open_menu().is_some();
        if !modal && field.has_text_focus() {
            return Ok(self
                .text_keys
                .route(key, self.modifiers, field)
                .map_or(Consumed, Text));
        }
        if !key.state.is_pressed() {
            // A release can arrive under a different modifier or focus owner.
            if let PhysicalKey::Code(code) = key.key
                && self.handle_key_code(code, key.state)
            {
                return Ok(Profile);
            }
            return Ok(Consumed);
        }
        let PhysicalKey::Code(code) = key.key else {
            return Ok(Consumed);
        };
        if key.synthetic || key.repeat {
            return Ok(Consumed);
        }
        let modifiers = self.modifiers;
        let chord = modifiers.control_key() || modifiers.alt_key() || modifiers.super_key();
        let focused = view.active().input().focused().is_some();
        if !chord {
            if let Some(nav) = navigation(code)
                && view.navigate(nav)?
            {
                return Ok(Ui);
            }
            if (modal || focused || code == KeyCode::Tab)
                && let Some(input) = WinitUiAdapter::keyboard_input(code, modifiers)
            {
                let replies = view.route::<UiError>(|tree, layout, state| {
                    Ok(vec![handle_keyboard_input(tree, layout, state, input)?])
                })?;
                if replies.iter().any(|r| r.target().is_some()) {
                    self.sync_keyboard_focus(view, field);
                    return Ok(Ui);
                }
            }
        }
        if modal {
            return Ok(Consumed);
        }
        if let Some(action) = shortcut(view, code, modifiers) {
            view.dispatch(action)?;
            self.sync_keyboard_focus(view, field);
            return Ok(Ui);
        }
        if !focused && !chord && self.handle_key_code(code, key.state) {
            return Ok(Profile);
        }
        Ok(Consumed)
    }
}

fn navigation(code: KeyCode) -> Option<Navigation> {
    Some(match code {
        KeyCode::ArrowLeft => Navigation::Left,
        KeyCode::ArrowRight => Navigation::Right,
        KeyCode::ArrowUp => Navigation::Up,
        KeyCode::ArrowDown => Navigation::Down,
        KeyCode::Home => Navigation::Home,
        KeyCode::End => Navigation::End,
        KeyCode::Escape => Navigation::Escape,
        _ => return None,
    })
}
