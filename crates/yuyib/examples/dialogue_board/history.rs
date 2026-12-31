//! Source-order dialogue edits. Only validated JSON snapshots enter the timeline.

use std::{collections::HashSet, sync::Arc};
use yuyib::gameplay::dialogue::json::{
    Choice, Condition, DialogueFile, DialogueFileError, Effect, MAX_CHOICES, MAX_NODES,
    MAX_OPTIONS, MAX_RULES, MAX_SOURCE_BYTES, Node,
};

#[cfg(test)]
#[path = "history/tests.rs"]
mod tests;

const MAX_EDITS: usize = 32;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const _: () = assert!(2 * MAX_SOURCE_BYTES <= MAX_BYTES);
const NO_NODE: &str = "Реплика не найдена.";
const NO_CHOICE: &str = "Ответ не найден.";

/// Indices refer to the current source, not a filtered list or the runtime graph.
/// For rules, omit the index to append or omit the value to remove an existing rule.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Edit {
    Start(usize),
    Link {
        node: usize,
        choice: usize,
        to: Option<usize>,
    },
    Text {
        node: usize,
        text: String,
    },
    /// Trim the name. An empty name removes the speaker.
    Speaker {
        node: usize,
        text: String,
    },
    /// Without a choice, edit the effects on entering the node.
    Effect {
        node: usize,
        choice: Option<usize>,
        index: Option<usize>,
        value: Option<Effect>,
    },
    Condition {
        node: usize,
        choice: usize,
        index: Option<usize>,
        value: Option<Condition>,
    },
    Caption {
        node: usize,
        choice: usize,
        text: String,
    },
    AddNode {
        from: Option<(usize, usize)>,
        text: String,
    },
    AddChoice {
        node: usize,
        text: String,
    },
    RemoveChoice {
        node: usize,
        choice: usize,
    },
    RemoveNode(usize),
}

/// Undo and redo share a single window, so moving its cursor never evicts edits.
pub(super) struct History {
    file: DialogueFile,
    versions: Vec<Arc<[u8]>>,
    cursor: usize,
    saved: Arc<[u8]>,
    dirty: bool,
}

impl History {
    /// Start with a valid, saved document, normally from `DialogueFile::decode`.
    ///
    /// # Panics
    /// Panics if the initial file cannot be encoded.
    pub(super) fn new(file: DialogueFile) -> Self {
        let saved: Arc<[u8]> = file.encode().expect("validated dialogue source").into();
        Self {
            file,
            versions: vec![Arc::clone(&saved)],
            cursor: 0,
            saved,
            dirty: false,
        }
    }

    pub(super) fn file(&self) -> &DialogueFile {
        &self.file
    }

    pub(super) fn dirty(&self) -> bool {
        self.dirty
    }

    pub(super) fn can_undo(&self) -> bool {
        self.cursor > 0
    }

    pub(super) fn can_redo(&self) -> bool {
        self.cursor + 1 < self.versions.len()
    }

    /// Call after a successful export. The redo branch remains available.
    pub(super) fn mark_saved(&mut self) {
        self.saved = Arc::clone(&self.versions[self.cursor]);
        self.dirty = false;
    }

    /// Returns false for an unchanged source.
    ///
    /// # Errors
    /// An out-of-range index, unsafe removal or invalid source leaves the file and both
    /// directions of history untouched.
    pub(super) fn apply(&mut self, edit: Edit) -> Result<bool, String> {
        let mut next = self.file.clone();
        edit.apply_to(&mut next)?;
        if next == self.file {
            return Ok(false);
        }
        let bytes = next.encode().map_err(|error| edit_error(&error))?;
        self.versions.truncate(self.cursor + 1);
        self.versions.push(bytes.into());
        self.trim();
        self.select(self.versions.len() - 1, next);
        Ok(true)
    }

    pub(super) fn undo(&mut self) -> bool {
        self.can_undo() && self.restore(self.cursor - 1)
    }

    pub(super) fn redo(&mut self) -> bool {
        self.can_redo() && self.restore(self.cursor + 1)
    }

    fn restore(&mut self, index: usize) -> bool {
        // Every snapshot has already passed encode. Decode checks the graph again.
        let Ok(file) = DialogueFile::decode(&self.versions[index]) else {
            return false;
        };
        self.select(index, file);
        true
    }

    fn select(&mut self, index: usize, file: DialogueFile) {
        // An independent edit can recreate the saved source after a branch or eviction.
        self.dirty = self.versions[index] != self.saved;
        self.cursor = index;
        self.file = file;
    }

    fn trim(&mut self) {
        // Count the saved copy even if it is now outside the undo/redo window.
        // Two legal documents always fit, including a detached save and the head.
        let mut bytes = self.saved.len();
        let mut keep = 0;
        for version in self.versions.iter().rev().take(MAX_EDITS + 1) {
            if !Arc::ptr_eq(version, &self.saved) {
                bytes += version.len();
            }
            if bytes > MAX_BYTES {
                break;
            }
            keep += 1;
        }
        self.versions.drain(..self.versions.len() - keep);
    }
}

fn choice_mut(
    file: &mut DialogueFile,
    node: usize,
    choice: usize,
) -> Result<&mut Choice, &'static str> {
    file.nodes
        .get_mut(node)
        .ok_or(NO_NODE)?
        .choices
        .get_mut(choice)
        .ok_or(NO_CHOICE)
}

fn edit_rule<T>(
    rules: &mut Vec<T>,
    index: Option<usize>,
    value: Option<T>,
) -> Result<(), &'static str> {
    match (index, value) {
        (None, None) => return Err("Выберите правило для удаления."),
        (None, Some(rule)) => rules.push(rule),
        (Some(i), _) if i >= rules.len() => return Err("Правило не найдено."),
        (Some(i), Some(rule)) => rules[i] = rule,
        (Some(i), None) => {
            rules.remove(i);
        }
    }
    Ok(())
}

// Choice IDs are global, including responses hidden by conditions. Also avoid
// reusing a hand-authored node ID for a choice or the converse.
fn fresh_id(file: &DialogueFile, prefix: &str) -> String {
    let mut used = HashSet::from([file.id.as_str()]);
    for node in &file.nodes {
        used.insert(node.id.as_str());
        used.extend(node.choices.iter().map(|choice| choice.id.as_str()));
    }
    (1..=used.len() + 1)
        .map(|n| format!("{prefix}_{n}"))
        .find(|id| !used.contains(id.as_str()))
        .expect("one more candidate than occupied IDs")
}

impl Edit {
    fn apply_to(self, file: &mut DialogueFile) -> Result<(), &'static str> {
        match self {
            Self::Start(node) => {
                file.start
                    .clone_from(&file.nodes.get(node).ok_or(NO_NODE)?.id);
            }
            Self::Link { node, choice, to } => {
                let next = match to {
                    Some(i) => Some(file.nodes.get(i).ok_or(NO_NODE)?.id.clone()),
                    None => None,
                };
                choice_mut(file, node, choice)?.next = next;
            }
            Self::Text { node, text } => file.nodes.get_mut(node).ok_or(NO_NODE)?.text = text,
            Self::Speaker { node, text } => {
                let name = text.trim();
                file.nodes.get_mut(node).ok_or(NO_NODE)?.speaker =
                    (!name.is_empty()).then(|| name.to_owned());
            }
            Self::Effect {
                node,
                choice,
                index,
                value,
            } => {
                let effects = match choice {
                    Some(i) => &mut choice_mut(file, node, i)?.effects,
                    None => &mut file.nodes.get_mut(node).ok_or(NO_NODE)?.enter,
                };
                edit_rule(effects, index, value)?;
            }
            Self::Condition {
                node,
                choice,
                index,
                value,
            } => {
                edit_rule(&mut choice_mut(file, node, choice)?.requires, index, value)?;
            }
            Self::Caption { node, choice, text } => choice_mut(file, node, choice)?.text = text,
            Self::AddNode { from, text } => {
                let id = fresh_id(file, "node");
                if let Some((node, choice)) = from {
                    choice_mut(file, node, choice)?.next = Some(id.clone());
                }
                file.nodes.push(Node {
                    id,
                    text,
                    speaker: None,
                    enter: Vec::new(),
                    choices: Vec::new(),
                });
            }
            Self::AddChoice { node, text } => {
                let id = fresh_id(file, "choice");
                file.nodes
                    .get_mut(node)
                    .ok_or(NO_NODE)?
                    .choices
                    .push(Choice {
                        id,
                        text,
                        next: None,
                        requires: Vec::new(),
                        effects: Vec::new(),
                    });
            }
            Self::RemoveChoice { node, choice } => {
                let choices = &mut file.nodes.get_mut(node).ok_or(NO_NODE)?.choices;
                if choice >= choices.len() {
                    return Err(NO_CHOICE);
                }
                choices.remove(choice);
            }
            Self::RemoveNode(index) => {
                let id = &file.nodes.get(index).ok_or(NO_NODE)?.id;
                if file.nodes.len() == 1 {
                    return Err("В диалоге должна остаться хотя бы одна реплика.");
                }
                if id == &file.start {
                    return Err("Сначала выберите другую начальную реплику.");
                }
                if file.nodes.iter().any(|other| {
                    &other.id != id && other.choices.iter().any(|c| c.next.as_ref() == Some(id))
                }) {
                    return Err("Сначала уберите переходы к этой реплике из других реплик.");
                }
                file.nodes.remove(index);
            }
        }
        Ok(())
    }
}

fn edit_error(error: &DialogueFileError) -> String {
    match error {
        DialogueFileError::TooLarge => {
            format!("Сократите диалог до {} КиБ.", MAX_SOURCE_BYTES / 1024)
        }
        DialogueFileError::Invalid { field: "nodes", .. } => {
            format!("В диалоге допускается до {MAX_NODES} реплик.")
        }
        DialogueFileError::Invalid {
            field: "speaker", ..
        } => "Введите имя говорящего в одну строку без управляющих символов, до 256 байт.".into(),
        DialogueFileError::Invalid { field: "enter", .. }
        | DialogueFileError::Invalid {
            field: "choices",
            choice: Some(_),
            ..
        } => {
            format!("В каждом списке допускается до {MAX_RULES} условий или эффектов.")
        }
        DialogueFileError::Invalid {
            field: "id" | "event",
            ..
        } => "Укажите ID до 96 байт. Допустимы буквы, цифры, дефис, точка и подчёркивание.".into(),
        DialogueFileError::Invalid {
            field: "amount", ..
        } => "Для сигнала задания укажите количество больше нуля.".into(),
        DialogueFileError::Invalid {
            field: "choices", ..
        } => {
            format!("Допускается до {MAX_OPTIONS} ответов на реплику и до {MAX_CHOICES} на диалог.")
        }
        DialogueFileError::Invalid {
            field: "text",
            choice: Some(_),
            ..
        } => "Введите непустой ответ в одну строку без управляющих символов, до 512 байт.".into(),
        DialogueFileError::Invalid { field: "text", .. } => {
            "Введите непустой текст реплики до 8192 байт без служебных символов.".into()
        }
        _ => "Проверьте текст реплик и переходы между ними.".into(),
    }
}
