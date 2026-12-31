use super::super::history::History;
use super::*;
use yuyib::gameplay::dialogue::json::DialogueFile;

#[test]
fn all_rules_round_trip_in_source_order_including_hidden_choices() {
    let file = DialogueFile::decode(
        br#"{
        "version":1,"id":"port","start":"intro","nodes":[
            {"id":"intro","text":"Hello","choices":[{"id":"walk","text":"Walk","next":"pier"}]},
            {"id":"pier","text":"Pier","enter":[{"op":"set_flag","id":"seen"}],
             "choices":[
                {"id":"wait","text":"Wait"},
                {"id":"open","text":"Open","requires":[
                    {"op":"counter_at_least","id":"keys","minimum":0},
                    {"op":"flag_clear","id":"locked"},
                    {"op":"flag_set","id":"ready"}
                ],"effects":[
                    {"op":"add_counter","id":"visits","amount":0},
                    {"op":"clear_flag","id":"ready"},
                    {"op":"emit_quest_signal","event":"port.open","amount":3},
                    {"op":"set_counter","id":"keys","value":4294967295},
                    {"op":"set_flag","id":"opened"}
                ]}
             ]}
        ]
    }"#,
    )
    .unwrap();
    let node = &file.nodes[1];
    let mut history = History::new(file.clone());
    let mut check = |list: List, rows: &[(Kind, &str, &str)]| {
        assert_eq!(list.len(node), rows.len());
        assert!(list.get(node, rows.len()).is_none());
        for (i, &(kind, key, value)) in rows.iter().enumerate() {
            let rule = list.get(node, i).unwrap();
            assert_eq!(
                (rule.kind, rule.key.as_str(), rule.value.as_str()),
                (kind, key, value)
            );
            assert_eq!(kind.numeric(), !value.is_empty());
            let description = rule.describe();
            assert!(description.contains(key) && description.contains(value));
            let same = list.put(1, Some(i), rule).unwrap();
            assert!(!history.apply(same).unwrap());
        }
        for i in (0..rows.len()).rev() {
            assert!(history.apply(list.remove(1, i)).unwrap());
            assert_eq!(list.len(&history.file().nodes[1]), i);
        }
        for i in 0..rows.len() {
            let append = list.put(1, None, list.get(node, i).unwrap()).unwrap();
            assert!(history.apply(append).unwrap());
        }
        assert_eq!(history.file(), &file);
        assert!(!history.dirty());
    };
    check(List::Enter, &[(Kind::Set, "seen", "")]);
    check(
        List::Requires(1),
        &[
            (Kind::AtLeast, "keys", "0"),
            (Kind::IsClear, "locked", ""),
            (Kind::IsSet, "ready", ""),
        ],
    );
    check(
        List::Effects(1),
        &[
            (Kind::Add, "visits", "0"),
            (Kind::Clear, "ready", ""),
            (Kind::Signal, "port.open", "3"),
            (Kind::Assign, "keys", "4294967295"),
            (Kind::Set, "opened", ""),
        ],
    );
    for stale in [List::Requires(2), List::Effects(usize::MAX)] {
        assert_eq!(stale.len(node), 0);
        assert_eq!(stale.get(node, 0), None);
    }
}

fn put(list: List, kind: Kind, key: &str, value: &str) -> Result<Edit, String> {
    list.put(
        7,
        Some(2),
        Rule {
            key: key.into(),
            value: value.into(),
            kind,
        },
    )
}

#[test]
fn menus_offer_only_compatible_kinds_in_button_order() {
    let conditions = &[Kind::IsSet, Kind::IsClear, Kind::AtLeast];
    let effects = &[
        Kind::Set,
        Kind::Clear,
        Kind::Assign,
        Kind::Add,
        Kind::Signal,
    ];
    assert_eq!(List::Requires(0).kinds(), conditions);
    assert_eq!(List::Enter.kinds(), effects);
    assert_eq!(List::Effects(0).kinds(), effects);
    for &kind in conditions.iter().chain(effects) {
        assert!((1..=20).contains(&kind.title().chars().count()));
        for list in [List::Enter, List::Effects(3), List::Requires(3)] {
            let value = if kind.numeric() { "1" } else { "" };
            assert_eq!(
                put(list, kind, "ключ", value).is_ok(),
                list.kinds().contains(&kind)
            );
        }
    }
}

#[test]
fn numbers_are_unsigned_and_only_signals_require_positive_progress() {
    for value in ["", "  ", "-1", "1.5", "4294967296"] {
        assert!(put(List::Enter, Kind::Add, "keys", value).is_err());
        assert!(put(List::Requires(1), Kind::AtLeast, "keys", value).is_err());
    }
    assert!(put(List::Enter, Kind::Signal, "arrived", "0").is_err());
    assert!(put(List::Enter, Kind::Set, "  ", "").is_err());
    assert_eq!(
        put(List::Effects(3), Kind::Signal, " маяк ", " 12 ").unwrap(),
        Edit::Effect {
            node: 7,
            choice: Some(3),
            index: Some(2),
            value: Some(Effect::EmitQuestSignal {
                event: "маяк".into(),
                amount: 12
            }),
        }
    );
}
