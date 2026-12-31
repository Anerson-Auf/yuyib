use super::*;
use crate::{hud, terrain::START};
use yuyib::{prelude::LightingBudget2d, render::RenderViewport, ui_render::UiImages};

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
