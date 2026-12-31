use super::{DialogueFile, Play};

fn dialogue() -> DialogueFile {
    DialogueFile::decode(
        br#"{"version":1,"id":"tower","start":"ask","nodes":[
          {"id":"top","text":"You made it.","choices":[
            {"id":"locked","text":"Wait","requires":[{"op":"flag_clear","id":"seen"}]}
          ]},
          {"id":"ask","text":"Climb?","enter":[{"op":"add_counter","id":"tries","amount":1}],
           "choices":[
            {"id":"climb","text":"Up","next":"top","requires":[
              {"op":"counter_at_least","id":"tries","minimum":3},
              {"op":"flag_set","id":"seen"}]},
            {"id":"again","text":"Again","next":"ask","effects":[{"op":"set_flag","id":"seen"}]},
            {"id":"leave","text":"Leave"},
            {"id":"skip","text":"Skip","requires":[{"op":"flag_clear","id":"seen"}]}
          ]}
        ]}"#,
    )
    .unwrap()
}

#[test]
fn loops_restore_flags_counters_and_repeated_edges() {
    let file = dialogue();
    let original = file.clone();
    let mut play = Play::start(&file).unwrap();
    assert_eq!(play.node(), Some(1));
    assert_eq!(play.visible(), &[1, 2, 3]);
    assert!(!play.can_back());
    assert!(!play.back());
    assert!(play.choose(0).is_err());
    assert!(play.choose(usize::MAX).is_err());
    assert!(play.finish().is_err());
    assert_eq!((play.steps(), play.visits(1)), (0, 1));

    play.choose(1).unwrap();
    assert_eq!(play.visible(), &[1, 2]);
    assert!(play.choose(3).is_err());
    assert!(!play.used(1, 3));
    play.choose(1).unwrap();
    assert_eq!(play.visible(), &[0, 1, 2]);
    assert_eq!((play.steps(), play.visits(1)), (2, 3));
    assert_eq!(Play::start(&file).unwrap().visible(), &[1, 2, 3]);
    assert!(play.back());
    assert_eq!(play.visible(), &[1, 2]);
    assert!(play.used(1, 1));
    assert!(play.back());
    assert!(!play.used(1, 1));
    assert_eq!(play.visible(), &[1, 2, 3]);
    assert_eq!((play.steps(), play.visits(1)), (0, 1));
    assert_eq!(file, original);
}

#[test]
fn undo_acknowledgement_then_take_a_different_exit() {
    let mut play = Play::start(&dialogue()).unwrap();
    for choice in [1, 1, 0] {
        play.choose(choice).unwrap();
    }
    assert_eq!(play.node(), Some(0));
    assert!(play.visible().is_empty());
    assert!(play.choose(0).is_err());
    play.finish().unwrap();
    assert_eq!(play.node(), None);
    assert_eq!((play.steps(), play.visits(0)), (4, 1));
    assert!(play.used(1, 0));
    assert!(!play.used(0, 0));
    assert!(play.can_back());
    assert!(play.back());
    assert_eq!(play.node(), Some(0));
    assert_eq!(play.visits(0), 1);
    assert!(play.back());
    assert_eq!(play.visits(0), 0);
    assert!(!play.used(1, 0));

    play.choose(2).unwrap();
    assert_eq!(play.node(), None);
    assert!(play.visible().is_empty());
    assert!(play.finish().is_err());
    assert!(play.choose(1).is_err());
    assert_eq!((play.steps(), play.visits(1)), (3, 3));
    assert!(play.used(1, 2));
    assert!(play.back());
    assert!(!play.used(1, 2));
    assert_eq!(play.visible(), &[0, 1, 2]);
}

#[test]
fn limit_preserves_the_path_and_back_frees_one_step() {
    let mut play = Play::start(&dialogue()).unwrap();
    for _ in 0..127 {
        play.choose(1).unwrap();
    }
    play.choose(0).unwrap();
    assert!(play.finish().is_err());
    assert_eq!(play.node(), Some(0));
    assert_eq!((play.steps(), play.visits(1)), (128, 128));
    assert!(play.back());
    play.choose(1).unwrap();
    assert!(play.choose(2).is_err());
    assert_eq!((play.steps(), play.visits(1)), (128, 129));
    assert_eq!(play.visible(), &[0, 1, 2]);
    assert!(!play.used(1, 2));
    assert!(!play.used(1, 0));
}

#[test]
fn invalid_edits_do_not_change_a_running_session() {
    let mut file = dialogue();
    let mut play = Play::start(&file).unwrap();
    file.nodes.remove(0);
    assert!(Play::start(&file).is_err());
    for choice in [1, 1, 0] {
        play.choose(choice).unwrap();
    }
    assert_eq!(play.node(), Some(0));
    assert_eq!(play.visits(usize::MAX), 0);
    assert!(!play.used(0, usize::MAX));
    assert!(!play.used(usize::MAX, 0));
}
