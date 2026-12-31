use super::*;

fn source() -> DialogueFile {
    DialogueFile::decode(
        r#"{
            "version":1,"id":"harbour","start":"intro",
            "nodes":[
                {
                    "id":"intro","speaker":"Смотритель","text":"Куда?",
                    "enter":[{"op":"add_counter","id":"visits","amount":1}],
                    "choices":[
                        {
                            "id":"choice_1","text":"К маяку","next":"node_1",
                            "requires":[{"op":"flag_set","id":"key"}],
                            "effects":[{"op":"set_flag","id":"departed"}]
                        },
                        {"id":"end","text":"Уйти"}
                    ]
                },
                {
                    "id":"node_1","text":"Маяк",
                    "choices":[{"id":"choice_2","text":"Осмотреть","next":"node_1"}]
                }
            ]
        }"#
        .as_bytes(),
    )
    .unwrap()
}

fn text(value: &str) -> Edit {
    Edit::Text {
        node: 0,
        text: value.into(),
    }
}

#[test]
fn speaker_is_trimmed_or_removed_and_invalid_names_preserve_redo() {
    let mut history = History::new(source());
    let speaker = |name: &str| Edit::Speaker {
        node: 0,
        text: name.into(),
    };
    assert!(!history.apply(speaker("  Смотритель ")).unwrap());
    assert!(history.apply(speaker("\u{2003}Анна Ли\n")).unwrap());
    assert_eq!(history.file().nodes[0].speaker.as_deref(), Some("Анна Ли"));
    assert!(history.apply(speaker(" \t\u{2003}")).unwrap());
    assert!(history.file().nodes[0].speaker.is_none());
    assert!(!history.apply(speaker("")).unwrap());
    assert!(history.undo());
    assert!(history.apply(speaker("Анна\nЛи")).is_err());
    assert!(history.apply(speaker(&"я".repeat(129))).is_err());
    assert_eq!(history.file().nodes[0].speaker.as_deref(), Some("Анна Ли"));
    assert!(history.redo());
    assert!(history.file().nodes[0].speaker.is_none());
}

fn effect(choice: Option<usize>, index: Option<usize>, value: Option<Effect>) -> Edit {
    Edit::Effect {
        node: 0,
        choice,
        index,
        value,
    }
}

fn condition(index: Option<usize>, value: Option<Condition>) -> Edit {
    Edit::Condition {
        node: 0,
        choice: 0,
        index,
        value,
    }
}

#[test]
fn ordered_rules_on_entry_and_a_hidden_choice_round_trip_independently() {
    let mut expected = source();
    let mut history = History::new(expected.clone());
    let signal = Effect::EmitQuestSignal {
        event: "arrived".into(),
        amount: 1,
    };
    let clear = Effect::ClearFlag { id: "key".into() };
    let set = Effect::SetCounter {
        id: "visits".into(),
        value: 3,
    };
    let counter = Condition::CounterAtLeast {
        id: "visits".into(),
        minimum: 2,
    };
    let locked = Condition::FlagClear { id: "open".into() };
    for edit in [
        effect(None, None, Some(signal.clone())),
        effect(Some(0), None, Some(clear.clone())),
        effect(Some(0), None, Some(signal.clone())),
        condition(None, Some(counter.clone())),
        effect(Some(0), Some(0), Some(set.clone())),
        condition(Some(0), Some(locked.clone())),
    ] {
        assert!(history.apply(edit).unwrap());
    }
    expected.nodes[0].enter.push(signal.clone());
    expected.nodes[0].choices[0].effects = vec![set, clear, signal];
    expected.nodes[0].choices[0].requires = vec![locked, counter];
    assert_eq!(history.file(), &expected);
    history.mark_saved();

    for edit in [
        effect(None, Some(0), None),
        effect(Some(0), Some(0), None),
        condition(Some(0), None),
    ] {
        assert!(history.apply(edit).unwrap());
    }
    let mut removed = expected.clone();
    removed.nodes[0].enter.remove(0);
    removed.nodes[0].choices[0].effects.remove(0);
    removed.nodes[0].choices[0].requires.remove(0);
    assert_eq!(history.file(), &removed);
    for _ in 0..3 {
        assert!(history.undo());
    }
    assert_eq!(history.file(), &expected);
    assert!(!history.dirty());
    for _ in 0..3 {
        assert!(history.redo());
    }
    assert_eq!(history.file(), &removed);
    assert!(history.dirty());
}

#[test]
fn invalid_rules_and_full_lists_leave_the_source_and_history_intact() {
    let mut file = source();
    let node = &mut file.nodes[0];
    let entry = node.enter[0].clone();
    node.enter.resize(MAX_RULES, entry.clone());
    let choice = &mut node.choices[0];
    let required = choice.requires[0].clone();
    choice.requires.resize(MAX_RULES, required.clone());
    choice.effects.resize(MAX_RULES, entry.clone());
    let mut history = History::new(file.clone());
    assert!(history.apply(text("Изменено")).unwrap());
    assert!(history.undo());
    assert!(
        !history
            .apply(effect(None, Some(0), Some(entry.clone())))
            .unwrap()
    );
    for edit in [
        effect(None, None, Some(entry.clone())),
        effect(Some(0), None, Some(entry.clone())),
        condition(None, Some(required)),
        condition(None, None),
        effect(None, None, None),
        effect(Some(2), Some(0), None),
        effect(None, Some(MAX_RULES), Some(entry)),
        condition(Some(usize::MAX), None),
        Edit::Condition {
            node: 2,
            choice: 0,
            index: Some(0),
            value: None,
        },
        condition(
            Some(0),
            Some(Condition::FlagSet {
                id: "два слова".into(),
            }),
        ),
        effect(
            Some(0),
            Some(0),
            Some(Effect::EmitQuestSignal {
                event: "arrived".into(),
                amount: 0,
            }),
        ),
    ] {
        assert!(!history.apply(edit).unwrap_err().is_empty());
    }
    assert_eq!(history.file(), &file);
    assert!(!history.dirty());
    assert!(!history.can_undo());
    assert!(history.redo());
    assert_eq!(history.file().nodes[0].text, "Изменено");
}

#[test]
fn edits_round_trip_in_source_order_with_speaker_conditions_and_effects() {
    let original = source();
    let mut history = History::new(original.clone());
    let mut versions = vec![original.clone()];
    for edit in [
        Edit::Start(1),
        text("Снова здесь?\nКуда идём?"),
        Edit::Caption {
            node: 0,
            choice: 0,
            text: "На причал".into(),
        },
        Edit::AddNode {
            from: Some((0, 0)),
            text: "Причал".into(),
        },
        Edit::AddChoice {
            node: 0,
            text: "Остаться".into(),
        },
        Edit::Link {
            node: 0,
            choice: 2,
            to: Some(0),
        },
    ] {
        assert!(history.apply(edit).unwrap());
        let next = history.file();
        assert_eq!(
            &DialogueFile::decode(&next.encode().unwrap()).unwrap(),
            next
        );
        versions.push(next.clone());
    }

    let edited = history.file();
    assert_eq!(edited.start, "node_1");
    assert_eq!(edited.nodes.len(), 3);
    assert_eq!(edited.nodes[1], original.nodes[1]);
    let mut intro = original.nodes[0].clone();
    intro.text = "Снова здесь?\nКуда идём?".into();
    intro.choices[0].text = "На причал".into();
    intro.choices[0].next = Some("node_2".into());
    intro.choices.push(Choice {
        id: "choice_3".into(),
        text: "Остаться".into(),
        next: Some("intro".into()),
        requires: vec![],
        effects: vec![],
    });
    assert_eq!(edited.nodes[0], intro);
    assert_eq!(edited.nodes[2].id, "node_2");
    assert_eq!(edited.nodes[2].text, "Причал");

    for expected in versions.iter().rev().skip(1) {
        assert!(history.undo());
        assert_eq!(history.file(), expected);
    }
    assert!(!history.undo());
    assert!(!history.dirty());
    for expected in versions.iter().skip(1) {
        assert!(history.redo());
        assert_eq!(history.file(), expected);
    }
    assert!(!history.redo());
}

#[test]
fn only_external_references_block_removal_of_a_non_starting_node() {
    let mut history = History::new(source());
    assert!(history.apply(Edit::RemoveNode(0)).is_err());
    // The incoming choice is conditional, but still references the destination.
    assert!(history.apply(Edit::RemoveNode(1)).is_err());
    assert!(!history.can_undo());
    assert!(
        history
            .apply(Edit::Link {
                node: 0,
                choice: 0,
                to: None
            })
            .unwrap()
    );
    assert!(history.apply(Edit::RemoveNode(1)).unwrap());
    assert!(history.apply(Edit::RemoveNode(0)).is_err());
    let remaining = history.file().nodes[0].clone();
    assert!(remaining.choices[0].next.is_none());
    assert!(
        history
            .apply(Edit::AddNode {
                from: None,
                text: "Отдельно".into()
            })
            .unwrap()
    );
    assert_eq!(history.file().nodes[0], remaining);
    assert!(history.file().nodes[1].choices.is_empty());
    assert!(
        history
            .apply(Edit::RemoveChoice { node: 0, choice: 0 })
            .unwrap()
    );
    assert_eq!(history.file().nodes[0].choices, remaining.choices[1..]);
    assert!(history.undo());
    assert_eq!(history.file().nodes[0], remaining);
}

#[test]
fn invalid_edits_and_no_ops_preserve_the_redo_branch() {
    let original = source();
    let mut history = History::new(original.clone());
    assert!(history.apply(text("Изменено")).unwrap());
    history.mark_saved();
    assert!(history.undo());
    for edit in [
        Edit::Start(usize::MAX),
        Edit::Text {
            node: 2,
            text: "Нет".into(),
        },
        Edit::Link {
            node: 0,
            choice: 0,
            to: Some(2),
        },
        Edit::AddNode {
            from: Some((0, 2)),
            text: "Нет".into(),
        },
        Edit::AddNode {
            from: Some((0, 0)),
            text: "   ".into(),
        },
        Edit::AddChoice {
            node: 2,
            text: "Нет".into(),
        },
        Edit::Caption {
            node: 0,
            choice: 0,
            text: "Две\nстроки".into(),
        },
        Edit::RemoveChoice {
            node: 0,
            choice: usize::MAX,
        },
        Edit::RemoveNode(usize::MAX),
        text(&"я".repeat(4097)),
    ] {
        assert!(!history.apply(edit).unwrap_err().is_empty());
    }
    for edit in [
        Edit::Start(0),
        text("Куда?"),
        Edit::Caption {
            node: 0,
            choice: 1,
            text: "Уйти".into(),
        },
        Edit::Link {
            node: 0,
            choice: 0,
            to: Some(1),
        },
    ] {
        assert!(!history.apply(edit).unwrap());
    }
    assert_eq!(history.file(), &original);
    assert!(history.dirty());
    assert!(!history.can_undo());
    assert!(history.redo());
    assert_eq!(history.file().nodes[0].text, "Изменено");
    assert!(!history.dirty());
}

#[test]
fn saved_state_follows_content_even_after_branching() {
    let mut history = History::new(source());
    assert!(!history.dirty());
    assert!(history.apply(text("А")).unwrap());
    assert!(history.apply(text("Б")).unwrap());
    assert!(history.undo());
    history.mark_saved();
    assert!(!history.dirty());
    assert!(history.redo());
    assert!(history.dirty());
    assert!(history.undo());
    assert!(!history.dirty());
    assert!(history.undo());
    assert!(history.dirty());
    assert!(history.apply(text("В")).unwrap());
    assert!(!history.can_redo());
    assert!(history.dirty());
    assert!(history.apply(text("А")).unwrap());
    assert!(!history.dirty());
}

#[test]
fn undo_and_redo_share_one_bounded_edit_count() {
    let mut history = History::new(source());
    for i in 0..MAX_EDITS + 3 {
        assert!(history.apply(text(&i.to_string())).unwrap());
    }
    for _ in 0..MAX_EDITS {
        assert!(history.undo());
    }
    assert!(!history.can_undo());
    assert_eq!(history.file().nodes[0].text, "2");
    for _ in 0..MAX_EDITS {
        assert!(history.redo());
    }
    assert!(!history.can_redo());
    assert!(history.apply(text("Куда?")).unwrap());
    assert!(!history.dirty());
}

#[test]
fn reaching_the_node_or_choice_limit_does_not_replace_an_existing_link() {
    let mut file = source();
    for i in file.nodes.len()..MAX_NODES {
        file.nodes.push(Node {
            id: format!("line_{i}"),
            speaker: None,
            text: "Да".into(),
            enter: vec![],
            choices: vec![],
        });
    }
    let replies = &mut file.nodes[0].choices;
    for i in replies.len()..MAX_OPTIONS {
        replies.push(Choice {
            id: format!("reply_{i}"),
            text: "Нет".into(),
            next: None,
            requires: vec![],
            effects: vec![],
        });
    }
    let mut history = History::new(file.clone());
    for edit in [
        Edit::AddChoice {
            node: 0,
            text: "Ещё".into(),
        },
        Edit::AddNode {
            from: Some((0, 0)),
            text: "Ещё".into(),
        },
    ] {
        assert!(history.apply(edit).is_err());
        assert_eq!(history.file(), &file);
        assert!(!history.can_undo());
        assert!(!history.dirty());
    }
}

#[test]
fn large_documents_evict_by_encoded_bytes_and_reject_oversized_additions_atomically() {
    let mut file = source();
    for i in 0..31 {
        file.nodes.push(Node {
            id: format!("line_{i}"),
            speaker: None,
            text: "я".repeat(4096),
            enter: vec![],
            choices: vec![],
        });
    }
    let mut history = History::new(file);
    let add = Edit::AddNode {
        from: Some((0, 0)),
        text: "x".repeat(8192),
    };
    assert!(history.apply(add).is_err());
    assert_eq!(
        history.file().nodes[0].choices[0].next.as_deref(),
        Some("node_1")
    );
    assert!(!history.can_undo());
    for i in 0..12 {
        assert!(history.apply(text(&i.to_string())).unwrap());
    }
    // The initial save no longer fits inside the window of recent edits.
    let mut bytes = history.saved.len();
    let mut count = 0;
    loop {
        bytes += history.file().encode().unwrap().len();
        count += 1;
        if !history.undo() {
            break;
        }
    }
    assert!((2..12).contains(&count));
    assert!(bytes <= MAX_BYTES);
    for _ in 1..count {
        assert!(history.redo());
    }
    assert!(!history.can_redo());
    assert_eq!(history.file().nodes[0].text, "11");
}
