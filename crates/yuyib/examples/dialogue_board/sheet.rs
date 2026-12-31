//! One rule draft. Only a successful save or removal goes through the board's history.

use super::{
    history::{Edit, History},
    rules::{List, Rule},
};
use yuyib::gameplay::dialogue::json::Node;

#[cfg(test)]
#[path = "sheet/tests.rs"]
mod tests;

#[derive(Clone, Debug)]
pub(super) struct Sheet {
    pub list: List,
    pub index: Option<usize>,
    pub draft: Option<Rule>,
    opened: Option<Target>,
}

// Rules have no IDs. Check the original value and length as well as the owning
// IDs so a deletion shifting another (possibly identical) rule cannot retarget an edit.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Target {
    node: String,
    choice: Option<String>,
    list: List,
    index: Option<usize>,
    len: usize,
    rule: Option<Rule>,
}

fn target(node: &Node, list: List, index: Option<usize>) -> Result<Target, &'static str> {
    let choice = match list {
        List::Enter => None,
        List::Requires(i) | List::Effects(i) => {
            Some(node.choices.get(i).ok_or("Ответ не найден.")?.id.clone())
        }
    };
    let rule = index
        .map(|i| list.get(node, i).ok_or("Правило не найдено."))
        .transpose()?;
    Ok(Target {
        node: node.id.clone(),
        choice,
        list,
        index,
        len: list.len(node),
        rule,
    })
}

impl Sheet {
    pub(super) fn new(list: List) -> Self {
        Self {
            list,
            index: None,
            draft: None,
            opened: None,
        }
    }

    /// Begin an edit at a source index, or a new draft when the index is absent.
    ///
    /// # Errors
    /// A missing choice or rule leaves the previous draft intact.
    pub(super) fn open(&mut self, node: &Node, index: Option<usize>) -> Result<(), String> {
        let opened = target(node, self.list, index)?;
        self.draft = Some(opened.rule.clone().unwrap_or_else(|| Rule {
            key: String::new(),
            value: "1".into(),
            kind: self.list.kinds()[0],
        }));
        self.index = index;
        self.opened = Some(opened);
        Ok(())
    }

    /// The numeric field stays in the draft even when a flag hides it.
    pub(super) fn cycle(&mut self, step: i8) {
        let Some(draft) = &mut self.draft else { return };
        let kinds = self.list.kinds();
        let Some(i) = kinds.iter().position(|&kind| kind == draft.kind) else {
            return;
        };
        let offset = usize::from(step.unsigned_abs()) % kinds.len();
        let next = if step < 0 {
            i + kinds.len() - offset
        } else {
            i + offset
        };
        draft.kind = kinds[next % kinds.len()];
    }

    pub(super) fn set_key(&mut self, key: String) {
        if let Some(draft) = &mut self.draft {
            draft.key = key;
        }
    }

    pub(super) fn set_value(&mut self, value: String) {
        if let Some(draft) = &mut self.draft {
            draft.value = value;
        }
    }

    /// An unchanged save also closes the draft and returns false.
    ///
    /// # Errors
    /// Rejects missing or invalid drafts and stale selections without closing the draft.
    pub(super) fn save(&mut self, history: &mut History, node: usize) -> Result<bool, String> {
        let draft = self.draft.clone().ok_or("Сначала откройте правило.")?;
        let edit = self.list.put(node, self.index, draft)?;
        self.commit(history, node, edit)
    }

    /// Remove the original rule after host confirmation, ignoring uncommitted fields.
    ///
    /// # Errors
    /// Rejects new drafts, missing rules and stale selections.
    pub(super) fn remove(&mut self, history: &mut History, node: usize) -> Result<bool, String> {
        let index = self
            .index
            .ok_or("Выберите существующее правило для удаления.")?;
        self.commit(history, node, self.list.remove(node, index))
    }

    fn commit(&mut self, history: &mut History, node: usize, edit: Edit) -> Result<bool, String> {
        let current = history
            .file()
            .nodes
            .get(node)
            .ok_or("Реплика не найдена.")?;
        let selected = target(current, self.list, self.index)?;
        if self.opened.as_ref() != Some(&selected) {
            return Err("Список изменился. Откройте правило заново.".into());
        }
        let changed = history.apply(edit)?;
        self.cancel();
        Ok(changed)
    }

    /// Return true only when leaving the draft for the list.
    pub(super) fn cancel(&mut self) -> bool {
        self.opened = None;
        self.index = None;
        self.draft.take().is_some()
    }
}
