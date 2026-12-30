use mapkit::{Cell, Map, Result, RouteStatus, read_map};
use std::{ffi::OsStr, io, path::Path};

fn endpoint(map: &Map, arg: &OsStr) -> Result<Cell> {
    let bad = "Укажите имя точки или пару координат x,y без пробелов";
    let text = arg.to_str().ok_or(bad)?;
    if let Some((x, y)) = text.split_once(',') {
        let parse = |s: &str| {
            if s.bytes().all(|b| b.is_ascii_digit()) {
                s.parse::<u32>().map_err(|_| bad)
            } else {
                Err(bad)
            }
        };
        return Ok(Cell::new(parse(x)?, parse(y)?));
    }
    let mut hits = map.markers().iter().filter(|m| m.name == text);
    let marker = hits.next().ok_or("На карте нет точки с таким именем")?;
    if hits.next().is_some() {
        return Err("Имя точки повторяется. Укажите координаты x,y".into());
    }
    Ok(marker.cell)
}

pub fn run(path: &OsStr, from: &OsStr, to: &OsStr, json: bool) -> Result<u8> {
    let map = read_map(Path::new(path))?;
    let route = map.route(endpoint(&map, from)?, endpoint(&map, to)?)?;
    if json {
        serde_json::to_writer(io::stdout().lock(), &route).map_err(|e| e.to_string())?;
        println!();
    } else {
        println!(
            "({}, {}) → ({}, {})   {}",
            route.start.x,
            route.start.y,
            route.goal.x,
            route.goal.y,
            route.summary()
        );
    }
    Ok(u8::from(route.status != RouteStatus::Found))
}
