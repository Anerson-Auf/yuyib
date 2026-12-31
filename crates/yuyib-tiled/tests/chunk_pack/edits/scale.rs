use super::*;
use std::time::Instant;

#[test]
fn zero_and_excessive_limits_are_checked_before_work() {
    let reader = map(MULTI);
    for limits in [
        Limits {
            max_edits: MAX_EDITS + 1,
            ..Limits::default()
        },
        Limits {
            max_batch: MAX_EDIT_BATCH + 1,
            ..Limits::default()
        },
    ] {
        assert!(matches!(reader.edits(limits), Err(Error::Limit { .. })));
    }
    let mut empty = reader
        .edits(Limits {
            max_edits: 0,
            max_batch: 0,
        })
        .unwrap();
    empty.apply_batch(&[]).unwrap();
    empty.restore(&empty.encode().unwrap()).unwrap();
    assert!(matches!(
        empty.apply_batch(&[PAINT]),
        Err(Error::Limit { field: "batch", .. })
    ));
    let mut zero = reader
        .edits(Limits {
            max_edits: 0,
            max_batch: 1,
        })
        .unwrap();
    zero.apply_batch(&[UNDO]).unwrap();
    assert!(matches!(
        zero.apply_batch(&[PAINT]),
        Err(Error::Limit { field: "edits", .. })
    ));
}

#[test]
fn exact_edit_budget_and_sparse_view_costs() {
    for size in [1024, MAX_EDITS] {
        let mut reader = map(MULTI);
        let mut edits = reader.edits(Limits::default()).unwrap();
        let start = Instant::now();
        for begin in (0..size).step_by(MAX_EDIT_BATCH) {
            let commands: Vec<_> = (begin..(begin + MAX_EDIT_BATCH).min(size))
                .map(|i| {
                    let x = i32::try_from(i % 256).unwrap() - 128;
                    let y = i32::try_from(i / 256).unwrap() - 2;
                    Paint {
                        layer: 0,
                        cell: [x, y],
                        region: 2,
                        flip: H,
                    }
                })
                .collect();
            edits.apply_batch(&commands).unwrap();
        }
        let build = start.elapsed();
        assert_eq!(edits.len(), size);
        let start = Instant::now();
        let pack = edits.encode().unwrap();
        let save = start.elapsed();
        assert!(pack.len() <= edits.max_encoded_bytes());
        if size == MAX_EDITS {
            assert!(matches!(edits.apply_batch(&[OPEN]), Err(Error::Limit {
                field: "edits", actual, limit: MAX_EDITS
            }) if actual == MAX_EDITS + 1));
            assert!(matches!(
                edits.apply_batch(&vec![OPEN; MAX_EDIT_BATCH + 1]),
                Err(Error::Limit { field: "batch", .. })
            ));
            assert_eq!(edits.encode().unwrap(), pack);
        }
        let mut restored = reader.edits(Limits::default()).unwrap();
        let start = Instant::now();
        restored.restore(&pack).unwrap();
        let load = start.elapsed();
        let mut small = reader.load_editable(VIEW).unwrap();
        let mut gap = reader
            .load_editable(TiledRegion::new([900_000; 2], [64; 2]))
            .unwrap();
        let start = Instant::now();
        for _ in 0..1000 {
            assert_eq!(small.apply(&restored).unwrap(), 8);
        }
        let small_time = start.elapsed();
        let start = Instant::now();
        for _ in 0..1000 {
            assert_eq!(gap.apply(&restored).unwrap(), 0);
        }
        let gap_time = start.elapsed();
        let mut full = reader
            .load_editable(TiledRegion::new([-128, -2], [256; 2]))
            .unwrap();
        let source = full.frame().map.clone();
        let start = Instant::now();
        assert_eq!(full.apply(&restored).unwrap(), size);
        let all_time = start.elapsed();
        full.restore_source();
        assert_eq!(full.frame().map, source);
        println!(
            "edits={size} bytes={} build={build:?} save={save:?} load={load:?} small1000={small_time:?} empty1000={gap_time:?} full={all_time:?}",
            pack.len()
        );
    }
}
