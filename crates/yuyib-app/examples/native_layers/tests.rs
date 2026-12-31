use std::{cell::RefCell, rc::Rc, time::Duration};

use yuyib_app::ApplicationUi;
use yuyib_platform::winit::{
    dpi::PhysicalPosition,
    event::{DeviceId, ElementState, MouseButton, WindowEvent},
};
use yuyib_ui::{Size, WidgetId, components::Navigation};

use super::{
    model::{BASE, COUNT, Command, Layers},
    panel::{self, LIST, SIZE, SORT, STARS},
};

fn click(ui: &mut ApplicationUi, size: Size, id: WidgetId) {
    let area = ui.layout_for(size).unwrap().visible_bounds(id).unwrap();
    let center = PhysicalPosition::new(
        f64::from(area.origin.x) + f64::from(area.size.width) * 0.5,
        f64::from(area.origin.y) + f64::from(area.size.height) * 0.5,
    );
    let _ = ui.handle_window_event(&WindowEvent::CursorMoved {
        device_id: DeviceId::dummy(),
        position: center,
    });
    for state in [ElementState::Pressed, ElementState::Released] {
        let _ = ui.handle_window_event(&WindowEvent::MouseInput {
            device_id: DeviceId::dummy(),
            state,
            button: MouseButton::Left,
        });
    }
    ui.update_input(size, Duration::ZERO).unwrap();
}

#[test]
fn filter_commits_once_and_favorites_follow_the_record_across_sort_and_search() {
    let mut model = Layers::new().unwrap();
    let id = WidgetId::new(BASE + 1);
    let initial = model.keys.clone();
    assert!(model.edit("", false, None));
    model.update(None).unwrap();
    assert!(std::ptr::eq(initial.as_slice(), model.keys.as_slice()));
    assert!(!model.edit("", false, None));
    model.update(Some(Command::Star(id, true))).unwrap();
    assert!(std::ptr::eq(initial.as_slice(), model.keys.as_slice()));
    assert!(model.edit("  набережная ФОНАРИ ", false, None));
    model.update(None).unwrap();
    assert_eq!(model.keys.len(), 10_000);
    assert!(!model.edit("набережная фонари", false, None));
    model.update(Some(Command::Reverse)).unwrap();
    assert_eq!(model.keys.index_of(id), Some(9_999));
    model.update(Some(Command::Favorites(true))).unwrap();
    assert_eq!(model.keys.as_slice(), &[id]);
    model.update(Some(Command::Star(id, false))).unwrap();
    assert!(model.keys.is_empty());
    assert!(model.edit("№ 091857", false, None));
    model.update(None).unwrap();
    assert_eq!(model.keys.as_slice(), &[WidgetId::new(BASE + 91_857)]);
    for query in ["0", "100001", "18446744073709551615", "неизвестно"] {
        model.edit(query, false, None);
        model.update(None).unwrap();
        assert!(model.keys.is_empty());
    }
}

#[test]
fn compact_panel_clips_overscan_and_keeps_the_search_box_clear() {
    let data = Rc::new(RefCell::new(Layers::new().unwrap()));
    let mut ui = panel::ui(data).unwrap();
    assert!(ui.navigate_list(LIST, Navigation::End, SIZE).unwrap());
    for size in [
        SIZE,
        Size::new(280, 210),
        Size::new(0, 0),
        Size::new(320, 420),
        Size::new(1400, 810),
    ] {
        let field = panel::search(size);
        ui.layout_for(size).unwrap();
        let layout = ui.cached_layout().unwrap();
        let state = ui.input_state().unwrap();
        let rows: Vec<_> = state.visible_list_rows(layout, LIST).collect();
        if size.width == 0 {
            assert!(rows.is_empty());
            continue;
        }
        let focused = rows.last().unwrap();
        assert!(focused.focused);
        assert_eq!(focused.id, WidgetId::new(BASE + COUNT));
        assert_eq!(focused.count, 100_000);
        assert!(rows.len() <= size.height as usize / 34 + 1);
        for row in rows {
            assert_eq!(row.bounds.origin.x, field.origin.x);
            assert!(row.bounds.origin.y >= field.origin.y + field.size.height as i32);
            assert_eq!(row.bounds.size.width, field.size.width);
            assert!(row.bounds.origin.y + row.bounds.size.height as i32 <= size.height as i32);
        }
        assert!(ui.tree().widget_count() <= 38);
    }
}

#[test]
fn a_row_click_changes_its_check_state_and_the_filter_leaves_no_stale_actions() {
    let data = Rc::new(RefCell::new(Layers::new().unwrap()));
    let mut ui = panel::ui(data.clone()).unwrap();
    let first = WidgetId::new(BASE + 1);
    click(&mut ui, SIZE, first);
    assert!(data.borrow().stars.contains(&first));
    click(&mut ui, SIZE, STARS);
    assert_eq!(data.borrow().keys.len(), 6);
    click(&mut ui, SIZE, SORT);
    assert_eq!(data.borrow().keys.index_of(first), Some(5));
    click(&mut ui, SIZE, first);
    assert_eq!(data.borrow().keys.len(), 5);
    assert_ne!(ui.input_state().unwrap().focused(), Some(first));
    data.borrow_mut().edit("нет такого", false, None);
    ui.component_refresh().unwrap().request();
    let layout = ui.layout_for(SIZE).unwrap();
    assert!(layout.visible_bounds(first).is_none());
    assert!(layout.visible_bounds(LIST).is_none());
    assert_eq!(ui.input_state().unwrap().focused(), None);
}

#[cfg(windows)]
#[test]
#[ignore = "Windows fonts and a WGPU adapter for offscreen readback"]
fn search_and_rows_paint_together_before_and_after_a_narrow_resize() {
    use super::window::{self, BACKGROUND};
    use yuyib_app::TextInputResponse;
    use yuyib_render::OffscreenRenderer;

    let data = Rc::new(RefCell::new(Layers::new().unwrap()));
    let (mut ui, mut field) = window::build(data.clone()).unwrap();
    let refresh = ui.component_refresh().unwrap();
    let mut gpu = OffscreenRenderer::new(SIZE.width, SIZE.height).unwrap();
    for (size, query) in [
        (SIZE, ""),
        (Size::new(320, 394), "Фонари"),
        (
            Size::new(244, 270),
            "Сверхдлинный запрос без совпадений, который прокручивается",
        ),
        (Size::new(720, 340), "91857"),
    ] {
        if size.width == 720 {
            // A new device must replace the field's old GPU resources too.
            gpu = OffscreenRenderer::new(size.width, size.height).unwrap();
        } else if size != SIZE {
            gpu.resize(size.width, size.height).unwrap();
        }
        field.set_bounds(panel::search(size)).unwrap();
        use yuyib_platform::winit::keyboard::{KeyCode, ModifiersState};
        field.handle_window_event(&WindowEvent::ModifiersChanged(
            ModifiersState::CONTROL.into(),
        ));
        for state in [ElementState::Pressed, ElementState::Released] {
            field.handle_key(KeyCode::KeyA.into(), state, None);
        }
        field.handle_window_event(&WindowEvent::ModifiersChanged(
            ModifiersState::empty().into(),
        ));
        let response = field.replace_selection(query);
        assert!(matches!(
            response,
            TextInputResponse::Updated | TextInputResponse::Ignored
        ));
        if window::update(&mut data.borrow_mut(), field.editor(), response) {
            refresh.request();
        }
        let image = gpu
            .render_and_capture_rgba8(BACKGROUND, |frame| {
                field.draw(frame).unwrap();
                ui.render_to_frame(frame).unwrap();
            })
            .unwrap();
        let text_pixels = |top: u32, bottom: u32| {
            let stride = size.width as usize * 4;
            image.pixels()[top as usize * stride..bottom as usize * stride]
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[0] > 145 && p[1] > 145)
                .count()
        };
        let field = panel::search(size);
        let top = field.origin.y as u32;
        let bottom = top + field.size.height;
        assert!(text_pixels(top, bottom) > 20);
        assert!(text_pixels(bottom + 10, bottom + 42) > 20);
        assert_eq!(text_pixels(bottom, bottom + 10), 0);
        let visible = ui
            .input_state()
            .unwrap()
            .visible_list_rows(ui.cached_layout().unwrap(), LIST)
            .count();
        assert_eq!(visible == 0, data.borrow().keys.is_empty());
    }
}
