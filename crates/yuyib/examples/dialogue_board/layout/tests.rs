use super::*;
use yuyib::gameplay::dialogue::json::{Choice, MAX_CHOICES, MAX_NODES, Node};

fn graph(
    count: usize,
    start: usize,
    links: impl IntoIterator<Item = (usize, Option<usize>)>,
) -> DialogueFile {
    let mut nodes: Vec<_> = (0..count)
        .map(|i| Node {
            id: i.to_string(),
            speaker: None,
            text: "Line".into(),
            enter: vec![],
            choices: vec![],
        })
        .collect();
    for (i, (from, to)) in links.into_iter().enumerate() {
        nodes[from].choices.push(Choice {
            id: format!("c{i}"),
            text: "Next".into(),
            next: to.map(|id| id.to_string()),
            requires: vec![],
            effects: vec![],
        });
    }
    let file = DialogueFile {
        version: 1,
        id: "board".into(),
        start: start.to_string(),
        nodes,
    };
    file.build().unwrap();
    file
}

fn check_spacing(layout: &Layout) {
    let mut points = layout.at.clone();
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
    for pair in points.windows(2) {
        assert!(
            pair[1][0] - pair[0][0] >= CARD[0] + 72. || pair[1][1] - pair[0][1] >= CARD[1] + 40.
        );
    }
}

#[test]
fn diamond_centres_columns_and_keeps_source_indices_through_loops() {
    let file = graph(
        4,
        2,
        [
            (2, Some(3)),
            (2, None),
            (2, Some(1)),
            (3, Some(3)),
            (3, Some(0)),
            (1, Some(0)),
            (0, Some(2)),
        ],
    );
    let layout = Layout::new(&file);
    assert_eq!(layout.start, 2);
    assert_eq!(
        layout.at,
        [[576., 70.], [288., 140.], [0., 70.], [288., 0.]]
    );
    assert!(layout.edges.iter().map(|e| (e.from, e.choice, e.to)).eq([
        (0, 0, 2),
        (1, 0, 0),
        (2, 0, 3),
        (2, 2, 1),
        (3, 0, 3),
        (3, 1, 0)
    ]));
}

#[test]
fn shared_child_sits_between_the_two_private_branches() {
    let file = graph(
        6,
        0,
        [
            (0, Some(1)),
            (0, Some(2)),
            (1, Some(3)),
            (1, Some(4)),
            (2, Some(5)),
            (2, Some(3)),
        ],
    );
    let layout = Layout::new(&file);
    let at = &layout.at;
    assert!(at[4][1] < at[3][1] && at[3][1] < at[5][1]);
    check_spacing(&layout);
}

#[test]
fn detached_chain_cycle_and_isolates_stay_below_the_story() {
    let file = graph(
        8,
        4,
        [
            (4, Some(7)),
            (0, Some(7)),
            (3, Some(3)),
            (3, Some(0)),
            (1, Some(2)),
            (2, Some(1)),
        ],
    );
    let layout = Layout::new(&file);
    assert_eq!(
        layout.reachable,
        [false, false, false, false, true, false, false, true]
    );
    assert!(layout.at[3][0] < layout.at[0][0]);
    for (point, &reachable) in layout.at.iter().zip(&layout.reachable) {
        if !reachable {
            assert!(point[1] >= layout.at[4][1] + CARD[1] + 40.);
        }
    }
    check_spacing(&layout);
}

#[test]
fn full_graph_is_repeatable_and_spaced() {
    let links = (0..MAX_CHOICES).map(|i| {
        let from = i % MAX_NODES;
        (from, Some((from + 1 + i / MAX_NODES) % MAX_NODES))
    });
    let file = graph(MAX_NODES, 0, links);
    let layout = Layout::new(&file);
    assert_eq!(layout.at.len(), MAX_NODES);
    assert_eq!(layout.edges.len(), MAX_CHOICES);
    assert!(layout.reachable.iter().all(|&b| b));
    check_spacing(&layout);
    let again = Layout::new(&file);
    assert_eq!(layout.at, again.at);
    assert_eq!(layout.edges, again.edges);
}
