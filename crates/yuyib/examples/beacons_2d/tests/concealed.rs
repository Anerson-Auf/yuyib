use super::*;
use terrain::{GRID, Tile, cells, index};

const TILE_PX: u32 = 12;

fn frames(game: &mut Game, target: &mut OffscreenRenderer) -> [Vec<u8>; 3] {
    // Rebuild for each terrain variant so a mask cached by World::new
    // cannot make two different maps look identical by accident.
    let mut world = world::World::new(game).unwrap();
    let images = [(48, false), (0, false), (0, true)].map(|(step, beacon)| {
        game.daylight.set_value(step);
        // Illuminate unknown cells near the second beacon without advancing
        // the simulation or revealing those cells to the player's chart.
        game.status.lit[1] = beacon;
        target
            .render_and_capture_rgba8(BACKGROUND, |frame| world.render(game, frame).unwrap())
            .unwrap()
            .into_pixels()
    });
    game.status.lit[1] = false;
    game.daylight.set_value(48);
    images
}

#[test]
#[ignore = "requires a DX12 or Vulkan adapter"]
fn island_gpu_concealed_terrain_cannot_change_shores_or_shadows() {
    let [width, height] = GRID.map(|n| n * TILE_PX);
    let view = RenderViewport::new(0, 0, width, height).unwrap();
    let mut game = Game::new(view, UiImages::default()).unwrap();
    game.command(Command::Overview);

    // The chart reaches two cells north of the crossing. An unfiltered
    // shoreline mask would expose the hidden northern neighbour here.
    let shore = [21, 5];
    let north = [21, 4];
    let south = [21, 6];
    assert!(game.fog.is_explored(shore) && game.fog.is_explored(south));
    assert_eq!(game.fog.visibility(north), Some(TileVisibility2d::Unknown));
    assert_eq!(
        game.fog.visibility([33, 4]),
        Some(TileVisibility2d::Unknown)
    );
    assert!(
        [north, shore, south]
            .into_iter()
            .all(|p| game.tiles[index(p)] == Tile::Sea)
    );

    let mut target = OffscreenRenderer::new(width, height).unwrap();
    let original = frames(&mut game, &mut target);
    assert!(original[0] != original[1], "the night pass had no effect");
    assert!(original[1] != original[2], "the beacon had no effect");
    for cell in cells() {
        if game.fog.visibility(cell) == Some(TileVisibility2d::Unknown) {
            let tile = &mut game.tiles[index(cell)];
            *tile = if *tile == Tile::Rock {
                Tile::Trail
            } else {
                Tile::Rock
            };
        }
    }

    let variants = ["noon", "midnight", "midnight with beacon"];
    let concealed = frames(&mut game, &mut target);
    for (i, label) in variants.into_iter().enumerate() {
        assert!(
            original[i] == concealed[i],
            "hidden terrain changed the {label} frame"
        );
    }
    drop(original);

    // Change only known water to land. Check inside the adjacent shore,
    // away from the edited cell itself, at the exact overview scale.
    game.tiles[index(south)] = Tile::Grass;
    let control = frames(&mut game, &mut target);
    let side = TILE_PX as usize;
    let [x, y] = shore.map(|n| n as usize * side);
    for (i, label) in variants.into_iter().enumerate() {
        let changed = (y + 1..y + side - 1).any(|row| {
            let start = (row * width as usize + x + 1) * 4;
            let end = start + (side - 2) * 4;
            concealed[i][start..end] != control[i][start..end]
        });
        assert!(changed, "known land did not change the {label} shoreline");
    }
}
