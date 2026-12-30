use mapkit::{
    Result,
    world::{WorldDocument, WorldError},
};
use serde::Serialize;
use std::{
    io::{self, Write},
    path::Path,
};

#[derive(Serialize)]
struct Floor<'a> {
    id: &'a str,
    map: &'a str,
    grid: [u32; 2],
}

#[derive(Serialize)]
struct Visit<'a> {
    level: &'a str,
    cells: Vec<[u32; 2]>,
}

#[derive(Serialize)]
struct Report<'a> {
    ready: bool,
    status: &'static str,
    levels: Vec<Floor<'a>>,
    portals: usize,
    steps: Option<usize>,
    visits: Vec<Visit<'a>>,
    message: String,
}

fn print_json(report: &Report<'_>) -> Result<()> {
    let mut out = io::stdout().lock();
    serde_json::to_writer(&mut out, report).map_err(|e| e.to_string())?;
    writeln!(out).map_err(|e| e.to_string())
}

pub fn run(path: &Path, json: bool) -> Result<u8> {
    let doc = match WorldDocument::open(path) {
        Ok(doc) => doc,
        Err(message) if json => {
            print_json(&Report {
                ready: false,
                status: "invalid",
                levels: vec![],
                portals: 0,
                steps: None,
                visits: vec![],
                message,
            })?;
            return Ok(2);
        }
        Err(message) => return Err(message),
    };
    let world = doc.manifest();
    let mut out = Report {
        ready: false,
        status: "invalid",
        levels: Vec::new(),
        portals: world.portals.len(),
        steps: None,
        visits: vec![],
        message: doc.summary(),
    };
    for (i, level) in world.levels.iter().enumerate() {
        out.levels.push(Floor {
            id: &level.id,
            map: &level.map,
            grid: doc.sheet(i).ok_or("Нет данных этажа")?.grid(),
        });
    }
    let code = match doc.plan() {
        Ok(plan) => {
            out.ready = true;
            out.steps = plan.steps();
            out.status = if out.steps.is_some() {
                "found"
            } else {
                "ready"
            };
            for segment in plan.segments() {
                let (index, _) = segment[0];
                out.visits.push(Visit {
                    level: &world.levels[index].id,
                    cells: segment.iter().map(|(_, cell)| *cell).collect(),
                });
            }
            0
        }
        Err(WorldError::NoPath) => {
            out.status = "unreachable";
            1
        }
        Err(WorldError::BlockedPortal(_)) => {
            out.status = "blocked_portal";
            1
        }
        Err(_) => 2,
    };
    if json {
        print_json(&out)?;
    } else {
        println!("Этажей  {}    Переходов  {}", out.levels.len(), out.portals);
        println!("{}", out.message);
        for visit in out.visits {
            let from = visit.cells[0];
            let to = visit.cells[visit.cells.len() - 1];
            println!(
                "{}    {},{} → {},{}",
                visit.level, from[0], from[1], to[0], to[1]
            );
        }
    }
    Ok(code)
}
