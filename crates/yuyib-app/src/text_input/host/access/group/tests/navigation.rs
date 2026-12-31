use std::{cell::Cell, num::NonZeroU32};

use super::super::super::controls::Controls;
use super::*;
use crate::ApplicationUi;
use yuyib_input::{UiDpiPolicy, WinitUiAdapter};
use yuyib_ui::{
    Dimension, LayoutConstraints, WidgetId,
    components::{ListKeys, UniformList, button, column},
};

const FIRST: WidgetId = WidgetId::new(1);
const LIST: WidgetId = WidgetId::new(2);
const LOCKED: WidgetId = WidgetId::new(3);
const BASE: u64 = 10;

fn stroke(code: KeyCode) -> KeyStroke<'static> {
    KeyStroke {
        key: PhysicalKey::Code(code),
        state: ElementState::Pressed,
        text: None,
        repeat: false,
        synthetic: false,
    }
}

fn layer(selected: Rc<Cell<Option<WidgetId>>>) -> ApplicationUi {
    let order = ListKeys::new((BASE..BASE + 100_000).map(WidgetId::new).collect()).unwrap();
    let adapter = WinitUiAdapter::new(UiDpiPolicy::PhysicalPixels).unwrap();
    ApplicationUi::from_components(adapter, CLIENT.size, move |command, state, size| {
        if let Some(id) = command {
            selected.set(Some(id));
        }
        let row = LayoutConstraints::auto()
            .with_width(Dimension::Fill)
            .with_height(Dimension::Points(24));
        let list = UniformList::new(
            LIST,
            order.len(),
            NonZeroU32::new(24).unwrap(),
            size.height.saturating_sub(48).min(96),
        )?;
        Ok(column(WidgetId::new(0))
            .child(button(FIRST, "Вид", FIRST).with_constraints(row))
            .child(
                button(LOCKED, "Печать", LOCKED)
                    .with_constraints(row)
                    .with_enabled(false),
            )
            .child(list.keyed_rows(state, &order, |i, key| {
                button(key, format!("Слой {i}"), key)
            })?))
    })
    .unwrap()
}

fn press(
    surface: &mut impl TextSurface,
    ui: &mut ApplicationUi,
    controls: &mut Controls,
    code: KeyCode,
    clip: Rect,
) -> Option<WidgetId> {
    assert!(controls.navigate(surface, ui, clip, stroke(code)).unwrap());
    let mut snapshot = surface.snapshot("Слои", clip).unwrap();
    controls.append(ui, clip, &mut snapshot).unwrap();
    let focused = ui.input_state().unwrap().focused();
    assert_eq!(focused.is_none(), snapshot.has_text_focus());
    if let Some(id) = focused {
        let tree = snapshot.tree();
        let node = tree
            .nodes
            .iter()
            .find(|(key, _)| *key == tree.focus)
            .unwrap();
        assert_eq!(
            node.1.author_id(),
            Some(ApplicationUi::automation_id(id).as_str())
        );
        assert!(ui.cached_layout().unwrap().visible_bounds(id).is_some());
    }
    focused
}

#[test]
fn editors_controls_and_a_virtual_list_share_focus_and_survive_live_resize() {
    let group = Rc::new(RefCell::new(group()));
    let mut surface = GroupSurface {
        group: group.clone(),
        bounds: |_: &str, _: Size, _: f64| CLIENT,
        on_response: |_: &mut NativeTextGroup, _: &str, _: TextInputResponse| {},
    };
    let selected = Rc::new(Cell::new(None));
    let mut ui = layer(selected.clone());
    let mut controls = Controls::new([(LIST, "Слои".to_owned())].into());
    assert!(
        !controls
            .navigate(&mut surface, &mut ui, CLIENT, stroke(KeyCode::Home))
            .unwrap()
    );
    let mut tab = stroke(KeyCode::Tab);
    tab.repeat = true;
    assert!(
        controls
            .navigate(&mut surface, &mut ui, CLIENT, tab)
            .unwrap()
    );
    tab.repeat = false;
    tab.synthetic = true;
    assert!(
        controls
            .navigate(&mut surface, &mut ui, CLIENT, tab)
            .unwrap()
    );
    assert_eq!(group.borrow().focused(), Some("name"));
    assert_eq!(
        press(&mut surface, &mut ui, &mut controls, KeyCode::Tab, CLIENT),
        None
    );
    assert_eq!(group.borrow().focused(), Some("note"));
    event(&mut group.borrow_mut(), WindowEvent::Ime(Ime::Enabled));
    event(
        &mut group.borrow_mut(),
        WindowEvent::Ime(Ime::Preedit("東京".into(), Some((0, 6)))),
    );
    assert_eq!(
        press(&mut surface, &mut ui, &mut controls, KeyCode::Tab, CLIENT),
        Some(FIRST)
    );
    assert_eq!(group.borrow().focused(), None);
    assert_eq!(
        group.borrow().get("note").unwrap().editor().display_text(),
        "אב"
    );
    for (key, index) in [
        (KeyCode::Tab, 0),
        (KeyCode::ArrowDown, 1),
        (KeyCode::PageDown, 5),
        (KeyCode::End, 99_999),
        (KeyCode::ArrowUp, 99_998),
    ] {
        assert_eq!(
            press(&mut surface, &mut ui, &mut controls, key, CLIENT),
            Some(WidgetId::new(BASE + index))
        );
    }
    assert!(selected.get().is_none());
    let compact = Rect {
        size: Size::new(280, 96),
        ..CLIENT
    };
    surface.resize(compact, 1.0);
    let mut snapshot = surface.snapshot("Слои", compact).unwrap();
    controls.append(&mut ui, compact, &mut snapshot).unwrap();
    let row = WidgetId::new(BASE + 99_998);
    assert_eq!(ui.input_state().unwrap().focused(), Some(row));
    assert!(ui.cached_layout().unwrap().visible_bounds(row).is_some());
    let _ = ui
        .input
        .as_mut()
        .unwrap()
        .adapter
        .handle_key_code(KeyCode::Enter.into(), ElementState::Pressed);
    // The pending activation belongs to the row before Tab, not to the field.
    assert_eq!(
        press(&mut surface, &mut ui, &mut controls, KeyCode::Tab, compact),
        None
    );
    assert_eq!(selected.get(), Some(row));
    assert_eq!(group.borrow().focused(), Some("name"));
    event(
        &mut group.borrow_mut(),
        WindowEvent::ModifiersChanged(ModifiersState::SHIFT.into()),
    );
    let back = press(&mut surface, &mut ui, &mut controls, KeyCode::Tab, compact).unwrap();
    assert!(
        ui.input_state()
            .unwrap()
            .list_keys(LIST)
            .unwrap()
            .index_of(back)
            .is_some()
    );
    assert_eq!(
        press(&mut surface, &mut ui, &mut controls, KeyCode::Tab, compact),
        Some(FIRST)
    );
    group
        .borrow_mut()
        .set_state("note", TextFieldState::Disabled)
        .unwrap();
    assert_eq!(
        press(&mut surface, &mut ui, &mut controls, KeyCode::Tab, compact),
        None
    );
    assert_eq!(group.borrow().focused(), Some("name"));
}

#[test]
fn a_clipped_list_and_disabled_control_cannot_trap_tab() {
    let fields = Rc::new(RefCell::new(group()));
    fields
        .borrow_mut()
        .set_state("note", TextFieldState::Hidden)
        .unwrap();
    let mut surface = GroupSurface {
        group: fields.clone(),
        bounds: |_: &str, _: Size, _: f64| CLIENT,
        on_response: |_: &mut NativeTextGroup, _: &str, _: TextInputResponse| {},
    };
    let mut ui = layer(Rc::new(Cell::new(None)));
    let mut controls = Controls::new([(LIST, "Слои".to_owned())].into());
    let clip = Rect {
        size: Size::new(320, 48),
        ..CLIENT
    };
    surface.resize(clip, 1.0);
    assert_eq!(
        press(&mut surface, &mut ui, &mut controls, KeyCode::Tab, clip),
        Some(FIRST)
    );
    assert_eq!(
        press(&mut surface, &mut ui, &mut controls, KeyCode::Tab, clip),
        None
    );
    assert_eq!(fields.borrow().focused(), Some("name"));
    event(&mut fields.borrow_mut(), WindowEvent::Focused(false));
    assert!(
        !controls
            .navigate(&mut surface, &mut ui, clip, stroke(KeyCode::Tab))
            .unwrap()
    );
    assert!(ui.input_state().unwrap().focused().is_none());
}
