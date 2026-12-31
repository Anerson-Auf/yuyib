use super::*;
use yuyib::gameplay::dialogue::json::{Choice, Node};

fn graph(count: usize, links: &[(usize, usize)]) -> (DialogueFile, Layout) {
    let mut file = DialogueFile {
        version: 1,
        id: "board".into(),
        start: "0".into(),
        nodes: (0..count)
            .map(|i| Node {
                id: i.to_string(),
                text: "Line".into(),
                speaker: None,
                enter: vec![],
                choices: vec![],
            })
            .collect(),
    };
    for (i, &(from, to)) in links.iter().enumerate() {
        file.nodes[from].choices.push(Choice {
            id: format!("c{i}"),
            text: "Next".into(),
            next: Some(to.to_string()),
            requires: vec![],
            effects: vec![],
        });
    }
    let layout = Layout::new(&file);
    (file, layout)
}

fn on_border(point: Point, at: Point) -> bool {
    let dx = (point[0] - at[0] - CARD[0] / 2.).abs() - CARD[0] / 2.;
    let dy = (point[1] - at[1] - CARD[1] / 2.).abs() - CARD[1] / 2.;
    dx.max(dy).abs() < 1e-8
}

// Independent rectangle checks on small fixtures, including the endpoint cards.
fn check(layout: &Layout, wires: &Wires) {
    for (i, edge) in layout.edges.iter().enumerate() {
        let line = wires.points(i);
        assert!((2..=6).contains(&line.len()));
        assert!(on_border(line[0], layout.at[edge.from]));
        assert!(on_border(line[line.len() - 1], layout.at[edge.to]));
        for (j, pair) in line.windows(2).enumerate() {
            let (a, b) = (pair[0], pair[1]);
            let dx = (a[0] - b[0]).abs();
            let dy = (a[1] - b[1]).abs();
            assert!((dx > 0.) ^ (dy > 0.), "{edge:?} {line:?}");
            if j + 2 == line.len() {
                assert!(dx + dy >= 9., "{edge:?} {line:?}");
            }
            for at in &layout.at {
                assert!(
                    (0..2).any(|k| a[k].max(b[k]) <= at[k] || a[k].min(b[k]) >= at[k] + CARD[k]),
                    "{edge:?} through {at:?} on {line:?}"
                );
            }
        }
    }
}

#[test]
fn terminal_and_straight_parallel_answers_need_no_bends() {
    let (file, layout) = graph(1, &[]);
    let empty = Wires::new(&file, &layout);
    assert!(empty.points(0).is_empty());
    let (file, layout) = graph(3, &[(0, 1), (0, 1), (0, 1), (1, 2)]);
    let wires = Wires::new(&file, &layout);
    check(&layout, &wires);
    assert_eq!(wires.points(3), &[[504., 50.], [576., 50.]]);
    for i in 0..3 {
        assert_eq!(wires.points(i).len(), 2);
        if i > 0 {
            for end in 0..2 {
                assert!(wires.points(i - 1)[end][1] < wires.points(i)[end][1]);
            }
        }
    }
}

#[test]
fn branches_loops_and_returns_keep_ports_and_avoid_cards() {
    let (file, layout) = graph(
        8,
        &[
            (0, 0),
            (0, 0),
            (0, 1),
            (0, 2),
            (0, 3),
            (1, 4),
            (1, 3),
            (1, 2),
            (2, 1),
            (2, 5),
            (3, 1),
            (3, 6),
            (4, 7),
            (5, 7),
            (6, 7),
            (7, 0),
            (7, 0),
        ],
    );
    let wires = Wires::new(&file, &layout);
    check(&layout, &wires);
    let (inner, outer) = (wires.points(0), wires.points(1));
    assert_eq!((inner.len(), outer.len()), (5, 5));
    assert!(inner[0][1] < outer[0][1] && inner[4][0] > outer[4][0]);
    assert!(inner[1][0] < outer[1][0] && inner[2][1] > outer[2][1]);
    assert!(wires.points(15)[1][1] < layout.at[7][1]);
    assert!(wires.points(16)[1][1] > layout.at[7][1] + CARD[1]);
    let again = Wires::new(&file, &layout);
    for i in 0..layout.edges.len() {
        assert_eq!(wires.points(i), again.points(i));
    }
}

#[test]
fn long_links_ignore_remote_columns_and_shorten_after_drag() {
    let (file, mut layout) = graph(6, &[(0, 4), (4, 0)]);
    layout.at = vec![
        [0., 70.],
        [288., 0.],
        [576., 70.],
        [864., 140.],
        [1152., 70.],
        [1440., -50_000.],
    ];
    let wires = Wires::new(&file, &layout);
    check(&layout, &wires);
    for i in 0..2 {
        assert_eq!(wires.points(i).len(), 6);
        assert!(
            wires
                .points(i)
                .iter()
                .all(|p| (-24.0..=264.0).contains(&p[1]))
        );
    }
    for p in &mut layout.at[1..4] {
        p[1] += 420.;
    }
    let moved = Wires::new(&file, &layout);
    check(&layout, &moved);
    assert_eq!(moved.points(0).len(), 2);

    layout.at[4][0] = CARD[0] + 5.;
    check(&layout, &Wires::new(&file, &layout));
}

#[test]
fn staggered_columns_can_block_several_mask_words() {
    let cards: Vec<_> = (0..512)
        .map(|i| [288. * f64::from(1 + i % 2), 70. * f64::from(i)])
        .collect();
    let lanes = Lanes::new(&cards);
    let both = lanes.between(216., 864.);
    assert!((lanes.nearest(&both, 5600.) + 16.).abs() < 1e-8);
    assert!((lanes.nearest(&both, 28000.) - (511. * 70. + 116.)).abs() < 1e-8);
    let one = lanes.between(216., 576.);
    assert!(lanes.blocked(&one, 120.).is_none());
    assert!(lanes.blocked(&both, 120.).is_some());
}
