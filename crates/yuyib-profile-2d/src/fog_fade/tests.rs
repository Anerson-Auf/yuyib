use super::*;
use yuyib_game_2d::{
    TileFog2d,
    TileVisibility2d::{Explored, Unknown, Visible},
    TileVision2d,
};

const A: [u32; 2] = [0, 0];
const B: [u32; 2] = [1, 0];
const C: [u32; 2] = [2, 0];
const FULL: Duration = Duration::from_millis(160);
const TICK: Duration = Duration::from_nanos(1);

fn check(fade: &FogFade2d, cell: [u32; 2], state: TileVisibility2d, expected: f32) {
    let amount = fade.amount(cell, state);
    assert!((0.0..=1.0).contains(&amount));
    assert!(
        (amount - expected).abs() <= f32::EPSILON,
        "{cell:?} {state:?} was {amount}"
    );
}

fn edits(fade: &mut FogFade2d, delta: Duration) -> Vec<([u32; 2], f32)> {
    let mut changes = Vec::new();
    fade.advance_with(delta, |cell, amount| changes.push((cell, amount)));
    changes.sort_unstable_by_key(|&(cell, _)| cell);
    changes
}

#[test]
fn advance_with_reports_new_weights_and_retires_each_cell_once() {
    let mut fade = FogFade2d::new(FULL, 3).unwrap();
    assert_eq!(fade.remaining(), Duration::ZERO);
    fade.change(A, Visible);
    fade.change(B, Explored);
    assert_eq!(fade.remaining(), FULL);
    assert!(edits(&mut fade, Duration::ZERO).is_empty());
    assert_eq!(edits(&mut fade, FULL / 4), [(A, 0.15625), (B, 0.84375)]);

    fade.change(A, Explored);
    assert_eq!(fade.remaining(), FULL * 3 / 4);
    fade.change(C, Visible);
    assert_eq!(
        edits(&mut fade, FULL / 4),
        [(A, 0.0), (B, 0.5), (C, 0.15625)]
    );
    assert_eq!(fade.len(), 2);
    assert_eq!(fade.remaining(), FULL * 3 / 4);
    fade.change(C, Explored);
    assert_eq!(fade.remaining(), FULL / 2);
    fade.change(C, Visible);
    assert_eq!(edits(&mut fade, Duration::MAX), [(B, 0.0), (C, 1.0)]);
    assert_eq!(fade.remaining(), Duration::ZERO);
    assert!(edits(&mut fade, FULL).is_empty());
}

#[test]
fn advance_with_skips_unchanged_intermediate_weights_and_delivers_the_endpoint() {
    let mut fade = FogFade2d::new(Duration::MAX, 1).unwrap();
    fade.change(A, Visible);
    let half = Duration::MAX / 2;
    assert_eq!(edits(&mut fade, half), [(A, 0.5)]);
    assert!(edits(&mut fade, TICK).is_empty());
    assert_eq!(fade.remaining(), Duration::MAX - half - TICK);
    // At this scale the final nanosecond rounds to the same f32 as the target.
    fade.advance(fade.remaining() - TICK);
    assert_eq!(fade.remaining(), TICK);
    assert_eq!(edits(&mut fade, TICK), [(A, 1.0)]);
    assert!(fade.is_empty());
}

#[test]
fn advance_with_has_no_deferred_edits_after_immediate_changes_or_clear() {
    let mut fade = FogFade2d::new(FULL, 1).unwrap();
    fade.change(A, Visible);
    fade.change(B, Visible); // No slot.
    check(&fade, B, Visible, 1.0);
    fade.change(A, Explored); // Reversed at the initial weight.
    check(&fade, A, Explored, 0.0);
    assert_eq!(fade.remaining(), Duration::ZERO);
    assert!(edits(&mut fade, FULL).is_empty());

    fade.change(B, Explored);
    assert_eq!(edits(&mut fade, FULL / 2), [(B, 0.5)]);
    fade.change(B, Unknown);
    assert!(edits(&mut fade, FULL).is_empty());
    fade.change(C, Visible);
    fade.clear();
    assert_eq!(fade.remaining(), Duration::ZERO);
    assert!(edits(&mut fade, FULL).is_empty());
}

#[test]
fn advance_with_matches_plain_advance_across_staggered_frames() {
    let mut plain = FogFade2d::new(FULL, 2).unwrap();
    plain.change(A, Visible);
    plain.advance(FULL / 4);
    plain.change(B, Explored);
    let mut reported = plain.clone();
    for millis in [0, 7, 33, 80, 19, 39] {
        let delta = Duration::from_millis(millis);
        plain.advance(delta);
        reported.advance_with(delta, |cell, amount| {
            let state = if cell == A { Visible } else { Explored };
            check(&plain, cell, state, amount);
        });
        assert_eq!(plain.len(), reported.len());
        assert_eq!(plain.remaining(), reported.remaining());
        for (cell, state) in [(A, Visible), (B, Explored)] {
            check(&reported, cell, state, plain.amount(cell, state));
        }
    }
    assert!(!reported.is_active());
}

#[test]
fn limits_and_initial_targets_do_not_depend_on_grid_dimensions() {
    assert!(FogFade2d::new(Duration::ZERO, 1).is_none());
    for limit in [0, FogFade2d::MAX_ACTIVE + 1, usize::MAX] {
        assert!(FogFade2d::new(FULL, limit).is_none());
    }
    let mut fade = FogFade2d::new(TICK, FogFade2d::MAX_ACTIVE).unwrap();
    assert!(fade.is_empty());
    assert!(!fade.is_active());
    let far = [u32::MAX; 2];
    check(&fade, far, Unknown, 0.0);
    check(&fade, far, Explored, 0.0);
    check(&fade, far, Visible, 1.0);
    fade.change(far, Visible);
    check(&fade, far, Visible, 0.0);
    fade.advance(TICK);
    check(&fade, far, Visible, 1.0);
    assert!(fade.is_empty());
}

#[test]
fn fog_changes_blend_only_terrain_while_visibility_changes_immediately() {
    let mut fog = TileFog2d::new([3, 1], Default::default()).unwrap();
    let mut fade = FogFade2d::new(FULL, 2).unwrap();
    let eye = |cell| TileVision2d { cell, radius: 0 };
    fog.update_with(&[eye(A)], |_| false).unwrap();
    // Initial view uses the current target. Animate the next observer update.
    check(&fade, A, fog.visibility(A).unwrap(), 1.0);
    fog.update_with(&[eye(B)], |_| false).unwrap();
    for (cell, state) in fog.changes() {
        fade.change(cell, state);
    }
    assert_eq!(fade.len(), 2);
    assert_eq!(fog.visibility(A), Some(Explored));
    assert_eq!(fog.visibility(B), Some(Visible));
    assert_eq!(fog.visibility(C), Some(Unknown));
    check(&fade, A, Explored, 1.0);
    check(&fade, B, Visible, 0.0);
    fade.advance(FULL / 4);
    check(&fade, A, Explored, 0.84375);
    check(&fade, B, Visible, 0.15625);
    check(&fade, C, Unknown, 0.0);
    fade.advance(FULL * 3 / 4);
    check(&fade, A, Explored, 0.0);
    check(&fade, B, Visible, 1.0);
    assert!(!fade.is_active());
}

#[test]
fn a_full_budget_allows_reversals_and_never_queues_skipped_cells() {
    let mut fade = FogFade2d::new(FULL, 1).unwrap();
    fade.change(A, Visible);
    fade.advance(FULL / 4);
    fade.change(B, Visible);
    fade.change(C, Explored);
    assert_eq!(fade.len(), 1);
    check(&fade, B, Visible, 1.0);
    check(&fade, C, Explored, 0.0);
    fade.change(A, Visible);
    check(&fade, A, Visible, 0.15625);
    fade.change(A, Explored);
    check(&fade, A, Explored, 0.15625);
    fade.advance(FULL / 8);
    let midway = fade.amount(A, Explored);
    fade.change(A, Visible);
    check(&fade, A, Visible, midway);
    fade.advance(FULL / 8);
    check(&fade, A, Visible, 0.15625);
    fade.change(A, Explored);
    fade.advance(FULL / 4);
    assert!(fade.is_empty());
    check(&fade, B, Visible, 1.0);
    check(&fade, C, Explored, 0.0);
    fade.change(B, Explored);
    fade.advance(FULL / 2);
    check(&fade, B, Explored, 0.5);
}

#[test]
fn unknown_same_tick_reversals_and_clear_release_slots_immediately() {
    let mut fade = FogFade2d::new(FULL, 1).unwrap();
    for (first, second) in [(Visible, Explored), (Explored, Visible)] {
        fade.change(A, first);
        fade.change(A, second);
        assert!(fade.is_empty());
    }
    fade.change(A, Visible);
    fade.advance(FULL / 2);
    check(&fade, A, Visible, 0.5);
    check(&fade, A, Unknown, 0.0);
    check(&fade, A, Explored, 0.0);
    fade.change(A, Unknown);
    assert!(fade.is_empty());
    check(&fade, A, Visible, 1.0);
    fade.change(B, Explored);
    fade.advance(FULL / 2);
    check(&fade, B, Explored, 0.5);
    check(&fade, B, Visible, 1.0);
    fade.clear();
    assert!(!fade.is_active());
    check(&fade, B, Explored, 0.0);
}

#[test]
fn staggered_fades_are_independent_of_frame_partition_and_pauses() {
    let mut whole = FogFade2d::new(FULL, 3).unwrap();
    whole.change(A, Visible);
    whole.change(B, Explored);
    whole.advance(FULL / 4);
    whole.change(C, Visible);
    let mut split = whole.clone();
    whole.advance(FULL * 3 / 4);
    for millis in [13, 0, 39, 68] {
        split.advance(Duration::from_millis(millis));
    }
    for fade in [&whole, &split] {
        assert!(fade.is_active());
        assert_eq!(fade.len(), 1);
        check(fade, A, Visible, 1.0);
        check(fade, B, Explored, 0.0);
        check(fade, C, Visible, 0.84375);
    }
    split.advance(FULL / 4 - TICK);
    assert!(split.is_active());
    split.advance(TICK);
    assert!(split.is_empty());
}

#[test]
fn extreme_durations_finish_without_overflow_or_non_finite_weights() {
    let mut fade = FogFade2d::new(Duration::MAX, 2).unwrap();
    fade.change(A, Visible);
    fade.change(B, Explored);
    fade.advance(Duration::MAX / 2);
    check(&fade, A, Visible, 0.5);
    check(&fade, B, Explored, 0.5);
    fade.advance(Duration::MAX - TICK);
    assert!(fade.is_empty());
    check(&fade, A, Visible, 1.0);
    check(&fade, B, Explored, 0.0);
    fade.change(A, Explored);
    fade.advance(Duration::MAX);
    assert!(!fade.is_active());
    check(&fade, A, Explored, 0.0);
}
