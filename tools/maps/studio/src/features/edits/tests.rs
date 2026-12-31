use super::*;
use mapkit::{Cell, Document, Layer, Map};
fn fresh() -> Editor {
    Editor::new(Document::new(Map::new(12, 10).unwrap()))
}
#[test]
fn route_retains_endpoints_across_edits_and_refreshes_on_history() {
    use mapkit::RouteStatus;
    let mut ed = fresh();
    let (a, b) = (c(1, 2), c(5, 2));
    let status = |ed: &Editor| match &ed.route {
        RoutePreview::Complete(route) => (route.status, route.steps),
        _ => panic!("missing route"),
    };
    ed.set_tool(Tool::Route);
    ed.begin(a, false).unwrap();
    ed.begin(b, false).unwrap();
    assert_eq!(status(&ed), (RouteStatus::Found, Some(4)));
    assert!(!ed.drawing() && !ed.can_undo() && !ed.doc.changed());
    ed.set_tool(Tool::Brush);
    ed.begin(c(3, 0), false).unwrap();
    ed.drag(c(3, 9));
    ed.finish();
    ed.set_tool(Tool::Route);
    assert_eq!(status(&ed), (RouteStatus::Unreachable, None));
    ed.undo();
    assert_eq!(status(&ed), (RouteStatus::Found, Some(4)));
    ed.redo();
    assert_eq!(status(&ed), (RouteStatus::Unreachable, None));
    ed.begin(c(3, 1), false).unwrap();
    assert_eq!(status(&ed), (RouteStatus::BlockedGoal, None));
    ed.begin(c(2, 2), false).unwrap();
    assert_eq!(status(&ed), (RouteStatus::Found, Some(1)));
    ed.begin(a, true).unwrap();
    assert!(matches!(ed.route, RoutePreview::Empty));
    ed.undo();
    assert!(!ed.doc.changed());
    assert!(ed.can_redo());
}

#[test]
fn temporary_name_collision_preserves_self_reference() {
    let mut m = Map::new(8, 6).unwrap();
    for (x, name) in [(0, "A"), (1, "AB")] {
        let id = m.add_marker(c(x, 2)).unwrap();
        let mut mark = m.marker(id).unwrap().clone();
        mark.name = name.into();
        if x == 0 {
            mark.fields.insert("ref_target".into(), "A".into());
        }
        m.update_marker(mark).unwrap();
    }
    let mut ed = Editor::new(Document::new(m));
    ed.select(1);
    for name in ["AB", "ABC"] {
        let mut mark = ed.marker().unwrap().clone();
        mark.name = name.into();
        ed.edit(mark).unwrap();
    }
    ed.finish();
    assert_eq!(ed.marker().unwrap().fields["ref_target"], "ABC");
    assert_eq!(ed.issues[0].code, "REF_SELF");
}

#[test]
fn undo_across_save_point_keeps_exported_ids_reserved() {
    let folder = tempfile::tempdir().unwrap();
    let mut ed = fresh();
    ed.set_plane(Plane::Points);
    ed.begin(c(1, 1), false).unwrap();
    ed.finish();
    ed.doc.save_as(&folder.path().join("before.tmx")).unwrap();
    ed.undo();
    ed.begin(c(2, 2), false).unwrap();
    ed.finish();
    assert_eq!(ed.marker().unwrap().id, 2);
}
fn c(x: u32, y: u32) -> Cell {
    Cell::new(x, y)
}
#[test]
fn one_drag_one_undo_no_holes() {
    let mut ed = fresh();
    ed.begin(c(0, 0), false).unwrap();
    ed.drag(c(11, 0));
    ed.drag(c(11, 9));
    ed.finish();
    assert_eq!(ed.wall_count, 21);
    ed.undo();
    assert_eq!(ed.wall_count, 0);
    assert!(!ed.can_undo() && !ed.doc.changed());
    ed.redo();
    assert_eq!(ed.wall_count, 21);
    ed.begin(c(8, 0), true).unwrap();
    ed.drag(c(1, 0));
    ed.finish();
    assert_eq!(ed.wall_count, 13);
    for x in 1..=8 {
        assert_eq!(ed.map().tile(Layer::Walls, c(x, 0)), Some(0))
    }
    ed.undo();
    assert_eq!(ed.wall_count, 21);
    ed.begin(c(0, 1), false).unwrap();
    ed.finish();
    assert!(!ed.can_redo())
}
#[test]
fn rectangle_replaces_its_preview_and_escape_cancels() {
    let mut ed = fresh();
    ed.set_tool(Tool::Rect);
    ed.begin(c(7, 6), false).unwrap();
    ed.drag(c(0, 0));
    assert_eq!(ed.wall_count, 56);
    ed.drag(c(9, 8));
    assert_eq!(ed.wall_count, 9);
    ed.cancel();
    assert_eq!(ed.wall_count, 0);
    assert!(!ed.can_undo());
}
#[test]
fn fill_cannot_cross_partition() {
    let mut ed = fresh();
    ed.begin(c(3, 0), false).unwrap();
    ed.drag(c(3, 9));
    ed.finish();
    ed.set_tool(Tool::Fill);
    ed.begin(c(1, 2), false).unwrap();
    assert_eq!(ed.wall_count, 40);
    assert_eq!(ed.map().tile(Layer::Walls, c(4, 1)), Some(0));
    ed.undo();
    assert_eq!(ed.wall_count, 10);
    ed.set_plane(Plane::Floor);
    ed.set_tool(Tool::Erase);
    ed.begin(c(0, 4), false).unwrap();
    ed.finish();
    assert_eq!(ed.errors, 1);
    ed.undo();
    assert_eq!(ed.errors, 0);
}
#[test]
fn marker_create_move_rename_and_delete_restore() {
    let mut ed = fresh();
    ed.set_plane(Plane::Points);
    ed.begin(c(2, 1), false).unwrap();
    ed.drag(c(3, 2));
    ed.finish();
    let mut mark = ed.marker().unwrap().clone();
    assert_eq!(mark.cell, c(3, 2));
    mark.fields.insert("code".into(), "007".into());
    ed.edit(mark).unwrap();
    ed.finish();
    ed.move_by(-1, -1).unwrap();
    assert_eq!(ed.marker().unwrap().cell, c(2, 1));
    ed.delete();
    assert!(ed.map().markers().is_empty());
    ed.undo();
    assert_eq!(ed.marker().unwrap().fields["code"], "007");
    ed.undo();
    assert_eq!(ed.marker().unwrap().cell, c(3, 2));
    ed.undo();
    assert!(ed.marker().unwrap().fields.is_empty());
    ed.undo();
    assert_eq!(ed.map().markers().len(), 0);
    ed.redo();
    assert_eq!(ed.marker().unwrap().cell, c(3, 2));
}
#[test]
fn clear_then_type_name_retains_incoming_references() {
    let mut ed = Editor::new(Document::new(Map::demo()));
    ed.select(8);
    let mut p = ed.marker().unwrap().clone();
    p.name.clear();
    ed.edit(p.clone()).unwrap();
    assert!(ed.errors > 0);
    p.name = "next".into();
    ed.edit(p).unwrap();
    ed.finish();
    assert_eq!(ed.map().marker(6).unwrap().fields["ref_target"], "next");
    assert_eq!(ed.errors, 0);
    ed.undo();
    assert_eq!(ed.map(), &Map::demo());
}
#[test]
fn hidden_plane_cannot_be_modified() {
    let mut ed = fresh();
    ed.toggle(Plane::Walls);
    assert!(ed.begin(c(0, 0), false).is_err());
    assert_eq!(ed.wall_count, 0);
    ed.set_plane(Plane::Walls);
    assert!(ed.visible[1]);
}
#[test]
fn history_is_bounded_even_for_large_maps() {
    let mut ed = Editor::new(Document::new(Map::new(128, 128).unwrap()));
    for i in 0..140 {
        ed.begin(c(i % 128, i / 128), false).unwrap();
        ed.finish()
    }
    for _ in 0..128 {
        ed.undo()
    }
    assert!(!ed.can_undo());
    assert_eq!(ed.wall_count, 12)
}

#[test]
fn region_overlap_keeps_an_immutable_copy_and_one_step_history() {
    let mut m = Map::new(12, 10).unwrap();
    m.paint(Layer::Walls, c(0, 0), true);
    m.paint(Layer::Walls, c(2, 0), true);
    m.add_marker(c(1, 0)).unwrap();
    let mut ed = Editor::new(Document::new(m.clone()));
    ed.set_tool(Tool::Region);
    ed.begin(c(2, 1), false).unwrap();
    ed.drag(c(0, 0));
    ed.finish();
    assert!(!ed.can_undo());
    ed.copy_region().unwrap();
    ed.start_paste(Some(c(1, 0))).unwrap();
    assert_eq!(ed.preview_tile(Layer::Floor, c(1, 0)), None);
    assert_eq!(ed.preview_tile(Layer::Walls, c(1, 0)), Some(2));
    assert_eq!(ed.preview_tile(Layer::Walls, c(2, 0)), Some(0));
    assert_eq!(ed.map(), &m);
    assert!(ed.commit_paste());
    assert_eq!(ed.map().markers(), m.markers());
    assert_eq!(ed.map().tile(Layer::Walls, c(1, 0)), Some(2));
    assert_eq!(ed.map().tile(Layer::Walls, c(2, 0)), Some(0));
    assert_eq!(ed.map().tile(Layer::Walls, c(3, 0)), Some(2));
    assert!(
        ed.map()
            .cells()
            .all(|cell| ed.map().tile(Layer::Floor, cell) == Some(1))
    );
    assert_eq!(ed.errors, 1);
    let after = ed.map().clone();
    ed.undo();
    assert_eq!(ed.map(), &m);
    assert!(!ed.can_undo());
    ed.redo();
    assert_eq!(ed.map(), &after);
    ed.start_paste(Some(c(6, 0))).unwrap();
    assert_eq!(ed.preview_tile(Layer::Walls, c(8, 0)), Some(2));
    assert_eq!(ed.preview_tile(Layer::Walls, c(7, 0)), Some(0));
    ed.cancel();
    assert!(!ed.pasting() && ed.region().is_none());
    assert_eq!(ed.map(), &after);
}

#[test]
fn edges_one_cell_and_hidden_planes_never_clip_a_paste() {
    let mut ed = fresh();
    ed.begin(c(0, 0), false).unwrap();
    ed.finish();
    ed.set_tool(Tool::Region);
    ed.begin(c(0, 0), false).unwrap();
    ed.finish();
    ed.copy_region().unwrap();
    ed.start_paste(Some(c(11, 9))).unwrap();
    assert!(ed.commit_paste());
    assert_eq!(ed.map().tile(Layer::Walls, c(11, 9)), Some(2));
    ed.begin(c(0, 0), false).unwrap();
    ed.drag(c(1, 1));
    ed.finish();
    ed.copy_region().unwrap();
    let before = ed.map().clone();
    ed.start_paste(Some(c(11, 9))).unwrap();
    assert!(!ed.fits_paste() && !ed.commit_paste());
    ed.begin(c(11, 8), false).unwrap();
    assert!(ed.pasting() && !ed.fits_paste());
    assert_eq!(ed.map(), &before);
    ed.move_by(-1, 0).unwrap();
    assert!(ed.fits_paste());
    ed.move_by(-30, 0).unwrap();
    assert_eq!(ed.region().unwrap().start, c(0, 8));
    ed.toggle(Plane::Walls);
    assert!(!ed.pasting() && !ed.commit_paste());
    assert!(ed.start_paste(None).is_err());
    ed.set_plane(Plane::Floor);
    assert!(ed.start_paste(None).is_err());
    ed.set_plane(Plane::Points);
    assert!(ed.start_paste(None).is_err());
    assert_eq!(ed.map(), &before);
    ed.set_plane(Plane::Walls);
    ed.start_paste(Some(c(0, 8))).unwrap();
    ed.begin(c(0, 8), true).unwrap();
    assert_eq!(ed.map(), &before);
    assert!(!ed.pasting());
    ed.start_paste(Some(c(0, 8))).unwrap();
    ed.begin(c(0, 8), false).unwrap();
    assert_eq!(ed.map().tile(Layer::Walls, c(0, 8)), Some(2));
}
