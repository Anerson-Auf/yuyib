use super::*;
use crate::hud;
use yuyib::{
    prelude::{TileFog2d, TileFogLimits2d, TileVision2d},
    ui_render::UiImages,
};

fn charted_cell(cell: Cell, tile: Tile) -> Game {
    let mut game = Game::new(hud::viewport(hud::SIZE), UiImages::default()).unwrap();
    game.tiles[index(cell)] = tile;
    game.fog = TileFog2d::new(GRID, TileFogLimits2d::default()).unwrap();
    game.fog
        .update_with(&[TileVision2d { cell, radius: 0 }], |_| false)
        .unwrap();
    game
}

#[test]
fn shore_ignores_unknown_land_at_the_map_edge() {
    let sea = [0, 0];
    let mut game = charted_cell(sea, Tile::Sea);
    for hidden in [Tile::Sea, Tile::Bridge, Tile::Grass, Tile::Rock] {
        game.tiles[index([1, 0])] = hidden;
        game.tiles[index([0, 1])] = hidden;
        assert_eq!(ground(&game, sea), art::WATER);
    }
}

#[test]
fn trail_ignores_unknown_paths_at_the_opposite_edge() {
    let [x, y] = GRID.map(|n| n - 1);
    let mut game = charted_cell([x, y], Tile::Trail);
    for hidden in [Tile::Grass, Tile::Trail, Tile::Bridge] {
        game.tiles[index([x - 1, y])] = hidden;
        game.tiles[index([x, y - 1])] = hidden;
        assert_eq!(ground(&game, [x, y]), 0);
    }
}

#[test]
fn ground_masks_follow_discovery_memory_and_restored_exploration() {
    let cell = [0, 0];
    let east = [1, 0];
    for (tile, base) in [(Tile::Sea, art::WATER), (Tile::Trail, 0)] {
        let mut game = charted_cell(cell, tile);
        game.tiles[index(east)] = Tile::Trail;
        let limit = game.fog.exploration_save_len();
        let saved = game.fog.save_exploration(limit).unwrap();
        assert_eq!(ground(&game, cell), base);

        let eye = TileVision2d {
            cell: east,
            radius: 0,
        };
        game.fog.update_with(&[eye], |_| false).unwrap();
        assert_eq!(game.fog.visibility(east), Some(TileVisibility2d::Visible));
        assert_eq!(ground(&game, cell), base + 2);
        game.fog.update_with(&[], |_| false).unwrap();
        assert_eq!(game.fog.visibility(east), Some(TileVisibility2d::Explored));
        assert_eq!(ground(&game, cell), base + 2);

        game.fog.restore_exploration(&saved, limit).unwrap();
        assert!(game.fog.is_explored(cell));
        assert_eq!(game.fog.visibility(east), Some(TileVisibility2d::Unknown));
        assert_eq!(ground(&game, cell), base);
    }
}
