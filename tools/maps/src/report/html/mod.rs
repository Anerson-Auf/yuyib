use mapkit::{Changes, Layer, Map, Result, read_map, write_new};
use serde::Serialize;
use std::path::Path;

#[derive(Serialize)]
struct Revision<'a> {
    filename: String,
    floor: Vec<u8>,
    walls: Vec<u8>,
    pixels: &'a [u8],
    points: Vec<(u32, mapkit::Cell)>,
}

impl<'a> Revision<'a> {
    fn new(map: &'a Map, file: &Path) -> Self {
        let tiles = |layer| {
            map.cells()
                .filter_map(|cell| map.tile(layer, cell))
                .collect()
        };
        Self {
            filename: file
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .to_string(),
            floor: tiles(Layer::Floor),
            walls: tiles(Layer::Walls),
            pixels: map.atlas().pixels(),
            points: map.markers().iter().map(|m| (m.id, m.cell)).collect(),
        }
    }
}

#[derive(Serialize)]
struct Data<'a> {
    delta: Changes<'a>,
    maps: [Revision<'a>; 2],
    changed_pixels: usize,
}

const SHELL: &str = include_str!("app/index.html");
const STYLE: &str = include_str!("app/style.css");
const SCRIPT: &str = concat!(
    "'use strict';\n",
    include_str!("shared/virtual-list/index.js"),
    "\n",
    include_str!("entities/change/index.js"),
    "\n",
    include_str!("widgets/plan/index.js"),
    "\n",
    include_str!("app/index.js")
);

pub fn save(out: &Path, a: &Path, b: &Path) -> Result<u8> {
    if !out
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("html"))
    {
        return Err("Для отчёта выберите новый файл .html".into());
    }
    let before = read_map(a)?;
    let after = read_map(b)?;
    let delta = before.compare(&after);
    let same = delta.is_empty();
    let changed_pixels = before
        .atlas()
        .pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(after.atlas().pixels().as_chunks::<4>().0)
        .filter(|(p, q)| p != q)
        .count();
    let data = Data {
        delta,
        maps: [Revision::new(&before, a), Revision::new(&after, b)],
        changed_pixels,
    };
    // Only the JSON element contains untrusted text. Escape raw-text delimiters
    // and insert this last, so document values cannot expand template slots.
    let json = serde_json::to_string(&data)
        .map_err(|e| e.to_string())?
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let nonce = format!("{:032x}", u128::from_le_bytes(random));
    let summary = if same {
        "Карты совпадают"
    } else {
        "Изменения карты"
    };
    let html = SHELL
        .replace("{{NONCE}}", &nonce)
        .replace("{{TITLE}}", summary)
        .replace("{{STYLE}}", STYLE)
        .replace("{{SCRIPT}}", SCRIPT)
        .replace("{{DATA}}", &json);
    write_new(out, html.as_bytes())?;
    println!("{summary}. Отчёт сохранён в {}", out.display());
    Ok(u8::from(!same))
}
