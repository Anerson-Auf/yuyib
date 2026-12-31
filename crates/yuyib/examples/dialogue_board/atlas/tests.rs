use super::*;

fn centre([x, y, w, h]: Rect) -> Point {
    [x + w / 2., y + h / 2.]
}

fn near(point: Point, expected: Point) {
    assert!(
        (0..2).all(|i| (point[i] - expected[i]).abs() < 1e-7),
        "{point:?} != {expected:?}"
    );
}

#[test]
fn small_story_needs_a_map_only_when_clipped() {
    let at = [
        [0., 140.],
        [288., 0.],
        [288., 140.],
        [288., 280.],
        [576., 0.],
        [576., 140.],
        [576., 280.],
    ];
    let mut cam = Camera::default();
    let size = [840., 400.];
    cam.pan([48., 20.]);
    assert!(Atlas::new(&at, &cam, size).is_none());
    cam.pan([1., 0.]);
    let map = Atlas::new(&at, &cam, size).unwrap();
    let window = map.window.unwrap();
    near(
        map.world([window[0] + window[2], window[1]]).unwrap(),
        [791., 0.],
    );
    for small in [[479., 320.], [480., 319.], [f64::NAN, 400.]] {
        assert!(Atlas::new(&at, &cam, small).is_none());
    }
    assert!(Atlas::new(&[], &cam, size).is_none());
    assert!(Atlas::new(&[[0., f64::INFINITY]], &cam, size).is_none());
}

#[test]
fn pan_and_zoom_move_only_the_window() {
    let at = [[1100., 600.], [-100., -200.], [288., 120.]];
    let size = [800., 500.];
    let mut cam = Camera::default();
    let map = Atlas::new(&at, &cam, size).unwrap();
    let [x, y, w, h] = map.bounds;
    near(map.world([x, y]).unwrap(), [-100., -200.]);
    near(map.world([x + w - 1., y + h - 1.]).unwrap(), [1316., 700.]);
    for point in [[x - 1., y], [x + w, y], [x, y + h], [x, f64::NAN]] {
        assert!(map.world(point).is_none());
    }
    cam.pan([60., -75.]);
    cam.zoom_at([400., 250.], 2.);
    let moved = Atlas::new(&at, &cam, size).unwrap();
    assert_eq!(map.cards, moved.cards);
    let window = moved.window.unwrap();
    near(moved.world(centre(window)).unwrap(), [340., 325.]);
    assert!((window[2] * 2. - map.window.unwrap()[2]).abs() < 1e-8);
    cam.pan([10000., 0.]);
    assert!(Atlas::new(&at, &cam, size).unwrap().window.is_none());
}

#[test]
fn fitted_long_chain_keeps_visible_markers_and_exact_centres() {
    let at: Vec<_> = (0..512).map(|i| [288. * f64::from(i), 0.]).collect();
    let size = [480., 320.];
    let mut cam = Camera::default();
    cam.fit(&at, size);
    let map = Atlas::new(&at, &cam, size).unwrap();
    let [x, y, w, h] = map.bounds;
    assert!((150.0..=180.0).contains(&w) && (96.0..=118.0).contains(&h));
    assert!(x > 0. && y > 0. && x + w < size[0] && y + h < size[1]);
    assert_eq!(map.cards.len(), at.len());
    cam.reveal(at[255], size);
    let zoomed = Atlas::new(&at, &cam, size).unwrap();
    let window = zoomed.window.unwrap();
    assert!(window[2] >= 4. && window[3] >= 4.);
    near(
        zoomed.world(centre(window)).unwrap(),
        cam.world([240., 160.]),
    );
    for (card, pos) in map.cards.iter().zip(at) {
        assert!(card[2] > 1. && card[3] > 1.);
        assert!(card[0] >= x && card[0] + card[2] <= x + w);
        assert!(card[1] >= y && card[1] + card[3] <= y + h);
        near(map.world(centre(*card)).unwrap(), [pos[0] + 108., 50.]);
    }
}
