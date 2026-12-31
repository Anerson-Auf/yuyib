use std::rc::Rc;

use yuyib_platform::{
    WindowConfig,
    winit::{
        application::ApplicationHandler,
        dpi::PhysicalSize,
        event::{Ime, WindowEvent},
        event_loop::EventLoop,
        platform::windows::EventLoopBuilderExtWindows,
        window::WindowId,
    },
};
use yuyib_ui::Size;
use yuyib_ui_text::{TextAffinity, TextEditor};

use super::super::Single;
use super::*;
use crate::{
    Application, ApplicationError, ApplicationHost, ApplicationUiError,
    text_input::tests::{action as request, bounds, input},
};

#[test]
fn single_editor_and_retained_button_share_tab_without_leaking_keys() {
    use yuyib_input::{KeyStroke, UiDpiPolicy, WinitUiAdapter};
    use yuyib_platform::winit::{event::ElementState, keyboard::KeyCode};
    use yuyib_ui::{
        UiAction, WidgetId,
        components::{button, column},
    };
    let mut surface = Single {
        field: Rc::new(RefCell::new(Field {
            input: input("фильтр", Default::default(), Default::default()),
            failure: None,
        })),
        bounds: |_: Size| bounds(),
        on_response: |_: &TextEditor, _: TextInputResponse| {},
    };
    let id = WidgetId::new(1);
    let (tree, _) = column(WidgetId::new(0))
        .child(button(id, "Слой", ()))
        .build()
        .unwrap();
    let seen = Rc::new(RefCell::new(Vec::new()));
    let actions = seen.clone();
    let mut ui = ApplicationUi::new(tree).with_winit_input(
        WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap(),
        move |event| actions.borrow_mut().extend_from_slice(event.actions()),
    );
    let clip = super::super::client_clip(PhysicalSize::new(800, 600));
    let controls = controls::Controls::default();
    let tab = KeyStroke {
        key: KeyCode::Tab.into(),
        state: ElementState::Pressed,
        repeat: false,
        text: None,
        synthetic: false,
    };
    assert!(controls.navigate(&mut surface, &mut ui, clip, tab).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), Some(id));
    assert!(!surface.field.borrow().input.editor().is_focused());
    assert!(controls.navigate(&mut surface, &mut ui, clip, tab).unwrap());
    assert_eq!(ui.input_state().unwrap().focused(), None);
    assert!(surface.field.borrow().input.editor().is_focused());
    assert_eq!(surface.field.borrow().input.editor().text(), "фильтр");
    assert_eq!(*seen.borrow(), [UiAction::Focused(id)]);
}

#[test]
fn initial_editor_focus_cannot_transfer_before_the_window_has_focus() {
    use yuyib_ui_text::clipboard::{ClipboardAction, MemoryClipboard, TextClipboard};
    use yuyib_ui_text::{TextEditLimits, TextLimits};

    let mut input = input("имя", TextEditLimits::default(), TextLimits::default());
    let clipboard = Arc::new(MemoryClipboard::new(16));
    clipboard.write("initial").unwrap();
    input.set_clipboard(Some(clipboard.clone()));
    input.apply(TextEditor::select_all);
    let mut single = Single {
        field: Rc::new(RefCell::new(Field {
            input,
            failure: None,
        })),
        bounds: |_: Size| bounds(),
        on_response: |_: &TextEditor, _: TextInputResponse| {},
    };
    single.resume(false);
    let mut field = single.field.borrow_mut();
    assert!(field.input.editor().is_focused());
    for action in [
        ClipboardAction::Copy,
        ClipboardAction::Cut,
        ClipboardAction::Paste,
    ] {
        assert!(matches!(
            field.input.clipboard_action(action),
            TextInputResponse::Ignored
        ));
    }
    assert_eq!(clipboard.read(16).unwrap(), b"initial");
    assert_eq!(field.input.editor().text(), "имя");
    field.route(&WindowEvent::Focused(true));
    assert!(matches!(
        field.input.clipboard_action(ClipboardAction::Copy),
        TextInputResponse::Copied
    ));
    assert_eq!(clipboard.read(16).unwrap(), "имя".as_bytes());
}

#[test]
fn invalid_access_options_fail_before_creating_an_event_loop() {
    for (name, value, reason) in [
        (" ", String::new(), AccessError::InvalidLabel),
        ("a\0b", "имя".to_owned(), AccessError::InvalidLabel),
        (
            "Note",
            format!("a{}", "\u{301}".repeat(128)),
            AccessError::GraphemeTooLong,
        ),
    ] {
        let field = input(&value, Default::default(), Default::default());
        let err = Application::new()
            .run_with_accessible_text_input(
                field,
                WindowsTextAccess::new(name),
                |_| bounds(),
                |_, _| unreachable!(),
            )
            .unwrap_err();
        assert!(
            matches!(err, ApplicationError::Ui(ApplicationUiError::TextAccess(
            WindowsTextError::Snapshot(error))) if error == reason)
        );
    }
}

#[test]
fn preview_or_edit_cannot_mask_an_oversized_grapheme_restored_on_cancel() {
    let oversized = format!("e{}", "\u{301}".repeat(128));
    for preedit in [true, false] {
        let mut field = input(&oversized, Default::default(), Default::default());
        let result = field.apply(|editor| {
            editor.select_all()?;
            if preedit {
                editor.set_preedit("東", None)
            } else {
                editor.replace_selection("東")
            }
        });
        assert!(matches!(result, TextInputResponse::Updated));
        assert_eq!(field.editor().display_text(), "東");
        assert_eq!(
            validate_initial(&field, "Note"),
            Err(AccessError::GraphemeTooLong)
        );
        assert_eq!(field.editor().original_text(), Some(oversized.as_str()));
    }
}

#[test]
fn hidden_edits_need_an_existing_session_and_never_grant_focus() {
    let mut field = input("е\u{301}🚀", Default::default(), Default::default());
    field.window_focused = false;
    let snapshot = field.access_snapshot("Имя", bounds()).unwrap();
    let select = snapshot.select_utf16(2, 4, TextAffinity::After).unwrap();
    let focus = request(Action::Focus, None);
    let blur = request(Action::Blur, None);
    for (req, hidden, focused) in [
        (&focus, true, false),
        (&blur, true, false),
        (&select, false, false),
        (&select, true, true),
        (&select, false, true),
    ] {
        assert!(matches!(
            action(&mut field, &snapshot, req, hidden, focused),
            Err(AccessError::Edit(TextEditError::Unfocused))
        ));
    }
    action(&mut field, &snapshot, &select, true, false).unwrap();
    let next = field.access_snapshot("Имя", bounds()).unwrap();
    assert_eq!(next.selection_utf16(), Some((2, 4)));
    let replace = request(Action::ReplaceSelectedText, Some("字"));
    assert!(matches!(
        action(&mut field, &snapshot, &replace, true, false),
        Err(AccessError::StaleSnapshot)
    ));
    action(&mut field, &next, &replace, true, false).unwrap();
    assert_eq!(field.editor().text(), "е\u{301}字");
    assert!(!field.window_focused && !field.ime_requested);
    field.set_focused(false);
    let end = field.access_snapshot("Имя", bounds()).unwrap();
    assert!(matches!(
        action(&mut field, &end, &replace, true, false),
        Err(AccessError::Edit(TextEditError::Unfocused))
    ));
}

#[test]
fn native_ime_keeps_its_selection_and_rejects_late_uia_edits() {
    let mut field = input("אב", Default::default(), Default::default());
    let old = field.access_snapshot("Note", bounds()).unwrap();
    let focus = request(Action::Focus, None);
    assert!(matches!(
        action(&mut field, &old, &focus, false, true),
        Ok(TextInputResponse::Ignored)
    ));
    field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("東京".into(), Some((0, 6)))));
    let preview = field.access_snapshot("Note", bounds()).unwrap();
    assert_eq!(preview.composition_utf16(), Some(2..4));
    let set = request(Action::SetValue, Some("X"));
    assert!(matches!(
        action(&mut field, &preview, &set, false, true),
        Err(AccessError::Composing)
    ));
    let cancel = request(Action::Blur, None);
    assert!(matches!(
        action(&mut field, &preview, &cancel, false, true),
        Ok(TextInputResponse::Blurred)
    ));
    field.handle_window_event(&WindowEvent::Ime(Ime::Commit("東京".into())));
    assert_eq!(field.editor().display_text(), "אב");
    let blurred = field.access_snapshot("Note", bounds()).unwrap();
    action(&mut field, &blurred, &focus, false, true).unwrap();
    assert!(matches!(
        action(&mut field, &old, &set, false, true),
        Err(AccessError::StaleSnapshot)
    ));
    field.handle_window_event(&WindowEvent::Focused(false));
    assert!(matches!(
        action(&mut field, &old, &set, false, false),
        Err(AccessError::Edit(TextEditError::Unfocused))
    ));
    assert_eq!(field.editor().text(), "אב");
}

#[test]
fn rejected_ime_extension_preserves_the_value_selection_and_undo_history() {
    let mut field = Field {
        input: input("a", Default::default(), Default::default()),
        failure: None,
    };
    field.input.replace_selection("e");
    field
        .route_accessible(&WindowEvent::Ime(Ime::Enabled))
        .unwrap();
    let selection = field.input.editor().selection();
    let scroll = field.input.scroll;
    let over = "\u{301}".repeat(128);
    for edit in [Ime::Preedit(over.clone(), None), Ime::Commit(over)] {
        assert!(matches!(
            field.route_accessible(&WindowEvent::Ime(edit)),
            Err(AccessError::GraphemeTooLong)
        ));
        assert!(field.failure.is_none());
        assert_eq!(field.input.editor().display_text(), "ae");
        assert_eq!(field.input.editor().selection(), selection);
        assert_eq!(field.input.scroll, scroll);
        let mut history = field.input.editor().clone();
        assert!(history.undo());
        assert_eq!(history.text(), "a");
    }
    let exact = WindowEvent::Ime(Ime::Commit("\u{301}".repeat(127)));
    assert!(matches!(
        field.route_accessible(&exact),
        Ok((TextInputResponse::Updated, true))
    ));
    let view = field.input.access_snapshot("Note", bounds()).unwrap();
    assert_eq!(view.text().len(), 256);
}

#[test]
#[ignore = "release timing for a selection and the next measured snapshot"]
fn selection_snapshot_cost() {
    use std::{hint::black_box, time::Instant};

    for (bytes, rounds) in [(64, 500), (16 * 1024, 25)] {
        let value = "ёж 🚀漢".repeat(bytes / 12) + &"x".repeat(bytes % 12);
        assert_eq!(value.len(), bytes);
        let mut field = input(&value, Default::default(), Default::default());
        let mut view = field.access_snapshot("Note", bounds()).unwrap();
        let end = value.encode_utf16().count();
        let start = Instant::now();
        for i in 0..rounds {
            let caret = if i % 2 == 0 { 0 } else { end };
            let set = view
                .select_utf16(caret, caret, TextAffinity::Before)
                .unwrap();
            action(&mut field, &view, &set, false, true).unwrap();
            view = black_box(field.access_snapshot("Note", bounds()).unwrap());
        }
        let mean = start.elapsed() / rounds;
        println!("{bytes} bytes, {rounds} selection updates, mean {mean:?}");
        assert_eq!(field.editor().text(), value);
    }
}

#[test]
#[ignore = "requires Windows, a WGPU adapter and a hidden HWND"]
fn one_provider_survives_repeated_resume_minimize_and_suspend() {
    struct Lifecycle(Option<Provider>);
    impl ApplicationHandler for Lifecycle {
        fn resumed(&mut self, events: &ActiveEventLoop) {
            let config = WindowConfig {
                width: 400,
                height: 160,
                ..Default::default()
            };
            let mut field = input("ёж", Default::default(), Default::default());
            field.handle_window_event(&WindowEvent::Ime(Ime::Enabled));
            field.handle_window_event(&WindowEvent::Ime(Ime::Preedit("東".into(), None)));
            let mut host = TextHost {
                app: ApplicationHost::new(Application::new().window(config)),
                surface: Single {
                    field: Rc::new(RefCell::new(Field {
                        input: field,
                        failure: None,
                    })),
                    bounds: |_: Size| bounds(),
                    on_response: |_: &TextEditor, _: TextInputResponse| {},
                },
                clip: Rect::default(),
                access: Some(self.0.take().unwrap()),
            };
            host.resumed(events);
            assert!(host.app.failure.is_none(), "{:?}", host.app.failure);
            let window = host.app.window.clone().unwrap();
            let id = window.raw().id();
            assert!(host.app.renderer.is_some());
            host.resumed(events);
            let adapter = host.access.as_ref().unwrap().adapter.as_ref().unwrap();
            assert!(Arc::ptr_eq(window.raw(), adapter.window()));
            assert!(!window.raw().has_focus() && window.raw().is_visible() == Some(false));
            assert!(!host.surface.field.borrow().input.ime_requested);
            let minimized = WindowEvent::Resized(PhysicalSize::new(0, 0));
            host.window_event(events, id, minimized);
            assert_eq!(host.clip.size, Size::new(0, 0));
            assert_eq!(
                host.app.renderer.as_ref().unwrap().state(),
                RendererState::Minimized
            );
            host.suspended(events);
            assert_eq!(
                host.surface.field.borrow().input.editor().display_text(),
                "ёж"
            );
            host.resumed(events);
            assert_ne!(host.clip.size, Size::new(0, 0));
            // Resume alone restores a drawable extent. Close without
            // acquiring a texture to cover early shutdown on Windows.
            assert_eq!(
                host.app.renderer.as_ref().unwrap().state(),
                RendererState::Ready
            );
            assert!(!host.surface.field.borrow().input.editor().is_focused());
            assert!(host.app.failure.is_none());
            host.exiting(events);
            assert!(host.access.is_none());
            // The same still-hidden window can accept a new adapter only after teardown.
            let view = host
                .surface
                .field
                .borrow()
                .input
                .access_snapshot("Note", host.clip)
                .unwrap();
            let _again = WindowsTextAdapter::attach(Arc::clone(window.raw()), view, || {}).unwrap();
            events.exit();
        }

        fn window_event(&mut self, _: &ActiveEventLoop, _: WindowId, _: WindowEvent) {}
    }
    let events = EventLoop::builder().with_any_thread(true).build().unwrap();
    let config = WindowsTextAccess::new("Note").with_hidden_window(|_| ControlFlow::Break(()));
    let mut test = Lifecycle(Some(Provider::new(config, events.create_proxy())));
    events.run_app(&mut test).unwrap();
    assert!(test.0.is_none());
}
