use super::*;
use std::num::NonZeroU32;
use yuyib_input::{
    InputControl, InputProfile, KeyStroke,
    KeyboardRoute::{self, *},
    WinitProfileAdapter,
};
use yuyib_ui::{
    UiError, UiInputState, WidgetId,
    components::{
        Choice, Element, Navigation, UniformList, View, ViewState, button, column, menu_button,
    },
};

const MENU: WidgetId = WidgetId::new(1);

#[derive(Clone, Default, PartialEq)]
struct Document {
    saves: usize,
    selected: Option<usize>,
    closed: bool,
}

#[derive(Clone)]
enum Edit {
    Open(usize),
    Save,
    Close,
}

impl View for Document {
    type Action = Edit;

    fn update(&mut self, action: Edit) {
        match action {
            Edit::Open(row) => self.selected = Some(row),
            Edit::Save => self.saves += 1,
            Edit::Close => self.closed = true,
        }
    }

    fn render(&self, size: Size, state: &mut UiInputState) -> Result<Element<Edit>, UiError> {
        let root = column(WidgetId::new(2));
        if self.closed {
            return Ok(root);
        }
        let menu = menu_button(
            MENU,
            "Файл",
            [Choice::new(MENU.child("save"), "Сохранить", Edit::Save)],
        );
        let list = UniformList::new(
            WidgetId::new(3),
            100_000,
            NonZeroU32::new(32).unwrap(),
            size.height.saturating_sub(44),
        )?;
        Ok(root.child(menu).child(list.rows(state, |row| {
            button(
                list.row_id(&row.to_string()),
                format!("Строка {}", row + 1),
                Edit::Open(row),
            )
        })))
    }
}

fn shortcut(view: &ViewState<Document>, code: KeyCode, mods: ModifiersState) -> Option<Edit> {
    match code {
        KeyCode::KeyS if mods == ModifiersState::CONTROL => Some(Edit::Save),
        KeyCode::Escape if mods.is_empty() && !view.model().closed => Some(Edit::Close),
        _ => None,
    }
}

fn stroke(code: KeyCode, text: Option<&str>) -> KeyStroke<'_> {
    KeyStroke {
        key: code.into(),
        state: ElementState::Pressed,
        text,
        repeat: false,
        synthetic: false,
    }
}

struct Host {
    input: WinitProfileAdapter,
    view: ViewState<Document>,
    field: NativeTextInput,
}

impl Host {
    fn new() -> Self {
        use KeyCode::*;
        let mut profile = InputProfile::default();
        for code in [KeyW, KeyS, Tab, Space, Enter, Escape] {
            profile.bind(InputControl::Key(code), "canvas").unwrap();
        }
        let limits = TextEditLimits {
            max_lines: 1,
            max_bytes: 32,
            ..Default::default()
        };
        Self {
            input: WinitProfileAdapter::new(profile),
            view: ViewState::new(Document::default(), Size::new(360, 240)).unwrap(),
            field: input("", limits, Default::default()),
        }
    }

    fn event(&mut self, event: WindowEvent) -> KeyboardRoute<TextInputResponse> {
        self.input
            .route_keyboard_event(&event, &mut self.view, &mut self.field, shortcut)
            .unwrap()
    }

    fn key(&mut self, key: KeyStroke<'_>) -> KeyboardRoute<TextInputResponse> {
        self.input
            .route_key(key, &mut self.view, &mut self.field, shortcut)
            .unwrap()
    }

    fn mods(&mut self, mods: ModifiersState) {
        self.event(WindowEvent::ModifiersChanged(mods.into()));
    }
}

#[test]
fn keyboard_routing_from_application_to_editor_menu_and_back() {
    use KeyCode::*;
    let mut host = Host::new();
    let mut actions = Default::default();
    host.field.set_focused(false);
    let held = stroke(KeyW, Some("ц"));
    assert!(matches!(host.key(held), Profile));
    assert!(host.input.emit_frame(&mut actions, 1)[0].value.is_active());
    host.key(stroke(Tab, None));
    host.key(stroke(Tab, None));
    host.key(stroke(Enter, None));
    assert_eq!(host.view.model().selected, Some(0));
    let row = host.view.active().input().focused().unwrap();
    host.field.set_focused(true);
    host.input.sync_keyboard_focus(&host.view, &mut host.field);
    assert!(!host.input.emit_frame(&mut actions, 2)[0].value.is_active());
    assert!(matches!(
        host.key(KeyStroke {
            repeat: true,
            ..held
        }),
        Consumed
    ));
    host.key(KeyStroke {
        state: ElementState::Released,
        ..held
    });
    host.key(stroke(KeyW, Some("е\u{301}")));
    host.key(stroke(Space, Some(" ")));
    host.mods(ModifiersState::CONTROL);
    assert!(matches!(
        host.key(stroke(KeyS, Some("ы"))),
        Text(TextInputResponse::Ignored)
    ));
    host.mods(ModifiersState::empty());
    host.event(WindowEvent::Ime(Ime::Enabled));
    host.event(WindowEvent::Ime(Ime::Preedit("東京".into(), Some((6, 6)))));
    for key in [
        stroke(Enter, Some("\r")),
        stroke(Tab, None),
        stroke(Space, Some(" ")),
    ] {
        assert!(matches!(host.key(key), Text(TextInputResponse::Ignored)));
    }
    assert_eq!(host.field.editor().display_text(), "е\u{301} 東京");
    let preview = host.field.access_snapshot("Имя", bounds()).unwrap();
    assert_eq!(preview.composition_utf16(), Some(3..5));
    host.event(WindowEvent::Ime(Ime::Commit("東京".into())));
    assert_eq!(host.field.editor().text(), "е\u{301} 東京");
    let committed = host.field.access_snapshot("Имя", bounds()).unwrap();
    assert_eq!(committed.composition_utf16(), None);
    assert_eq!(host.view.model().saves, 0);
    assert_eq!(host.view.active().input().focused(), Some(row));
    assert!(host.input.emit_frame(&mut actions, 3).is_empty());

    assert!(matches!(
        host.key(stroke(Enter, None)),
        Text(TextInputResponse::Submitted)
    ));
    assert!(matches!(
        host.key(KeyStroke {
            repeat: true,
            ..stroke(Enter, None)
        }),
        Consumed
    ));
    host.mods(ModifiersState::CONTROL);
    assert!(matches!(host.key(stroke(KeyS, None)), Ui));
    assert_eq!(host.view.model().saves, 1);
    host.mods(ModifiersState::SHIFT);
    host.key(stroke(Tab, None));
    host.mods(ModifiersState::empty());
    host.key(stroke(Space, Some(" ")));
    assert_eq!(host.view.open_menu(), Some(MENU));
    host.key(stroke(Escape, None));
    assert_eq!(host.view.open_menu(), None);
    assert!(!host.view.model().closed);
    assert!(host.input.emit_frame(&mut actions, 4).is_empty());
    host.key(stroke(Escape, None));
    assert!(host.view.model().closed);
    assert!(host.view.active().input().focused().is_none());
    assert!(matches!(host.key(held), Profile));
    assert!(host.input.emit_frame(&mut actions, 5)[0].value.is_active());
}

#[test]
fn scoped_sequences_yield_to_editor_altgr_preedit_and_modal_menu() {
    use KeyCode::*;
    use std::time::Duration;
    use yuyib_input::{KeyChord, ShortcutMap, ShortcutScope::Window};

    let mut host = Host::new();
    let mut keys = ShortcutMap::new(Duration::from_millis(750)).unwrap();
    let ctrl = |code| KeyChord::new(code, ModifiersState::CONTROL);
    keys.bind_sequence(Window, [ctrl(KeyK), ctrl(KeyF)], Edit::Save)
        .unwrap();
    keys.bind(Window, ctrl(KeyS), Edit::Save).unwrap();
    keys.bind(
        Window,
        KeyChord::new(KeyQ, ModifiersState::empty()),
        Edit::Close,
    )
    .unwrap();
    let now = Duration::from_secs(1);
    let key = |host: &mut Host, code, text: Option<&str>| {
        host.input
            .route_shortcut_key(
                stroke(code, text),
                &mut host.view,
                &mut host.field,
                &keys,
                now,
            )
            .unwrap()
    };
    let event = |host: &mut Host, event| {
        host.input
            .route_shortcut_event(&event, &mut host.view, &mut host.field, &keys, now)
            .unwrap()
    };
    let modifiers = |host: &mut Host, mods: ModifiersState| {
        event(host, WindowEvent::ModifiersChanged(mods.into()));
    };

    host.field.set_focused(false);
    modifiers(&mut host, ModifiersState::CONTROL);
    assert!(matches!(key(&mut host, KeyK, None), Consumed));
    assert!(host.input.shortcut_deadline().is_some());
    host.field.set_focused(true);
    host.input.sync_keyboard_focus(&host.view, &mut host.field);
    assert_eq!(host.input.shortcut_deadline(), None);
    assert!(matches!(
        key(&mut host, KeyF, Some("а")),
        Text(TextInputResponse::Ignored)
    ));
    modifiers(&mut host, ModifiersState::empty());
    key(&mut host, KeyQ, Some("е\u{301}"));
    modifiers(&mut host, ModifiersState::CONTROL | ModifiersState::ALT);
    key(&mut host, KeyQ, Some("@"));
    assert_eq!(host.field.editor().text(), "е\u{301}@");
    event(&mut host, WindowEvent::Ime(Ime::Enabled));
    event(
        &mut host,
        WindowEvent::Ime(Ime::Preedit("東京".into(), None)),
    );
    modifiers(&mut host, ModifiersState::CONTROL);
    for code in [KeyK, KeyF, KeyS] {
        assert!(matches!(
            key(&mut host, code, None),
            Text(TextInputResponse::Ignored)
        ));
    }
    assert_eq!(host.field.editor().display_text(), "е\u{301}@東京");
    assert_eq!(host.input.shortcut_deadline(), None);
    assert!(host.view.focus(MENU));
    assert!(host.view.navigate(Navigation::Down).unwrap());
    assert!(matches!(
        event(&mut host, WindowEvent::Ime(Ime::Commit("東京".into()))),
        Consumed
    ));
    assert!(!host.field.editor().is_focused());
    assert_eq!(host.field.editor().text(), "е\u{301}@");
    for code in [KeyK, KeyF, KeyS] {
        assert!(matches!(key(&mut host, code, None), Consumed));
    }
    modifiers(&mut host, ModifiersState::empty());
    assert!(matches!(key(&mut host, KeyQ, Some("й")), Consumed));
    assert!(!host.view.model().closed);
    assert_eq!(host.view.model().saves, 0);
    assert!(matches!(key(&mut host, Escape, None), Ui));
    modifiers(&mut host, ModifiersState::CONTROL);
    assert!(matches!(key(&mut host, KeyK, Some("л")), Consumed));
    assert!(matches!(key(&mut host, KeyF, Some("а")), Ui));
    assert_eq!(host.view.model().saves, 1);
    assert!(host.input.emit_frame(&mut Default::default(), 1).is_empty());
}

#[test]
fn invalid_ime_and_rejected_text_stay_in_the_editor_and_modal_blur_rejects_late_commit() {
    use KeyCode::*;
    let mut host = Host::new();
    host.event(WindowEvent::Ime(Ime::Enabled));
    let invalid = host.event(WindowEvent::Ime(Ime::Preedit("界".into(), Some((1, 1)))));
    assert!(matches!(
        invalid,
        Text(TextInputResponse::Rejected(
            TextEditError::InvalidPreeditCursor
        ))
    ));
    let too_large = host.key(stroke(KeyW, Some(&"я".repeat(17))));
    assert!(matches!(
        too_large,
        Text(TextInputResponse::Rejected(TextEditError::TooManyBytes))
    ));
    host.event(WindowEvent::Ime(Ime::Preedit("界".into(), None)));
    host.mods(ModifiersState::CONTROL);
    host.key(stroke(KeyS, None));
    host.mods(ModifiersState::empty());
    assert!(matches!(
        host.key(stroke(Escape, None)),
        Text(TextInputResponse::Updated)
    ));
    assert!(host.field.editor().is_focused());
    assert_eq!(host.field.editor().display_text(), "");
    host.event(WindowEvent::Ime(Ime::Enabled));
    host.event(WindowEvent::Ime(Ime::Preedit("漢".into(), None)));
    assert!(host.view.focus(MENU));
    assert!(host.view.navigate(Navigation::Down).unwrap());
    assert!(matches!(
        host.event(WindowEvent::Ime(Ime::Commit("漢".into()))),
        Consumed
    ));
    assert!(!host.field.editor().is_focused());
    host.key(stroke(Escape, None));
    assert!(matches!(
        host.event(WindowEvent::Ime(Ime::Commit("漢".into()))),
        Consumed
    ));
    assert!(host.field.editor().display_text().is_empty());
    assert_eq!(host.view.model().saves, 0);
    assert!(host.input.emit_frame(&mut Default::default(), 1).is_empty());
}

#[test]
fn repeated_unicode_and_altgr_edit_but_shortcuts_tab_and_escape_do_not_repeat() {
    use KeyCode::*;
    let mut host = Host::new();
    let key = stroke(KeyW, Some("ж"));
    host.key(KeyStroke {
        synthetic: true,
        ..key
    });
    assert!(host.field.editor().text().is_empty());
    host.key(key);
    host.key(KeyStroke {
        repeat: true,
        ..key
    });
    host.mods(ModifiersState::CONTROL | ModifiersState::ALT);
    host.key(stroke(KeyS, Some("€")));
    host.key(KeyStroke {
        repeat: true,
        ..stroke(KeyS, Some("€"))
    });
    host.mods(ModifiersState::empty());
    host.key(KeyStroke {
        repeat: true,
        ..stroke(KeyS, Some("ы"))
    });
    for modifier in [
        ModifiersState::CONTROL,
        ModifiersState::ALT,
        ModifiersState::SUPER,
    ] {
        host.mods(modifier);
        host.key(stroke(KeyS, Some("ы")));
        host.mods(ModifiersState::empty());
        host.key(KeyStroke {
            repeat: true,
            ..stroke(KeyS, Some("ы"))
        });
    }
    assert_eq!(host.field.editor().text(), "жж€€");
    assert!(matches!(
        host.key(stroke(Tab, None)),
        Text(TextInputResponse::Blurred)
    ));
    assert!(matches!(
        host.key(KeyStroke {
            repeat: true,
            ..stroke(Tab, None)
        }),
        Consumed
    ));
    assert!(host.view.active().input().focused().is_none());
    host.field.set_focused(true);
    host.key(stroke(Space, Some(" ")));
    assert!(matches!(
        host.key(stroke(Escape, None)),
        Text(TextInputResponse::Cancelled)
    ));
    assert_eq!(host.field.editor().text(), "жж€€");
    assert!(matches!(
        host.key(KeyStroke {
            repeat: true,
            ..stroke(Escape, None)
        }),
        Consumed
    ));
    assert!(host.input.emit_frame(&mut Default::default(), 1).is_empty());
}

#[test]
fn composition_cannot_survive_window_blur_or_revive_a_repeat_after_profile_swap() {
    use KeyCode::*;
    let mut host = Host::new();
    let typed = stroke(KeyW, Some("ц"));
    let mut states = Default::default();
    host.field.set_focused(false);
    host.key(typed);
    assert!(host.input.emit_frame(&mut states, 1)[0].value.is_active());
    host.field.set_focused(true);
    host.input.sync_keyboard_focus(&host.view, &mut host.field);
    assert!(!host.input.emit_frame(&mut states, 2)[0].value.is_active());
    host.key(KeyStroke {
        state: ElementState::Released,
        ..typed
    });
    host.key(typed);
    host.input.replace_profile(host.input.profile().clone());
    assert!(matches!(
        host.key(KeyStroke {
            repeat: true,
            ..typed
        }),
        Consumed
    ));
    host.event(WindowEvent::Ime(Ime::Enabled));
    host.event(WindowEvent::Ime(Ime::Preedit("東京".into(), None)));
    host.mods(ModifiersState::CONTROL);
    assert!(matches!(
        host.event(WindowEvent::Focused(false)),
        State(TextInputResponse::Blurred)
    ));
    assert_eq!(host.field.editor().display_text(), "ц");
    assert!(matches!(host.key(stroke(KeyS, None)), Consumed));
    assert!(matches!(
        host.event(WindowEvent::Ime(Ime::Commit("別".into()))),
        Consumed
    ));
    host.event(WindowEvent::Focused(true));
    host.field.set_focused(true);
    host.event(WindowEvent::Ime(Ime::Commit("別".into())));
    host.key(KeyStroke {
        repeat: true,
        ..typed
    });
    host.key(stroke(KeyS, Some("ы")));
    assert_eq!(host.field.editor().text(), "цы");
    assert_eq!(host.view.model().saves, 0);
    assert!(host.input.emit_frame(&mut states, 3).is_empty());
}

#[test]
fn standalone_host_consumes_ignored_shortcuts_and_filters_repeated_submission() {
    use super::host::field_key;
    use KeyCode::*;
    let Host {
        mut field,
        mut input,
        ..
    } = Host::new();
    let mut states = Default::default();
    let mut repeat = Default::default();
    modifiers(&mut field, ModifiersState::CONTROL);
    let key = stroke(KeyS, Some("ы"));
    assert!(matches!(
        field_key(&mut field, &mut repeat, key),
        (TextInputResponse::Ignored, true)
    ));
    modifiers(&mut field, ModifiersState::empty());
    let enter = stroke(Enter, Some("\r"));
    assert!(matches!(
        field_key(&mut field, &mut repeat, enter),
        (TextInputResponse::Submitted, true)
    ));
    assert!(
        field_key(
            &mut field,
            &mut repeat,
            KeyStroke {
                repeat: true,
                ..enter
            }
        )
        .1
    );
    assert!(
        !field_key(
            &mut field,
            &mut repeat,
            KeyStroke {
                state: ElementState::Released,
                ..key
            }
        )
        .1
    );
    assert!(!field_key(&mut field, &mut repeat, key).1);
    input.handle_key_code(KeyS, ElementState::Pressed);
    assert!(input.emit_frame(&mut states, 1)[0].value.is_active());
    assert!(field_key(&mut field, &mut repeat, stroke(Tab, None)).1);
    assert!(field.editor().is_focused());
    input.release_keyboard();
    assert!(!input.emit_frame(&mut states, 2)[0].value.is_active());
    assert!(!input.handle_key_code(KeyS, ElementState::Released));
    assert!(input.emit_frame(&mut states, 3).is_empty());
    assert!(field.editor().text().is_empty());
}
