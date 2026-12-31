use super::*;
use crate::{
    Dimension, KeyboardInput, LayoutConstraints, PointerInput, UiAction, UiInputState, UiResponse,
    UiTree, components::column, handle_input, handle_keyboard_input, layout_with_input_state,
};

const ID: WidgetId = WidgetId::new(72);
const AREA: Rect = Rect {
    origin: Point::new(-8, 7),
    size: Size::new(200, 150),
};
use MinimapAction::{PanTo, Select};

#[test]
fn markers_and_letterbox_hit_tests_share_the_same_transform() {
    let p = MinimapProjection::fit([10, 5], AREA).unwrap();
    assert_eq!(
        p.bounds(),
        Rect {
            origin: Point::new(-8, 32),
            size: Size::new(200, 100)
        }
    );
    assert_eq!(p.cell_at(Point::new(-8, 32)), Some([0, 0]));
    assert_eq!(p.cell_at(Point::new(191, 131)), Some([9, 4]));
    for point in [
        Point::new(192, 35),
        Point::new(-9, 33),
        Point::new(5, 31),
        Point::new(-5, 132),
    ] {
        assert_eq!(p.cell_at(point), None);
    }
    for width in 20..50 {
        for height in 24..45 {
            let fit = MinimapProjection::fit(
                [11, 7],
                Rect {
                    origin: AREA.origin,
                    size: Size::new(width, height),
                },
            )
            .unwrap();
            for y in 0..7 {
                for x in 0..11 {
                    assert_eq!(fit.cell_at(fit.marker([x, y]).unwrap()), Some([x, y]));
                }
            }
        }
    }
}

#[test]
fn camera_rectangle_is_clipped_and_invalid_transforms_never_wrap() {
    let p = MinimapProjection::fit([10, 5], AREA).unwrap();
    assert_eq!(
        p.viewport([-2., 1.25], [3.25, 8.]),
        Some(Rect {
            origin: Point::new(-8, 57),
            size: Size::new(65, 75)
        })
    );
    assert_eq!(p.viewport([-1., 0.], [99., 6.]), Some(p.bounds()));
    for max in [[f64::NAN, 0.], [f64::INFINITY, 1.], [0., 0.], [-1., 2.]] {
        assert_eq!(p.viewport([0., 0.], max), None);
    }
    assert_eq!(p.project([10., 1.]), None);
    assert_eq!(p.marker([0, 5]), None);
    assert_eq!(MinimapProjection::fit([0, 2], AREA), None);
    assert_eq!(MinimapProjection::fit([2, 2], Rect::default()), None);
    assert_eq!(
        MinimapProjection::fit(
            [2, 2],
            Rect {
                origin: Point::new(i32::MAX, 0),
                ..AREA
            }
        ),
        None
    );
    let tiny = MinimapProjection::fit([u32::MAX, 1], AREA).unwrap();
    assert_eq!(tiny.bounds().size, Size::new(200, 1));
    let huge = MinimapProjection::fit(
        [u32::MAX; 2],
        Rect {
            origin: Point::new(0, 0),
            size: Size::new(i32::MAX as u32, i32::MAX as u32),
        },
    )
    .unwrap();
    assert!(
        huge.cell_at(Point::new(i32::MAX - 1, i32::MAX - 1))
            .is_some()
    );
}

struct TestMap {
    map: Minimap,
    tree: UiTree,
    size: Size,
    state: UiInputState,
}

impl TestMap {
    fn new() -> Self {
        let map = Minimap::new(ID, [10, 5]).unwrap();
        let widget = map.widget().with_constraints(
            LayoutConstraints::auto()
                .with_width(Dimension::Fill)
                .with_height(Dimension::Fill),
        );
        let (tree, _) = column::<()>(WidgetId::new(0))
            .child(widget)
            .build()
            .unwrap();
        Self {
            map,
            tree,
            size: Size::new(100, 100),
            state: UiInputState::default(),
        }
    }
    fn send(&mut self, response: &UiResponse) -> Vec<MinimapAction> {
        response
            .actions()
            .iter()
            .filter_map(|a| {
                if let UiAction::Custom(event) = *a {
                    self.map.handle(event)
                } else {
                    None
                }
            })
            .collect()
    }
    fn mouse(&mut self, event: PointerInput) -> Vec<MinimapAction> {
        let layout = layout_with_input_state(&self.tree, self.size, &self.state).unwrap();
        let response = handle_input(&self.tree, &layout, &mut self.state, event).unwrap();
        self.send(&response)
    }
    fn key(&mut self, key: KeyboardInput) -> Vec<MinimapAction> {
        let layout = layout_with_input_state(&self.tree, self.size, &self.state).unwrap();
        let response = handle_keyboard_input(&self.tree, &layout, &mut self.state, key).unwrap();
        self.send(&response)
    }
}

#[test]
fn capture_outside_clamps_and_drag_back_never_commits_a_click() {
    use PointerInput::{Move, PrimaryDown, PrimaryUp};
    let mut t = TestMap::new();
    let at = Point::new(23, 56);
    assert!(t.mouse(PrimaryDown(at)).is_empty());
    assert_eq!(t.state.focused(), Some(ID));
    assert_eq!(t.mouse(Move(Point::new(-200, 999))), [PanTo([0, 4])]);
    assert!(t.mouse(Move(Point::new(-5, 101))).is_empty());
    assert_eq!(t.mouse(Move(at)), [PanTo([2, 3])]);
    assert!(t.mouse(PrimaryUp(at)).is_empty());
    assert!(t.mouse(PrimaryDown(at)).is_empty());
    assert_eq!(t.mouse(PrimaryUp(Point::new(25, 57))), [Select([2, 3])]);
    assert_eq!(t.map.cursor(), [2, 3]);
    t.mouse(PrimaryDown(Point::new(15, 24)));
    assert!(t.mouse(PrimaryUp(Point::new(15, 26))).is_empty());
    assert_eq!(t.map.hovered(), Some([1, 0]));
    assert_eq!(t.map.cursor(), [2, 3]);
}

#[test]
fn resize_or_cancellation_drops_the_old_gesture() {
    use PointerInput::{PrimaryDown, PrimaryUp};
    let mut t = TestMap::new();
    let at = Point::new(30, 40);
    t.mouse(PrimaryDown(at));
    t.size = Size::new(200, 100);
    assert!(t.mouse(PrimaryUp(at)).is_empty());
    t.mouse(PrimaryDown(at));
    assert!(t.map.navigate(Navigation::Escape));
    assert!(t.mouse(PrimaryUp(at)).is_empty());
    t.mouse(PrimaryDown(at));
    assert_eq!(t.mouse(PrimaryUp(at)), [Select([1, 2])]);
}

#[test]
fn tab_arrows_and_activation_do_not_depend_on_hover() {
    let mut t = TestMap::new();
    assert!(t.key(KeyboardInput::Tab).is_empty());
    assert_eq!(t.state.focused(), Some(ID));
    assert!(!t.map.navigate(Navigation::Up));
    assert!(t.map.navigate(Navigation::End));
    assert!(t.map.navigate(Navigation::PageDown));
    assert!(!t.map.navigate(Navigation::Right));
    assert!(!t.map.navigate(Navigation::Down));
    assert!(t.mouse(PointerInput::Move(Point::new(31, 35))).is_empty());
    assert_eq!(t.map.hovered(), Some([3, 1]));
    assert_eq!(t.key(KeyboardInput::Enter), [Select([9, 4])]);
    assert!(t.map.navigate(Navigation::Left));
    assert_eq!(t.key(KeyboardInput::Space), [Select([8, 4])]);
    assert_eq!(
        t.map.handle(UiCustomEvent::Activated(WidgetId::new(999))),
        None
    );
}
