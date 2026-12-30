use super::*;
use crate::{Ray2d, Vec2};

fn world() -> RapierDynamicsWorld2d {
    RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz()).unwrap()
}

#[test]
fn overlapping_bounds_without_solver_contacts_are_not_contacts() {
    let mut world = world();
    world.insert_fixed_cuboid([0.0; 2], [1.0; 2]).unwrap();
    world.insert_dynamic_ball([1.4; 2], 0.5).unwrap();
    world.step(None).unwrap();
    assert_eq!(world.narrow_phase.contact_pairs().count(), 1);
    assert!(world.collect_contact_pairs().is_empty());
}

#[test]
fn character_query_does_not_consume_first_step_pairs() {
    let mut world = world();
    let zone = world.insert_trigger_ball([0.0; 2], 1.0).unwrap();
    let probe = world.insert_dynamic_ball([0.0; 2], 0.25).unwrap();
    let actor = world
        .insert_kinematic_position_capsule([5.0, 0.0], 0.3, 0.2)
        .unwrap();
    world
        .move_kinematic_character(
            actor,
            [0.1, 0.0],
            1.0 / 60.0,
            CharacterMoveConfig2d::default(),
        )
        .unwrap();
    assert!(world.collect_trigger_overlaps().is_empty());
    world.step(None).unwrap();
    assert_eq!(world.collect_trigger_overlaps(), [(zone, probe)]);
}

#[test]
fn character_queries_respect_collision_groups_and_immediate_pose_changes() {
    let mut world = world();
    let wall = world.insert_fixed_cuboid([1.0, 0.0], [0.1, 1.0]).unwrap();
    let actor = world
        .insert_kinematic_position_capsule([0.0; 2], 0.3, 0.2)
        .unwrap();
    world
        .set_collision_groups(wall, CollisionGroups2d::new(1, 1))
        .unwrap();
    world
        .set_collision_groups(actor, CollisionGroups2d::new(2, 1))
        .unwrap();
    let advance = |world: &mut RapierDynamicsWorld2d| {
        world
            .move_kinematic_character(
                actor,
                [2.0, 0.0],
                1.0 / 60.0,
                CharacterMoveConfig2d::default(),
            )
            .unwrap()
            .translation[0]
    };
    assert!((advance(&mut world) - 2.0).abs() < 1.0e-5);
    world
        .set_collision_groups(actor, CollisionGroups2d::new(1, 1))
        .unwrap();
    world.set_translation(wall, [3.0, 0.0]).unwrap();
    assert!((0.6..0.8).contains(&advance(&mut world)));
}

fn right() -> Ray2d {
    Ray2d::new(Vec2::ZERO, Vec2::new(4.0, 0.0)).unwrap()
}

#[test]
fn ray_budget_counts_misses_and_filtered_leaves_without_a_partial_answer() {
    use DynamicsBackendError2d::*;
    let mut world = world();
    let groups = CollisionGroups2d::all();
    let cast = |w: &RapierDynamicsWorld2d, n| w.raycast(right(), 4.0, n, groups, None, false);
    assert_eq!(cast(&world, 0), Ok(None));
    world
        .insert_fixed_convex_hull([3.0, -1.0], &[[0.0, 0.0], [3.0, 0.0], [3.0, 2.0]])
        .unwrap();
    assert_eq!(cast(&world, 0), Err(RayCandidateLimit { limit: 0 }));
    assert_eq!(cast(&world, 1), Ok(None));
    let near = world.insert_dynamic_ball([1.0, 0.0], 0.25).unwrap();
    world.insert_trigger_ball([2.0, 0.0], 0.1).unwrap();
    assert_eq!(cast(&world, 2), Err(RayCandidateLimit { limit: 2 }));
    assert_eq!(
        cast(&world, 3),
        Ok(Some((near, 0.75, Vec2::new(-1.0, 0.0))))
    );
    assert_eq!(
        world.raycast(right(), 0.75, 1, groups, None, false),
        cast(&world, 3)
    );
    assert_eq!(
        world.raycast(right(), 0.74, 1, groups, None, false),
        Ok(None)
    );
}

#[test]
fn ray_uses_reciprocal_groups_sensors_exclusion_and_id_ties() {
    let mut world = world();
    let shape = [[-0.5, -0.5], [0.5, -0.5], [0.0, 0.5]];
    let sensor = world
        .insert_trigger_convex_hull([1.0, 0.0], &shape)
        .unwrap();
    let first = world.insert_fixed_convex_hull([3.0, 0.0], &shape).unwrap();
    let second = world.insert_fixed_convex_hull([3.0, 0.0], &shape).unwrap();
    world
        .set_collision_groups(first, CollisionGroups2d::new(1, 2))
        .unwrap();
    world
        .set_collision_groups(second, CollisionGroups2d::new(4, 8))
        .unwrap();
    let all = CollisionGroups2d::all();
    let id = |mask, ignored, sensors| {
        world
            .raycast(right(), 5.0, 3, mask, ignored, sensors)
            .unwrap()
            .map(|(body, _, _)| body)
    };
    assert_eq!(id(all, None, true), Some(sensor));
    assert_eq!(id(all, Some(sensor), true), Some(first));
    assert_eq!(id(all, None, false), Some(first));
    assert_eq!(id(all, Some(first), false), Some(second));
    assert_eq!(id(CollisionGroups2d::new(8, 4), None, false), Some(second));
    assert_eq!(id(CollisionGroups2d::new(8, 1), None, false), None);
    let stale = BodyId2d::from_raw_parts(first.index(), first.generation() + 1);
    assert_eq!(
        world.raycast(right(), 5.0, 3, all, Some(stale), false),
        Err(DynamicsBackendError2d::UnknownBody(stale))
    );
}

#[test]
fn ray_reads_current_pose_without_advancing_or_consuming_pending_kinematics() {
    let mut world = world();
    let body = world
        .insert_kinematic_position_cuboid([1.0, 0.0], [0.25; 2])
        .unwrap();
    let cast = |w: &RapierDynamicsWorld2d| {
        w.raycast(right(), 4.0, 1, CollisionGroups2d::all(), None, false)
            .unwrap()
    };
    assert_eq!(cast(&world).unwrap().1, 0.75);
    world
        .set_next_kinematic_translation(body, [2.0, 0.0])
        .unwrap();
    assert_eq!(cast(&world).unwrap().1, 0.75);
    world.step(None).unwrap();
    assert_eq!(cast(&world).unwrap().1, 1.75);
    world.set_translation(body, [0.0, 3.0]).unwrap();
    assert_eq!(cast(&world), None);
    world.set_translation(body, [3.0, 0.0]).unwrap();
    assert_eq!(cast(&world).unwrap().1, 2.75);
}

#[test]
fn ray_checks_distance_bounds_and_inside_origin() {
    use DynamicsBackendError2d::*;
    let mut world = world();
    let body = world
        .insert_dynamic_convex_hull([0.0; 2], &[[-1.0, -1.0], [1.0, -1.0], [0.0, 1.0]])
        .unwrap();
    let cast = |d| world.raycast(right(), d, 1, CollisionGroups2d::all(), None, false);
    assert_eq!(cast(1.0), Ok(Some((body, 0.0, Vec2::new(-1.0, 0.0)))));
    assert_eq!(cast(0.0), Err(NonPositiveExtent));
    assert_eq!(cast(-1.0), Err(NonPositiveExtent));
    assert_eq!(cast(f32::NAN), Err(NonFiniteInput));
    assert_eq!(cast(f32::INFINITY), Err(NonFiniteInput));
    assert_eq!(cast(f32::MAX), Err(GeometryOutOfRange));
    assert!(Ray2d::new(Vec2::ZERO, Vec2::ZERO).is_err());
    let far = Ray2d::new(Vec2::new(-f32::MAX, 1.0), Vec2::new(1.0, 0.0)).unwrap();
    assert_eq!(
        world.raycast(far, 1.0, 1, CollisionGroups2d::all(), None, false),
        Err(GeometryOutOfRange)
    );
}
