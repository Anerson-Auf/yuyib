use super::*;

// A small dense reference has no sorted merge, page index or sparse undo log.
#[test]
fn mixed_batches_and_reloads_match_direct_cell_updates() {
    let mut reader = map(MULTI);
    let mut edits = reader.edits(Limits::default()).unwrap();
    let mut window = reader
        .load_editable(TiledRegion::new([-4, -4], [8, 8]))
        .unwrap();
    let base = window.frame().map.clone();
    let mut cells = base.cells().to_vec();
    let mut flips = base.flips().to_vec();
    let mut solid = base.solid().to_vec();
    let mut occupied = [false; 128];
    for round in 0..128 {
        let mut batch = Vec::new();
        // The odd stride visits each tile and collision key once per cycle.
        for n in 0..=round % 29 {
            let key = (round * 19 + n * 37) % occupied.len();
            let i = key % 64;
            let x = i32::try_from(i % 8).unwrap() - 4;
            let y = i32::try_from(i / 8).unwrap() - 4;
            let cell = [x, y];
            let reset = (round + n) % 4 == 0;
            occupied[key] = !reset;
            batch.push(if key >= 64 {
                if reset {
                    solid[i] = base.solid()[i];
                    ResetSolid { cell }
                } else {
                    solid[i] = (i + round) % 3 == 0;
                    Solid {
                        cell,
                        solid: solid[i],
                    }
                }
            } else if reset {
                cells[i] = base.cells()[i];
                flips[i] = base.flips()[i];
                ResetTile { layer: 0, cell }
            } else if (round + i) % 3 == 0 {
                cells[i] = None;
                flips[i] = TileFlip2d::NONE;
                Erase { layer: 0, cell }
            } else {
                let region = u32::try_from((round + n) % 4).unwrap();
                cells[i] = Some(region);
                flips[i] = if round % 2 == 0 { H } else { TileFlip2d::NONE };
                Paint {
                    layer: 0,
                    cell,
                    region,
                    flip: flips[i],
                }
            });
        }
        edits.apply_batch(&batch).unwrap();
        if round % 7 == 0 {
            let bytes = edits.encode().unwrap();
            edits.clear();
            edits.restore(&bytes).unwrap();
        }
        let count = occupied.iter().filter(|&&set| set).count();
        assert_eq!(edits.len(), count);
        assert_eq!(window.apply(&edits).unwrap(), count);
        let map = &window.frame().map;
        assert_eq!(map.cells(), cells);
        assert_eq!(map.flips(), flips);
        assert_eq!(map.solid(), solid);
    }
    window.restore_source();
    assert_eq!(window.frame().map, base);
}
