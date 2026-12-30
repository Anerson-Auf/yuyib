use super::*;
use crate::{Aabb2d, Ray2d, StaticAabb2d, Vec2};

fn rect(x: f32) -> StaticAabb2d {
    StaticAabb2d::new(
        41,
        Vec2::new(x, 0.0),
        Aabb2d::new(Vec2::new(0.5, 0.5)).unwrap(),
    )
    .unwrap()
}

fn first(world: &RapierDynamicsWorld2d, budget: usize) -> Option<(BodyId2d, f32)> {
    let ray = Ray2d::new(Vec2::ZERO, Vec2::new(1.0, 0.0)).unwrap();
    world
        .raycast(ray, 12.0, budget, CollisionGroups2d::all(), None, false)
        .unwrap()
        .map(|(id, d, _)| (id, d))
}

#[test]
fn replacing_a_chunk_validates_the_whole_transaction_before_removing_anything() {
    let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap();
    let mut chunks = RapierFixedChunks2d::default();
    chunks
        .replace(&mut world, Some(2), &[(0, vec![rect(1.0), rect(3.0)])])
        .unwrap();
    let old = first(&world, 2).unwrap();
    assert_eq!(old.1, 0.5);
    assert_eq!((world.body_count(), world.collider_count()), (1, 2));

    for (updates, error) in [
        (
            vec![(0, vec![]), (2, vec![])],
            RapierFixedError2d::InvalidChunk(2),
        ),
        (
            vec![(0, vec![]), (0, vec![])],
            RapierFixedError2d::InvalidChunk(0),
        ),
        (
            vec![(1, vec![]), (0, vec![])],
            RapierFixedError2d::InvalidChunk(0),
        ),
        (
            vec![(0, vec![]), (1, vec![rect(2.0), rect(2_000_000.0)])],
            RapierFixedError2d::InvalidGeometry { chunk: 1, key: 41 },
        ),
    ] {
        assert_eq!(chunks.replace(&mut world, None, &updates), Err(error));
        assert_eq!(first(&world, 2), Some(old));
    }
    assert_eq!(
        chunks.replace(&mut world, Some(usize::MAX), &[]),
        Err(RapierFixedError2d::ChunkLimit)
    );
    assert_eq!(first(&world, 2), Some(old));

    // Обе записи удалены, одна позиция повторно используется до первого шага.
    chunks
        .replace(&mut world, None, &[(0, vec![rect(6.0)])])
        .unwrap();
    let new = first(&world, 1).unwrap();
    assert_eq!(new.1, 5.5);
    assert_ne!(old.0, new.0);
    assert_eq!(world.translation(old.0), None);
    world.step(None).unwrap();
    assert_eq!(first(&world, 1), Some(new));
    chunks.release(&mut world).unwrap();
    assert_eq!(first(&world, 0), None);
    world.step(None).unwrap();
    assert_eq!(first(&world, 0), None);
    assert_eq!((world.body_count(), world.collider_count()), (0, 0));
}

#[test]
fn world_budget_accounts_for_siblings_retirements_and_only_successful_steps() {
    let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap();
    let mut a = RapierFixedChunks2d::default();
    let mut b = RapierFixedChunks2d::default();
    let insert = [(0, vec![rect(1.0)])];
    a.replace(&mut world, Some(1), &insert).unwrap();
    let old = first(&world, 1);
    let limit = RapierFixedChunks2d::MAX_COLLIDERS;
    let large = [(0, vec![rect(2.0); limit])];
    assert_eq!(
        b.replace(&mut world, Some(1), &large),
        Err(RapierFixedError2d::ColliderLimit)
    );
    assert_eq!(world.body_count(), 1);
    assert_eq!(first(&world, 1), old);
    a.release(&mut world).unwrap();
    assert_eq!(world.fixed_chunks.retired, 1);
    assert!(world.step(Some(f32::NAN)).is_err());
    assert_eq!(world.fixed_chunks.retired, 1);
    world.step(None).unwrap();
    assert_eq!(world.fixed_chunks.retired, 0);
    b.replace(&mut world, Some(1), &insert).unwrap();
    assert_eq!(world.collider_count(), 1);
    a.release(&mut world).unwrap();
    assert_eq!(first(&world, 1).unwrap().1, 0.5);
}

#[test]
fn removing_support_wakes_a_sleeping_body_and_preserves_unrelated_contacts() {
    let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::earth_60hz()).unwrap();
    let mut chunks = RapierFixedChunks2d::default();
    chunks
        .replace(
            &mut world,
            Some(2),
            &[(0, vec![rect(1.0)]), (1, vec![rect(5.0)])],
        )
        .unwrap();
    let a = world.insert_dynamic_ball([1.0, 1.5], 0.25).unwrap();
    let b = world.insert_dynamic_ball([5.0, 1.5], 0.25).unwrap();
    for _ in 0..300 {
        world.step(None).unwrap();
    }
    assert!(world.bodies[handle_from_body_id(a).unwrap()].is_sleeping());
    assert_eq!(world.collect_contact_pairs().len(), 2);
    let still = world.translation(b).unwrap();
    chunks.replace(&mut world, None, &[(0, vec![])]).unwrap();
    assert_eq!(world.collect_contact_pairs().len(), 1);
    for _ in 0..60 {
        world.step(None).unwrap();
    }
    assert!(world.translation(a).unwrap()[1] < -3.0);
    assert_eq!(world.translation(b), Some(still));
    assert_eq!(world.collect_contact_pairs().len(), 1);
}
