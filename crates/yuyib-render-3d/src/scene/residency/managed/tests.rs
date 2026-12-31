use super::{
    Entry, ManagedUploadError3d as Fault, ModelReclaimPolicy3d as Policy, ReclaimedModel3d, choose,
    plan,
};
use yuyib_assets::Assets;
use yuyib_model::{Model, ModelHandle};

fn entry(model: ModelHandle, order: usize, bytes: u64, was_ready: bool) -> Entry {
    Entry {
        start: (11, order),
        release: ReclaimedModel3d {
            model,
            bytes,
            was_ready,
        },
    }
}

#[test]
fn priority_and_minimum_bytes_are_independent_of_hash_order() {
    let mut models = Assets::<Model>::new();
    let [a, b, c, d] = [(); 4].map(|()| models.reserve(Default::default()));
    let mut candidates = [
        entry(a, 0, 20, false),
        entry(b, 1, 20, false),
        entry(c, 2, 4, true),
        entry(d, 3, 6, false),
    ];
    let policy = Policy {
        maximum_releases: 3,
        maximum_release_bytes: 30,
        reserve_models: 0,
    };
    for _ in 0..4 {
        assert!(matches!(
            choose(
                &mut candidates,
                4,
                7,
                false,
                Policy {
                    maximum_release_bytes: 19,
                    ..policy
                }
            ),
            Err(Fault::Pressure {
                maximum: 4,
                required: 7,
                reclaimable: 4,
                minimum_release_bytes: Some(20),
                paused: false
            })
        ));
        let released = choose(&mut candidates, 4, 7, false, policy).unwrap();
        assert_eq!(
            released.iter().map(|old| old.model).collect::<Vec<_>>(),
            [d, a, c]
        );
        candidates.rotate_left(1);
        let one = choose(&mut candidates, 4, 5, false, policy).unwrap();
        assert_eq!(one[0].model, d);
        let cheapest = choose(
            &mut candidates,
            4,
            5,
            false,
            Policy {
                maximum_release_bytes: 4,
                ..policy
            },
        )
        .unwrap();
        assert_eq!(cheapest[0].model, c);
        candidates.reverse();
    }
}

#[test]
fn full_cache_can_select_one_model_at_the_hard_limit() {
    let mut models = Assets::<Model>::new();
    let mut entries: Vec<_> = (0..plan::MAX_MODELS)
        .rev()
        .map(|index| entry(models.reserve(Default::default()), index, 220, false))
        .collect();
    let first = entries.last().unwrap().release;
    let policy = Policy {
        maximum_release_bytes: 220,
        ..Policy::default()
    };
    let selected = choose(
        &mut entries,
        plan::MAX_MODELS,
        plan::MAX_MODELS + 1,
        false,
        policy,
    )
    .unwrap();
    assert_eq!(selected, [first]);
    assert!(matches!(
        choose(
            &mut entries,
            plan::MAX_MODELS,
            plan::MAX_MODELS + 1,
            false,
            Policy {
                maximum_releases: 0,
                ..policy
            }
        ),
        Err(Fault::Pressure {
            paused: true,
            minimum_release_bytes: Some(220),
            ..
        })
    ));
}

#[test]
fn saturated_byte_limit_never_wraps_or_releases_too_much() {
    let mut models = Assets::<Model>::new();
    let mut entries = [0, 1].map(|i| entry(models.reserve(Default::default()), i, u64::MAX, false));
    let policy = Policy {
        maximum_releases: usize::MAX,
        maximum_release_bytes: u64::MAX,
        reserve_models: 0,
    };
    let selected = choose(&mut entries, 2, 4, false, policy).unwrap();
    assert_eq!(selected, [entries[0].release]);
}
