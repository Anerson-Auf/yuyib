use super::*;
use model::{Action, Field};
use yuyib::{
    platform::winit::{
        dpi::PhysicalPosition,
        event::{DeviceId, ElementState, MouseButton},
    },
    ui::{Rect, WidgetId},
};

fn board() -> Board {
    Board::new(
        DialogueFile::decode(walk::STORY.as_bytes()).unwrap(),
        None,
        None,
    )
}
fn tick(e: &mut Editor, size: Size) {
    e.update(size, Duration::ZERO).unwrap();
}
fn app(size: Size) -> Editor {
    let mut e = Editor::new(board(), size, false).unwrap();
    tick(&mut e, size);
    e
}

fn pointer(e: &mut Editor, [x, y]: [f64; 2]) {
    e.event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: PhysicalPosition::new(x, y),
    });
}
fn mouse(e: &mut Editor, state: ElementState) {
    e.event(&WindowEvent::MouseInput {
        device_id: DeviceId::dummy(),
        button: MouseButton::Left,
        state,
    });
}
fn drag(e: &mut Editor, from: [f64; 2], to: [f64; 2]) {
    pointer(e, from);
    mouse(e, ElementState::Pressed);
    pointer(e, to);
    mouse(e, ElementState::Released);
    tick(e, e.surface);
}
fn button(e: &mut Editor, id: u64) {
    let r =
        e.ui.cached_layout()
            .unwrap()
            .bounds(WidgetId::new(id))
            .unwrap_or_else(|| panic!("missing control {id}"));
    let at = center(r);
    drag(e, at, at);
}
fn center(r: Rect) -> [f64; 2] {
    [
        f64::from(r.origin.x) + r.size.width as f64 / 2.,
        f64::from(r.origin.y) + r.size.height as f64 / 2.,
    ]
}

fn act(e: &mut Editor, a: Action) {
    e.state.borrow_mut().dispatch(a);
    tick(e, e.surface);
}

fn card(e: &Editor, index: usize) -> [f64; 2] {
    let state = e.state.borrow();
    let g = &state.b.graph;
    let [x, y] = g.layout.at[index];
    let [x, y] = g.cam.project([x + 100., y + 52.]);
    [x, y + panels::split(e.surface).graph.origin.y as f64]
}

#[test]
fn edits_keep_the_selected_branch_valid_and_undo_restores_the_original() {
    let mut b = board();
    let original = b.file().clone();
    b.perform(Action::Open(0));
    b.perform(Action::Link(0));
    b.perform(Action::Select(2));
    assert_eq!(b.selected, 2);
    assert_eq!(
        b.file().nodes[0].choices[0].next,
        Some(b.file().nodes[2].id.clone())
    );
    b.perform(Action::Undo);
    assert_eq!(b.file(), &original);
    assert!(!b.history.dirty());
    b.perform(Action::Redo);
    b.perform(Action::Write(Field::NewNode(None)));
    b.submit("На берегу зажёгся свет.".into());
    assert_eq!(b.file().nodes.len(), original.nodes.len() + 1);
    assert_eq!(b.selected, original.nodes.len());
    b.perform(Action::Write(Field::NewChoice));
    b.submit("К пирсу".into());
    assert_eq!(b.choice, Some(0));
    b.perform(Action::End(0));
    assert!(b.history.dirty());
    assert!(!b.try_close());
    b.perform(Action::Cancel);
    assert!(!b.exit);
    assert!(b.history.dirty());
}

#[test]
fn a_new_document_is_closeable_but_a_draft_survives_close_cancellation() {
    let mut b = board();
    assert!(b.try_close());
    b.perform(Action::Write(Field::Text));
    assert!(!b.try_close());
    b.perform(Action::Cancel);
    assert_eq!(b.field, Some(Field::Text));
    b.perform(Action::Cancel);
    assert!(b.try_close());
}

#[test]
fn preview_rolls_back_flags_without_changing_the_published_model() {
    let mut b = board();
    let file = b.file().clone();
    b.perform(Action::Preview);
    for cmd in [0, 1, 0] {
        b.perform(Action::Choose(cmd));
    }
    let play = b.play.as_ref().unwrap();
    assert_eq!(play.visible(), &[0, 2]);
    assert!(play.used(0, 0));
    b.perform(Action::Back);
    assert_eq!(b.selected, 2);
    b.perform(Action::Cancel);
    assert!(b.play.is_none());
    assert_eq!(b.file(), &file);
    assert!(!b.history.dirty());
}

#[test]
fn a_search_can_find_nodes_off_the_visible_canvas() {
    let mut b = board();
    b.graph.resize([480., 320.]);
    b.update_search("Спасатели".into());
    assert_eq!(b.results.len(), 1);
    assert_eq!(
        b.file().nodes[b.selected].speaker.as_deref(),
        Some("Спасатели")
    );
    assert!(b.graph.cam.zoom >= 0.65);
    b.update_search("#остров".into());
    assert!(b.results.is_empty());
}

#[test]
fn real_controls_edit_text_and_return_to_the_same_selection() {
    let mut e = app(panels::SIZE);
    button(&mut e, 20);
    assert_eq!(e.state.borrow().b.selected, 1);
    button(&mut e, 23);
    let name = "Шторм утих. Ты где?";
    e.state
        .borrow_mut()
        .active
        .as_mut()
        .unwrap()
        .input
        .replace_selection(name);
    button(&mut e, 50);
    assert_eq!(e.state.borrow().b.file().nodes[1].text, name);
    button(&mut e, 12);
    assert!(!e.state.borrow().b.history.dirty());
    button(&mut e, 13);
    assert_eq!(e.state.borrow().b.file().nodes[1].text, name);
}

#[test]
fn card_pan_click_overlap_rejection_and_focus_loss_are_independent() {
    let mut e = app(panels::SIZE);
    let p = card(&e, 2);
    drag(&mut e, p, p);
    assert_eq!(e.state.borrow().b.selected, 2);
    let q = card(&e, 0);
    drag(&mut e, p, q);
    assert_eq!(card(&e, 2), p);
    drag(&mut e, p, [p[0] + 14., p[1] + 6.]);
    assert_ne!(card(&e, 2), p);
    let moved = card(&e, 2);
    pointer(&mut e, moved);
    mouse(&mut e, ElementState::Pressed);
    pointer(&mut e, [p[0] + 26., p[1]]);
    tick(&mut e, panels::SIZE);
    e.event(&WindowEvent::Focused(false));
    mouse(&mut e, ElementState::Released);
    tick(&mut e, panels::SIZE);
    assert_eq!(card(&e, 2), moved);
    assert!(!e.state.borrow().b.history.dirty());
}

#[test]
fn compact_controls_are_inside_the_inspector_at_phone_and_desktop_widths() {
    let mut e = app(panels::SIZE);
    for [w, h] in [
        [272, 400],
        [320, 568],
        [375, 812],
        [640, 480],
        [768, 560],
        [910, 400],
        [1190, 720],
        [1416, 820],
    ] {
        let size = Size::new(w, h);
        tick(&mut e, size);
        let areas = panels::split(size);
        for id in [20, 21, 22, 23, 24, 25, 26, 27, 200] {
            let r =
                e.ui.cached_layout()
                    .unwrap()
                    .bounds(WidgetId::new(id))
                    .unwrap();
            assert!(
                r.origin.y >= areas.detail.origin.y
                    && r.origin.y + r.size.height as i32 <= areas.footer.origin.y,
                "{id} at {size:?} {r:?}"
            );
        }
    }
}

#[path = "tests/surface.rs"]
mod surface;

#[path = "tests/geometry.rs"]
mod geometry;

#[path = "tests/editing.rs"]
mod editing;
