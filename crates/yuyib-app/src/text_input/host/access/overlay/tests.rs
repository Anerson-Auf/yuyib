use std::{cell::RefCell, rc::Rc};

use yuyib_input::{UiDpiPolicy, WinitUiAdapter};
use yuyib_platform::winit::event::{Ime, WindowEvent};
use yuyib_ui::{
    Point, Size, WidgetId,
    components::{button, column},
};
use yuyib_ui_text::{
    TextAffinity, TextEditor,
    accessibility::accesskit::{Action, ActionRequest},
};

use super::super::{TextSurface, controls::Controls};
use super::*;
use crate::{
    ApplicationUi,
    text_input::{
        host::overlay::Overlay,
        tests::{action as command, input},
    },
};

const CLIP: Rect = Rect {
    origin: Point::new(0, 0),
    size: Size::new(640, 480),
};

struct Session {
    id: u64,
    visible: bool,
    input: NativeTextInput,
    replies: Vec<TextInputResponse>,
}

impl NativeTextOverlay for Session {
    fn active_input(&mut self) -> Option<(u64, &str, &mut NativeTextInput)> {
        self.visible.then_some((self.id, "Поиск", &mut self.input))
    }

    fn on_text_response(&mut self, response: TextInputResponse) {
        self.replies.push(response);
    }
}

fn setup() -> (Rc<RefCell<Session>>, Overlay<Session>) {
    let session = Rc::new(RefCell::new(Session {
        id: 1,
        visible: true,
        input: input("a", Default::default(), Default::default()),
        replies: Vec::new(),
    }));
    (Rc::clone(&session), Overlay::new(session))
}

fn field(surface: &mut Overlay<Session>) -> Arc<TextSnapshot> {
    let window = surface.snapshot("Диалог", CLIP).unwrap();
    let tree = window.tree();
    let (id, node) = tree
        .nodes
        .iter()
        .find(|(_, n)| n.author_id() == Some("overlay"))
        .unwrap();
    assert_eq!(node.label(), Some("Поиск"));
    Arc::clone(window.field(*id).unwrap())
}

fn send(
    surface: &mut Overlay<Session>,
    snapshot: &Arc<TextSnapshot>,
    mut request: ActionRequest,
) -> Result<bool, AccessError> {
    request.target_node = snapshot.field_node();
    surface.action(Request {
        snapshot,
        request: &request,
        hidden: false,
        has_focus: true,
    })
}

#[test]
fn value_selection_and_control_blur_reach_the_same_layer_editor() {
    let (session, mut surface) = setup();
    let first = field(&mut surface);
    assert!(send(&mut surface, &first, command(Action::SetValue, Some("Я🚀"))).unwrap());
    let edit = field(&mut surface);
    assert_eq!(edit.field_node(), first.field_node());
    assert_eq!(edit.text(), "Я🚀");
    let select = edit.select_utf16(1, 3, TextAffinity::After).unwrap();
    assert!(send(&mut surface, &edit, select).unwrap());
    assert_eq!(field(&mut surface).selection_utf16(), Some((1, 3)));
    surface.blur_for_control();
    assert_eq!(field(&mut surface).selection_utf16(), None);
    let session = session.borrow();
    assert_eq!(session.input.editor().text(), "Я🚀");
    assert!(matches!(
        session.replies.as_slice(),
        [
            TextInputResponse::Updated,
            TextInputResponse::Updated,
            TextInputResponse::Blurred
        ]
    ));
}

#[test]
fn hidden_overlay_edits_only_an_existing_selection_without_window_focus() {
    let (session, mut surface) = setup();
    session.borrow_mut().input.window_focused = false;
    let active = field(&mut surface);
    let mut request = command(Action::SetValue, Some("новый"));
    request.target_node = active.field_node();
    assert!(
        surface
            .action(Request {
                snapshot: &active,
                request: &request,
                hidden: true,
                has_focus: false,
            })
            .unwrap()
    );
    let edit = field(&mut surface);
    assert_eq!(edit.text(), "новый");
    let mut focus = command(Action::Focus, None);
    focus.target_node = edit.field_node();
    assert!(
        surface
            .action(Request {
                snapshot: &edit,
                request: &focus,
                hidden: true,
                has_focus: false,
            })
            .is_err()
    );
    let session = session.borrow();
    assert!(matches!(
        session.replies.as_slice(),
        [TextInputResponse::Updated]
    ));
    assert!(!session.input.window_focused && !session.input.ime_requested);
}

#[test]
fn removal_clipping_and_same_name_replacement_retire_old_handles() {
    let (session, mut surface) = setup();
    let old = field(&mut surface);
    // A replacement may occur between publication and dequeue, with the
    // same text, name and selection. Check the owner before the next redraw.
    session.borrow_mut().id += 1;
    let write = || command(Action::SetValue, Some("late"));
    assert_eq!(
        send(&mut surface, &old, write()),
        Err(AccessError::StaleSnapshot)
    );
    let current = field(&mut surface);
    assert_ne!(current.field_node(), old.field_node());
    session.borrow_mut().visible = false;
    assert!(
        surface
            .snapshot("Диалог", CLIP)
            .unwrap()
            .field(current.field_node())
            .is_none()
    );
    session.borrow_mut().visible = true;
    let restored = field(&mut surface);
    assert_ne!(restored.field_node(), current.field_node());
    assert_eq!(
        send(&mut surface, &current, write()),
        Err(AccessError::StaleSnapshot)
    );
    assert!(
        !surface
            .snapshot("Диалог", Rect::default())
            .unwrap()
            .has_text_focus()
    );
    assert_eq!(
        send(&mut surface, &restored, write()),
        Err(AccessError::StaleSnapshot)
    );
    assert_eq!(session.borrow().input.editor().text(), "a");
    assert!(session.borrow().replies.is_empty());
}

#[test]
fn oversized_ime_preview_and_commit_leave_the_button_live_until_repair() {
    let (session, mut surface) = setup();
    let initial = field(&mut surface);
    let (tree, _) = column(WidgetId::new(0))
        .child(button(WidgetId::new(1), "Готово", ()))
        .build()
        .unwrap();
    let mut ui = ApplicationUi::new(tree).with_winit_input(
        WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap(),
        |_| {},
    );
    let mut controls = Controls::default();
    let over = "\u{301}".repeat(128);
    session
        .borrow_mut()
        .input
        .handle_window_event(&WindowEvent::Ime(Ime::Enabled));
    for ime in [Ime::Preedit(over.clone(), None), Ime::Commit(over)] {
        let event = WindowEvent::Ime(ime);
        assert_eq!(surface.route(&event, None), (false, false));
        // The application, and only the application, routes the Winit input.
        let mut session = session.borrow_mut();
        assert_eq!(session.input.editor().text(), "a");
        assert!(matches!(
            session.input.handle_window_event(&event),
            TextInputResponse::Updated
        ));
        assert_eq!(session.input.editor().display_text().len(), 257);
        drop(session);
        let mut window = surface.snapshot("Диалог", CLIP).unwrap();
        assert!(window.field(initial.field_node()).is_none());
        controls.append(&mut ui, CLIP, &mut window).unwrap();
        let tree = window.tree();
        let (id, button) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some("Готово"))
            .unwrap();
        assert!(!button.is_disabled());
        let mut click = command(Action::Click, None);
        click.target_node = *id;
        assert!(
            controls
                .apply(&mut ui, &mut surface, CLIP.size, &click, true, false)
                .unwrap()
        );
    }
    let mut state = session.borrow_mut();
    assert_eq!(state.input.editor().text().len(), 257);
    state.input.apply(TextEditor::select_all);
    state.input.replace_selection("исправлено");
    drop(state);
    let repaired = field(&mut surface);
    assert_ne!(initial.field_node(), repaired.field_node());
    assert_eq!(repaired.text(), "исправлено");
    assert!(session.borrow().replies.is_empty());
}
