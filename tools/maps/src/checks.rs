use crate::{Cell, Map, Marker, Result};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Issue {
    pub code: &'static str,
    pub severity: Severity,
    pub layer: &'static str,
    pub cell: Option<Cell>,
    pub marker: Option<u32>,
    pub message: String,
}
impl Issue {
    fn tile(code: &'static str, layer: &'static str, c: Cell, message: &str) -> Self {
        Self {
            code,
            severity: Severity::Error,
            layer,
            cell: Some(c),
            marker: None,
            message: message.into(),
        }
    }
    pub(crate) fn marker(code: &'static str, m: &Marker, message: impl Into<String>) -> Self {
        Self {
            code,
            severity: Severity::Error,
            layer: "logic",
            cell: Some(m.cell),
            marker: Some(m.id),
            message: message.into(),
        }
    }
    pub fn location(&self) -> String {
        match self.cell {
            Some(c) => format!("{} ({}, {})", self.layer, c.x, c.y),
            None => self.layer.to_string(),
        }
    }
}

pub(crate) fn identifier(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.as_bytes()[0].is_ascii_alphabetic()
        && s.bytes()
            .all(|v| v.is_ascii_alphanumeric() || b"_-.".contains(&v))
}
pub(crate) fn printable(s: &str) -> bool {
    !s.chars()
        .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
}
impl Map {
    pub fn validate(&self) -> Vec<Issue> {
        let mut items = Vec::new();
        for cell in self.cells() {
            let i = self.index(cell);
            if self.floor[i] != 1 {
                items.push(Issue::tile(
                    "FLOOR_TILE",
                    "floor",
                    cell,
                    "Заполните пол левой плиткой",
                ));
            }
            if !matches!(self.walls[i], 0 | 2) {
                items.push(Issue::tile(
                    "WALL_TILE",
                    "walls",
                    cell,
                    "Используйте правую плитку для стен",
                ));
            }
        }
        let mut names = BTreeMap::new();
        for mark in &self.markers {
            *names.entry(&mark.name).or_insert(0usize) += 1;
        }
        let mut cells = BTreeSet::new();
        for m in &self.markers {
            if !identifier(&m.name) {
                items.push(Issue::marker("MARK_NAME",m,"Начните имя с латинской буквы. Допустимы цифры, дефис, точка и подчёркивание. До 64 символов"))
            }
            if names[&m.name] > 1 {
                items.push(Issue::marker(
                    "DUP_NAME",
                    m,
                    format!("Повторяется имя «{}»", m.name),
                ))
            }
            if !identifier(&m.class) {
                items.push(Issue::marker(
                    "MARK_CLASS",
                    m,
                    "Укажите класс по тем же правилам, что и имя",
                ))
            }
            if !cells.insert(m.cell) {
                items.push(Issue::marker(
                    "DUP_CELL",
                    m,
                    "В клетке уже есть точка. Перенесите одну из них",
                ))
            }
            if self.walls[self.index(m.cell)] != 0 {
                items.push(Issue::marker(
                    "MARK_WALL",
                    m,
                    "Перенесите точку со стены на пол",
                ))
            }
            for (key, value) in &m.fields {
                if !identifier(key) {
                    items.push(Issue::marker(
                        "FIELD_KEY",
                        m,
                        format!("Исправьте имя поля «{key}»"),
                    ))
                }
                if !printable(value) || value.chars().count() > 256 {
                    items.push(Issue::marker(
                        "FIELD_VALUE",
                        m,
                        format!("Поле {key} допускает одну строку до 256 символов"),
                    ))
                }
                if key.starts_with("ref_") {
                    match names.get(value) {
                        None => items.push(Issue::marker(
                            "REF_MISSING",
                            m,
                            format!("Поле {key} ссылается на отсутствующую точку «{value}»"),
                        )),
                        Some(1) if value == &m.name => items.push(Issue {
                            severity: Severity::Warning,
                            ..Issue::marker(
                                "REF_SELF",
                                m,
                                format!("Поле {key} ссылается на эту же точку"),
                            )
                        }),
                        Some(1) => {}
                        _ => items.push(Issue::marker(
                            "REF_AMBIGUOUS",
                            m,
                            format!("Ссылка {key} неоднозначна"),
                        )),
                    }
                }
            }
        }
        items
    }
    pub fn ensure_valid(&self) -> Result<()> {
        if let Some(issue) = self
            .validate()
            .iter()
            .find(|i| i.severity == Severity::Error)
        {
            return Err(format!(
                "{} / {}. {}",
                issue.code,
                issue.location(),
                issue.message
            ));
        }
        Ok(())
    }
}
