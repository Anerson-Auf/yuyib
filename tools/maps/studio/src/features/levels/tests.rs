use super::*;
use mapkit::world::WorldError;

fn sample() -> Session {
    Session::new(WorldDocument::open(Path::new("../examples/levels.yworld")).unwrap())
}

#[test]
fn edit_links_across_floors_and_recover_a_blocked_route() {
    let mut s = sample();
    let original = s.world().clone();
    assert_eq!(s.doc.plan().unwrap().steps(), Some(35));
    s.change_tool(Tool::Erase);
    s.click([21, 14]).unwrap();
    assert!(matches!(s.doc.plan(), Err(WorldError::NoPath)));
    assert_eq!(s.world().portals.len(), 1);
    s.change_tool(Tool::Forward);
    s.click([21, 14]).unwrap();
    assert_eq!(s.floor, 1);
    assert!(s.click([8, 5]).is_err());
    assert_eq!(s.start.as_ref().unwrap().level, "Тоннель");
    s.click([10, 5]).unwrap();
    assert_eq!(s.world(), &original);
    assert!(!s.doc.changed());
    s.reverse(1).unwrap();
    assert!(matches!(s.doc.plan(), Err(WorldError::NoPath)));
    s.toggle(1).unwrap();
    assert_eq!(s.doc.plan().unwrap().steps(), Some(35));
    for _ in 0..4 {
        s.history(true).unwrap();
    }
    assert_eq!(s.world(), &original);
    assert!(!s.can_undo());
    for _ in 0..4 {
        s.history(false).unwrap();
    }
    assert_eq!(s.world().portals[1].from.level, "Верх");
    assert!(s.world().portals[1].two_way);
    assert!(!s.can_redo());
}

#[test]
fn one_history_entry_per_pair_and_disabled_reverse_departure_is_atomic() {
    let mut s = sample();
    s.change_tool(Tool::Both);
    assert!(s.click([4, 14]).is_err());
    assert!(!s.can_undo());
    s.click([3, 14]).unwrap();
    assert!(s.click([6, 5]).is_err());
    assert!(!s.can_undo());
    s.click([3, 5]).unwrap();
    assert_eq!(s.world().portals.len(), 3);
    s.history(true).unwrap();
    assert!(!s.can_undo());
    assert!(!s.doc.changed());
    s.switch(0);
    s.change_tool(Tool::Forward);
    s.click([3, 14]).unwrap();
    s.click([6, 5]).unwrap();
    assert!(!s.can_redo());
    let before = s.world().clone();
    assert!(s.toggle(2).is_err());
    assert!(s.reverse(2).is_err());
    assert_eq!(s.world(), &before);
    s.focus(2, false);
    assert_eq!(s.floor, 0);
    assert_eq!(s.cursor, Some([3, 14]));
    s.focus(2, true);
    assert_eq!(s.floor, 1);
    assert_eq!(s.cursor, Some([6, 5]));
}

#[test]
fn route_changes_rename_and_delete_restore_named_visits() {
    let mut s = sample();
    s.change_tool(Tool::Route);
    s.click([3, 14]).unwrap();
    s.cycle(false);
    s.click([5, 5]).unwrap();
    assert_eq!(s.doc.plan().unwrap().steps(), Some(3));
    s.rename("Балкон").unwrap();
    s.reorder(0).unwrap();
    assert_eq!(s.world().route.as_ref().unwrap().goal.level, "Балкон");
    assert_eq!(s.doc.plan().unwrap().steps(), Some(3));
    s.remove().unwrap();
    assert!(s.world().portals.is_empty());
    assert!(s.world().route.is_none());
    assert!(s.remove().is_err());
    s.history(true).unwrap();
    assert_eq!(s.id(), "Балкон");
    assert_eq!(s.doc.plan().unwrap().steps(), Some(3));
    s.clear_route().unwrap();
    assert!(!s.can_redo());
    assert_eq!(s.doc.plan().unwrap().steps(), None);
}

#[test]
fn history_is_bounded_and_incomplete_selection_is_discarded() {
    let mut s = sample();
    s.change_tool(Tool::Both);
    s.click([3, 14]).unwrap();
    s.change_tool(Tool::Select);
    assert!(s.start.is_none());
    assert!(!s.doc.changed());
    for _ in 0..60 {
        s.toggle(1).unwrap();
    }
    assert_eq!(s.undo.len(), 48);
    for _ in 0..50 {
        s.history(true).unwrap();
    }
    assert!(!s.can_undo());
    assert_eq!(s.redo.len(), 48);
}

#[test]
fn testing_doors_keeps_the_authored_world_and_invalid_edits_are_atomic() {
    let mut s = sample();
    let original = s.world().clone();
    s.change_tool(Tool::Reach);
    s.switch(1);
    assert!(s.toggle_obstacle([6, 5]).is_err());
    s.click([13, 5]).unwrap();
    s.toggle_obstacle([6, 5]).unwrap();
    let report = s.coverage.as_ref().unwrap();
    assert_eq!((report.reachable, report.walkable), (377, 429));
    assert_eq!(report.levels[1].distance([6, 5]), None);
    let revision = s.revision;
    let before = s.coverage.clone();
    for cell in [[13, 5], [8, 5], [u32::MAX, 0]] {
        assert!(s.toggle_obstacle(cell).is_err());
    }
    assert!(s.click([6, 5]).is_err());
    assert_eq!(s.coverage, before);
    assert_eq!(s.revision, revision);
    s.switch(0);
    s.toggle_obstacle([21, 14]).unwrap();
    s.switch(1);
    s.click([12, 5]).unwrap();
    let report = s.coverage.as_ref().unwrap();
    assert_eq!((report.reachable, report.walkable), (53, 428));
    assert_eq!(s.obstacles().len(), 2);
    s.toggle_obstacle([6, 5]).unwrap();
    s.reload().unwrap();
    assert_eq!(s.obstacles().len(), 1);
    s.clear_obstacles().unwrap();
    assert!(s.coverage.as_ref().unwrap().complete());
    assert!(s.obstacles().is_empty());
    assert_eq!(s.world(), &original);
    assert_eq!(s.doc.plan().unwrap().steps(), Some(35));
    assert!(!s.doc.changed() && !s.can_undo() && !s.can_redo());
    s.toggle_obstacle([6, 5]).unwrap();
    s.change_tool(Tool::Select);
    assert!(s.obstacles().is_empty());
}

#[test]
fn closures_revalidate_across_edits_and_never_steal_an_undo_step() {
    let mut s = sample();
    s.change_tool(Tool::Reach);
    s.switch(1);
    s.click([13, 5]).unwrap();
    s.switch(0);
    s.toggle_obstacle([21, 14]).unwrap();
    s.toggle(1).unwrap();
    assert_eq!(s.coverage.as_ref().unwrap().reachable, 53);
    s.history(true).unwrap();
    assert!(s.can_redo() && !s.doc.changed());
    assert_eq!(s.obstacles().len(), 1);
    s.toggle_obstacle([21, 14]).unwrap();
    assert!(s.can_redo());
    assert!(s.coverage.as_ref().unwrap().complete());
    s.history(false).unwrap();
    assert!(s.world().portals[1].two_way);
    s.cursor = Some([0, 0]);
    s.step_cursor(-1, -1);
    assert_eq!(s.cursor, Some([0, 0]));
    s.step_cursor(i32::MAX, i32::MAX);
    assert_eq!(s.cursor, Some([25, 17]));
}

#[test]
fn checking_two_goals_never_authors_a_trip_or_discards_history() {
    let mut s = sample();
    let original = s.world().clone();
    s.change_tool(Tool::Reach);
    s.switch(1);
    s.click([3, 5]).unwrap();
    let report = s.coverage.as_ref().unwrap();
    assert_eq!((report.reachable, report.walkable), (377, 430));
    assert_eq!(report.levels[1].first_unreachable, Some([9, 1]));
    assert_eq!(report.levels[1].distance([3, 5]), Some(0));
    assert!(s.click([8, 5]).is_err());
    assert_eq!(s.coverage.as_ref().unwrap().goal.cell, [3, 5]);
    s.cycle(false);
    assert_eq!(s.coverage.as_ref().unwrap().levels[s.floor].reachable, 324);
    s.cycle(true);
    s.click([13, 5]).unwrap();
    assert!(s.coverage.as_ref().unwrap().complete());
    assert_eq!(s.world(), &original);
    assert!(!s.doc.changed());
    assert!(!s.can_undo());
    assert!(s.start.is_none());
    s.change_tool(Tool::Route);
    assert!(s.coverage.is_none());
    assert_eq!(s.doc.plan().unwrap().steps(), Some(35));
}

#[test]
fn reach_follows_the_current_links_including_history_and_refresh() {
    let mut s = sample();
    s.change_tool(Tool::Reach);
    s.switch(1);
    s.click([3, 5]).unwrap();
    s.toggle(1).unwrap();
    assert!(s.coverage.as_ref().unwrap().complete());
    s.history(true).unwrap();
    assert_eq!(s.coverage.as_ref().unwrap().reachable, 377);
    s.click([13, 5]).unwrap();
    assert!(s.can_redo());
    s.history(false).unwrap();
    s.delete(1).unwrap();
    assert!(matches!(s.doc.plan(), Err(WorldError::NoPath)));
    assert_eq!(s.coverage.as_ref().unwrap().reachable, 53);
    s.reload().unwrap();
    assert_eq!(s.coverage.as_ref().unwrap().reachable, 53);
    s.reorder(0).unwrap();
    let field = s.coverage.as_ref().unwrap();
    assert_eq!(field.levels[0].distance([13, 5]), Some(0));
    assert_eq!(field.levels[1].reachable, 0);
    s.remove().unwrap();
    assert!(s.coverage.is_none());
}
