use super::*;

const GOALS: [[u32; 2]; 3] = [[4, 0], [4, 3], [0, 3]];

#[test]
fn waypoint_frames_match_single_legs_across_detours_and_retraced_edges() {
    // Cumulative entry numbers at each goal. On the last map the third
    // leg must pass through the first goal again on its way around the wall.
    for (rows, ends) in [
        ([".....", ".....", ".....", "....."], [4, 7, 11]),
        (["..#..", "....#", ".....", "..#.."], [6, 11, 17]),
        ([".#...", ".#.#.", "...#.", "..#.."], [8, 11, 21]),
    ] {
        let flags = rows
            .into_iter()
            .flat_map(str::bytes)
            .map(|c| c == b'#')
            .collect();
        let collision = TileCollision2d::new([5, 4], flags).unwrap();
        let nav = TileNavGrid2d::from_collision([5, 4], &collision).unwrap();
        let mut start = HOME;
        let mut steps = Vec::new();
        let mut stats = TileNavStats2d::default();
        for (goal, end) in GOALS.into_iter().zip(ends) {
            let single = TileRoute2d::new(&nav, start, config()).unwrap();
            let leg = single.preview(&nav, goal).unwrap();
            steps.extend(leg.remaining());
            assert_eq!(steps.len(), end, "{rows:?} to {goal:?}");
            assert_eq!(steps.last(), Some(&goal));
            let work = leg.plan.stats;
            stats.processed += work.processed;
            stats.discovered += work.discovered;
            stats.stale += work.stale;
            stats.peak_frontier = stats.peak_frontier.max(work.peak_frontier);
            start = goal;
        }

        // Exactly enough search work and catch-up time for the whole trip.
        let cfg = TileRouteConfig2d {
            max_nodes: stats.processed,
            max_steps: u16::try_from(steps.len()).unwrap(),
            ..config()
        };
        let mut trip = TileRoute2d::new(&nav, HOME, cfg).unwrap();
        let hint = trip.preview_via_where(&nav, &GOALS, |_| true).unwrap();
        assert_eq!(hint.plan.outcome, Ready(steps.len()));
        assert_eq!(hint.plan.stats, stats);
        assert!(hint.remaining().eq(steps.iter().copied()));
        assert_eq!(
            trip.move_via_where(&nav, &GOALS, |_| true).unwrap(),
            hint.plan
        );
        compare_frames(&nav, cfg, &trip, &steps, None);
        compare_frames(&nav, cfg, &trip, &steps[..ends[1]], Some(GOALS[1]));
    }
}

fn compare_frames(
    nav: &TileNavGrid2d,
    cfg: TileRouteConfig2d,
    trip: &TileRoute2d,
    expected: &[[u32; 2]],
    stop: Option<[u32; 2]>,
) {
    let total = cfg.step * u32::from(cfg.max_steps) + ms(37);
    let motion = cfg.step * u32::try_from(expected.len()).unwrap();
    let mut whole = trip.clone();
    let mut visits = Vec::new();
    let frame = whole
        .advance_until(
            nav,
            total,
            |_| true,
            |cell| {
                visits.push(cell);
                Some(cell) == stop
            },
        )
        .unwrap();
    assert_eq!(frame.entered, expected);
    assert_eq!(visits, expected);
    assert_eq!(frame.replan, None);
    assert_eq!(frame.arrived, stop.is_none());
    assert_eq!(frame.dropped, total - motion);
    assert_eq!(whole.waypoints().len(), 0);

    let mut split = trip.clone();
    let half = cfg.step / 2;
    let mut pending = GOALS.as_slice();
    for (i, &next) in expected.iter().enumerate() {
        let from = split.cell();
        assert_eq!(from[0].abs_diff(next[0]) + from[1].abs_diff(next[1]), 1);
        let first = split
            .advance_until(nav, half, |_| true, |_| panic!())
            .unwrap();
        assert_eq!(first, TileRouteUpdate2d::default());
        assert_eq!(split.cell(), from);
        assert!(split.waypoints().eq(pending.iter().copied()));
        let midpoint: [f64; 2] =
            std::array::from_fn(|axis| (f64::from(from[axis]) + f64::from(next[axis]) + 1.0) / 2.0);
        assert_eq!(split.position(), midpoint);
        if i == expected.len() / 2 {
            let mut direct = trip.clone();
            direct
                .advance(nav, cfg.step * u32::try_from(i).unwrap() + half)
                .unwrap();
            let steps = split.remaining().collect::<Vec<_>>();
            let goals = split.waypoints().collect::<Vec<_>>();
            let mut loaded = TileRoute2d::new(nav, from, cfg).unwrap();
            loaded
                .resume_via_where(nav, &steps, split.segment_elapsed(), &goals, |_| true)
                .unwrap();
            assert_eq!(loaded.segment_elapsed(), half);
            assert_eq!(loaded.position(), midpoint);
            assert_eq!(direct.position(), loaded.position());
            assert_eq!(direct.remaining_duration(), loaded.remaining_duration());
            assert!(direct.remaining().eq(loaded.remaining()));
            assert!(direct.waypoints().eq(loaded.waypoints()));
            split = loaded;
        }

        // Only the last slice gets the excess time, including the rest of
        // the trip after an intermediate trigger. Idle updates drop nothing.
        let last = i + 1 == expected.len();
        let excess = if last { total - motion } else { Duration::ZERO };
        let second = split
            .advance_until(nav, half + excess, |_| true, |cell| Some(cell) == stop)
            .unwrap();
        assert_eq!(second.entered, [next]);
        assert_eq!(second.replan, None);
        assert_eq!(second.arrived, last && frame.arrived);
        assert_eq!(second.dropped, excess);
        assert_eq!(split.cell(), next);
        assert_eq!(split.segment_elapsed(), Duration::ZERO);
        assert_eq!(split.position(), next.map(|v| f64::from(v) + 0.5));
        if pending.first() == Some(&next) {
            pending = &pending[1..];
        }
        if !last {
            assert!(split.waypoints().eq(pending.iter().copied()));
        }
    }
    assert_eq!(split.position(), whole.position());
    assert_eq!(split.waypoints().len(), 0);
    assert_eq!(split.remaining_duration(), Some(Duration::ZERO));
}
