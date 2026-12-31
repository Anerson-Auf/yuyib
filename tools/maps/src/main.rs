mod report;

use mapkit::{Atlas, Document, Map, Output, PROFILE, Result, read_map};
use std::{env, ffi::OsString, io, path::Path, process::ExitCode};

const HELP: &str = r#"Yuyib Maps / mapcheck
  mapcheck demo <план.tmx>                      Создать пример с точками
  mapcheck new <план.tmx> <ширина> <высота>     Создать чистый план
  mapcheck check [--json] [--strict] [--schema <правила.json>] <файлы.tmx...>
  mapcheck scan <папка> [--json] [--strict] [--schema <правила.json>]
  mapcheck route [--json] <план.tmx> <начало> <конец>   Имя точки или x,y
  mapcheck world [--json] <этажи.yworld|.zip>   Проверить переходы и маршрут
  mapcheck reach [--json] <этажи.yworld|.zip> <этаж> <x,y> [--block <этаж> <x,y>]...
                                                 Откуда можно дойти до цели
  mapcheck bundle <этажи.yworld|.zip> <набор.zip> Упаковать проект с картами
  mapcheck assets <каталог.json> [--json]       Проверить описания ресурсов
  mapcheck atlas <плитки.png>                   Проверить набор плиток
  mapcheck tiles <пол.png> <стены.png> <набор.png>
  mapcheck diff [--json] <до.tmx> <после.tmx>   Сравнить две карты
  mapcheck diff --html <отчёт.html> <до.tmx> <после.tmx>
  mapcheck export <план.tmx> <вид.png|данные.json|сцена.glb|карта.ypack>
  mapcheck pack <план.tmx> <набор.zip>          Собрать карту, атлас, JSON и вид
  mapcheck inspect <набор.zip> [--json]         Сверить пакет перед передачей

  Координаты считаются от нуля слева сверху. Указывайте новые имена файлов.
  Код 0 означает успех, 1 означает замечания или различия, 2 означает ошибку выполнения.
  --strict считает предупреждения ошибками. --json выдаёт отчёт в stdout."#;

fn assets(path: &OsString, json: bool) -> Result<u8> {
    let report = mapkit::check_assets(path.as_ref())?;
    if json {
        serde_json::to_writer(io::stdout().lock(), &report).map_err(|e| e.to_string())?;
        println!();
    } else {
        for item in &report.issues {
            println!(
                "{}  №{}  {}  {}",
                item.code, item.row, item.path, item.message
            );
        }
        for name in &report.internal {
            println!("INTERNAL  {name}  Исключите из внешней поставки");
        }
        println!(
            "Записей {} / внутренних {} / замечаний {}",
            report.total,
            report.internal.len(),
            report.issues.len()
        );
        if report.issues.is_empty() {
            println!("Описания заполнены. Условия распространения проверьте отдельно");
        }
    }
    Ok(u8::from(!report.issues.is_empty()))
}

fn compare(a: &OsString, b: &OsString, json: bool) -> Result<u8> {
    let before = read_map(a.as_ref())?;
    let after = read_map(b.as_ref())?;
    let delta = before.compare(&after);
    if json {
        serde_json::to_writer(io::stdout().lock(), &delta).map_err(|e| e.to_string())?;
        println!();
    } else if delta.is_empty() {
        println!("Карты совпадают");
    } else {
        println!(
            "Размер {} × {} → {} × {}",
            before.width(),
            before.height(),
            after.width(),
            after.height()
        );
        if delta.image_changed || delta.atlas[0] != delta.atlas[1] {
            println!(
                "Набор плиток {} → {} / пиксели {}",
                delta.atlas[0],
                delta.atlas[1],
                if delta.image_changed {
                    "различаются"
                } else {
                    "совпадают"
                }
            );
        }
        println!(
            "Правок плиток {}, изменений точек {}",
            delta.tiles.len(),
            delta.markers.len()
        );
        if delta.order_changed {
            println!("Изменён порядок точек")
        }
        for change in delta.tiles.iter().take(20) {
            let id = |v: Option<u8>| {
                v.map(|n| n.to_string())
                    .unwrap_or_else(|| "вне карты".into())
            };
            println!(
                "{} ({}, {})   {} → {}",
                change.layer,
                change.cell.x,
                change.cell.y,
                id(change.before),
                id(change.after)
            );
        }
        for mark in delta.markers.iter().take(20) {
            let point = |m: Option<&mapkit::Marker>| {
                m.map_or_else(
                    || "нет".into(),
                    |m| format!("{} ({}, {})", m.name, m.cell.x, m.cell.y),
                )
            };
            println!(
                "#{}   {} → {}",
                mark.id,
                point(mark.before),
                point(mark.after)
            );
            if let (Some(a), Some(b)) = (mark.before, mark.after) {
                if a.class != b.class {
                    println!("  Класс  {} → {}", a.class, b.class);
                }
                let fields = a
                    .fields
                    .keys()
                    .chain(b.fields.keys())
                    .filter(|key| a.fields.get(*key) != b.fields.get(*key))
                    .collect::<std::collections::BTreeSet<_>>();
                for key in fields {
                    println!(
                        "  {key}  {} → {}",
                        a.fields.get(key).map_or("нет", String::as_str),
                        b.fields.get(key).map_or("нет", String::as_str)
                    );
                }
            }
        }
        println!("Все значения и поля доступны через --json");
    }
    Ok(u8::from(!delta.is_empty()))
}
fn inspect_pack(path: &OsString, json: bool) -> Result<u8> {
    let result = mapkit::inspect(path.as_ref());
    if json {
        let report = result.unwrap_or_else(|message| mapkit::Inspection {
            format: PROFILE,
            ready: false,
            code: "READ",
            message,
        });
        serde_json::to_writer(io::stdout().lock(), &report).map_err(|e| e.to_string())?;
        println!();
        return Ok(if report.code == "READ" {
            2
        } else {
            u8::from(!report.ready)
        });
    }
    let report = result?;
    if !report.ready {
        println!("Пакет не готов к передаче");
    }
    println!("{}  {}", report.code, report.message);
    Ok(u8::from(!report.ready))
}
fn size(s: &OsString) -> Result<u32> {
    s.to_str()
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| "Укажите целое число от 3 до 128".into())
}
fn command(args: &[OsString]) -> Result<u8> {
    let Some((cmd, params)) = args.split_first() else {
        println!("{HELP}");
        return Ok(0);
    };
    match (cmd.to_str().unwrap_or_default(), params) {
        ("-h" | "--help" | "help", []) => println!("{HELP}"),
        ("--version", []) => println!("mapcheck {}", env!("CARGO_PKG_VERSION")),
        ("check", _) => return report::run(params, report::Mode::Check),
        ("scan", _) => return report::run(params, report::Mode::Scan),
        ("route", [path, from, to]) => return report::route::run(path, from, to, false),
        ("route", [flag, path, from, to]) if flag == "--json" => {
            return report::route::run(path, from, to, true);
        }
        ("world", [path]) if path != "--json" => return report::world::run(path.as_ref(), false),
        ("world", [flag, path]) if flag == "--json" => {
            return report::world::run(path.as_ref(), true);
        }
        ("reach", [path, level, cell, extra @ ..]) if path != "--json" => {
            return report::reach::run(path.as_ref(), level, cell, extra, false);
        }
        ("reach", [flag, path, level, cell, extra @ ..]) if flag == "--json" => {
            return report::reach::run(path.as_ref(), level, cell, extra, true);
        }
        ("bundle", [path, out]) => {
            mapkit::world::WorldDocument::open(path.as_ref())?.export_zip(out.as_ref())?
        }
        ("assets", [path]) if path != "--json" => return assets(path, false),
        ("assets", [flag, path]) | ("assets", [path, flag]) if flag == "--json" => {
            return assets(path, true);
        }
        ("inspect", [path]) if path != "--json" => return inspect_pack(path, false),
        ("inspect", [flag, path]) | ("inspect", [path, flag]) if flag == "--json" => {
            return inspect_pack(path, true);
        }
        ("diff", [a, b]) => return compare(a, b, false),
        ("diff", [flag, a, b]) if flag == "--json" => return compare(a, b, true),
        ("diff", [flag, out, a, b]) if flag == "--html" => {
            return report::html::save(out.as_ref(), a.as_ref(), b.as_ref());
        }
        ("tiles", [a, b, path]) => {
            let atlas = Atlas::compose(a.as_ref(), b.as_ref(), path.as_ref())?;
            println!("Собран {} / 64 × 32", atlas.name());
        }
        ("demo", [path]) => Document::new(Map::demo()).save_as(path.as_ref())?,
        ("new", [path, w, h]) => {
            Document::new(Map::new(size(w)?, size(h)?)?).save_as(path.as_ref())?
        }
        ("atlas", [path]) => {
            let atlas = Atlas::open(path.as_ref())?;
            println!("OK  {} / 64 × 32 / 2 плитки", atlas.name())
        }
        ("export", [path, dest]) => {
            let out = Path::new(dest);
            let mode = match out
                .extension()
                .and_then(|x| x.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "png" => Output::Png,
                "json" => Output::Json,
                "glb" => Output::Glb,
                "ypack" => Output::YPack,
                _ => return Err("Ожидается расширение .png, .json, .glb или .ypack".into()),
            };
            read_map(path.as_ref())?.export(mode, out)?
        }
        ("pack", [path, dest]) => read_map(path.as_ref())?.export(Output::Zip, dest.as_ref())?,
        _ => return Err(HELP.into()),
    }
    Ok(0)
}
fn main() -> ExitCode {
    match command(&env::args_os().skip(1).collect::<Vec<_>>()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("{e}");
            ExitCode::from(2)
        }
    }
}
