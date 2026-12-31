//! Typed shortcuts share the retained view's action type and keyboard owner.

use std::{collections::BTreeMap, error::Error, fmt, sync::Arc, time::Duration};

use winit::{
    event::{Ime, WindowEvent},
    keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey},
};
use yuyib_ui::{
    UiError, Widget, WidgetId,
    components::{View, ViewState},
};

use super::{
    KeyStroke, KeyboardRoute, KeyboardTextInput, WinitProfileAdapter, routing::Resolution,
};
use crate::{InputControl, InputProfile, WinitUiAdapter};

mod registry;
pub use registry::ShortcutRegistry;

/// Maximum number of actions in one map, counting every distinct second stroke.
pub const MAX_SHORTCUTS: usize = 256;

/// One physical key with an exact set of modifiers. Text and translated key
/// labels are never used as binding keys.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct KeyChord {
    /// Physical Winit key position.
    pub key: KeyCode,
    /// Exact modifiers, including Shift.
    pub modifiers: ModifiersState,
}

impl KeyChord {
    /// Describes a stroke. [`ShortcutMap::bind`] validates it before installation.
    #[must_use]
    pub const fn new(key: KeyCode, modifiers: ModifiersState) -> Self {
        Self { key, modifiers }
    }

    pub(super) fn has_command_modifier(self) -> bool {
        self.modifiers
            .intersects(ModifiersState::CONTROL | ModifiersState::ALT | ModifiersState::SUPER)
    }

    fn validate(self, sequence: bool) -> Result<(), ShortcutError> {
        if modifier(self.key)
            || ime_key(self.key)
            || is_altgr(self.modifiers)
            || !ModifiersState::all().contains(self.modifiers)
            || !self.has_command_modifier()
                && (WinitUiAdapter::keyboard_input(self.key, self.modifiers).is_some()
                    || sequence && self.key == KeyCode::Escape)
        {
            return Err(ShortcutError::Reserved(self));
        }
        Ok(())
    }

    fn conflicts(self, profile: &InputProfile) -> bool {
        !self.has_command_modifier()
            && profile
                .bindings()
                .contains_key(&InputControl::Key(self.key))
    }
}

/// One shortcut. Both physical positions and exact modifiers survive a layout change.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ShortcutKeys {
    /// Single key or sequence prefix.
    pub first: KeyChord,
    /// Optional second press.
    pub second: Option<KeyChord>,
}

impl From<KeyChord> for ShortcutKeys {
    fn from(first: KeyChord) -> Self {
        Self {
            first,
            second: None,
        }
    }
}

impl From<[KeyChord; 2]> for ShortcutKeys {
    fn from([first, second]: [KeyChord; 2]) -> Self {
        Self {
            first,
            second: Some(second),
        }
    }
}

impl ShortcutKeys {
    pub(in crate::profile) fn validate(self) -> Result<(), ShortcutError> {
        self.first.validate(self.second.is_some())?;
        if let Some(key) = self.second {
            key.validate(true)?;
        }
        Ok(())
    }

    pub(in crate::profile) fn strokes(self) -> impl Iterator<Item = KeyChord> {
        std::iter::once(self.first).chain(self.second)
    }
}

fn modifier(code: KeyCode) -> bool {
    use KeyCode::*;
    matches!(
        code,
        ControlLeft
            | ControlRight
            | AltLeft
            | AltRight
            | ShiftLeft
            | ShiftRight
            | SuperLeft
            | SuperRight
            | Fn
            | FnLock
            | Meta
            | Hyper
    )
}

fn ime_key(code: KeyCode) -> bool {
    use KeyCode::*;
    matches!(
        code,
        Convert
            | NonConvert
            | KanaMode
            | Lang1
            | Lang2
            | Lang3
            | Lang4
            | Lang5
            | Hiragana
            | Katakana
    )
}

// A layout switch or IME command can use an ordinary physical key. Winit's
// logical symbol is useful for excluding these keys, never for binding text.
fn system_text(key: &Key) -> bool {
    use NamedKey::*;
    matches!(
        key,
        Key::Dead(_)
            | Key::Named(
                AltGraph
                    | AllCandidates
                    | Alphanumeric
                    | CodeInput
                    | Compose
                    | Convert
                    | FinalMode
                    | GroupFirst
                    | GroupLast
                    | GroupNext
                    | GroupPrevious
                    | ModeChange
                    | NextCandidate
                    | NonConvert
                    | PreviousCandidate
                    | Process
                    | SingleCandidate
                    | HangulMode
                    | HanjaMode
                    | JunjaMode
                    | Eisu
                    | Hankaku
                    | Hiragana
                    | HiraganaKatakana
                    | KanaMode
                    | KanjiMode
                    | Katakana
                    | Romaji
                    | Zenkaku
                    | ZenkakuHankaku
            )
    )
}

pub(super) fn is_altgr(modifiers: ModifiersState) -> bool {
    modifiers.control_key() && modifiers.alt_key()
}

/// Ownership of a first stroke, resolved against the live retained view.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum ShortcutScope {
    /// Fallback for the window when no nearer scope claims this stroke.
    Window,
    /// The visible focused control or one of its enclosing widgets.
    Within(WidgetId),
}

/// A rejected binding or configuration. Registration leaves the map intact.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ShortcutError {
    /// The sequence timeout must be between 1 ms and 10 s inclusive.
    InvalidTimeout,
    /// A modifier, AltGr, IME control or reserved navigation key.
    Reserved(KeyChord),
    /// The same shortcut is already registered in this scope.
    Duplicate,
    /// A single stroke cannot also start a sequence in the same scope.
    AmbiguousPrefix(KeyChord),
    /// The map already contains [`MAX_SHORTCUTS`] actions.
    Full,
    /// A window-level stroke can also start a bare profile action.
    ProfileConflict(KeyCode),
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidTimeout => f.write_str("shortcut timeout must be between 1 ms and 10 s"),
            Self::Reserved(key) => write!(f, "reserved shortcut stroke {key:?}"),
            Self::Duplicate => f.write_str("duplicate shortcut in this scope"),
            Self::AmbiguousPrefix(key) => write!(f, "ambiguous shortcut prefix {key:?}"),
            Self::Full => write!(f, "shortcut map exceeds {MAX_SHORTCUTS} actions"),
            Self::ProfileConflict(key) => {
                write!(f, "window shortcut conflicts with profile key {key:?}")
            }
        }
    }
}

impl Error for ShortcutError {}

enum Binding<A> {
    Single(A),
    Sequence(BTreeMap<KeyChord, A>),
}

impl<A> Binding<A> {
    fn insert<K: Ord>(
        slot: std::collections::btree_map::Entry<'_, K, Self>,
        keys: ShortcutKeys,
        action: A,
    ) -> Result<(), ShortcutError> {
        use std::collections::btree_map::Entry;
        match (slot, keys.second) {
            (Entry::Vacant(slot), None) => {
                slot.insert(Binding::Single(action));
            }
            (Entry::Vacant(slot), Some(key)) => {
                slot.insert(Binding::Sequence(BTreeMap::from([(key, action)])));
            }
            (Entry::Occupied(slot), suffix) => match (slot.into_mut(), suffix) {
                (Binding::Sequence(tails), Some(key)) => {
                    let Entry::Vacant(slot) = tails.entry(key) else {
                        return Err(ShortcutError::Duplicate);
                    };
                    slot.insert(action);
                }
                (Binding::Single(_), None) => return Err(ShortcutError::Duplicate),
                _ => return Err(ShortcutError::AmbiguousPrefix(keys.first)),
            },
        }
        Ok(())
    }
}

/// Bounded shortcuts for a [`View::Action`]. Build directly for fixed keys or
/// use [`ShortcutRegistry::map`] for user assignments. The window adapter owns
/// the pending prefix and the host supplies time.
pub struct ShortcutMap<A> {
    first: BTreeMap<KeyChord, BTreeMap<ShortcutScope, Binding<A>>>,
    count: usize,
    timeout: Duration,
    version: Arc<()>,
}

impl<A> ShortcutMap<A> {
    /// Creates an empty map with a deterministic host-clock timeout.
    ///
    /// # Errors
    /// Returns [`ShortcutError::InvalidTimeout`] outside 1 ms through 10 s.
    pub fn new(timeout: Duration) -> Result<Self, ShortcutError> {
        if !(Duration::from_millis(1)..=Duration::from_secs(10)).contains(&timeout) {
            return Err(ShortcutError::InvalidTimeout);
        }
        Ok(Self {
            first: BTreeMap::new(),
            count: 0,
            timeout,
            version: Arc::new(()),
        })
    }

    /// Registers a single stroke with an application action.
    ///
    /// # Errors
    /// Rejects reserved keys, duplicates, ambiguous prefixes and full maps.
    pub fn bind(
        &mut self,
        scope: ShortcutScope,
        key: KeyChord,
        action: A,
    ) -> Result<(), ShortcutError> {
        self.insert(scope, key.into(), action)
    }

    /// Registers two consecutive presses. A scope may share a prefix among
    /// several sequences, but cannot bind a single action to that prefix.
    ///
    /// # Errors
    /// Same checks as [`Self::bind`]. Escape without Ctrl, Alt or Super
    /// is reserved for cancellation in either position of a sequence.
    pub fn bind_sequence(
        &mut self,
        scope: ShortcutScope,
        keys: [KeyChord; 2],
        action: A,
    ) -> Result<(), ShortcutError> {
        self.insert(scope, keys.into(), action)
    }

    fn insert(
        &mut self,
        scope: ShortcutScope,
        keys: ShortcutKeys,
        action: A,
    ) -> Result<(), ShortcutError> {
        keys.validate()?;
        if self.count >= MAX_SHORTCUTS {
            return Err(ShortcutError::Full);
        }
        let slot = self.first.entry(keys.first).or_default().entry(scope);
        Binding::insert(slot, keys, action)?;
        self.count += 1;
        // Pending prefixes keep a reference to the old map version. A failed
        // bind must not invalidate them or leave a partial prefix behind.
        Arc::make_mut(&mut self.version);
        Ok(())
    }

    /// Check a candidate profile before [`WinitProfileAdapter::replace_profile`].
    /// UI-only scopes cannot conflict because focused controls own their keys.
    ///
    /// # Errors
    /// Reports the first unmodified or Shift-only window stroke (including
    /// suffixes) also bound in the profile. Even without this check the
    /// profile wins such a collision when the UI has no keyboard focus.
    pub fn check_profile(&self, profile: &InputProfile) -> Result<(), ShortcutError> {
        for (&key, scopes) in &self.first {
            let Some(binding) = scopes.get(&ShortcutScope::Window) else {
                continue;
            };
            if key.conflicts(profile) {
                return Err(ShortcutError::ProfileConflict(key.key));
            }
            if let Binding::Sequence(tails) = binding
                && let Some(suffix) = tails.keys().find(|k| k.conflicts(profile))
            {
                return Err(ShortcutError::ProfileConflict(suffix.key));
            }
        }
        Ok(())
    }
}

// Search only mounted controls and stop at the focused path. The first
// binding found on the way back is the nearest enclosing scope.
fn owner<A>(
    widget: &Widget,
    focus: WidgetId,
    scopes: &BTreeMap<ShortcutScope, Binding<A>>,
) -> Option<ShortcutScope> {
    let scope = if widget.id() == focus {
        ShortcutScope::Window
    } else {
        widget
            .children()
            .iter()
            .find_map(|child| owner(child, focus, scopes))?
    };
    let here = ShortcutScope::Within(widget.id());
    Some(
        if scope == ShortcutScope::Window && scopes.contains_key(&here) {
            here
        } else {
            scope
        },
    )
}

struct Pending {
    first: KeyChord,
    scope: ShortcutScope,
    focus: Option<WidgetId>,
    revision: u64,
    version: Arc<()>,
    last: Duration,
    deadline: Duration,
}

#[derive(Default)]
pub(super) struct ShortcutState {
    pending: Option<Pending>,
    alt_graph: Option<PhysicalKey>,
    external_preedit: bool,
}

impl ShortcutState {
    pub(super) fn sync<V: View>(&mut self, view: &ViewState<V>, editing: bool) {
        if editing || view.open_menu().is_some() {
            self.pending = None;
            self.external_preedit = false;
        } else if self.pending.as_ref().is_some_and(|p| {
            p.focus != view.active().input().focused() || p.revision != view.revision()
        }) {
            self.pending = None;
        }
    }

    pub(super) fn ime(&mut self, ime: &Ime, external: bool) {
        self.pending = None;
        self.external_preedit =
            external && matches!(ime, Ime::Preedit(text, _) if !text.is_empty());
    }

    fn system_key(&mut self, key: KeyStroke<'_>, logical: Option<&Key>) -> bool {
        // AltGr can be remapped. Its logical symbol may change before release,
        // so remember the physical position without retaining any typed text.
        if !key.state.is_pressed() {
            if self.alt_graph == Some(key.key) {
                self.alt_graph = None;
            }
        } else if !key.synthetic
            && !key.repeat
            && (key.key == PhysicalKey::Code(KeyCode::AltRight)
                || matches!(logical, Some(Key::Named(NamedKey::AltGraph))))
        {
            self.alt_graph = Some(key.key);
        }
        self.alt_graph.is_some()
            || logical.is_some_and(system_text)
            || matches!(key.key, PhysicalKey::Code(code) if ime_key(code))
    }

    fn resolve<V: View>(
        &mut self,
        key: KeyChord,
        view: &ViewState<V>,
        map: &ShortcutMap<V::Action>,
        profile: &InputProfile,
        now: Duration,
    ) -> Resolution<V::Action> {
        if modifier(key.key) {
            return if self.pending.is_some() {
                Resolution::Consume
            } else {
                Resolution::Pass
            };
        }
        let focus = view.active().input().focused();
        let pending = self.pending.take();
        if focus.is_none() && key.conflicts(profile) {
            return Resolution::Pass;
        }
        if let Some(p) = pending
            && let Some(Binding::Sequence(tails)) =
                map.first.get(&p.first).and_then(|b| b.get(&p.scope))
            && let Some(action) = tails.get(&key)
        {
            return Resolution::Dispatch(action.clone());
        }
        // A mismatch is one fresh stroke. Never replay the old prefix.
        let Some(scopes) = map.first.get(&key) else {
            return Resolution::Pass;
        };
        let layer = view.active();
        let scope = if let Some(id) = focus
            && (scopes.len() > 1 || !scopes.contains_key(&ShortcutScope::Window))
            && layer.visible_bounds(id).is_some()
        {
            if scopes.contains_key(&ShortcutScope::Within(id)) {
                ShortcutScope::Within(id)
            } else {
                owner(layer.tree().root(), id, scopes).unwrap_or(ShortcutScope::Window)
            }
        } else {
            ShortcutScope::Window
        };
        match scopes.get(&scope) {
            Some(Binding::Single(action)) => Resolution::Dispatch(action.clone()),
            Some(Binding::Sequence(_)) => {
                let deadline = now.saturating_add(map.timeout);
                if deadline > now {
                    self.pending = Some(Pending {
                        first: key,
                        scope,
                        focus,
                        revision: view.revision(),
                        version: map.version.clone(),
                        last: now,
                        deadline,
                    });
                }
                Resolution::Consume
            }
            None => Resolution::Pass,
        }
    }
}

impl WinitProfileAdapter {
    /// Cancels a pending sequence without dispatching or replaying a key.
    /// Call when replacing a view with a different instance using the same IDs.
    pub fn cancel_shortcut(&mut self) -> bool {
        self.shortcuts.pending.take().is_some()
    }

    /// Absolute deadline in the same time domain as [`Self::route_shortcut_event`].
    /// A host can schedule a wakeup even when no further input arrives.
    #[must_use]
    pub fn shortcut_deadline(&self) -> Option<Duration> {
        self.shortcuts.pending.as_ref().map(|p| p.deadline)
    }

    /// Advance the host clock without an input event. Returns true if the
    /// prefix expired. A clock going backwards also cancels it.
    pub fn expire_shortcut(&mut self, now: Duration) -> bool {
        let Some(pending) = &mut self.shortcuts.pending else {
            return false;
        };
        if now < pending.last || now >= pending.deadline {
            return self.cancel_shortcut();
        }
        pending.last = now;
        false
    }

    fn advance_shortcut<A>(&mut self, map: &ShortcutMap<A>, now: Duration) {
        if self
            .shortcuts
            .pending
            .as_ref()
            .is_some_and(|p| !Arc::ptr_eq(&p.version, &map.version))
        {
            self.cancel_shortcut();
        } else {
            self.expire_shortcut(now);
        }
    }

    /// Route one Winit event with a typed shortcut map. Supply monotonic
    /// elapsed time from a fixed host origin. Forward only [`KeyboardRoute::Other`]
    /// to another input path. Popup, editor and retained navigation keep the
    /// same priority as in [`Self::route_keyboard_event`].
    ///
    /// # Errors
    /// Propagates [`UiError`] from layout or dispatch, without profile fallback.
    pub fn route_shortcut_event<V: View, T: KeyboardTextInput>(
        &mut self,
        event: &WindowEvent,
        view: &mut ViewState<V>,
        field: &mut T,
        map: &ShortcutMap<V::Action>,
        now: Duration,
    ) -> Result<KeyboardRoute<T::Response>, UiError> {
        if let WindowEvent::KeyboardInput { event: native, .. } = event
            && let Some(key) = KeyStroke::from_window_event(event)
        {
            return self.route_mapped_key(key, view, field, map, now, Some(&native.logical_key));
        }
        self.advance_shortcut(map, now);
        let reply = self.route_keyboard_state(event, view, field)?;
        match event {
            // A composing IME can consume the release of a previously held key.
            WindowEvent::Ime(_) if self.shortcuts.external_preedit => self.release_keyboard(),
            WindowEvent::ModifiersChanged(mods) if is_altgr(mods.state()) => {
                self.cancel_shortcut();
            }
            _ => {}
        }
        Ok(reply)
    }

    /// Route one decoded physical press or release using the same path.
    /// Use [`Self::route_shortcut_event`] for modifiers, IME and focus too.
    /// A prefix or its cancellation returns [`KeyboardRoute::Consumed`].
    /// A completed command goes through [`ViewState::dispatch`] exactly once.
    ///
    /// # Errors
    /// Propagates UI navigation and rebuild errors.
    pub fn route_shortcut_key<V: View, T: KeyboardTextInput>(
        &mut self,
        key: KeyStroke<'_>,
        view: &mut ViewState<V>,
        field: &mut T,
        map: &ShortcutMap<V::Action>,
        now: Duration,
    ) -> Result<KeyboardRoute<T::Response>, UiError> {
        self.route_mapped_key(key, view, field, map, now, None)
    }

    fn route_mapped_key<V: View, T: KeyboardTextInput>(
        &mut self,
        key: KeyStroke<'_>,
        view: &mut ViewState<V>,
        field: &mut T,
        map: &ShortcutMap<V::Action>,
        now: Duration,
        logical: Option<&Key>,
    ) -> Result<KeyboardRoute<T::Response>, UiError> {
        self.advance_shortcut(map, now);
        let blocked = self.focused && self.shortcuts.system_key(key, logical)
            || self.shortcuts.external_preedit
            || is_altgr(self.modifiers);
        let result = self.route_key_inner(key, view, field, blocked, |input, view, stroke| {
            input
                .shortcuts
                .resolve(stroke, view, map, &input.profile, now)
        });
        if matches!(result, Ok(KeyboardRoute::Ui) | Err(_)) {
            self.cancel_shortcut();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remapped_altgr_stays_reserved_until_its_physical_release() {
        use winit::event::ElementState::{Pressed, Released};
        let mut state = ShortcutState::default();
        let key = |code: KeyCode, state| KeyStroke {
            key: code.into(),
            state,
            repeat: false,
            synthetic: false,
            text: None,
        };
        let altgr = Key::Named(NamedKey::AltGraph);
        let at = Key::Character("@".into());
        assert!(state.system_key(key(KeyCode::AltLeft, Pressed), Some(&altgr)));
        assert!(state.system_key(key(KeyCode::KeyQ, Pressed), Some(&at)));
        assert!(state.system_key(key(KeyCode::KeyQ, Released), None));
        assert!(!state.system_key(key(KeyCode::AltLeft, Released), None));
        assert!(!state.system_key(key(KeyCode::KeyQ, Pressed), None));
    }

    #[test]
    fn logical_ime_and_layout_controls_are_excluded_but_translated_letters_are_not() {
        assert!(system_text(&Key::Dead(Some('^'))));
        for key in [
            NamedKey::AltGraph,
            NamedKey::Process,
            NamedKey::Compose,
            NamedKey::GroupNext,
            NamedKey::KanjiMode,
            NamedKey::HangulMode,
        ] {
            assert!(system_text(&Key::Named(key)));
        }
        assert!(!system_text(&Key::Character("ы".into())));
        assert!(!system_text(&Key::Named(NamedKey::Enter)));
    }
}
