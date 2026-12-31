//! Inspector fields for the ordered rules in a dialogue source.

use super::history::Edit;
use yuyib::gameplay::dialogue::json::{Condition, Effect, Node};

#[cfg(test)]
#[path = "rules/tests.rs"]
mod tests;

/// Choice indices refer to the source, including currently hidden responses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum List {
    Enter,
    Requires(usize),
    Effects(usize),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Kind {
    Set,
    Clear,
    IsSet,
    IsClear,
    AtLeast,
    Assign,
    Add,
    Signal,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Rule {
    pub key: String,
    pub value: String,
    pub kind: Kind,
}

impl List {
    pub(super) fn kinds(self) -> &'static [Kind] {
        match self {
            Self::Requires(_) => &[Kind::IsSet, Kind::IsClear, Kind::AtLeast],
            Self::Enter | Self::Effects(_) => &[
                Kind::Set,
                Kind::Clear,
                Kind::Assign,
                Kind::Add,
                Kind::Signal,
            ],
        }
    }

    pub(super) fn len(self, node: &Node) -> usize {
        match self {
            Self::Enter => node.enter.len(),
            Self::Requires(i) => node.choices.get(i).map_or(0, |c| c.requires.len()),
            Self::Effects(i) => node.choices.get(i).map_or(0, |c| c.effects.len()),
        }
    }

    pub(super) fn get(self, node: &Node, index: usize) -> Option<Rule> {
        let fields = |kind, key: &str, value: Option<&u32>| Rule {
            key: key.to_owned(),
            value: value.map_or_else(String::new, u32::to_string),
            kind,
        };
        let effect = match self {
            Self::Enter => node.enter.get(index)?,
            Self::Effects(i) => node.choices.get(i)?.effects.get(index)?,
            Self::Requires(i) => {
                return Some(match node.choices.get(i)?.requires.get(index)? {
                    Condition::FlagSet { id } => fields(Kind::IsSet, id, None),
                    Condition::FlagClear { id } => fields(Kind::IsClear, id, None),
                    Condition::CounterAtLeast { id, minimum } => {
                        fields(Kind::AtLeast, id, Some(minimum))
                    }
                });
            }
        };
        Some(match effect {
            Effect::SetFlag { id } => fields(Kind::Set, id, None),
            Effect::ClearFlag { id } => fields(Kind::Clear, id, None),
            Effect::SetCounter { id, value } => fields(Kind::Assign, id, Some(value)),
            Effect::AddCounter { id, amount } => fields(Kind::Add, id, Some(amount)),
            Effect::EmitQuestSignal { event, amount } => fields(Kind::Signal, event, Some(amount)),
        })
    }

    pub(super) fn remove(self, node: usize, index: usize) -> Edit {
        let index = Some(index);
        let choice = match self {
            Self::Enter => None,
            Self::Effects(i) => Some(i),
            Self::Requires(choice) => {
                return Edit::Condition {
                    node,
                    choice,
                    index,
                    value: None,
                };
            }
        };
        Edit::Effect {
            node,
            choice,
            index,
            value: None,
        }
    }

    /// Append without an index, or replace a rule in place. Flag kinds ignore the
    /// hidden numeric field. History validates source indices, ID syntax and list
    /// limits before committing the edit.
    ///
    /// # Errors
    /// Rejects incompatible kinds, blank names and invalid numeric fields.
    pub(super) fn put(self, node: usize, index: Option<usize>, rule: Rule) -> Result<Edit, String> {
        let id = match rule.key.trim() {
            "" => return Err("Укажите имя флага, счётчика или события.".into()),
            trimmed if trimmed.len() != rule.key.len() => trimmed.to_owned(),
            _ => rule.key,
        };
        let number = || {
            let min = u32::from(rule.kind == Kind::Signal);
            rule.value
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|n| *n >= min)
                .ok_or_else(|| format!("Введите целое число от {min} до {}.", u32::MAX))
        };
        let choice = match self {
            Self::Enter => None,
            Self::Effects(i) => Some(i),
            Self::Requires(choice) => {
                let condition = match rule.kind {
                    Kind::IsSet => Condition::FlagSet { id },
                    Kind::IsClear => Condition::FlagClear { id },
                    Kind::AtLeast => Condition::CounterAtLeast {
                        id,
                        minimum: number()?,
                    },
                    _ => return Err("Выберите условие для флага или счётчика.".into()),
                };
                return Ok(Edit::Condition {
                    node,
                    choice,
                    index,
                    value: Some(condition),
                });
            }
        };
        let effect = match rule.kind {
            Kind::Set => Effect::SetFlag { id },
            Kind::Clear => Effect::ClearFlag { id },
            Kind::Assign => Effect::SetCounter {
                id,
                value: number()?,
            },
            Kind::Add => Effect::AddCounter {
                id,
                amount: number()?,
            },
            Kind::Signal => Effect::EmitQuestSignal {
                event: id,
                amount: number()?,
            },
            _ => return Err("Выберите эффект для реплики или ответа.".into()),
        };
        Ok(Edit::Effect {
            node,
            choice,
            index,
            value: Some(effect),
        })
    }
}

impl Kind {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Set => "Установить флаг",
            Self::Clear => "Снять флаг",
            Self::IsSet => "Флаг установлен",
            Self::IsClear => "Флаг не установлен",
            Self::AtLeast => "Счётчик не меньше",
            Self::Assign => "Задать счётчик",
            Self::Add => "Увеличить счётчик",
            Self::Signal => "Сигнал задания",
        }
    }

    pub(super) fn numeric(self) -> bool {
        matches!(
            self,
            Self::AtLeast | Self::Assign | Self::Add | Self::Signal
        )
    }
}

impl Rule {
    pub(super) fn describe(&self) -> String {
        let Self { key, value, kind } = self;
        match kind {
            Kind::Set | Kind::Clear => format!("{} {key}", kind.title()),
            Kind::IsSet => format!("Флаг {key} установлен"),
            Kind::IsClear => format!("Флаг {key} не установлен"),
            Kind::AtLeast => format!("Счётчик {key} ≥ {value}"),
            Kind::Assign => format!("Счётчик {key} = {value}"),
            Kind::Add => format!("Счётчик {key} +{value}"),
            Kind::Signal => format!("Сигнал {key} · {value}"),
        }
    }
}
