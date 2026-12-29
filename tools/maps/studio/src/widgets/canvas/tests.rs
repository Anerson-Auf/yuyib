use super::*;
#[test]
fn zoom_preserves_pointer_target_and_fit_is_bounded() {
    let mut v = View::default();
    let map = Map::demo();
    let rect = Rect::from_min_size(pos2(80., 92.), vec2(616., 483.));
    v.layout(rect, &map);
    let c = Cell::new(3, 5);
    let pos = v.origin(rect, &map) + vec2(3.5, 5.5) * v.step();
    assert_eq!(v.locate(rect, &map, pos), Some(c));
    v.zoom_at(1.7, pos - rect.center());
    v.layout(rect, &map);
    assert_eq!(v.locate(rect, &map, pos), Some(c));
    assert!(v.locate(rect, &map, rect.min - vec2(1., 1.)).is_none());
    v.focus(&map, Cell::new(25, 17));
    v.layout(rect, &map);
    assert_eq!(v.locate(rect, &map, rect.center()), Some(Cell::new(25, 17)));
    v.fit();
    v.layout(rect, &map);
    assert!(v.step() * 26. <= rect.width() && v.step() * 18. <= rect.height());
}
