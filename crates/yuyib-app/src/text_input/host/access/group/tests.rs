use std::{cell::RefCell, rc::Rc};

use yuyib_input::KeyStroke;
use yuyib_platform::winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, Ime, MouseButton, WindowEvent},
    keyboard::{KeyCode, PhysicalKey},
};
use yuyib_ui::Size;
use yuyib_ui_text::{
    TextAffinity, TextEditError,
    accessibility::accesskit::{Action, ActionData, ActionRequest, TreeId},
};

use super::super::{Request, TextSurface};
use super::{surface::GroupSurface, *};
use crate::text_input::tests::input;

mod navigation;

const CLIENT: Rect = Rect {
    origin: Point::new(0, 0),
    size: Size::new(640, 480),
};

fn field(value: &str) -> NativeTextInput {
    let mut field = input(value, Default::default(), Default::default());
    field.set_focused(false);
    field
}

fn group() -> NativeTextGroup {
    let mut group = NativeTextGroup::new();
    group.insert("name", "Слой", field("е\u{301}🚀")).unwrap();
    group.insert("note", "Слой", field("אב")).unwrap();
    group.focus("name").unwrap();
    group.clip = Some(CLIENT);
    group
        .route(&WindowEvent::Focused(true), &mut Vec::new())
        .unwrap();
    group
}

fn view(group: &mut NativeTextGroup, key: &str) -> Arc<TextSnapshot> {
    group.snapshot("Layers", group.clip.unwrap()).unwrap();
    group.entries[group.index(key).unwrap()]
        .snapshot
        .clone()
        .unwrap()
}

fn send(
    group: &mut NativeTextGroup,
    snapshot: &Arc<TextSnapshot>,
    request: &ActionRequest,
) -> Result<Replies, AccessError> {
    let mut replies = Replies::new();
    group.apply(
        Request {
            snapshot,
            request,
            has_focus: true,
            hidden: false,
        },
        &mut replies,
    )?;
    Ok(replies)
}

fn command(snapshot: &TextSnapshot, action: Action, text: Option<&str>) -> ActionRequest {
    ActionRequest {
        target_tree: TreeId::ROOT,
        target_node: snapshot.field_node(),
        action,
        data: text.map(|s| ActionData::Value(s.into())),
    }
}

fn key(group: &mut NativeTextGroup, code: KeyCode, text: Option<&str>, repeat: bool) -> Replies {
    let mut replies = Replies::new();
    assert!(
        group
            .key(
                KeyStroke {
                    key: PhysicalKey::Code(code),
                    state: ElementState::Pressed,
                    repeat,
                    text,
                    synthetic: false
                },
                &mut replies
            )
            .unwrap()
    );
    replies
}

fn event(group: &mut NativeTextGroup, event: WindowEvent) -> Replies {
    let mut replies = Replies::new();
    group.route(&event, &mut replies).unwrap();
    replies
}

#[test]
fn clipboard_requires_window_focus_and_follows_only_the_active_visible_field() {
    use yuyib_ui_text::clipboard::{MemoryClipboard, TextClipboard};
    let clipboard = Arc::new(MemoryClipboard::new(64));
    clipboard.write("initial").unwrap();
    let mut group = NativeTextGroup::new();
    for (id, value) in [("title", "Слой"), ("target", "")] {
        let mut input = field(value);
        input.set_clipboard(Some(clipboard.clone()));
        group.insert(id, id, input).unwrap();
    }
    group.focus("title").unwrap();
    group.clip = Some(CLIENT);
    assert!(key(&mut group, KeyCode::Paste, None, false).is_empty());
    assert_eq!(group.get("title").unwrap().editor().text(), "Слой");
    event(&mut group, WindowEvent::Focused(true));
    event(
        &mut group,
        WindowEvent::ModifiersChanged(ModifiersState::CONTROL.into()),
    );
    key(&mut group, KeyCode::KeyA, None, false);
    let selected = view(&mut group, "title");
    assert!(matches!(
        key(&mut group, KeyCode::Insert, None, false)[..],
        [(_, TextInputResponse::Copied)]
    ));
    assert!(Arc::ptr_eq(&selected, &view(&mut group, "title")));
    assert_eq!(clipboard.read(64).unwrap(), "Слой".as_bytes());
    clipboard.write("\0").unwrap();
    assert!(matches!(
        key(&mut group, KeyCode::KeyV, None, false)[..],
        [(
            _,
            TextInputResponse::Rejected(TextEditError::ControlCharacter)
        )]
    ));
    assert!(Arc::ptr_eq(&selected, &view(&mut group, "title")));
    key(&mut group, KeyCode::KeyC, None, false);
    event(
        &mut group,
        WindowEvent::ModifiersChanged(ModifiersState::empty().into()),
    );
    key(&mut group, KeyCode::Tab, None, false);
    assert_eq!(group.focused(), Some("target"));
    event(
        &mut group,
        WindowEvent::ModifiersChanged(ModifiersState::SHIFT.into()),
    );
    assert!(key(&mut group, KeyCode::Insert, None, true).is_empty());
    key(&mut group, KeyCode::Insert, None, false);
    assert_eq!(group.get("target").unwrap().editor().text(), "Слой");
    group.set_state("target", TextFieldState::Hidden).unwrap();
    clipboard.write("other").unwrap();
    assert_eq!(group.focused(), None);
    assert!(group.focus("target").is_err());
    group.focus("title").unwrap();
    key(&mut group, KeyCode::Insert, None, false);
    assert_eq!(group.get("target").unwrap().editor().text(), "Слой");
    assert_eq!(group.get("title").unwrap().editor().text(), "other");
}

#[test]
fn clipboard_never_publishes_a_cut_rejected_by_the_accessible_grapheme_limit() {
    use yuyib_ui_text::clipboard::{MemoryClipboard, TextClipboard};
    // Both sides fit separately, but deleting LF would create a 257-byte grapheme.
    let text = format!("a{}\n{}", "\u{301}".repeat(100), "\u{301}".repeat(28));
    let clipboard = Arc::new(MemoryClipboard::new(64));
    clipboard.write("unchanged").unwrap();
    let mut input = field(&text);
    input.set_clipboard(Some(clipboard.clone()));
    let mut group = NativeTextGroup::new();
    group.insert("title", "Title", input).unwrap();
    group.focus("title").unwrap();
    group.clip = Some(CLIENT);
    event(&mut group, WindowEvent::Focused(true));
    let initial = view(&mut group, "title");
    let select = initial.select_utf16(102, 101, TextAffinity::After).unwrap();
    send(&mut group, &initial, &select).unwrap();
    let selected = view(&mut group, "title");
    let key = KeyStroke {
        key: KeyCode::Cut.into(),
        state: ElementState::Pressed,
        text: None,
        repeat: false,
        synthetic: false,
    };
    let mut replies = Replies::new();
    assert_eq!(
        group.key(key, &mut replies),
        Err(AccessError::GraphemeTooLong)
    );
    assert!(replies.is_empty());
    assert_eq!(clipboard.read(64).unwrap(), b"unchanged");
    assert!(Arc::ptr_eq(&selected, &view(&mut group, "title")));
    let editor = group.get("title").unwrap().editor();
    assert_eq!(editor.text(), text);
    assert_eq!(editor.selection().range(), 201..202);
    assert!(!editor.clone().undo());
    assert!(
        group
            .key(
                KeyStroke {
                    key: KeyCode::Copy.into(),
                    ..key
                },
                &mut replies
            )
            .unwrap()
    );
    assert_eq!(clipboard.read(64).unwrap(), b"\n");
}

#[test]
fn endpoints_are_local_and_only_explicit_focus_switches_the_owner() {
    let mut group = group();
    let first = view(&mut group, "name");
    let second = view(&mut group, "note");
    let set = command(&second, Action::SetValue, Some("wrong"));
    assert!(matches!(
        send(&mut group, &second, &set),
        Err(AccessError::Edit(TextEditError::Unfocused))
    ));
    assert!(matches!(
        send(&mut group, &first, &set),
        Err(AccessError::WrongTarget)
    ));
    let mut other = second.select_utf16(0, 2, TextAffinity::Before).unwrap();
    other.target_node = first.field_node();
    assert!(matches!(
        send(&mut group, &first, &other),
        Err(AccessError::InvalidPosition)
    ));
    assert_eq!(group.focused(), Some("name"));
    let select = first.select_utf16(4, 2, TextAffinity::Before).unwrap();
    send(&mut group, &first, &select).unwrap();
    let selected = view(&mut group, "name");
    assert_eq!(selected.selection_utf16(), Some((4, 2)));
    assert!(Arc::ptr_eq(&second, &view(&mut group, "note")));
    let focus = command(&second, Action::Focus, None);
    let replies = send(&mut group, &second, &focus).unwrap();
    assert!(matches!(
        replies[..],
        [
            (_, TextInputResponse::Blurred),
            (_, TextInputResponse::Updated)
        ]
    ));
    assert_eq!(group.focused(), Some("note"));
    assert!(matches!(
        send(&mut group, &selected, &select),
        Err(AccessError::StaleSnapshot)
    ));
    let note = view(&mut group, "note");
    send(
        &mut group,
        &note,
        &command(&note, Action::SetValue, Some("東京")),
    )
    .unwrap();
    assert_eq!(group.get("note").unwrap().editor().text(), "東京");
    group.focus("name").unwrap();
    assert_eq!(view(&mut group, "name").selection_utf16(), Some((4, 2)));
    assert_eq!(group.get("name").unwrap().editor().text(), "е\u{301}🚀");
}

#[test]
fn removed_hidden_disabled_and_replaced_fields_cannot_replay_actions() {
    let mut group = group();
    let stale = view(&mut group, "note");
    let focus = command(&stale, Action::Focus, None);
    group.set_state("note", TextFieldState::Disabled).unwrap();
    let locked = view(&mut group, "note");
    assert!(matches!(
        send(&mut group, &locked, &focus),
        Err(AccessError::Edit(TextEditError::Unfocused))
    ));
    assert_eq!(group.focus("note"), Err(TextGroupError::Unavailable));
    group.set_state("note", TextFieldState::Hidden).unwrap();
    assert!(
        group
            .snapshot("Layers", CLIENT)
            .unwrap()
            .field(stale.field_node())
            .is_none()
    );
    group.set_state("note", TextFieldState::Enabled).unwrap();
    assert_eq!(view(&mut group, "note").field_node(), stale.field_node());
    assert!(matches!(
        send(&mut group, &stale, &focus),
        Err(AccessError::StaleSnapshot)
    ));
    let old = view(&mut group, "note");
    let removed = group.remove("note").unwrap();
    assert_eq!(group.focus("note"), Err(TextGroupError::UnknownId));
    group.insert("note", "Подпись", removed).unwrap();
    let current = view(&mut group, "note");
    assert_ne!(old.field_node(), current.field_node());
    assert!(matches!(
        send(&mut group, &old, &focus),
        Err(AccessError::StaleSnapshot)
    ));
    assert!(matches!(
        send(&mut group, &current, &focus),
        Err(AccessError::WrongTarget)
    ));
    assert_eq!(group.focused(), Some("name"));
    group.set_state("name", TextFieldState::Hidden).unwrap();
    assert_eq!(group.focused(), None);
    assert_eq!(key(&mut group, KeyCode::Tab, None, false).len(), 1);
    assert_eq!(group.focused(), Some("note"));
}

#[test]
fn tab_cancels_preedit_and_an_old_repeat_cannot_edit_the_next_field() {
    let mut group = group();
    key(&mut group, KeyCode::KeyD, Some("д"), false);
    event(&mut group, WindowEvent::Ime(Ime::Enabled));
    event(
        &mut group,
        WindowEvent::Ime(Ime::Preedit("東京".into(), Some((0, 6)))),
    );
    let preview = view(&mut group, "name");
    assert_eq!(preview.composition_utf16(), Some(5..7));
    let select = preview.select_utf16(0, 2, TextAffinity::Before).unwrap();
    assert!(matches!(
        send(&mut group, &preview, &select),
        Err(AccessError::Composing)
    ));
    let bad = view(&mut group, "note");
    assert!(matches!(
        send(&mut group, &bad, &command(&bad, Action::Focus, Some("x"))),
        Err(AccessError::UnsupportedAction)
    ));
    assert!(group.get("name").unwrap().editor().marked_range().is_some());
    key(&mut group, KeyCode::Tab, None, false);
    assert!(key(&mut group, KeyCode::Tab, None, true).is_empty());
    assert!(key(&mut group, KeyCode::KeyD, Some("д"), true).is_empty());
    assert_eq!(group.focused(), Some("note"));
    assert_eq!(
        group.get("name").unwrap().editor().display_text(),
        "е\u{301}🚀д"
    );
    event(&mut group, WindowEvent::Ime(Ime::Commit("東京".into())));
    assert_eq!(group.get("note").unwrap().editor().text(), "אב");
    event(&mut group, WindowEvent::Ime(Ime::Enabled));
    event(&mut group, WindowEvent::Ime(Ime::Commit("漢".into())));
    assert_eq!(group.get("note").unwrap().editor().text(), "אב漢");
    event(
        &mut group,
        WindowEvent::ModifiersChanged(ModifiersState::SHIFT.into()),
    );
    key(&mut group, KeyCode::Tab, None, false);
    assert_eq!(group.focused(), Some("name"));
    event(
        &mut group,
        WindowEvent::ModifiersChanged(ModifiersState::CONTROL.into()),
    );
    key(&mut group, KeyCode::KeyZ, None, false);
    assert_eq!(group.get("name").unwrap().editor().text(), "е\u{301}🚀");
    assert_eq!(group.get("note").unwrap().editor().text(), "אב漢");
}

#[test]
fn retained_control_focus_releases_only_the_current_editor_at_fractional_dpi() {
    use super::super::controls::Controls;
    use crate::ApplicationUi;
    use yuyib_input::{UiDpiPolicy, WinitUiAdapter};
    use yuyib_ui::{
        Dimension, LayoutConstraints, WidgetId,
        components::{button, column},
    };
    use yuyib_ui_text::accessibility::accesskit::Role;

    let group = Rc::new(RefCell::new(group()));
    let previous = view(&mut group.borrow_mut(), "name");
    let mut replies = Vec::new();
    let mut surface = GroupSurface {
        group: Rc::clone(&group),
        bounds: |key: &str, size: Size, scale: f64| Rect {
            origin: Point::new(0, (if key == "name" { 40.0 } else { 120.0 } * scale) as i32),
            size: Size::new(size.width, 72),
        },
        on_response: |_: &mut NativeTextGroup, key: &str, response| {
            replies.push((key.to_owned(), response))
        },
    };
    surface.resize(CLIENT, 1.5);
    let (tree, _) = column(WidgetId::new(0))
        .child(
            button(WidgetId::new(1), "Вид", ()).with_constraints(
                LayoutConstraints::auto()
                    .with_width(Dimension::Fill)
                    .with_height(Dimension::Points(32)),
            ),
        )
        .build()
        .unwrap();
    let mut ui = ApplicationUi::new(tree).with_winit_input(
        WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap(),
        |_| {},
    );
    let mut controls = Controls::default();
    let mut initial = surface.snapshot("Слои", CLIENT).unwrap();
    controls.append(&mut ui, CLIENT, &mut initial).unwrap();
    let tree = initial.tree();
    let (id, button) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.role() == Role::Button)
        .unwrap();
    assert_eq!(
        button.bounds().unwrap().width(),
        f64::from(CLIENT.size.width)
    );
    assert_eq!(button.bounds().unwrap().height(), 32.);
    assert_eq!(tree.focus, previous.field_node());
    let request = ActionRequest {
        action: Action::Focus,
        target_tree: TreeId::ROOT,
        target_node: *id,
        data: None,
    };
    controls
        .apply(&mut ui, &mut surface, CLIENT.size, &request, false, true)
        .unwrap();
    let mut next = surface.snapshot("Слои", CLIENT).unwrap();
    controls.append(&mut ui, CLIENT, &mut next).unwrap();
    assert_eq!(next.tree().focus, *id);
    assert_eq!(group.borrow().focused(), None);
    assert!(matches!(replies.as_slice(), [(key, TextInputResponse::Blurred)] if key == "name"));
    assert_eq!(group.borrow().get("note").unwrap().editor().text(), "אב");
}

#[test]
fn resize_dpi_hit_and_clipping_use_one_physical_viewport() {
    let group = Rc::new(RefCell::new(group()));
    let mut surface = GroupSurface {
        group: Rc::clone(&group),
        bounds: |key: &str, size: Size, scale: f64| Rect {
            origin: Point::new(
                (10.0 * scale) as i32,
                if key == "name" {
                    0
                } else {
                    (80.0 * scale) as i32
                },
            ),
            size: Size::new(size.width - 40, 70),
        },
        on_response: |_: &mut NativeTextGroup, _: &str, _: TextInputResponse| {},
    };
    surface.resize(CLIENT, 1.0);
    let a = view(&mut group.borrow_mut(), "name");
    let b = view(&mut group.borrow_mut(), "note");
    surface.resize(CLIENT, 1.5);
    let updated = view(&mut group.borrow_mut(), "name");
    assert_eq!(a.field_node(), updated.field_node());
    assert_eq!(updated.caret().unwrap().x0 - a.caret().unwrap().x0, 5.0);
    let request = command(&b, Action::Focus, None);
    assert!(matches!(
        send(&mut group.borrow_mut(), &b, &request),
        Err(AccessError::StaleSnapshot)
    ));
    let moved = WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(60.0, 155.0),
    };
    let pressed = WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        button: MouseButton::Left,
        state: ElementState::Pressed,
    };
    surface.route(&moved, None);
    assert_eq!(surface.route(&pressed, None), (true, true));
    assert_eq!(group.borrow().focused(), Some("note"));
    let mut narrow = CLIENT;
    narrow.size.height = 156;
    surface.resize(narrow, 1.5);
    let clipped = view(&mut group.borrow_mut(), "note");
    assert_eq!(clipped.tree().nodes[1].1.bounds().unwrap().y1, 156.0);
    narrow.size.height = 90;
    surface.resize(narrow, 1.5);
    assert_eq!(group.borrow().focused(), None);
    assert!(
        surface
            .snapshot("Layers", narrow)
            .unwrap()
            .field(b.field_node())
            .is_none()
    );
    assert_eq!(
        group.borrow_mut().focus("note"),
        Err(TextGroupError::Unavailable)
    );
    surface.resize(Rect::default(), 2.0);
    assert_eq!(
        surface
            .snapshot("Layers", Rect::default())
            .unwrap()
            .tree()
            .nodes
            .len(),
        1
    );
    surface.resize(CLIENT, 2.0);
    assert_eq!(group.borrow().focused(), None);
    assert_eq!(
        view(&mut group.borrow_mut(), "note").field_node(),
        b.field_node()
    );
}

#[test]
fn disabled_and_hidden_fields_skip_traversal_and_late_focus_after_window_blur() {
    let mut group = group();
    group.insert("locked", "Locked", field("3")).unwrap();
    group.insert("other", "Other", field("4")).unwrap();
    group.set_state("locked", TextFieldState::Disabled).unwrap();
    group.set_state("note", TextFieldState::Hidden).unwrap();
    let pending = view(&mut group, "other");
    let focus = command(&pending, Action::Focus, None);
    key(&mut group, KeyCode::Tab, None, false);
    assert_eq!(group.focused(), Some("other"));
    key(&mut group, KeyCode::Tab, None, false);
    assert_eq!(group.focused(), Some("name"));
    view(&mut group, "other");
    assert!(matches!(
        send(&mut group, &pending, &focus),
        Err(AccessError::StaleSnapshot)
    ));
    event(&mut group, WindowEvent::Focused(false));
    let pending = view(&mut group, "other");
    assert_eq!(group.focus("name"), Err(TextGroupError::Unavailable));
    assert!(key(&mut group, KeyCode::Tab, None, false).is_empty());
    event(&mut group, WindowEvent::Focused(true));
    view(&mut group, "other");
    assert!(matches!(
        send(&mut group, &pending, &focus),
        Err(AccessError::StaleSnapshot)
    ));
    assert_eq!(group.focused(), None);
}

#[test]
fn hidden_probe_rejects_focus_and_inactive_writes_but_preserves_the_document_session() {
    let mut group = group();
    group.hidden_window = true;
    group.window_focused = false;
    for entry in &mut group.entries {
        entry.field.input.window_focused = false;
    }
    let second = view(&mut group, "note");
    for request in [
        command(&second, Action::Focus, None),
        command(&second, Action::SetValue, Some("bad")),
    ] {
        let hidden = Request {
            snapshot: &second,
            request: &request,
            hidden: true,
            has_focus: false,
        };
        assert!(matches!(
            group.apply(hidden, &mut Vec::new()),
            Err(AccessError::Edit(TextEditError::Unfocused))
        ));
    }
    assert_eq!(group.focused(), Some("name"));
    group.focus("note").unwrap();
    let second = view(&mut group, "note");
    let set = command(&second, Action::SetValue, Some("新"));
    group
        .apply(
            Request {
                snapshot: &second,
                request: &set,
                hidden: true,
                has_focus: false,
            },
            &mut Vec::new(),
        )
        .unwrap();
    assert_eq!(group.get("note").unwrap().editor().text(), "新");
    assert!(
        group
            .entries
            .iter()
            .all(|e| !e.field.input.window_focused && !e.field.input.ime_requested)
    );
}

#[test]
fn empty_single_line_accepts_one_grapheme_and_submits_only_its_own_value() {
    let mut group = group();
    let limits = TextEditLimits {
        max_bytes: 4,
        max_lines: 1,
        max_history: 1,
    };
    let mut empty = input("", limits, Default::default());
    empty.set_focused(false);
    group.insert("title", "Заголовок", empty).unwrap();
    group.focus("title").unwrap();
    let title = view(&mut group, "title");
    assert_eq!(title.selection_utf16(), Some((0, 0)));
    assert!(title.caret().is_some());
    for (value, error) in [
        ("東京", TextEditError::TooManyBytes),
        ("\n", TextEditError::TooManyLines),
    ] {
        assert!(matches!(
            send(&mut group, &title, &command(&title, Action::SetValue, Some(value))),
            Err(AccessError::Edit(reason)) if reason == error
        ));
        assert!(Arc::ptr_eq(&title, &view(&mut group, "title")));
    }
    key(&mut group, KeyCode::KeyE, Some("е\u{301}"), false);
    let new = view(&mut group, "title");
    assert_eq!(new.selection_utf16(), Some((2, 2)));
    assert!(matches!(
        new.select_utf16(0, 1, TextAffinity::After),
        Err(AccessError::InvalidPosition)
    ));
    let replies = key(&mut group, KeyCode::Enter, None, false);
    assert!(matches!(replies[..], [(_, TextInputResponse::Submitted)]));
    assert_eq!(group.focused(), None);
    assert_eq!(group.get("title").unwrap().editor().text(), "е\u{301}");
    assert_eq!(group.get("note").unwrap().editor().text(), "אב");
}

#[test]
fn oversized_native_cluster_rolls_back_without_publishing_a_partial_edit() {
    let mut group = group();
    let old = view(&mut group, "name");
    let note = view(&mut group, "note");
    let mut replies = Replies::new();
    let marks = "\u{301}".repeat(126);
    let stroke = KeyStroke {
        key: PhysicalKey::Code(KeyCode::KeyE),
        state: ElementState::Pressed,
        repeat: false,
        text: Some(&marks),
        synthetic: false,
    };
    assert_eq!(
        group.key(stroke, &mut replies),
        Err(AccessError::GraphemeTooLong)
    );
    assert!(replies.is_empty());
    assert!(Arc::ptr_eq(&old, &view(&mut group, "name")));
    assert!(Arc::ptr_eq(&note, &view(&mut group, "note")));
    let select = old.select_utf16(2, 4, TextAffinity::After).unwrap();
    send(&mut group, &old, &select).unwrap();
    let editor = group.get("name").unwrap().editor();
    assert_eq!(editor.selection().range(), 4..8);
    assert!(!editor.clone().undo());
}

#[test]
fn registration_limits_are_atomic_and_focus_does_not_follow_a_reused_key() {
    let mut group = group();
    for key in ["", "a\0", "д", "a b", &"x".repeat(65)] {
        assert_eq!(
            group.insert(key, "Слой", field("x")),
            Err(TextGroupError::InvalidId)
        );
    }
    assert_eq!(
        group.insert("name", "Имя", field("x")),
        Err(TextGroupError::DuplicateId)
    );
    assert_eq!(
        group.insert("bad", " ", field("x")),
        Err(TextGroupError::Snapshot(AccessError::InvalidLabel))
    );
    assert_eq!(
        group.insert("big", &"я".repeat(129), field("")),
        Err(TextGroupError::BudgetExceeded)
    );
    assert_eq!(
        group.insert(
            "active",
            "two",
            input("new", Default::default(), Default::default())
        ),
        Err(TextGroupError::FocusConflict)
    );
    let mut big = input(
        "x",
        TextEditLimits {
            max_bytes: 16 * 1024 + 1,
            ..Default::default()
        },
        Default::default(),
    );
    big.set_focused(false);
    assert_eq!(
        group.insert("big", "Value", big),
        Err(TextGroupError::BudgetExceeded)
    );
    for i in 2..NativeTextGroup::MAX_FIELDS {
        group
            .insert(&format!("field.{i}"), "Слой", field(""))
            .unwrap();
    }
    assert_eq!(
        group.insert("one.more", "Слой", field("")),
        Err(TextGroupError::FieldLimit)
    );
    assert_eq!(group.focused(), Some("name"));
    let removed = group.remove("name").unwrap();
    group.insert("name", "Слой", removed).unwrap();
    assert_eq!(group.focused(), None);
    let old = view(&mut group, "note");
    group.remove("note").unwrap();
    group.last_instance = u32::MAX;
    assert_eq!(
        group.insert("note", "Слой", field("")),
        Err(TextGroupError::FieldLimit)
    );
    assert!(
        group
            .snapshot("Layers", CLIENT)
            .unwrap()
            .field(old.field_node())
            .is_none()
    );
}

#[test]
fn blur_callback_can_hide_or_replace_the_next_target_before_delivery() {
    for remove in [false, true] {
        let group = Rc::new(RefCell::new(group()));
        let mut delivered = Vec::new();
        let mut surface = GroupSurface {
            group: Rc::clone(&group),
            bounds: |_: &str, _: Size, _: f64| CLIENT,
            on_response: |fields: &mut NativeTextGroup, key: &str, response: TextInputResponse| {
                delivered.push(key.to_owned());
                if matches!(response, TextInputResponse::Blurred) {
                    if remove {
                        fields.remove("note").unwrap();
                        fields.insert("note", "Слой", field("new")).unwrap();
                    } else {
                        fields.set_state("note", TextFieldState::Hidden).unwrap();
                    }
                }
            },
        };
        let old = view(&mut group.borrow_mut(), "note");
        let focus = command(&old, Action::Focus, None);
        assert!(
            surface
                .action(Request {
                    snapshot: &old,
                    request: &focus,
                    hidden: false,
                    has_focus: true
                })
                .unwrap()
        );
        let next = surface.snapshot("Layers", CLIENT).unwrap();
        assert!(next.field(old.field_node()).is_none());
        assert_eq!(group.borrow().focused(), None);
        assert_eq!(
            group.borrow().get("note").unwrap().editor().text(),
            if remove { "new" } else { "אב" }
        );
        assert_eq!(delivered, ["name"]);
    }
}

#[test]
fn non_tab_repeats_and_ime_cannot_follow_a_removed_editor() {
    let mut group = group();
    key(&mut group, KeyCode::KeyD, Some("д"), false);
    event(&mut group, WindowEvent::Ime(Ime::Enabled));
    event(
        &mut group,
        WindowEvent::Ime(Ime::Preedit("仮".into(), Some((0, 3)))),
    );
    group.entries[0].field.input.ime_requested = true;
    let removed = group.remove("name").unwrap();
    assert!(group.reset_ime && !removed.ime_requested && !removed.ime_enabled);
    assert_eq!(removed.editor().display_text(), "е\u{301}🚀д");
    group.focus("note").unwrap();
    key(&mut group, KeyCode::KeyD, Some("д"), true);
    event(&mut group, WindowEvent::Ime(Ime::Commit("仮".into())));
    assert_eq!(group.get("note").unwrap().editor().text(), "אב");
    event(&mut group, WindowEvent::Ime(Ime::Enabled));
    event(
        &mut group,
        WindowEvent::Ime(Ime::Preedit("次".into(), None)),
    );
    key(&mut group, KeyCode::Escape, None, false);
    assert_eq!(group.focused(), Some("note"));
    key(&mut group, KeyCode::Escape, None, false);
    assert_eq!(group.focused(), None);
}

#[test]
#[ignore = "requires a WGPU adapter for offscreen readback"]
fn selection_paints_only_its_field_and_retired_controls_leave_no_pixels() {
    use yuyib_render::{ClearColor, OffscreenRenderer};

    let fields = Rc::new(RefCell::new(group()));
    let mut surface = GroupSurface {
        group: Rc::clone(&fields),
        bounds: |key: &str, _: Size, _: f64| Rect {
            origin: Point::new(8, if key == "name" { 8 } else { 88 }),
            size: Size::new(304, 64),
        },
        on_response: |_: &mut NativeTextGroup, _: &str, _: TextInputResponse| {},
    };
    let clip = Rect {
        origin: Point::new(0, 0),
        size: Size::new(320, 160),
    };
    surface.resize(clip, 1.0);
    let mut gpu = OffscreenRenderer::new(320, 160).unwrap();
    let clear = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
    let mut capture = || {
        let frame = gpu
            .render_and_capture_rgba8(clear, |frame| fields.borrow_mut().draw(frame))
            .unwrap();
        assert!(surface.take_failure().is_none());
        frame.into_pixels()
    };
    let half = 320 * 80 * 4;
    let blank = |pixels: &[u8]| pixels.as_chunks::<4>().0.iter().all(|p| p[..3] == [0; 3]);
    let before = capture();
    // The inactive second field has neither a caret nor a selection.
    // Its only light pixels are the glyphs.
    assert!(
        before[half..]
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3].iter().all(|c| *c > 160))
    );
    let name = view(&mut fields.borrow_mut(), "name");
    let caret = name.caret().unwrap();
    let select = name.select_utf16(0, 2, TextAffinity::After).unwrap();
    send(&mut fields.borrow_mut(), &name, &select).unwrap();
    let selected = view(&mut fields.borrow_mut(), "name");
    let after = capture();
    assert!(
        after[half..] == before[half..],
        "selection changed the other field"
    );
    for rect in [caret, selected.selection_rects()[0]] {
        let mut changed = 0;
        for y in rect.y0.ceil() as usize..rect.y1.floor() as usize {
            for x in rect.x0.ceil() as usize..rect.x1.floor() as usize {
                let offset = (y * 320 + x) * 4;
                changed += usize::from(before[offset..offset + 4] != after[offset..offset + 4]);
            }
        }
        assert!(changed > 0, "missing pixel change at {rect:?}");
    }
    fields.borrow_mut().focus("note").unwrap();
    let switched = capture();
    assert!(switched[half..] != after[half..], "missing focus change");
    fields
        .borrow_mut()
        .set_state("name", TextFieldState::Hidden)
        .unwrap();
    let hidden = capture();
    assert!(blank(&hidden[..half]));
    assert!(
        hidden[half..] == switched[half..],
        "hiding the first field changed the second"
    );
    fields.borrow_mut().remove("note").unwrap();
    assert!(blank(&capture()));
}

#[test]
#[ignore = "release timing for eight fields, one active editor and incremental publication"]
fn group_update_cost() {
    use std::{hint::black_box, time::Instant};
    for bytes in [64, 16 * 1024] {
        let value = "ёж 🚀漢".repeat(bytes / 12) + &"x".repeat(bytes % 12);
        assert_eq!(value.len(), bytes);
        let mut group = NativeTextGroup::new();
        for i in 0..NativeTextGroup::MAX_FIELDS {
            group.insert(&i.to_string(), "Слой", field(&value)).unwrap();
        }
        group.focus("0").unwrap();
        group.clip = Some(CLIENT);
        event(&mut group, WindowEvent::Focused(true));
        let mut last = group.snapshot("Layers", CLIENT).unwrap();
        let mut current = view(&mut group, "0");
        let end = value.encode_utf16().count();
        let rounds = if bytes == 64 { 500 } else { 25 };
        let start = Instant::now();
        for i in 0..rounds {
            let caret = if i % 2 == 0 { 0 } else { end };
            send(
                &mut group,
                &current,
                &current
                    .select_utf16(caret, caret, TextAffinity::Before)
                    .unwrap(),
            )
            .unwrap();
            let next = group.snapshot("Layers", CLIENT).unwrap();
            current = next.field(current.field_node()).unwrap().clone();
            let delta = black_box(next.update_from(&last));
            assert_eq!(delta.nodes.len(), current.tree().nodes.len());
            last = next;
        }
        println!(
            "8 fields x {bytes} bytes, {rounds} updates with tree delta, mean {:?}",
            start.elapsed() / rounds
        );
        let start = Instant::now();
        for _ in 0..rounds {
            let replies = key(&mut group, KeyCode::Tab, None, false);
            assert_eq!(replies.len(), 2);
            let next = group.snapshot("Layers", CLIENT).unwrap();
            let delta = black_box(next.update_from(&last));
            assert_eq!(
                delta
                    .nodes
                    .iter()
                    .filter(|(_, node)| node.author_id().is_some())
                    .count(),
                2
            );
            last = next;
        }
        println!(
            "8 fields x {bytes} bytes, {rounds} Tab switches with tree delta, mean {:?}",
            start.elapsed() / rounds
        );
    }
}
