use super::{
    Action, Duration, FLOOR, GOAL, Result, START, STRIP, TileNavGrid2d, TileNavLimits2d,
    TileNavOutcome2d, TileStamp2d, WALL, make_levels, path_length, percentiles, replay,
};

#[test]
fn replay_distinguishes_visual_edits_detours_and_blocked_routes() -> Result<()> {
    let samples = replay()?;
    let counts: Vec<_> = samples
        .iter()
        .map(|s| {
            let w = &s.work;
            (w.examined, w.updated, w.chunks, w.steps)
        })
        .collect();
    assert_eq!(
        counts,
        [
            (1, 1, 1, Some(112)),
            (2048, 0, 8, Some(112)),
            (2048, 2048, 8, None),
            (2048, 2048, 8, Some(112)),
            (2048, 2048, 8, None),
            (32, 32, 2, Some(112)),
            (1, 1, 1, Some(96)),
        ]
    );
    // Даже при недоступной цели обе конечные клетки остаются открыты.
    assert!(samples.iter().all(|s| s.work.nodes > 0));
    Ok(())
}

#[test]
fn undo_and_redo_restore_both_tiles_and_walkability() -> Result<()> {
    let mut levels = make_levels()?;
    let mut nav = TileNavGrid2d::from_active(&levels, TileNavLimits2d::default())?;
    for (action, before, after) in [
        (Action::Fill(STRIP, FLOOR), TileStamp2d::empty(), FLOOR),
        (Action::Fill(STRIP, WALL), FLOOR, WALL),
        (Action::Undo, WALL, FLOOR),
        (Action::Redo, FLOOR, WALL),
    ] {
        let changes = action.apply(&mut levels)?;
        nav.apply_changes(&changes)?;
        let level = levels.active().ok_or("нет активного уровня")?;
        assert_eq!(changes.cells().len(), 2048);
        for change in changes.cells() {
            assert_eq!((change.before, change.after), (before, after));
            assert_eq!(level.cell(change.cell), Some(after));
            assert_eq!(nav.is_walkable(change.cell), !after.solid);
        }
        assert_eq!(level.cell([63, 32]), Some(TileStamp2d::empty()));
        assert_eq!(level.cell([96, 32]), Some(TileStamp2d::empty()));
    }
    Ok(())
}

#[test]
fn a_search_cut_short_is_not_a_blocked_route() -> Result<()> {
    let nav = TileNavGrid2d::from_active(&make_levels()?, TileNavLimits2d::default())?;
    let limited = nav.find_path_bounded(START, GOAL, 1)?;
    assert_eq!(limited.outcome, TileNavOutcome2d::BudgetExhausted);
    assert!(path_length(&limited.outcome).is_err());
    Ok(())
}

#[test]
fn percentiles_use_nearest_rank_on_unsorted_samples() {
    let descending = (1..=31).rev().map(Duration::from_nanos).collect();
    assert_eq!(percentiles(descending), [16, 30]);
    assert_eq!(percentiles(vec![Duration::from_nanos(7)]), [7, 7]);
}
