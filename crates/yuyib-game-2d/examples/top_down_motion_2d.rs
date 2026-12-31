//! Путь круга, скольжение и правки активной карты без шага симуляции.
//! `cargo run --release --locked -p yuyib-game-2d --features rapier2d --example top_down_motion_2d`

#[cfg(not(feature = "rapier2d"))]
fn main() -> std::process::ExitCode {
    eprintln!("Для примера top_down_motion_2d включите --features rapier2d");
    std::process::ExitCode::from(2)
}

#[cfg(feature = "rapier2d")]
#[path = "top_down_motion_2d/map.rs"]
mod map;

#[cfg(feature = "rapier2d")]
#[path = "top_down_motion_2d/measure.rs"]
mod measure;

#[cfg(feature = "rapier2d")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    map::run(true)
}

#[cfg(all(test, feature = "rapier2d"))]
#[test]
fn live_tile_motion_follows_the_route_and_tracks_the_door() -> Result<(), Box<dyn std::error::Error>>
{
    map::run(false)
}
