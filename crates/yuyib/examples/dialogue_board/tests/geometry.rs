use super::*;
use yuyib::{
    gameplay::dialogue::json::{Choice, Node},
    ui::Point,
    ui_render::UiClipRect,
};

fn check_controls(e: &Editor) {
    let size = e.surface;
    let areas = panels::split(size);
    let ui = e.ui.cached_layout().unwrap();
    let mut controls = Vec::new();
    // Include disabled controls such as Back on page one. They still occupy space.
    for &widget in ui.paint_order() {
        let id = widget.get();
        let region = match id {
            _ if widget == CANVAS => areas.graph,
            11..=16 => Rect {
                origin: Point::new(0, 0),
                size: Size::new(size.width, areas.graph.origin.y.try_into().unwrap()),
            },
            10 | 40..=43 => areas.tools,
            20..=27 | 30..=33 | 70 | 71 | 83 | 100..=131 | 200..=231 => areas.detail,
            _ => continue,
        };
        let r = ui.bounds(widget).unwrap();
        assert_eq!(
            UiClipRect::new(region).intersection(r),
            Some(r),
            "control {id} outside {region:?} at {size:?}"
        );
        for &(other, bounds) in &controls {
            assert!(
                UiClipRect::new(bounds).intersection(r).is_none(),
                "{other} {bounds:?} overlaps {id} {r:?} at {size:?}"
            );
        }
        controls.push((id, r));
    }
    let playing = e.state.borrow().b.play.is_some();
    let required = if playing { 30..=31 } else { 20..=27 };
    for id in required {
        assert!(
            controls.iter().any(|&(n, _)| n == id),
            "missing {id} at {size:?}"
        );
    }
    let answers = if playing { 100..132 } else { 200..232 };
    assert!(
        controls.iter().any(|(id, _)| answers.contains(id)),
        "no answers at {size:?}"
    );
}

fn check_sizes(e: &mut Editor, paged: bool) {
    for [w, h] in [[272, 400], [480, 560], [910, 420]] {
        tick(e, Size::new(w, h));
        check_controls(e);
        if paged {
            button(e, 71);
            assert_eq!(e.state.borrow().b.page, 1);
            check_controls(e);
            button(e, 70);
            assert_eq!(e.state.borrow().b.page, 0);
        }
    }
}

#[test]
fn compact_controls_do_not_overlap_on_either_page_in_edit_and_play() {
    let mut e = app(panels::SIZE);
    check_sizes(&mut e, false);
    {
        let b = &mut e.state.borrow_mut().b;
        let count = b.file().nodes[b.selected].choices.len();
        for i in 1..=12 {
            b.perform(Action::Write(Field::NewChoice));
            b.submit(format!("Другой ответ {i}"));
            b.perform(Action::Cancel);
        }
        assert_eq!(b.file().nodes[b.selected].choices.len(), count + 12);
    }
    check_sizes(&mut e, true);
    act(&mut e, Action::Preview);
    assert!(e.state.borrow().b.play.is_some());
    check_sizes(&mut e, true);
}

#[test]
fn fitted_chain_accepts_a_click_on_a_single_painted_pixel() {
    let file = DialogueFile {
        version: 1,
        id: "chain".into(),
        start: "0".into(),
        nodes: (0..512)
            .map(|i| Node {
                id: i.to_string(),
                speaker: None,
                text: "Шаг".into(),
                enter: vec![],
                choices: vec![Choice {
                    id: format!("c{i}"),
                    text: "Далее".into(),
                    next: (i < 511).then(|| (i + 1).to_string()),
                    requires: vec![],
                    effects: vec![],
                }],
            })
            .collect(),
    };
    file.build().unwrap();
    let size = Size::new(1126, 545);
    let mut e = Editor::new(Board::new(file, None, None), size, false).unwrap();
    tick(&mut e, size);
    act(&mut e, Action::Fit);
    let index = 256;
    let pixel = {
        let state = e.state.borrow();
        let graph = &state.b.graph;
        // The odd viewport height centres the entire row between integer coordinates.
        let [x, y] = graph.cam.project(graph.layout.at[index]);
        let [width, height] = layout::CARD.map(|v| v * graph.cam.zoom);
        assert!((0.5..1.5).contains(&width) && height < 1. && y.round() < y);
        let local = [x.round(), y.round()];
        assert!(
            graph
                .atlas
                .as_ref()
                .is_none_or(|map| map.world(local).is_none())
        );
        let origin = panels::split(size).graph.origin;
        [
            local[0] + f64::from(origin.x),
            local[1] + f64::from(origin.y),
        ]
    };
    drag(&mut e, pixel, pixel);
    assert_eq!(e.state.borrow().b.selected, index);
}

#[test]
fn cancelling_pan_restores_automatic_fit_on_resize() {
    let mut e = app(panels::SIZE);
    act(&mut e, Action::Fit);
    let before = card(&e, 0);
    let top = f64::from(panels::split(e.surface).graph.origin.y);
    pointer(&mut e, [8., top + 8.]);
    mouse(&mut e, ElementState::Pressed);
    pointer(&mut e, [58., top + 38.]);
    tick(&mut e, panels::SIZE);
    assert_ne!(card(&e, 0), before);
    act(&mut e, Action::Cancel);
    mouse(&mut e, ElementState::Released);
    tick(&mut e, panels::SIZE);
    assert_eq!(card(&e, 0), before);

    tick(&mut e, Size::new(480, 560));
    let resized = [0, 2].map(|i| card(&e, i));
    act(&mut e, Action::Fit);
    assert_eq!(resized, [0, 2].map(|i| card(&e, i)));
}
