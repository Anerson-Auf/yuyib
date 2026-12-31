//! Public keyboard routes used with the retained action map and a live profile.

mod common;
#[path = "keyboard_routing/shortcuts.rs"]
mod shortcuts;

use winit::{
    dpi::PhysicalPosition,
    event::{
        DeviceId,
        ElementState::{Pressed, Released},
        MouseButton, WindowEvent,
    },
    keyboard::{
        KeyCode::{self, *},
        ModifiersState,
    },
};
use yuyib_gameplay::{
    ActionPhase::{Canceled, Started},
    ActionStates,
};
use yuyib_input::{
    GamepadButton, InputControl, InputProfile, KeyStroke,
    KeyboardRoute::{self, *},
    UiDpiPolicy, WinitProfileAdapter, WinitUiAdapter,
};
use yuyib_ui::{
    Size, UiError, UiInputState, WidgetId,
    components::{Choice, Element, View, ViewState, button, column, menu_button},
};

const SAVE: WidgetId = WidgetId::new(1);
const MENU: WidgetId = WidgetId::new(2);

#[derive(Clone, Default, PartialEq)]
struct Document {
    saves: usize,
    searches: usize,
    invalid: bool,
}

#[derive(Clone)]
enum Edit {
    Save,
    Find,
    Invalid,
}

impl View for Document {
    type Action = Edit;

    fn update(&mut self, action: Edit) {
        match action {
            Edit::Save => self.saves += 1,
            Edit::Find => self.searches += 1,
            Edit::Invalid => self.invalid = true,
        }
    }

    fn render(&self, _: Size, _: &mut UiInputState) -> Result<Element<Edit>, UiError> {
        let root = column(WidgetId::new(3)).child(button(SAVE, "Save", Edit::Save));
        if self.invalid {
            return Ok(root.child(button(SAVE, "Duplicate", Edit::Save)));
        }
        Ok(root.child(menu_button(
            MENU,
            "File",
            [Choice::new(MENU.child("save"), "Save", Edit::Save)],
        )))
    }
}

fn shortcut(_: &ViewState<Document>, code: KeyCode, mods: ModifiersState) -> Option<Edit> {
    (code == KeyS && mods == ModifiersState::CONTROL).then_some(Edit::Save)
}

fn press(code: KeyCode) -> KeyStroke<'static> {
    KeyStroke {
        key: code.into(),
        state: Pressed,
        text: None,
        repeat: false,
        synthetic: false,
    }
}

fn release(code: KeyCode) -> KeyStroke<'static> {
    KeyStroke {
        state: Released,
        ..press(code)
    }
}

fn repeat(code: KeyCode) -> KeyStroke<'static> {
    KeyStroke {
        repeat: true,
        ..press(code)
    }
}

struct Host {
    view: ViewState<Document>,
    input: WinitProfileAdapter,
    states: ActionStates,
}

impl Host {
    fn new() -> Self {
        let mut profile = InputProfile::default();
        for code in [
            Space,
            Enter,
            NumpadEnter,
            Tab,
            Escape,
            ArrowDown,
            KeyS,
            KeyW,
        ] {
            profile.bind(InputControl::Key(code), "canvas").unwrap();
        }
        profile
            .bind(InputControl::Button(GamepadButton::West), "canvas")
            .unwrap();
        Self {
            view: ViewState::new(Document::default(), Size::new(360, 240)).unwrap(),
            input: WinitProfileAdapter::new(profile),
            states: ActionStates::default(),
        }
    }

    fn key(&mut self, key: KeyStroke<'_>) -> KeyboardRoute<()> {
        self.input
            .route_key(key, &mut self.view, &mut (), shortcut)
            .unwrap()
    }

    fn event(&mut self, event: &WindowEvent) -> KeyboardRoute<()> {
        self.input
            .route_keyboard_event(event, &mut self.view, &mut (), shortcut)
            .unwrap()
    }

    fn mods(&mut self, state: ModifiersState) {
        assert_eq!(
            self.event(&WindowEvent::ModifiersChanged(state.into())),
            State(())
        );
    }

    fn frame(&mut self, frame: u64) -> Vec<yuyib_gameplay::ActionPhase> {
        self.input
            .emit_frame(&mut self.states, frame)
            .iter()
            .map(|e| e.phase)
            .collect()
    }
}

#[test]
fn tab_takes_over_held_key_and_activation_uses_one_command_path() {
    let mut host = Host::new();
    assert_eq!(host.key(press(Space)), Profile);
    assert_eq!(host.frame(1), [Started]);
    assert_eq!(host.key(press(Tab)), Ui);
    assert_eq!(host.view.active().input().focused(), Some(SAVE));
    assert_eq!(host.frame(2), [Canceled]);
    assert_eq!(host.key(repeat(Tab)), Consumed);
    assert_eq!(host.key(repeat(Space)), Consumed);
    assert_eq!(host.key(release(Space)), Consumed);
    assert_eq!(host.view.model().saves, 0);
    for code in [Enter, Space, NumpadEnter] {
        assert_eq!(host.key(press(code)), Ui);
        assert_eq!(host.key(repeat(code)), Consumed);
        assert_eq!(host.key(release(code)), Consumed);
    }
    assert_eq!(host.view.model().saves, 3);
    assert_eq!(host.key(press(KeyW)), Consumed);
    assert!(host.frame(3).is_empty());
}

#[test]
fn popup_is_modal_even_for_unhandled_keys_and_closes_before_the_next_press() {
    let mut host = Host::new();
    host.mods(ModifiersState::SHIFT);
    assert_eq!(host.key(press(Tab)), Ui);
    assert_eq!(host.view.active().input().focused(), Some(MENU));
    host.mods(ModifiersState::empty());
    assert_eq!(host.key(press(ArrowDown)), Ui);
    assert_eq!(host.view.open_menu(), Some(MENU));
    assert_eq!(host.key(press(KeyW)), Consumed);
    host.mods(ModifiersState::CONTROL);
    assert_eq!(host.key(press(KeyS)), Consumed);
    assert_eq!(host.key(press(Space)), Consumed);
    assert_eq!(host.view.model().saves, 0);
    host.mods(ModifiersState::empty());
    assert_eq!(host.key(press(Escape)), Ui);
    assert_eq!(host.view.open_menu(), None);
    assert_eq!(host.view.active().input().focused(), Some(MENU));
    assert_eq!(host.key(repeat(Escape)), Consumed);
    host.key(press(Enter));
    host.key(release(Enter));
    assert_eq!(host.view.open_menu(), Some(MENU));
    assert_eq!(host.key(press(Space)), Ui);
    assert_eq!(host.view.model().saves, 1);
    assert_eq!(host.view.open_menu(), None);
    assert!(host.frame(1).is_empty());
}

#[test]
fn chords_never_press_bare_bindings_and_releases_survive_modifiers() {
    let mut host = Host::new();
    assert_eq!(host.key(press(KeyS)), Profile);
    assert_eq!(host.frame(1), [Started]);
    host.mods(ModifiersState::CONTROL);
    assert_eq!(host.key(release(KeyS)), Profile);
    assert_eq!(host.frame(2), [Canceled]);
    assert_eq!(host.key(press(KeyS)), Ui);
    assert_eq!(host.key(repeat(KeyS)), Consumed);
    assert_eq!(host.view.model().saves, 1);
    for state in [
        ModifiersState::ALT,
        ModifiersState::SUPER,
        ModifiersState::CONTROL | ModifiersState::ALT,
        ModifiersState::CONTROL | ModifiersState::SHIFT,
    ] {
        host.mods(state);
        assert_eq!(host.key(press(KeyS)), Consumed);
        assert_eq!(host.key(press(Tab)), Consumed);
    }
    assert_eq!(host.view.model().saves, 1);
    assert!(host.view.active().input().focused().is_none());
    assert!(host.frame(3).is_empty());
}

#[test]
fn window_blur_discards_commands_and_profile_changes_cannot_resurrect_a_hold() {
    let mut host = Host::new();
    host.key(press(KeyW));
    assert_eq!(host.frame(1), [Started]);
    let mut next = InputProfile::default();
    next.bind(InputControl::Key(KeyW), "replacement").unwrap();
    host.input.replace_profile(next);
    assert_eq!(host.key(repeat(KeyW)), Consumed);
    assert_eq!(host.frame(2), [Canceled]);
    assert_eq!(host.key(release(KeyW)), Consumed);
    host.key(press(KeyW));
    assert_eq!(host.frame(3), [Started]);
    host.mods(ModifiersState::CONTROL);
    host.event(&WindowEvent::Focused(false));
    assert_eq!(host.frame(4), [Canceled]);
    assert_eq!(host.key(press(KeyS)), Consumed);
    assert_eq!(host.key(press(Tab)), Consumed);
    host.event(&WindowEvent::Focused(true));
    assert_eq!(
        host.key(KeyStroke {
            synthetic: true,
            ..press(KeyW)
        }),
        Consumed
    );
    assert_eq!(host.key(press(KeyW)), Profile);
    assert_eq!(host.frame(5), [Started]);
    assert_eq!(
        host.key(KeyStroke {
            synthetic: true,
            ..release(KeyW)
        }),
        Profile
    );
    assert_eq!(host.frame(6), [Canceled]);
    assert_eq!(host.view.model().saves, 0);
    host.view.focus(MENU);
    host.key(press(Enter));
    assert!(host.view.open_menu().is_some());
    host.event(&WindowEvent::Focused(false));
    assert!(host.view.open_menu().is_none());
    assert!(host.view.active().input().focused().is_none());
}

#[test]
fn pointer_capture_cancels_only_keyboard_contributions_at_the_frame_boundary() {
    let mut host = Host::new();
    let mut pointer = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap();
    host.key(press(KeyW));
    host.input
        .handle_gamepad_button(GamepadButton::West, Pressed);
    assert_eq!(host.frame(1), [Started]);
    let origin = host.view.active().visible_bounds(SAVE).unwrap().origin;
    for event in [
        WindowEvent::CursorMoved {
            device_id: DeviceId::dummy(),
            position: PhysicalPosition::new(f64::from(origin.x + 1), f64::from(origin.y + 1)),
        },
        WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state: Pressed,
            button: MouseButton::Left,
        },
    ] {
        assert_eq!(host.event(&event), Other);
        pointer.handle_window_event(&event).unwrap();
        host.view
            .route::<UiError>(|tree, layout, state| {
                Ok(pointer.emit_frame(tree, layout, state).unwrap())
            })
            .unwrap();
        host.input.sync_keyboard_focus(&host.view, &mut ());
    }
    assert_eq!(host.view.active().input().focused(), Some(SAVE));
    assert!(host.frame(2).is_empty());
    host.input.disconnect_gamepad();
    assert_eq!(host.frame(3), [Canceled]);
    assert_eq!(host.key(release(KeyW)), Consumed);
}

#[test]
fn failed_ui_rebuild_never_invokes_an_application_binding() {
    let mut host = Host::new();
    let before = host.view.revision();
    let result = host
        .input
        .route_key(press(KeyS), &mut host.view, &mut (), |_, _, _| {
            Some(Edit::Invalid)
        });
    assert_eq!(result, Err(UiError::DuplicateWidgetId(SAVE)));
    assert_eq!(host.view.revision(), before);
    assert!(!host.view.model().invalid);
    assert!(host.frame(1).is_empty());
    assert_eq!(host.key(press(KeyS)), Profile);
    assert_eq!(host.frame(2), [Started]);
}
