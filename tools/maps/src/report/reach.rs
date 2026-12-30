use mapkit::{
    Result,
    world::{Address, WorldDocument, WorldError, WorldReach},
};
use serde::Serialize;
use std::{
    ffi::OsStr,
    io::{self, Write},
    path::Path,
};

#[derive(Serialize)]
struct Report {
    status: &'static str,
    message: String,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    details: Option<WorldReach>,
}

fn address(level: &OsStr, xy: &OsStr) -> Result<Address> {
    let bad = "Укажите клетку двумя целыми числами через запятую";
    let level = level
        .to_str()
        .filter(|s| !s.is_empty() && s.len() <= 48)
        .ok_or("Проверьте имя этажа")?;
    let (x, y) = xy.to_str().and_then(|s| s.split_once(',')).ok_or(bad)?;
    let parse = |s: &str| {
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(bad);
        }
        s.parse::<u32>().map_err(|_| bad)
    };
    Ok(Address {
        level: level.into(),
        cell: [parse(x)?, parse(y)?],
    })
}

fn measure(path: &Path, level: &OsStr, xy: &OsStr) -> Result<(u8, Report)> {
    let goal = address(level, xy)?;
    let world = WorldDocument::open(path)?;
    let coverage = match world.reach(&goal) {
        Ok(coverage) => coverage,
        Err(WorldError::BlockedPortal(i)) => {
            return Ok((
                1,
                Report {
                    status: "blocked_portal",
                    message: format!("Проверьте переход {}", i + 1),
                    details: None,
                },
            ));
        }
        Err(why) => return Err(why.to_string()),
    };
    let (status, code) = if !coverage.goal_open {
        ("blocked_goal", 1)
    } else if coverage.complete() {
        ("complete", 0)
    } else {
        ("partial", 1)
    };
    let message = if coverage.goal_open {
        format!(
            "До цели можно дойти из {} клеток, всего проходимых клеток {}",
            coverage.reachable, coverage.walkable
        )
    } else {
        "Целевая клетка закрыта".into()
    };
    Ok((
        code,
        Report {
            status,
            message,
            details: Some(coverage),
        },
    ))
}

pub fn run(path: &Path, level: &OsStr, xy: &OsStr, json: bool) -> Result<u8> {
    let (code, report) = match measure(path, level, xy) {
        Ok(pair) => pair,
        Err(message) if json => (
            2,
            Report {
                status: "invalid",
                message,
                details: None,
            },
        ),
        Err(why) => return Err(why),
    };
    if json {
        let mut out = io::stdout().lock();
        serde_json::to_writer(&mut out, &report).map_err(|e| e.to_string())?;
        writeln!(out).map_err(|e| e.to_string())?;
    } else {
        println!("{}", report.message);
        if let Some(data) = report.details {
            for floor in data.levels {
                let missing = floor
                    .first_unreachable
                    .map_or_else(String::new, |[x, y]| format!("    Нет пути из {x},{y}"));
                let longest = floor.max_steps.map_or_else(String::new, |n| {
                    format!("    Самый длинный путь в шагах  {n}")
                });
                println!(
                    "{}    {} / {}{}{}",
                    floor.id, floor.reachable, floor.walkable, longest, missing
                );
            }
        }
    }
    Ok(code)
}
