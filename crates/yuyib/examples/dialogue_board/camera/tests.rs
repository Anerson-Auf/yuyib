use super::*;

fn near(point: [f64; 2], expected: [f64; 2]) {
    for i in 0..2 {
        assert!(
            (point[i] - expected[i]).abs() < 1e-8,
            "{point:?} != {expected:?}"
        );
    }
}

#[test]
fn wheel_keeps_the_anchor_and_pan_uses_viewport_pixels() {
    let mut camera = Camera::default();
    let cursor = [308.25, 117.5];
    near(camera.project(cursor), cursor);
    camera.pan([413., -28.5]);
    let fixed = camera.world(cursor);
    for (factor, expected) in [(1.3, 1.3), (f64::MAX, MAX_ZOOM), (0.0001, MIN_ZOOM)] {
        camera.zoom_at(cursor, factor);
        near(camera.project(fixed), cursor);
        near(camera.world(cursor), fixed);
        assert!((camera.zoom - expected).abs() < 1e-10);
    }
    camera.pan([-17., 42.]);
    near(camera.project(fixed), [291.25, 159.5]);
    let point = [-782.25, 997.75];
    near(camera.world(camera.project(point)), point);
}

#[test]
fn fit_centres_complete_cards_and_supports_a_long_chain() {
    let mut camera = Camera::default();
    let size = [960., 500.];
    let at = [-360., 80.];
    camera.fit(&[at], size);
    near(camera.project([-252., 130.]), [480., 250.]);
    assert!((camera.zoom - 1.1).abs() < 1e-10);

    camera.fit(&[[0., 300.], [0., -600.]], size);
    near(camera.project([108., -600.]), [480., 24.]);
    near(camera.project([108., 400.]), [480., 476.]);

    let chain: Vec<_> = (0..512).map(|i| [f64::from(i) * 288., 0.]).collect();
    camera.fit(&chain, size);
    let overview = camera.zoom;
    assert!(overview > 0. && overview < MIN_ZOOM);
    let end = [chain[511][0] + CARD[0], CARD[1]];
    near(
        camera.project(chain[0]),
        [24., 250. - overview * CARD[1] / 2.],
    );
    near(camera.project(end), [936., 250. + overview * CARD[1] / 2.]);
    let anchor = [185., 75.];
    camera.zoom_at(anchor, 1.2);
    assert!((camera.zoom - overview * 1.2).abs() < 1e-10);
    camera.zoom_at(anchor, 0.5);
    assert!((camera.zoom - overview).abs() < 1e-10);

    camera.reveal(chain[511], size);
    assert!(camera.zoom >= 0.9);
    near(camera.project(end), [size[0], 300.]);
}

#[test]
fn reveal_moves_only_clipped_axes_and_handles_a_tiny_viewport() {
    let mut camera = Camera::default();
    let size = [400., 180.];
    camera.reveal([2., 80.], size);
    near(camera.project([0.; 2]), [0.; 2]);
    let at = [260., 20.];
    camera.reveal(at, size);
    near(camera.project(at), [184., 20.]);
    camera.reveal(at, size);
    near(camera.project(at), [184., 20.]);
    camera.reveal([-10., -15.], size);
    near(camera.project([-10., -15.]), [0.; 2]);

    camera.reveal(at, [108., 50.]);
    near(camera.project(at), [0.; 2]);
    near(
        camera.project([at[0] + CARD[0], at[1] + CARD[1]]),
        [108., 50.],
    );
    camera.fit(&[at], [1., 1.]);
    near(camera.project([368., 70.]), [0.5, 0.5]);
}

#[test]
fn malformed_input_and_collapsed_viewports_keep_the_last_valid_view() {
    let mut camera = Camera::default();
    camera.pan([10., 20.]);
    let size = [800., 500.];
    let at = [-100., 500.];
    camera.fit(&[], size);
    camera.fit(&[[-f64::MAX, 0.], [f64::MAX, 0.]], size);
    for bad in [0., -1., f64::NAN, f64::INFINITY] {
        camera.zoom_at(at, bad);
        camera.fit(&[at], [bad, 200.]);
        camera.reveal(at, [200., bad]);
    }
    let invalid = [f64::NAN, 1.];
    camera.fit(&[at, invalid], size);
    camera.pan(invalid);
    camera.zoom_at(invalid, 2.);
    camera.reveal(invalid, size);
    near(camera.project(at), [-90., 520.]);
    assert!(finite(camera.world(invalid)) && finite(camera.project(invalid)));
}
