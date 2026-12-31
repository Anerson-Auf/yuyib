use super::super::rules::Kind;
use super::*;
use yuyib::gameplay::dialogue::json::DialogueFile;

fn history() -> History {
    let file = DialogueFile::decode(
        br#"{
        "version":1,"id":"port","start":"intro","nodes":[{
            "id":"intro","text":"Hello",
            "enter":[{"op":"add_counter","id":"visits","amount":2},{"op":"add_counter","id":"visits","amount":2}],
            "choices":[
                {"id":"a","text":"A","effects":[{"op":"set_flag","id":"ready"}]},
                {"id":"b","text":"B","effects":[{"op":"set_flag","id":"ready"}]}
            ]
        }]
    }"#,
    )
    .unwrap();
    History::new(file)
}

#[test]
fn new_condition_keeps_fields_across_kinds_and_uses_one_undo_step() {
    let mut history = history();
    let mut sheet = Sheet::new(List::Requires(1));
    assert!(!sheet.cancel());
    sheet.open(&history.file().nodes[0], None).unwrap();
    let draft = sheet.draft.as_ref().unwrap();
    assert!(draft.key.is_empty());
    assert_eq!(draft.value, "1");
    assert_eq!(draft.kind, Kind::IsSet);
    assert!(sheet.remove(&mut history, 0).is_err());
    sheet.set_key("visits".into());
    sheet.cycle(-1);
    sheet.set_value("12".into());
    let numeric = sheet.draft.clone();
    assert_eq!(numeric.as_ref().unwrap().kind, Kind::AtLeast);
    sheet.cycle(1);
    assert_eq!(sheet.draft.as_ref().unwrap().kind, Kind::IsSet);
    sheet.cycle(i8::MIN);
    sheet.cycle(i8::MAX);
    assert_eq!(sheet.draft, numeric);
    assert!(!history.can_undo());
    assert!(sheet.save(&mut history, 0).unwrap());
    assert!(sheet.draft.is_none() && sheet.index.is_none());
    assert_eq!(sheet.list.get(&history.file().nodes[0], 0), numeric);
    sheet.open(&history.file().nodes[0], Some(0)).unwrap();
    assert!(!sheet.save(&mut history, 0).unwrap());
    assert!(!sheet.cancel());
    assert!(history.undo());
    assert!(!history.dirty());
    assert!(history.redo());
    assert_eq!(sheet.list.get(&history.file().nodes[0], 0), numeric);
}

#[test]
fn rejected_changes_keep_the_draft_and_confirmed_removal_ignores_invalid_text() {
    let mut history = history();
    let mut sheet = Sheet::new(List::Enter);
    sheet.open(&history.file().nodes[0], Some(0)).unwrap();
    sheet.cycle(1);
    assert_eq!(sheet.draft.as_ref().unwrap().kind, Kind::Signal);
    for (key, value) in [("arrived", "0"), ("bad key", "4")] {
        sheet.set_key(key.into());
        sheet.set_value(value.into());
        let before = sheet.draft.clone();
        assert!(sheet.save(&mut history, 0).is_err());
        assert_eq!(sheet.draft, before);
        assert_eq!(sheet.index, Some(0));
        assert!(!history.can_undo());
    }
    sheet.set_key("arrived".into());
    let signal = sheet.draft.clone();
    assert!(sheet.save(&mut history, 0).unwrap());
    sheet.open(&history.file().nodes[0], Some(0)).unwrap();
    assert_eq!(sheet.draft, signal);
    sheet.set_value("invalid".into());
    assert!(sheet.remove(&mut history, 0).unwrap());
    assert!(sheet.index.is_none() && sheet.draft.is_none());
    assert_eq!(sheet.list.len(&history.file().nodes[0]), 1);
    assert!(history.undo());
    assert_eq!(sheet.list.get(&history.file().nodes[0], 0), signal);
    assert!(history.undo());
    assert!(!history.dirty());
}

#[test]
fn stale_indices_and_shifted_choices_cannot_redirect_an_edit() {
    let mut history = history();
    let replacement = List::Effects(0).get(&history.file().nodes[0], 0).unwrap();
    for (list, change) in [
        (
            List::Enter,
            List::Enter.put(0, Some(0), replacement).unwrap(),
        ),
        // The shifted rule is identical, but the original list length changed.
        (List::Enter, List::Enter.remove(0, 0)),
        // The second choice carries the same rule as the first.
        (List::Effects(0), Edit::RemoveChoice { node: 0, choice: 0 }),
    ] {
        let mut sheet = Sheet::new(list);
        sheet.open(&history.file().nodes[0], Some(0)).unwrap();
        sheet.set_key("other".into());
        let before = sheet.draft.clone();
        assert!(
            sheet
                .open(&history.file().nodes[0], Some(usize::MAX))
                .is_err()
        );
        assert!(sheet.save(&mut history, usize::MAX).is_err());
        assert!(history.apply(change).unwrap());
        assert!(list.get(&history.file().nodes[0], 0).is_some());
        assert!(sheet.save(&mut history, 0).is_err());
        assert!(sheet.remove(&mut history, 0).is_err());
        assert_eq!(sheet.draft, before);
        assert!(sheet.cancel());
        assert!(!sheet.cancel());
        assert!(history.undo());
        assert!(!history.dirty());
    }
    let mut missing = Sheet::new(List::Effects(2));
    assert!(missing.open(&history.file().nodes[0], None).is_err());
    assert!(missing.draft.is_none());
}
