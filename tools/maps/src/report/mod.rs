pub mod html;
pub mod reach;
pub mod route;
mod scan;
pub mod world;

use mapkit::{Issue, PROFILE, PropertySchema, Result, Severity, read_map};
use scan::Batch;
use serde::Serialize;
use std::{
    ffi::OsString,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Check,
    Scan,
}

struct Input {
    source: PathBuf,
    label: String,
}

#[derive(Serialize)]
struct Record<'a> {
    path: &'a str,
    ok: bool,
    width: Option<u32>,
    height: Option<u32>,
    markers: Option<usize>,
    issues: Vec<Issue>,
    failure: Option<String>,
}
impl<'a> Record<'a> {
    fn check(file: &'a Input, strict: bool, schema: Option<&PropertySchema>) -> Self {
        match read_map(&file.source) {
            Ok(m) => {
                let mut issues = m.validate();
                if let Some(schema) = schema {
                    issues.extend(schema.validate(&m));
                }
                Self {
                    path: &file.label,
                    ok: !issues
                        .iter()
                        .any(|issue| strict || issue.severity == Severity::Error),
                    width: Some(m.width()),
                    height: Some(m.height()),
                    markers: Some(m.markers().len()),
                    issues,
                    failure: None,
                }
            }
            Err(e) => Self {
                path: &file.label,
                ok: false,
                width: None,
                height: None,
                markers: None,
                issues: Vec::new(),
                failure: Some(e),
            },
        }
    }

    fn print(&self, out: &mut impl Write) -> io::Result<()> {
        let state = if self.ok { "OK" } else { "ОШИБКА" };
        writeln!(out, "{state}  {}", self.path)?;
        if let Some(reason) = &self.failure {
            writeln!(out, "  {reason}")?;
        } else if let (Some(w), Some(h), Some(n)) = (self.width, self.height, self.markers) {
            writeln!(
                out,
                "  {w} × {h} / точек {n} / замечаний {}",
                self.issues.len()
            )?;
            for i in self.issues.iter().take(30) {
                if i.code.starts_with("SCHEMA_") {
                    writeln!(out, "  {} / {}", i.code, i.message)?;
                } else {
                    writeln!(out, "  {} / {} / {}", i.code, i.location(), i.message)?;
                }
            }
            if self.issues.len() > 30 {
                writeln!(out, "  Полный список доступен через --json")?;
            }
        }
        Ok(())
    }
}

#[derive(Default, Serialize)]
struct Summary {
    total: usize,
    passed: usize,
    invalid: usize,
    unreadable: usize,
    scan_errors: usize,
    skipped: usize,
    other_files: usize,
}

fn emit(
    batch: Batch,
    mode: Mode,
    json: bool,
    strict: bool,
    schema: Option<&PropertySchema>,
    mut out: impl Write,
) -> io::Result<u8> {
    let mut totals = Summary {
        total: batch.files.len(),
        scan_errors: batch.skipped.iter().filter(|s| s.error).count(),
        skipped: batch.skipped.len(),
        other_files: batch.other_files,
        ..Default::default()
    };
    if json {
        write!(out, r#"{{"format":"{PROFILE}","files":["#)?;
    }
    // A folder full of damaged maps can have millions of issues. Release each
    // parsed map and its diagnostics before moving to the next file.
    for (index, file) in batch.files.iter().enumerate() {
        let row = Record::check(file, strict, schema);
        if row.ok {
            totals.passed += 1;
        } else if row.failure.is_some() {
            totals.unreadable += 1;
        } else {
            totals.invalid += 1;
        }
        if json {
            if index > 0 {
                out.write_all(b",")?;
            }
            serde_json::to_writer(&mut out, &row)?;
        } else {
            row.print(&mut out)?;
        }
    }
    if json {
        out.write_all(b"]")?;
        if mode == Mode::Scan {
            out.write_all(br#","skipped":"#)?;
            serde_json::to_writer(&mut out, &batch.skipped)?;
            out.write_all(br#","summary":"#)?;
            serde_json::to_writer(&mut out, &totals)?;
        }
        writeln!(out, "}}")?;
    } else if mode == Mode::Scan {
        for skip in batch.skipped.iter().take(30) {
            let state = if skip.error {
                "ОШИБКА"
            } else {
                "ПРОПУСК"
            };
            writeln!(out, "{state}  {} / {}", skip.path, skip.reason)?;
        }
        if totals.skipped > 30 {
            writeln!(out, "Все пропуски доступны через --json")?;
        }
        if totals.total == 0 && totals.scan_errors == 0 {
            writeln!(out, "В папке нет карт TMX")?;
        }
        writeln!(
            out,
            "Карт {} / прошли {} / с замечаниями {} / не прочитано {}",
            totals.total, totals.passed, totals.invalid, totals.unreadable
        )?;
        writeln!(
            out,
            "Пропусков {} / из них ошибок обхода {} / файлов других форматов {}",
            totals.skipped, totals.scan_errors, totals.other_files
        )?;
    }
    out.flush()?;
    Ok(if totals.scan_errors + totals.unreadable > 0 {
        2
    } else if totals.total == 0 || totals.invalid > 0 {
        1
    } else {
        0
    })
}

pub fn run(args: &[OsString], mode: Mode) -> Result<u8> {
    let (mut json, mut strict, mut flags) = (false, false, true);
    let mut paths = Vec::new();
    let mut args = args.iter();
    let mut schema = None;
    while let Some(arg) = args.next() {
        if flags {
            if arg == "--" {
                flags = false;
                continue;
            }
            if arg == "--json" {
                json = true;
                continue;
            }
            if arg == "--strict" {
                strict = true;
                continue;
            }
            if arg == "--schema" {
                if schema.is_some() {
                    return Err("Укажите --schema один раз".into());
                }
                let filename = args
                    .next()
                    .filter(|v| !v.is_empty() && !v.to_string_lossy().starts_with("--"))
                    .ok_or("После --schema укажите файл JSON")?;
                schema = Some(PropertySchema::open(Path::new(filename))?);
                continue;
            }
            if arg.to_string_lossy().starts_with('-') {
                return Err(
                    "Проверьте параметры. Допустимы --json, --strict, --schema и -- перед путём"
                        .into(),
                );
            }
        }
        paths.push(Path::new(arg));
    }
    let batch = match mode {
        Mode::Check if paths.is_empty() => return Err("Передайте хотя бы одну карту TMX".into()),
        Mode::Check => Batch {
            files: paths
                .into_iter()
                .map(|p| Input {
                    source: p.to_owned(),
                    label: p.to_string_lossy().into_owned(),
                })
                .collect(),
            ..Batch::default()
        },
        Mode::Scan if paths.len() == 1 && !paths[0].as_os_str().is_empty() => Batch::scan(paths[0]),
        Mode::Scan => return Err("Укажите одну папку с картами TMX".into()),
    };
    emit(
        batch,
        mode,
        json,
        strict,
        schema.as_ref(),
        io::BufWriter::new(io::stdout().lock()),
    )
    .map_err(|e| e.to_string())
}
