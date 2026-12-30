use crate::{
    Issue, MAX_FIELDS, MAX_MARKERS, Map, Marker, Result,
    checks::{identifier, printable},
    storage::read_limited,
};
use serde::{
    Deserialize, Deserializer,
    de::{Error, MapAccess, Visitor},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    marker::PhantomData,
    path::Path,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Schema {
    version: u32,
    #[serde(deserialize_with = "unique_keys")]
    classes: BTreeMap<String, Class>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Class {
    #[serde(default, deserialize_with = "unique_keys")]
    fields: BTreeMap<String, Rule>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Rule {
    required: bool,
    values: Option<Vec<String>>,
    target_class: Option<String>,
}

// serde's default map deserializer would silently replace an earlier rule.
fn unique_keys<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<String, T>, D::Error> {
    struct Keys<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for Keys<T> {
        type Value = BTreeMap<String, T>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("список правил с разными именами")
        }
        fn visit_map<A: MapAccess<'de>>(
            self,
            mut input: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut out = BTreeMap::new();
            while let Some((key, value)) = input.next_entry::<String, T>()? {
                if out.insert(key, value).is_some() {
                    return Err(A::Error::custom("Имя повторяется в схеме"));
                }
            }
            Ok(out)
        }
    }
    d.deserialize_map(Keys(PhantomData))
}

/// Optional project rules, independent of TMX parsing and built-in validation.
pub struct PropertySchema(Schema);

impl PropertySchema {
    pub fn open(path: &Path) -> Result<Self> {
        Self::parse(&read_limited(path, 1024 * 1024)?)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self> {
        if bytes.len() > 1024 * 1024 {
            return Err("Размер схемы превышает 1 МиБ".into());
        }
        let schema: Schema =
            serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
                .map_err(|e| format!("Ошибка схемы. {e}"))?;
        if schema.version != 1 || !(1..=MAX_MARKERS).contains(&schema.classes.len()) {
            return Err("Для схемы версии 1 укажите от 1 до 256 классов".into());
        }
        for (name, class) in &schema.classes {
            if !identifier(name) || class.fields.len() > MAX_FIELDS {
                return Err("Проверьте имя класса и предел 32 поля на класс".into());
            }
            for (key, rule) in &class.fields {
                if !identifier(key) {
                    return Err(format!("У класса {name} некорректное имя поля"));
                }
                if let Some(values) = &rule.values
                    && (!(1..=256).contains(&values.len())
                        || values.iter().collect::<BTreeSet<_>>().len() != values.len()
                        || values.iter().any(|v| {
                            !printable(v)
                                || v.chars().count() > 256
                                || (rule.required && v.trim().is_empty())
                        }))
                {
                    return Err(format!(
                        "{name}.{key} требует от 1 до 256 разных допустимых строк"
                    ));
                }
                if let Some(target) = &rule.target_class
                    && (!key.starts_with("ref_") || !schema.classes.contains_key(target))
                {
                    return Err(format!(
                        "{name}.{key} может задавать target_class только для ref_* и объявленного класса"
                    ));
                }
            }
        }
        Ok(Self(schema))
    }

    /// Return only project-specific issues. Use Map::validate for base diagnostics.
    pub fn validate(&self, map: &Map) -> Vec<Issue> {
        let mut names = BTreeMap::new();
        for m in map.markers() {
            names
                .entry(m.name.as_str())
                .and_modify(|v| *v = None)
                .or_insert(Some(m));
        }
        let mut issues = Vec::new();
        for m in map.markers() {
            let Some(class) = self.0.classes.get(&m.class) else {
                issues.push(problem(
                    m,
                    "class",
                    "SCHEMA_CLASS",
                    "Класс отсутствует в схеме",
                ));
                continue;
            };
            for key in m.fields.keys() {
                if !class.fields.contains_key(key) {
                    issues.push(problem(
                        m,
                        key,
                        "SCHEMA_FIELD",
                        "Поле не объявлено у этого класса",
                    ));
                }
            }
            for (key, rule) in &class.fields {
                let value = m.fields.get(key);
                if rule.required && value.is_none_or(|v| v.trim().is_empty()) {
                    issues.push(problem(
                        m,
                        key,
                        "SCHEMA_REQUIRED",
                        "Заполните обязательное поле",
                    ));
                    continue;
                }
                let Some(value) = value else { continue };
                if let Some(allowed) = &rule.values
                    && !allowed.contains(value)
                {
                    issues.push(problem(
                        m,
                        key,
                        "SCHEMA_VALUE",
                        "Значение вне списка допустимых строк",
                    ));
                }
                if let Some(required) = &rule.target_class
                    && let Some(Some(target)) = names.get(value.as_str())
                    && &target.class != required
                {
                    issues.push(problem(
                        m,
                        key,
                        "SCHEMA_TARGET_CLASS",
                        &format!(
                            "Нужна цель класса {required}. Указана точка #{} класса {}",
                            target.id, target.class
                        ),
                    ));
                }
            }
        }
        issues
    }
}

fn problem(m: &Marker, key: &str, code: &'static str, detail: &str) -> Issue {
    Issue::marker(
        code,
        m,
        format!("#{} ({}, {}) / {key} / {detail}", m.id, m.cell.x, m.cell.y),
    )
}
