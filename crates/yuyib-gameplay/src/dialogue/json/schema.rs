use serde::{
    Deserialize, Deserializer, Serialize,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::fmt;

// JSON structs also accept positional tuples through derive. Persist only named
// fields so a later optional field can never silently reinterpret an old file.
pub(super) struct Object<T>(pub(super) T);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Object<T> {
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        struct Fields<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> Visitor<'de> for Fields<T> {
            type Value = Object<T>;

            fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str("a JSON object")
            }

            fn visit_map<M: MapAccess<'de>>(self, map: M) -> Result<Self::Value, M::Error> {
                T::deserialize(MapAccessDeserializer::new(map)).map(Object)
            }
        }
        input.deserialize_map(Fields(std::marker::PhantomData))
    }
}

fn objects<'de, T: Deserialize<'de>, D: Deserializer<'de>>(input: D) -> Result<Vec<T>, D::Error> {
    let list = Vec::<Object<T>>::deserialize(input)?;
    Ok(list.into_iter().map(|value| value.0).collect())
}

/// Editable versioned source. Use [`DialogueFile::decode`] at the byte boundary.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DialogueFile {
    /// Format version. Currently 1.
    pub version: u32,
    /// Semantic dialogue ID, independent of the file name.
    pub id: String,
    /// Node to enter at the beginning of a session.
    pub start: String,
    /// Nodes in authoring order.
    #[serde(deserialize_with = "objects")]
    pub nodes: Vec<Node>,
}

/// A speaker line and an ordered set of possible responses.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    /// Unique within the dialogue.
    pub id: String,
    /// Optional speaker label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
    /// Multiline body shown on entry.
    pub text: String,
    /// Effects applied on every visit, including the first one.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "objects"
    )]
    pub enter: Vec<Effect>,
    /// No visible choices means that the host may acknowledge the line.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "objects"
    )]
    pub choices: Vec<Choice>,
}

/// One response in a [`Node`].
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Choice {
    /// Unique across the graph, including choices hidden by conditions.
    pub id: String,
    /// Caption of the choice button.
    pub text: String,
    /// Destination node. Omit to end the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// All of these conditions must hold.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "objects"
    )]
    pub requires: Vec<Condition>,
    /// Applied in order before entering the destination.
    #[serde(
        default,
        skip_serializing_if = "Vec::is_empty",
        deserialize_with = "objects"
    )]
    pub effects: Vec<Effect>,
}

/// A closed set of predicates against story state.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Condition {
    /// The named flag is set.
    FlagSet {
        /// Flag ID.
        id: String,
    },
    /// The named flag is clear or absent.
    FlagClear {
        /// Flag ID.
        id: String,
    },
    /// The counter has reached a threshold.
    CounterAtLeast {
        /// Counter ID.
        id: String,
        /// Inclusive lower bound.
        minimum: u32,
    },
}

/// Declarative state changes. No scripts, file names or callbacks.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    /// Set a boolean story flag.
    SetFlag {
        /// Flag ID.
        id: String,
    },
    /// Clear a boolean story flag.
    ClearFlag {
        /// Flag ID.
        id: String,
    },
    /// Replace a counter.
    SetCounter {
        /// Counter ID.
        id: String,
        /// Absolute value.
        value: u32,
    },
    /// Add to a counter, saturating at its maximum.
    AddCounter {
        /// Counter ID.
        id: String,
        /// Increment.
        amount: u32,
    },
    /// Send a progress signal to the host's optional quest book.
    EmitQuestSignal {
        /// Event ID.
        event: String,
        /// Nonzero progress units.
        amount: u32,
    },
}
