use super::*;
use crate::{
    DialogueSession, DialogueSessionError, QuestBook, QuestDefinition, QuestObjective, QuestStatus,
    StoryFlags,
};
use yuyib_assets::{ImportCancellation, ImportError, ImporterRegistry};

const SAMPLE: &[u8] = include_bytes!("../../../examples/panel.ydialogue");

fn sample() -> DialogueFile {
    DialogueFile::decode(SAMPLE).unwrap()
}

fn registry() -> ImporterRegistry<DialogueGraph> {
    let mut registry = ImporterRegistry::default();
    registry.register(DialogueJsonImporter).unwrap();
    registry
}

#[test]
fn same_graph_from_memory_registry_and_reencoded_source() {
    let mut file = sample();
    file.nodes[1].text = "Готово\nجاهز\n確認".into();
    let bytes = file.encode().unwrap();
    assert_eq!(DialogueFile::decode(&bytes).unwrap(), file);
    assert_eq!(
        DialogueFile::decode(&bytes).unwrap().encode().unwrap(),
        bytes
    );
    let r = registry();
    for source in [
        ImportSource::new("panel.YDIALOGUE", &bytes),
        ImportSource::new("ui/panel", &bytes).with_media_type(MEDIA_TYPE),
    ] {
        let loaded = r.import(source).unwrap();
        assert_eq!(loaded.asset, file.build().unwrap());
        assert_eq!(loaded.importer.id, "yuyib.dialogue-json");
        assert!(loaded.dependencies.is_empty() && loaded.diagnostics.is_empty());
    }
    assert!(matches!(
        r.import(ImportSource::new("panel.json", &bytes)),
        Err(ImportError::NoImporterFound { .. })
    ));
    let cancelled = ImportCancellation::new();
    cancelled.cancel();
    assert!(matches!(
        r.import_with_cancellation(ImportSource::new("panel.ydialogue", &bytes), &cancelled),
        Err(ImportError::Cancelled)
    ));
}

#[test]
fn conditions_effects_and_quest_signals_run_only_on_valid_actions() {
    let graph = sample().build().unwrap();
    let mut flags = StoryFlags::new();
    let mut book = QuestBook::default();
    book.register(
        QuestDefinition::new(
            "panel",
            vec![QuestObjective::new("test", "indicator.test", 1).unwrap()],
        )
        .unwrap(),
    )
    .unwrap();
    let quest = "panel".into();
    book.start(&quest).unwrap();
    let (mut session, _, _) = DialogueSession::start(graph, &mut flags, Some(&mut book));
    let before = flags.clone();
    let hidden = session.choose(&"result".into(), &mut flags, Some(&mut book));
    assert!(matches!(
        hidden,
        Err(DialogueSessionError::ChoiceNotVisible { .. })
    ));
    assert_eq!(flags, before);
    assert_eq!(flags.counter(&"visits".into()), 1);
    let ids = |s: &DialogueSession, f: &StoryFlags| {
        s.presentation(f)
            .unwrap()
            .choices
            .iter()
            .map(|c| c.id.widget_key())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(&session, &flags),
        ["dlg-choice:test", "dlg-choice:cancel"]
    );
    let (_, events) = session
        .choose(&"test".into(), &mut flags, Some(&mut book))
        .unwrap();
    assert_eq!(
        events,
        [
            crate::QuestTransition::ObjectiveProgressed {
                quest: quest.clone(),
                objective: "test".into(),
                previous: 0,
                current: 1,
                target: 1,
            },
            crate::QuestTransition::Completed {
                quest: quest.clone()
            },
        ]
    );
    assert_eq!(
        book.progress(&quest).unwrap().status(),
        QuestStatus::Completed
    );
    assert_eq!(flags.counter(&"visits".into()), 2);
    assert_eq!(
        ids(&session, &flags),
        ["dlg-choice:result", "dlg-choice:cancel"]
    );
    session.choose(&"result".into(), &mut flags, None).unwrap();
    assert_eq!(flags.counter(&"visits".into()), 0);
    assert!(!flags.flag(&"tested".into()));
    session.acknowledge(&flags).unwrap();
    assert!(!session.is_active());
}

#[test]
fn cycles_are_valid_and_disconnected_nodes_get_one_warning() {
    let mut file = sample();
    let mut node = file.nodes[1].clone();
    for i in 0..100 {
        node.id = format!("orphan{i}");
        file.nodes.push(node.clone());
    }
    let bytes = file.encode().unwrap();
    let loaded = registry()
        .import(ImportSource::new("panel.ydialogue", &bytes))
        .unwrap();
    assert_eq!(loaded.diagnostics.len(), 1);
    assert_eq!(loaded.diagnostics[0].code, "dialogue.unreachable");
    assert!(loaded.diagnostics[0].message.starts_with("100 "));
}

#[test]
fn malformed_fields_unsupported_versions_and_dangling_edges_fail() {
    let text = std::str::from_utf8(SAMPLE).unwrap();
    for (from, to) in [
        (r#""version": 1"#, r#""version": 2"#),
        (r#""version": 1"#, r#""version": 1,"version": 1"#),
        (r#""id": "test""#, r#""id": "cancel""#),
        (r#""id": "test""#, r#""id": "bad key""#),
        (r#""id": "report""#, r#""id": "panel""#),
        (r#""next": "report""#, r#""next": "missing""#),
        (r#""speaker""#, r#""speeker""#),
        (r#""start": "panel""#, r#""start": "absent""#),
        (r#""set_flag""#, r#""run_script""#),
        (
            r#""op": "set_flag""#,
            r#""op": "set_flag","op":"clear_flag""#,
        ),
        (r#""set_flag""#, r#""set_flag","value":false"#),
        (r#""minimum": 2"#, r#""minimum": -2"#),
        (
            r#""event": "indicator.test", "amount": 1"#,
            r#""event":"event","amount":0"#,
        ),
        (r#""id": "report""#, r#""id":null"#),
    ] {
        assert!(text.contains(from));
        let bad = text.replacen(from, to, 1);
        assert!(
            DialogueFile::decode(bad.as_bytes()).is_err(),
            "accepted {to}"
        );
    }
    let tuple_choice = br#"{"version":1,"id":"d","start":"a","nodes":[
        {"id":"a","text":"line","choices":[["x","end",null,[],[]]]}
    ]}"#;
    for bytes in [
        &b"[1,\"a\",\"a\",[]]"[..],
        br#"{"version":1,"id":"d","start":"a","nodes":[["a",null,"line",[],[]]]}"#,
        tuple_choice,
        &[0xff, 0xff],
    ] {
        assert!(DialogueFile::decode(bytes).is_err());
    }
    for i in 0..SAMPLE.len() - 1 {
        assert!(DialogueFile::decode(&SAMPLE[..i]).is_err());
    }
}

#[test]
fn refuses_oversized_input_and_invalid_edits_before_publication() {
    let mut bytes = SAMPLE.to_vec();
    bytes.resize(MAX_SOURCE_BYTES, b' ');
    assert!(DialogueFile::decode(&bytes).is_ok());
    bytes.push(b' ');
    assert!(matches!(
        DialogueFile::decode(&bytes),
        Err(DialogueFileError::TooLarge)
    ));
    let mut file = sample();
    file.nodes[0].choices[0].effects[1] = Effect::EmitQuestSignal {
        event: "ok".into(),
        amount: 0,
    };
    assert!(matches!(
        file.encode(),
        Err(DialogueFileError::Invalid {
            node: Some(0),
            choice: Some(0),
            field: "amount",
            ..
        })
    ));
    let mut file = sample();
    file.nodes[0].text = "я".repeat(4096);
    assert!(file.encode().is_ok());
    file.nodes[0].text.push('a');
    assert!(file.encode().is_err());
    let mut file = sample();
    file.nodes[0].choices[0].requires = vec![Condition::FlagSet { id: "a".into() }; MAX_RULES + 1];
    assert!(file.build().is_err());
    file.nodes = vec![file.nodes[1].clone(); MAX_NODES + 1];
    assert!(matches!(
        file.build(),
        Err(DialogueFileError::Invalid { field: "nodes", .. })
    ));
}

#[test]
fn graph_limits_and_escaped_output_are_enforced_separately() {
    let mut file = sample();
    let template = file.nodes[0].choices[2].clone();
    file.nodes.clear();
    for i in 0..MAX_CHOICES / MAX_OPTIONS {
        let mut node = Node {
            id: format!("n{i}"),
            text: "x".into(),
            speaker: None,
            enter: vec![],
            choices: vec![],
        };
        for j in 0..MAX_OPTIONS {
            node.choices.push(Choice {
                id: format!("n{i}.c{j}"),
                text: "x".into(),
                ..template.clone()
            });
        }
        file.nodes.push(node);
    }
    file.start = "n0".into();
    let bytes = file.encode().unwrap();
    assert_eq!(DialogueFile::decode(&bytes).unwrap(), file);
    file.nodes.push(Node {
        id: "extra".into(),
        text: "x".into(),
        speaker: None,
        enter: vec![],
        choices: vec![template],
    });
    assert!(matches!(
        file.build(),
        Err(DialogueFileError::Invalid {
            field: "choices",
            ..
        })
    ));
    let mut file = sample();
    let mut node = file.nodes[1].clone();
    node.text = "\\".repeat(8000);
    for i in 0..20 {
        node.id = format!("n{i}");
        file.nodes.push(node.clone());
    }
    assert!(file.build().is_ok());
    assert!(matches!(file.encode(), Err(DialogueFileError::TooLarge)));
}
