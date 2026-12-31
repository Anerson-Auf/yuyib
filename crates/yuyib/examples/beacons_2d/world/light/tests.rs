use super::*;
use crate::{
    hud,
    model::Command,
    terrain::{GRID, START},
};
use yuyib::{
    prelude::{LightingBudget2d, TileFog2d, TileFogLimits2d, TileVision2d},
    render::RenderViewport,
    ui_render::UiImages,
};

#[test]
fn the_clock_gates_the_pass_and_hidden_obstacles_never_cast() {
    let mut game = Game::new(hud::viewport(hud::SIZE), UiImages::default()).unwrap();
    let mut light = IslandLight::default();
    assert!(!light.update(&game));
    assert!(light.lights.is_empty() && light.walls.is_empty());
    game.daylight.set_value(0);
    assert!(light.update(&game));
    assert_eq!(light.cones, [None]);
    assert!(!light.walls.is_empty());
    let midnight = light.ambient;
    let walls = light.walls.clone();
    for cell in cells() {
        if game.fog.visibility(cell) != Some(TileVisibility2d::Visible) {
            game.tiles[index(cell)] = Tile::Rock;
        }
    }
    game.daylight.set_value(96);
    assert!(light.update(&game));
    assert_eq!(midnight, light.ambient);
    assert_eq!(walls, light.walls);

    game.status.lit = [true; 3];
    assert!(light.update(&game));
    assert_eq!(light.lights.len(), 7);
    assert_eq!(light.cones.iter().flatten().count(), 3);
    game.daylight.set_value(48);
    assert!(!light.update(&game));
    assert!(light.walls.is_empty() && light.cones.is_empty());
}

const BRIDGE_EYE: TileVision2d = TileVision2d {
    cell: DRAWBRIDGE,
    radius: 0,
};

fn raised_bridge_at_night() -> Game {
    let mut game = Game::new(hud::viewport(hud::SIZE), UiImages::default()).unwrap();
    game.fog = TileFog2d::new(GRID, TileFogLimits2d::default()).unwrap();
    game.daylight.set_value(0);
    game.command(Command::Bridge);
    assert!(game.status.raised);
    game
}

#[test]
fn bridge_casts_only_while_visible_and_raised() {
    let mut game = raised_bridge_at_night();
    let mut light = IslandLight::default();
    let tree = TileVision2d {
        cell: cells()
            .find(|&p| game.tiles[index(p)] == Tile::Pine)
            .unwrap(),
        radius: 0,
    };
    game.fog.update_with(&[tree], |_| false).unwrap();
    assert_eq!(
        game.fog.visibility(DRAWBRIDGE),
        Some(TileVisibility2d::Unknown)
    );
    assert!(light.update(&game));
    let baseline = light.walls.clone();
    assert_eq!(baseline.len(), 1);

    game.fog
        .update_with(&[tree, BRIDGE_EYE], |_| false)
        .unwrap();
    assert!(light.update(&game));
    assert_eq!(light.walls.len(), baseline.len() + 2);
    game.command(Command::Bridge);
    assert!(!game.status.raised);
    assert!(light.update(&game));
    assert_eq!(light.walls, baseline);

    game.command(Command::Bridge);
    assert!(game.status.raised);
    game.fog.update_with(&[tree], |_| false).unwrap();
    assert_eq!(
        game.fog.visibility(DRAWBRIDGE),
        Some(TileVisibility2d::Explored)
    );
    assert!(light.update(&game));
    assert_eq!(light.walls, baseline);
}

#[test]
fn raised_bridge_shadows_match_the_two_beams_and_leave_open_water() {
    let mut game = raised_bridge_at_night();
    game.fog.update_with(&[BRIDGE_EYE], |_| false).unwrap();
    let mut light = IslandLight::default();
    assert!(light.update(&game));
    assert_eq!(light.walls.len(), 2);
    let [origin_x, origin_y] = DRAWBRIDGE.map(|n| n as f32);
    let scale = art::TILE as f32;
    for (wall, left) in light.walls.iter().zip([0.0, 19.0]) {
        let [x, y] = wall.origin;
        let [width, height] = wall.size;
        let edges = [
            x - origin_x,
            y - origin_y,
            x + width - origin_x,
            y + height - origin_y,
        ];
        for (edge, pixel) in edges.into_iter().zip([left, 1.0, left + 5.0, 22.0]) {
            assert!(
                (edge * scale - pixel).abs() < 0.0001,
                "{wall:?} at pixel {pixel}"
            );
        }
    }
}

#[test]
fn lighting_keeps_the_fragment_limit_at_high_scale_without_ignoring_other_errors() {
    let mut game = Game::new(hud::viewport(hud::SIZE), UiImages::default()).unwrap();
    game.daylight.set_value(0);
    game.status.lit = [true; 3];
    let mut light = IslandLight::default();
    light.update(&game);
    let cell = crate::terrain::center(START);
    for (width, height, zoom) in [(864, 664, 32.), (3840, 2160, 200.), (8192, 8192, 500.)] {
        let view = RenderViewport::new(0, 0, width, height).unwrap();
        let camera = Camera2d::new(cell, zoom);
        let mut attempts = 0;
        let stats = light
            .fit(|scene, cones| {
                attempts += 1;
                Ok(scene
                    .prepare_with_cones(camera, view, cones)?
                    .unwrap()
                    .stats())
            })
            .unwrap();
        assert!(stats.visible_lights > 0);
        assert!(stats.pixel_tests <= LightingBudget2d::default().max_pixel_tests);
        if width == 864 {
            assert_eq!(attempts, 1);
            assert!(stats.shadow_pairs > 0);
        } else if width == 8192 {
            assert!(attempts > 1 && attempts <= 3);
        }
    }
    let mut attempts = 0;
    let pass = light.fit(|_, _| {
        attempts += 1;
        Err(LightingError2d::IncompatibleFrame)
    });
    assert_eq!(pass, Err(LightingError2d::IncompatibleFrame));
    assert_eq!(attempts, 1);
}
