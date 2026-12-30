//! Shared limits for source documents, cooked maps and pack directories.

use serde::{
    Deserialize, Deserializer,
    de::{Error, SeqAccess, Visitor},
};

pub(super) const MAX_LAYERS: usize = 1024;
pub(super) const MAX_CELLS: usize = 16 * 1024 * 1024;

// Cap each array before growing it and avoid per-element JSON value trees.
pub(super) fn bounded_sequence<'de, T: Deserialize<'de>, A: SeqAccess<'de>>(
    mut seq: A,
    limit: usize,
    message: &'static str,
) -> Result<Vec<T>, A::Error> {
    let mut values = Vec::new();
    while let Some(value) = seq.next_element()? {
        if values.len() == limit {
            return Err(A::Error::custom(message));
        }
        values.push(value);
    }
    Ok(values)
}

pub(super) fn bounded_list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
    limit: usize,
    message: &'static str,
) -> Result<Option<Vec<T>>, D::Error> {
    struct List<T>(usize, &'static str, std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for List<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a bounded Tiled array")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            bounded_sequence(seq, self.0, self.1)
        }
    }
    d.deserialize_seq(List(limit, message, std::marker::PhantomData))
        .map(Some)
}
