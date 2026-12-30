//! Два запуска из корня проекта. build читает проект, load открывает только floors.ypack.
//! Текстуры предоставляет хост. Для проверки координат достаточно размеров без GPU.

#[path = "../tests/support/floors.rs"]
mod floors;
#[path = "../tests/support/input.rs"]
mod input;
#[path = "../tests/support/pack.rs"]
mod pack;

use input::Result;
use std::{
    env,
    path::{Path, PathBuf},
};

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let dir = args
        .next()
        .map_or_else(|| PathBuf::from("target/ldtk-world"), PathBuf::from);
    let source = args.next().map(PathBuf::from);
    match command.as_deref().and_then(|v| v.to_str()) {
        Some("build") if args.next().is_none() => pack::publish(
            &dir,
            "floors.ypack",
            &pack::cook_floors(
                source
                    .as_deref()
                    .unwrap_or(Path::new("crates/yuyib-tiled/tests/fixtures/world")),
            )?,
        ),
        Some("load") if source.is_none() => floors::load(&dir),
        _ => Err("expected build [output [source]] or load [output]".into()),
    }
}
