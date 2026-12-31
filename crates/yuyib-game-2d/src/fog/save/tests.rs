use std::collections::BTreeMap;

use super::{Error, checksum};
use crate::{
    TileFog2d, TileFogError2d, TileFogLimits2d, TileFogStats2d,
    TileVisibility2d::{Explored, Unknown, Visible},
    TileVision2d,
};

const LIMIT: usize = 1024;

fn fog(grid: [u32; 2]) -> TileFog2d {
    TileFog2d::new(grid, TileFogLimits2d::default()).unwrap()
}

fn point(cell: [u32; 2]) -> TileVision2d {
    TileVision2d { cell, radius: 0 }
}

fn seal(bytes: &mut [u8]) {
    let (body, digest) = bytes.split_at_mut(bytes.len() - 8);
    digest.copy_from_slice(&checksum(body).to_le_bytes());
}

#[test]
fn v1_fixture_pins_row_order_word_boundaries_and_checksum() {
    let mut field = fog([13, 5]);
    let sources = [[0, 0], [7, 0], [8, 0], [11, 4], [12, 4]].map(point);
    field.update_with(&sources, |_| false).unwrap();
    let expected = [
        b'Y', b'F', b'O', b'G', 1, 0, 0, 0, 13, 0, 0, 0, 5, 0, 0, 0, 0x81, 1, 0, 0, 0, 0, 0, 0x80,
        1, 0, 0, 0, 0, 0, 0, 0, 0x96, 0xf8, 0x5c, 0x3d, 0x2c, 0x48, 0x51, 0x6d,
    ];
    assert_eq!(field.exploration_save_len(), expected.len());
    assert_eq!(field.save_exploration(expected.len()).unwrap(), expected);
    field.update_with(&[], |_| false).unwrap();
    assert_eq!(field.save_exploration(LIMIT).unwrap(), expected);
    let mut back = fog(field.grid());
    let stats = back.restore_exploration(&expected, expected.len()).unwrap();
    assert_eq!(stats.explored, sources.len());
    assert_eq!(stats.changed, sources.len());
    for source in sources {
        assert_eq!(back.visibility(source.cell), Some(Explored));
    }
}

#[test]
fn round_trip_after_many_updates_matches_keeping_the_floor_in_memory() {
    let grid = [42, 28];
    let mut original = fog(grid);
    let rock = |[x, y]: [u32; 2]| x == 20 && y != 9;
    let beacon = TileVision2d {
        cell: [12, 6],
        radius: 5,
    };
    for x in 0..grid[0] {
        let hero = TileVision2d {
            cell: [x, 9],
            radius: 4,
        };
        original.update_with(&[hero, beacon, hero], rock).unwrap();
    }
    let bytes = original.save_exploration(LIMIT).unwrap();
    assert_eq!(bytes.len(), 176);
    assert!(original.stats().visible > 0);
    let mut back = fog(grid);
    let restored = back.restore_exploration(&bytes, LIMIT).unwrap();
    let explored = original.stats().explored;
    assert_eq!(
        restored,
        TileFogStats2d {
            explored,
            changed: explored,
            ..Default::default()
        }
    );
    assert_eq!(back.stats(), restored);
    assert_eq!(back.changes().count(), explored);
    assert!(
        back.changes()
            .all(|(cell, state)| state == Explored && original.is_explored(cell))
    );
    original.update_with(&[], rock).unwrap();
    for y in 0..grid[1] {
        for x in 0..grid[0] {
            assert_eq!(back.visibility([x, y]), original.visibility([x, y]));
        }
    }
    assert_eq!(back.save_exploration(LIMIT).unwrap(), bytes);
    for x in [41, 27, 21, 19, 3] {
        let eyes = [
            TileVision2d {
                cell: [x, 20],
                radius: 7,
            },
            beacon,
        ];
        let expected = original.update_with(&eyes, rock).unwrap();
        assert_eq!(back.update_with(&eyes, rock).unwrap(), expected);
        assert_eq!(
            back.changes().collect::<BTreeMap<_, _>>(),
            original.changes().collect::<BTreeMap<_, _>>()
        );
        assert_eq!(
            back.save_exploration(LIMIT),
            original.save_exploration(LIMIT)
        );
    }
}

#[test]
fn replacement_reports_each_transition_once_then_becomes_idempotent() {
    let mut live = fog([130, 1]);
    let blank = live.save_exploration(LIMIT).unwrap();
    live.update_with(&[[0, 0], [1, 0]].map(point), |_| false)
        .unwrap();
    live.update_with(&[[63, 0], [64, 0]].map(point), |_| false)
        .unwrap();
    let mut saved = fog(live.grid());
    saved
        .update_with(&[[0, 0], [63, 0], [129, 0]].map(point), |_| false)
        .unwrap();
    let bytes = saved.save_exploration(LIMIT).unwrap();
    let restored = live.restore_exploration(&bytes, LIMIT).unwrap();
    assert_eq!(
        restored,
        TileFogStats2d {
            explored: 3,
            changed: 4,
            ..Default::default()
        }
    );
    assert_eq!(live.changes().count(), 4);
    assert_eq!(
        live.changes().collect::<BTreeMap<_, _>>(),
        BTreeMap::from([
            ([1, 0], Unknown),
            ([63, 0], Explored),
            ([64, 0], Unknown),
            ([129, 0], Explored),
        ])
    );
    let again = live.restore_exploration(&bytes, LIMIT).unwrap();
    assert_eq!((again.changed, again.explored), (0, 3));
    assert_eq!(live.changes().count(), 0);
    let next = live
        .update_with(&[[63, 0], [64, 0]].map(point), |_| false)
        .unwrap();
    assert_eq!(
        (next.visible, next.discovered, next.changed, next.explored),
        (2, 1, 2, 4)
    );
    let reset = live.restore_exploration(&blank, LIMIT).unwrap();
    assert_eq!(
        reset,
        TileFogStats2d {
            changed: 4,
            ..Default::default()
        }
    );
    assert_eq!(live.changes().filter(|&(_, v)| v == Unknown).count(), 4);
    assert_eq!(live.save_exploration(LIMIT).unwrap(), blank);
}

#[test]
fn last_real_bit_survives_and_padding_is_rejected_even_with_a_valid_checksum() {
    for width in [1, 63, 64, 65, 127, 128, 129] {
        let mut field = fog([width, 1]);
        let last = [width - 1, 0];
        field.update_with(&[point(last)], |_| false).unwrap();
        let mut bytes = field.save_exploration(LIMIT).unwrap();
        assert_eq!(bytes.len(), 24 + 8 * (width as usize).div_ceil(64));
        field.restore_exploration(&bytes, LIMIT).unwrap();
        assert_eq!(field.changes().collect::<Vec<_>>(), [(last, Explored)]);
        if !width.is_multiple_of(64) {
            let end = bytes.len() - 8;
            bytes[end - 1] |= 0x80;
            seal(&mut bytes);
            assert_eq!(
                field.restore_exploration(&bytes, LIMIT),
                Err(Error::InvalidPadding)
            );
            assert_eq!(field.changes().collect::<Vec<_>>(), [(last, Explored)]);
            assert_eq!(field.stats().explored, 1);
        }
    }
}

#[test]
fn malformed_blocks_and_budget_failures_never_publish_partial_state() {
    let mut live = fog([13, 5]);
    live.update_with(&[point([0, 0])], |_| false).unwrap();
    let eye = point([12, 4]);
    let stats = live.update_with(&[eye], |_| false).unwrap();
    let changes = live.changes().collect::<Vec<_>>();
    let before = live.save_exploration(LIMIT).unwrap();
    let bytes = fog(live.grid()).save_exploration(LIMIT).unwrap();
    let required = bytes.len();
    let maximum = required - 1;
    let limit = Error::ByteLimit { required, maximum };
    assert_eq!(live.save_exploration(maximum), Err(limit));
    let mut reject = |input: &[u8], budget, error| {
        assert_eq!(live.restore_exploration(input, budget), Err(error));
        assert_eq!(live.stats(), stats);
        assert_eq!(live.changes().collect::<Vec<_>>(), changes);
        assert_eq!(live.save_exploration(LIMIT).unwrap(), before);
        assert_eq!(live.visibility([0, 0]), Some(Explored));
        assert_eq!(live.visibility(eye.cell), Some(Visible));
    };
    reject(&bytes, maximum, limit);
    for n in 0..bytes.len() {
        reject(&bytes[..n], LIMIT, Error::Truncated);
    }
    let mut extra = bytes.clone();
    extra.push(0);
    reject(&extra, LIMIT, Error::TrailingBytes);
    let mut bad = bytes.clone();
    bad[..4].copy_from_slice(b"YTLV");
    reject(&bad, LIMIT, Error::BadMagic);
    let mut future = bytes.clone();
    future[4..8].copy_from_slice(&2_u32.to_le_bytes());
    reject(&future, LIMIT, Error::UnsupportedVersion(2));
    for saved in [[5, 13], [0, 5], [13, 0], [u32::MAX; 2]] {
        let mut wrong = bytes.clone();
        wrong[8..12].copy_from_slice(&saved[0].to_le_bytes());
        wrong[12..16].copy_from_slice(&saved[1].to_le_bytes());
        seal(&mut wrong);
        reject(
            &wrong,
            LIMIT,
            Error::GridMismatch {
                saved,
                expected: [13, 5],
            },
        );
    }
    for offset in 16..bytes.len() {
        let mut corrupt = bytes.clone();
        corrupt[offset] ^= 1;
        reject(&corrupt, LIMIT, Error::Checksum);
    }
    let mut outside = bytes.clone();
    outside[24] = 2;
    seal(&mut outside);
    reject(&outside, LIMIT, Error::InvalidPadding);
    assert_eq!(live.update_with(&[eye], |_| false).unwrap().changed, 0);
}

#[test]
fn restore_clears_an_interrupted_sweep_and_preserves_live_work_limits() {
    let limits = TileFogLimits2d {
        max_cells: 65,
        max_visits: 1,
        max_sources: 1,
    };
    let mut live = TileFog2d::new([65, 1], limits).unwrap();
    let blank = live.save_exploration(LIMIT).unwrap();
    let far = point([64, 0]);
    live.update_with(&[far], |_| false).unwrap();
    let wide = TileVision2d {
        cell: [0, 0],
        radius: 2,
    };
    assert_eq!(
        live.update_with(&[wide], |_| false),
        Err(TileFogError2d::VisitLimit(1))
    );
    live.restore_exploration(&blank, LIMIT).unwrap();
    assert_eq!(
        live.update_with(&[far; 2], |_| false),
        Err(TileFogError2d::SourceLimit(1))
    );
    assert_eq!(live.changes().collect::<Vec<_>>(), [(far.cell, Unknown)]);
    let next = live.update_with(&[far], |_| false).unwrap();
    assert_eq!((next.visits, next.visible, next.discovered), (1, 1, 1));
    assert_eq!(live.visibility(wide.cell), Some(Unknown));
}
