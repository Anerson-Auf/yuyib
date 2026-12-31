use super::{
    Choice, Condition, DialogueFile, DialogueFileError, Effect, MAX_CHOICES, MAX_NODES,
    MAX_OPTIONS, MAX_RULES, MAX_SOURCE_BYTES, Node,
};
use crate::{
    DialogueChoice, DialogueCondition, DialogueEffect, DialogueGraph, DialogueNode, DialogueNodeId,
    QuestSignal, StoryFlagId,
};

type Result<T> = std::result::Result<T, DialogueFileError>;

#[derive(Default)]
struct Check {
    node: Option<usize>,
    choice: Option<usize>,
    remaining: usize,
    choices: usize,
}

impl Check {
    fn bad(&self, field: &'static str, reason: &'static str) -> DialogueFileError {
        DialogueFileError::Invalid {
            node: self.node,
            choice: self.choice,
            field,
            reason,
        }
    }

    fn debit(&mut self, len: usize) -> Result<()> {
        self.remaining = self
            .remaining
            .checked_sub(len)
            .ok_or(DialogueFileError::TooLarge)?;
        Ok(())
    }

    fn id<'a>(&mut self, field: &'static str, id: &'a str) -> Result<&'a str> {
        if id.is_empty()
            || id.len() > 96
            || !id
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(self.bad(field, "expected a semantic ID of 1 to 96 UTF-8 bytes"));
        }
        self.debit(id.len())?;
        Ok(id)
    }

    fn label(
        &mut self,
        field: &'static str,
        text: &str,
        max: usize,
        multiline: bool,
    ) -> Result<()> {
        if text.len() > max {
            return Err(self.bad(field, "text exceeds the field limit"));
        }
        if text.trim().is_empty()
            || text
                .chars()
                .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
        {
            return Err(self.bad(field, "empty text or unsupported control character"));
        }
        self.debit(text.len())
    }

    fn flag(&mut self, id: &str) -> Result<StoryFlagId> {
        Ok(self.id("id", id)?.into())
    }

    fn condition(&mut self, value: &Condition) -> Result<DialogueCondition> {
        Ok(match value {
            Condition::FlagSet { id } => DialogueCondition::FlagSet(self.flag(id)?),
            Condition::FlagClear { id } => DialogueCondition::FlagClear(self.flag(id)?),
            Condition::CounterAtLeast { id, minimum } => DialogueCondition::CounterAtLeast {
                id: self.flag(id)?,
                minimum: *minimum,
            },
        })
    }

    fn effect(&mut self, value: &Effect) -> Result<DialogueEffect> {
        Ok(match value {
            Effect::SetFlag { id } => DialogueEffect::SetFlag(self.flag(id)?),
            Effect::ClearFlag { id } => DialogueEffect::ClearFlag(self.flag(id)?),
            Effect::SetCounter { id, value } => DialogueEffect::SetCounter {
                id: self.flag(id)?,
                value: *value,
            },
            Effect::AddCounter { id, amount } => DialogueEffect::AddCounter {
                id: self.flag(id)?,
                amount: *amount,
            },
            Effect::EmitQuestSignal { event, amount } => {
                let event = self.id("event", event)?;
                let signal = QuestSignal::new(event, *amount)
                    .map_err(|_| self.bad("amount", "quest progress must be positive"))?;
                DialogueEffect::EmitQuestSignal(signal)
            }
        })
    }

    fn response(&mut self, c: &Choice) -> Result<DialogueChoice> {
        if c.effects.len() > MAX_RULES || c.requires.len() > MAX_RULES {
            return Err(self.bad("choices", "too many conditions or effects"));
        }
        self.id("id", &c.id)?;
        self.label("text", &c.text, super::MAX_CHOICE_TEXT_BYTES, false)?;
        let next = c
            .next
            .as_deref()
            .map(|id| self.id("next", id).map(DialogueNodeId::from))
            .transpose()?;
        let mut choice = DialogueChoice::new(c.id.as_str(), &c.text, next);
        for rule in &c.requires {
            choice = choice.with_require(self.condition(rule)?);
        }
        for effect in &c.effects {
            choice = choice.with_effect(self.effect(effect)?);
        }
        Ok(choice)
    }

    fn line(&mut self, line: &Node) -> Result<DialogueNode> {
        self.choice = None;
        if line.choices.len() > MAX_OPTIONS || self.choices + line.choices.len() > MAX_CHOICES {
            return Err(self.bad("choices", "too many choices for this node or graph"));
        }
        self.choices += line.choices.len();
        if line.enter.len() > MAX_RULES {
            return Err(self.bad("enter", "too many effects"));
        }
        self.id("id", &line.id)?;
        self.label("text", &line.text, super::MAX_NODE_TEXT_BYTES, true)?;
        let mut node = DialogueNode::new(line.id.as_str(), &line.text);
        if let Some(s) = &line.speaker {
            self.label("speaker", s, super::MAX_SPEAKER_BYTES, false)?;
            node = node.with_speaker(s);
        }
        for effect in &line.enter {
            node = node.with_enter_effect(self.effect(effect)?);
        }
        let mut choices = Vec::with_capacity(line.choices.len());
        for (index, response) in line.choices.iter().enumerate() {
            self.choice = Some(index);
            choices.push(self.response(response)?);
        }
        Ok(node.with_choices(choices))
    }
}

impl DialogueFile {
    /// Build the same validated graph used by manually authored sessions.
    ///
    /// # Errors
    ///
    /// Rejects invalid fields, excess content, duplicate IDs and missing targets.
    pub fn build(&self) -> Result<DialogueGraph> {
        if self.version != 1 {
            return Err(DialogueFileError::Version(self.version));
        }
        let mut check = Check {
            remaining: MAX_SOURCE_BYTES,
            ..Check::default()
        };
        if self.nodes.len() > MAX_NODES {
            return Err(check.bad("nodes", "too many nodes"));
        }
        check.id("id", &self.id)?;
        check.id("start", &self.start)?;
        let mut nodes = Vec::with_capacity(self.nodes.len());
        for (i, node) in self.nodes.iter().enumerate() {
            check.node = Some(i);
            nodes.push(check.line(node)?);
        }
        DialogueGraph::new(self.id.as_str(), self.start.as_str(), nodes)
            .map_err(DialogueFileError::Graph)
    }
}
