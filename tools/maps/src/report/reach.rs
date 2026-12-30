use mapkit::{
    Result,
    world::{Address, MAX_BLOCKS, WorldDocument, WorldError, WorldReach},
};
use serde::Serialize;
use std::{
    ffi::{OsStr, OsString},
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
    let bad = "Укажите имя этажа и клетку двумя целыми числами через запятую";
    Address::parse(level.to_str().ok_or(bad)?, xy.to_str().ok_or(bad)?).map_err(|_| bad.to_string())
}

fn measure(path: &Path, level: &OsStr, xy: &OsStr, extra: &[OsString]) -> Result<(u8, Report)> {
    let goal = address(level, xy)?;
    if extra.len() > MAX_BLOCKS * 3 {
        return Err(format!("За один раз можно закрыть до {MAX_BLOCKS} клеток"));
    }
    let mut closed = Vec::new();
    for group in extra.chunks(3) {
        let [flag, id, cell] = group else {
            return Err("После --block укажите этаж и клетку x,y".into());
        };
        if flag != "--block" {
            return Err("Для закрытия клетки используйте --block".into());
        }
        closed.push(address(id, cell)?);
    }
    let world = WorldDocument::open(path)?;
    let coverage = match world.reach_with_obstacles(&goal, &closed) {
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

pub fn run(path: &Path, level: &OsStr, xy: &OsStr, extra: &[OsString], json: bool) -> Result<u8> {
    let (code, report) = match measure(path, level, xy, extra) {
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
            if !data.blocked.is_empty() {
                println!("Временно закрыто клеток    {}", data.blocked.len());
            }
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
