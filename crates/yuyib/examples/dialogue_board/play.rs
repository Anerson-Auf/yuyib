//! A private playthrough of the validated source at the time the editor starts it.

use std::collections::BTreeMap;
use yuyib::gameplay::dialogue::{DialogueSession, StoryFlags, json::DialogueFile};

#[cfg(test)]
#[path = "play/tests.rs"]
mod tests;

const MAX_STEPS: usize = 128;

#[derive(Clone)]
struct Run {
    session: DialogueSession,
    flags: StoryFlags,
}

impl Run {
    // None acknowledges a line. A choice that ends the dialogue still has an index.
    fn apply(&mut self, choice: Option<usize>) -> Result<(), String> {
        if let Some(index) = choice {
            let id = self
                .session
                .current_node()
                .and_then(|node| node.choices().get(index))
                .ok_or_else(|| "Такого ответа здесь нет.".to_owned())?
                .id()
                .clone();
            self.session
                .choose(&id, &mut self.flags, None)
                .map_err(|_| "Этот ответ сейчас недоступен.".to_owned())?;
        } else {
            self.session
                .acknowledge(&self.flags)
                .map_err(|_| "Сначала выберите ответ.".to_owned())?;
        }
        Ok(())
    }
}

struct Step {
    node: usize,
    choice: Option<usize>,
}

struct Marks {
    departures: usize,
    uses: Vec<usize>,
}

pub(super) struct Play {
    initial: Run,
    live: Run,
    indices: BTreeMap<String, usize>,
    current: Option<usize>,
    visible: Vec<usize>,
    marks: Vec<Marks>,
    history: Vec<Step>,
}

impl Play {
    pub(super) fn start(file: &DialogueFile) -> Result<Self, String> {
        let graph = file
            .build()
            .map_err(|_| "Исправьте ошибки диалога перед проверкой.".to_owned())?;
        let mut flags = StoryFlags::new();
        let (session, _, _) = DialogueSession::start(graph, &mut flags, None);
        let initial = Run { session, flags };
        let mut play = Self {
            live: initial.clone(),
            initial,
            indices: file
                .nodes
                .iter()
                .enumerate()
                .map(|(index, node)| (node.id.clone(), index))
                .collect(),
            current: None,
            visible: Vec::new(),
            marks: file
                .nodes
                .iter()
                .map(|node| Marks {
                    departures: 0,
                    uses: vec![0; node.choices.len()],
                })
                .collect(),
            history: Vec::new(),
        };
        play.refresh();
        Ok(play)
    }

    fn refresh(&mut self) {
        self.visible.clear();
        let Some(node) = self.live.session.current_node() else {
            self.current = None;
            return;
        };
        self.current = Some(self.indices[node.id().as_str()]);
        self.visible.extend(
            node.choices()
                .iter()
                .enumerate()
                .filter_map(|(i, choice)| choice.is_visible(&self.live.flags).then_some(i)),
        );
    }

    pub(super) fn node(&self) -> Option<usize> {
        self.current
    }

    /// Local indices in the source node, including gaps left by hidden answers.
    pub(super) fn visible(&self) -> &[usize] {
        &self.visible
    }

    /// Queued UI actions must still belong to this presentation before dispatch.
    pub(super) fn choose(&mut self, choice: usize) -> Result<(), String> {
        self.step(Some(choice))
    }

    pub(super) fn finish(&mut self) -> Result<(), String> {
        self.step(None)
    }

    fn step(&mut self, choice: Option<usize>) -> Result<(), String> {
        let node = self
            .current
            .ok_or_else(|| "Диалог уже завершён.".to_owned())?;
        if self.steps() >= MAX_STEPS {
            return Err(format!(
                "Достигнут предел в {MAX_STEPS} шагов. Вернитесь на шаг назад."
            ));
        }
        self.live.apply(choice)?;
        self.history.push(Step { node, choice });
        self.marks[node].departures += 1;
        if let Some(index) = choice {
            self.marks[node].uses[index] += 1;
        }
        self.refresh();
        Ok(())
    }

    pub(super) fn back(&mut self) -> bool {
        let Some((last, prefix)) = self.history.split_last() else {
            return false;
        };
        // The session owns its graph. Replay from the original entry state only
        // on undo, keeping the live session intact until the whole prefix succeeds.
        let mut previous = self.initial.clone();
        for step in prefix {
            if previous.apply(step.choice).is_err() {
                return false;
            }
        }
        self.live = previous;
        self.marks[last.node].departures -= 1;
        if let Some(index) = last.choice {
            self.marks[last.node].uses[index] -= 1;
        }
        self.history.pop();
        self.refresh();
        true
    }

    pub(super) fn can_back(&self) -> bool {
        !self.history.is_empty()
    }

    pub(super) fn visits(&self, node: usize) -> usize {
        // Each visit has exactly one outgoing action, except the current line.
        self.marks.get(node).map_or(0, |marks| marks.departures)
            + usize::from(self.current == Some(node))
    }

    pub(super) fn used(&self, node: usize, choice: usize) -> bool {
        self.marks
            .get(node)
            .and_then(|marks| marks.uses.get(choice))
            .is_some_and(|&count| count > 0)
    }

    pub(super) fn steps(&self) -> usize {
        self.history.len()
    }
}
