use super::*;
use crate::{
    extract_models, extract_models_for_static_collision, extract_models_for_view,
    propagate_world_transforms,
};
use yuyib_assets::Assets;
use yuyib_model::{Model, ModelHandle};

const SCENE: u128 = 0xa1000000_0000_4000_8000_000000000010;
const IDS: [u128; 4] = [400, 300, 200, 100];

struct Fixture {
    world: World,
    set: SceneSaveSet3d,
    nodes: [Entity; 4],
    handle: ModelHandle,
}

fn fixture(order: [usize; 4], padding: usize) -> Fixture {
    let mut assets = Assets::new();
    let mut world = World::new();
    for _ in 0..padding {
        assets.insert(Model::cube(0.2).unwrap());
        world.spawn_empty();
    }
    let handle = assets.insert(Model::cube(0.5).unwrap());
    let mut set = SceneSaveSet3d::new(&world, SCENE).unwrap();
    let mut nodes = [Entity::PLACEHOLDER; 4];
    for index in order {
        let entity = world.spawn(LocalTransform3d::IDENTITY).id();
        if index < 3 {
            world
                .entity_mut(entity)
                .insert(Model3d::new(handle).with_mesh(0));
        }
        set.bind(IDS[index], entity).unwrap();
        nodes[index] = entity;
    }
    propagate_world_transforms(&mut world).unwrap();
    Fixture {
        world,
        set,
        nodes,
        handle,
    }
}

fn saved_fixture() -> Fixture {
    let mut f = fixture([0, 1, 2, 3], 0);
    let [root, group, leaf, free] = f.nodes;
    f.world.entity_mut(root).insert((
        LocalTransform3d::from_translation([10.0, 0.0, 0.0]).with_scale([-2.0, 1.0, 1.0]),
        Model3d::new(f.handle).with_visible(false),
        CollisionFlags3d::nocollide(),
    ));
    let shear = LocalMatrixTransform3d::new([
        1.0, 0.0, 0.0, 0.0, 0.25, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 2.0, 0.0, 1.0,
    ]);
    f.world
        .entity_mut(group)
        .remove::<LocalTransform3d>()
        .insert((
            shear,
            Parent3d::new(root),
            RenderFlags3d::NODRAW,
            CollisionFlags3d {
                enabled: true,
                layer: "слой".into(),
                collide_with: vec!["player".into(), "юг".into()],
            },
        ));
    f.world.entity_mut(leaf).insert((
        LocalTransform3d::from_translation([0.5, 1.0, 0.0]),
        Parent3d::new(group),
        Model3d::new(f.handle)
            .with_overlay(true)
            .with_render_order(-7),
        ViewMask::from_bits(1 << 60),
        RenderFlags3d::DRAW,
        CollisionFlags3d {
            enabled: true,
            layer: String::new(),
            collide_with: vec!["other".into()],
        },
    ));
    f.world
        .entity_mut(free)
        .remove::<(LocalTransform3d, WorldTransform3d)>()
        .insert(Transform3d::from_translation([11.0, 22.0, 33.0]));
    f
}

#[test]
fn two_fresh_worlds_rebind_models_and_extract_exact_nested_matrices() {
    let source = saved_fixture();
    let saved = source.set.capture(&source.world).unwrap();
    let bytes = saved.to_bytes();
    assert_eq!(&bytes[6..22], &SCENE.to_be_bytes());
    let decoded = SceneState3d::from_bytes(&bytes).unwrap();
    assert_eq!(decoded.scene_guid(), SCENE);
    assert_eq!(
        decoded.object_ids().collect::<Vec<_>>(),
        [100, 200, 300, 400]
    );
    assert_eq!(decoded.to_bytes(), bytes);
    for (order, padding) in [([3, 2, 1, 0], 1), ([1, 3, 0, 2], 3)] {
        let mut f = fixture(order, padding);
        assert_ne!(source.handle, f.handle);
        let [root, group, leaf, free] = f.nodes;
        f.world
            .entity_mut(root)
            .insert((RenderFlags3d::DRAW, ViewMask::NONE));
        let attached = f
            .world
            .spawn((
                Parent3d::new(leaf),
                LocalTransform3d::from_translation([1.0, 0.0, 0.0]),
            ))
            .id();
        let other = f.world.spawn(LocalTransform3d::IDENTITY).id();
        let report = f.set.restore(&mut f.world, &decoded).unwrap();
        assert_eq!(
            report,
            SceneRestoreStats3d {
                restored: 4,
                dependent_transforms: 1
            }
        );
        assert_eq!(f.world.get::<Parent3d>(group).unwrap().entity(), root);
        assert_eq!(f.world.get::<Parent3d>(leaf).unwrap().entity(), group);
        assert!(f.world.get::<WorldTransform3d>(other).is_none());
        assert!(f.world.get::<RenderFlags3d>(root).is_none());
        assert!(f.world.get::<ViewMask>(root).is_none());
        assert!(f.world.get::<Transform3d>(leaf).is_none());
        assert!(f.world.get::<WorldTransform3d>(free).is_none());
        assert_eq!(
            f.world.get::<Transform3d>(free).unwrap().translation,
            [11.0, 22.0, 33.0]
        );
        let matrix = *f.world.get::<WorldTransform3d>(leaf).unwrap();
        assert_eq!(matrix.translation(), [8.5, 3.0, 0.0]);
        assert_eq!(
            f.world
                .get::<WorldTransform3d>(attached)
                .unwrap()
                .translation(),
            [6.5, 3.0, 0.0]
        );
        let visible = extract_models(&mut f.world);
        assert_eq!(visible.model_count(), 1);
        let draw = visible.batches()[0].draws()[0];
        assert_eq!(
            (draw.model, draw.mesh, draw.overlay, draw.render_order),
            (f.handle, Some(0), true, -7)
        );
        assert_eq!(draw.model_matrix, matrix.column_major());
        assert_eq!(
            extract_models_for_view(&mut f.world, ViewMask::BASE).model_count(),
            0
        );
        let collisions = extract_models_for_static_collision(&mut f.world);
        assert_eq!(collisions.model_count(), 1);
        assert_eq!(
            collisions.batches()[0].draws()[0].model_matrix,
            f.world
                .get::<WorldTransform3d>(group)
                .unwrap()
                .column_major()
        );
        propagate_world_transforms(&mut f.world).unwrap();
        assert_eq!(extract_models(&mut f.world), visible);
        assert_eq!(f.set.capture(&f.world).unwrap().to_bytes(), bytes);
    }
}

#[test]
fn binding_is_bijective_and_world_specific() {
    let mut f = saved_fixture();
    assert!(matches!(
        SceneSaveSet3d::new(&f.world, 0),
        Err(Error::ZeroGuid)
    ));
    let snapshot = f.set.capture(&f.world).unwrap();
    assert_eq!(f.set.bind(0, f.nodes[0]), Err(Error::ZeroGuid));
    assert_eq!(f.set.bind(400, f.nodes[1]), Err(Error::DuplicateId(400)));
    assert_eq!(
        f.set.bind(999, f.nodes[0]),
        Err(Error::DuplicateEntity {
            first: 400,
            second: 999
        })
    );
    let mut other = fixture([0, 1, 2, 3], 0);
    assert_eq!(
        f.set.restore(&mut other.world, &snapshot),
        Err(Error::WrongWorld)
    );
    let wrong = SceneSaveSet3d::new(&other.world, SCENE + 1).unwrap();
    assert_eq!(
        wrong.restore(&mut other.world, &snapshot),
        Err(Error::WrongScene {
            expected: SCENE + 1,
            actual: SCENE
        })
    );
    let mut partial = SceneSaveSet3d::new(&f.world, SCENE).unwrap();
    partial.bind(200, f.nodes[2]).unwrap();
    assert_eq!(
        partial.capture(&f.world).unwrap_err(),
        Error::UnboundParent(200)
    );
    let mut empty = SceneSaveSet3d::new(&other.world, SCENE).unwrap();
    assert_eq!(
        empty.restore(&mut other.world, &snapshot),
        Err(Error::UnknownObject(100))
    );
    let no_objects = empty.capture(&other.world).unwrap();
    assert_eq!(
        empty.restore(&mut other.world, &no_objects).unwrap(),
        SceneRestoreStats3d::default()
    );
    empty.bind(15, other.nodes[0]).unwrap();
    assert_eq!(
        empty.restore(&mut other.world, &no_objects),
        Err(Error::MissingObject(15))
    );
}

#[test]
fn late_destination_failures_leave_source_and_derived_components_intact() {
    let source = saved_fixture();
    let state = source.set.capture(&source.world).unwrap();
    for case in 0..3 {
        let mut f = fixture([3, 1, 0, 2], 1);
        let [root, _, leaf, free] = f.nodes;
        let extra = f
            .world
            .spawn((Parent3d::new(root), LocalTransform3d::IDENTITY))
            .id();
        propagate_world_transforms(&mut f.world).unwrap();
        let before = extract_models(&mut f.world);
        let expected = match case {
            0 => {
                f.world.despawn(root);
                f.world.spawn(LocalTransform3d::IDENTITY);
                Error::StaleEntity(400)
            }
            1 => {
                f.world.entity_mut(root).remove::<Model3d>();
                Error::ModelMismatch(400)
            }
            _ => {
                f.world
                    .entity_mut(extra)
                    .insert(LocalTransform3d::from_translation([f32::MAX, 0.0, 0.0]));
                Error::Descendant(TransformHierarchyError::InvalidWorldTransform { entity: extra })
            }
        };
        let original = f.world.get::<WorldTransform3d>(extra).copied();
        let current = extract_models(&mut f.world);
        assert_eq!(f.set.restore(&mut f.world, &state), Err(expected));
        assert_eq!(f.world.get::<WorldTransform3d>(extra).copied(), original);
        assert_eq!(
            f.world.get::<LocalTransform3d>(free),
            Some(&LocalTransform3d::IDENTITY)
        );
        assert!(f.world.get::<Parent3d>(leaf).is_none());
        assert!(f.world.get::<ViewMask>(leaf).is_none());
        assert!(f.world.get::<CollisionFlags3d>(leaf).is_none());
        assert_eq!(extract_models(&mut f.world), current);
        if case == 2 {
            assert_eq!(before, current);
        }
    }
}

fn pair() -> (World, SceneSaveSet3d, [Entity; 2]) {
    let mut world = World::new();
    let mut set = SceneSaveSet3d::new(&world, SCENE).unwrap();
    let root = world.spawn(LocalTransform3d::IDENTITY).id();
    let child = world
        .spawn((LocalTransform3d::IDENTITY, Parent3d::new(root)))
        .id();
    set.bind(2, child).unwrap();
    set.bind(1, root).unwrap();
    (world, set, [root, child])
}

fn corrupted(bytes: &[u8], offset: usize, patch: &[u8]) -> Error {
    let mut input = bytes.to_vec();
    input[offset..offset + patch.len()].copy_from_slice(patch);
    SceneState3d::from_bytes(&input).unwrap_err()
}

#[test]
fn rejects_partial_records_duplicate_ids_dangling_links_cycles_and_bad_flags() {
    let (world, set, _) = pair();
    let bytes = set.capture(&world).unwrap().to_bytes();
    const ROOT: usize = binary::HEADER_BYTES;
    const CHILD: usize = ROOT + 74;
    assert_eq!(bytes.len(), CHILD + 74);
    assert_eq!(corrupted(&bytes, 0, b"Y3DX"), Error::InvalidMagic);
    assert_eq!(
        corrupted(&bytes, 4, &2_u16.to_le_bytes()),
        Error::UnsupportedVersion(2)
    );
    assert_eq!(corrupted(&bytes, 6, &[0; 16]), Error::ZeroGuid);
    assert_eq!(corrupted(&bytes, ROOT, &[0; 16]), Error::ZeroGuid);
    assert_eq!(corrupted(&bytes, ROOT + 32, &[3]), Error::InvalidRecord(1));
    for bits in [2, 4, 16, 64] {
        assert_eq!(
            corrupted(&bytes, CHILD + 33, &[bits]),
            Error::InvalidRecord(2)
        );
    }
    assert_eq!(
        corrupted(&bytes, CHILD, &1_u128.to_be_bytes()),
        Error::DuplicateId(1)
    );
    assert_eq!(
        corrupted(&bytes, CHILD + 16, &33_u128.to_be_bytes()),
        Error::InvalidParent {
            child: 2,
            parent: 33
        }
    );
    assert_eq!(
        corrupted(&bytes, ROOT + 32, &[0]),
        Error::InvalidParent {
            child: 2,
            parent: 1
        }
    );
    assert_eq!(
        corrupted(&bytes, ROOT + 16, &2_u128.to_be_bytes()),
        Error::Cycle(1)
    );
    assert_eq!(
        corrupted(&bytes, CHILD + 16, &2_u128.to_be_bytes()),
        Error::Cycle(2)
    );
    for value in [f32::INFINITY, f32::NEG_INFINITY, f32::NAN] {
        assert!(matches!(
            corrupted(&bytes, CHILD + 34, &value.to_le_bytes()),
            Error::InvalidTransform { id: 2, .. }
        ));
    }
    let source = saved_fixture();
    let mut full = source.set.capture(&source.world).unwrap().to_bytes();
    for length in 0..full.len() {
        assert!(matches!(
            SceneState3d::from_bytes(&full[..length]),
            Err(Error::Truncated(_))
        ));
    }
    full.push(0);
    assert_eq!(
        SceneState3d::from_bytes(&full).unwrap_err(),
        Error::TrailingBytes(1)
    );
}

#[test]
fn rejects_invalid_graph_and_nonfinite_composition_without_propagating() {
    let (mut world, set, [root, child]) = pair();
    world.entity_mut(root).insert(Parent3d::new(child));
    assert_eq!(set.capture(&world).unwrap_err(), Error::Cycle(1));
    world
        .entity_mut(root)
        .remove::<Parent3d>()
        .insert(LocalTransform3d::IDENTITY.with_uniform_scale(4.0));
    world
        .entity_mut(child)
        .insert(LocalTransform3d::from_translation([f32::MAX, 0.0, 0.0]));
    assert_eq!(
        set.capture(&world).unwrap_err(),
        Error::InvalidWorldTransform(2)
    );
    for bad in [
        LocalTransform3d::IDENTITY.with_scale([1.0, 0.0, 1.0]),
        LocalTransform3d::IDENTITY.with_rotation([0.0; 4]),
        LocalTransform3d::from_translation([0.0, f32::NAN, 0.0]),
    ] {
        world.entity_mut(child).insert(bad);
        assert!(matches!(
            set.capture(&world),
            Err(Error::InvalidTransform { id: 2, .. })
        ));
    }
    world
        .entity_mut(child)
        .insert(LocalMatrixTransform3d::new([0.0; 16]));
    assert!(matches!(
        set.capture(&world),
        Err(Error::InvalidTransform { id: 2, .. })
    ));
    world.entity_mut(child).remove::<LocalTransform3d>();
    for bad in [[0.0; 16], [f32::INFINITY; 16]] {
        world
            .entity_mut(child)
            .insert(LocalMatrixTransform3d::new(bad));
        assert!(matches!(
            set.capture(&world),
            Err(Error::InvalidTransform { id: 2, .. })
        ));
    }
    assert!(world.get::<WorldTransform3d>(root).is_none());
}

#[test]
fn budgets_cover_file_size_record_count_and_utf8_in_both_directions() {
    let (mut world, set, [root, _]) = pair();
    let tag = "я".repeat(32);
    let valid = CollisionFlags3d {
        enabled: true,
        layer: tag.clone(),
        collide_with: vec![tag; 16],
    };
    world.entity_mut(root).insert(valid.clone());
    let bytes = set.capture(&world).unwrap().to_bytes();
    assert_eq!(SceneState3d::from_bytes(&bytes).unwrap().to_bytes(), bytes);
    let start = binary::HEADER_BYTES + 74;
    assert_eq!(corrupted(&bytes, start + 2, &[255]), Error::InvalidTag(1));
    for (offset, actual, resource) in [
        (start, 17, Limit::CollisionTags),
        (start + 1, 65, Limit::TagBytes),
    ] {
        assert_eq!(
            corrupted(&bytes, offset, &[actual]),
            Error::Limit {
                resource,
                actual: usize::from(actual)
            }
        );
    }
    world
        .get_mut::<CollisionFlags3d>(root)
        .unwrap()
        .layer
        .push('a');
    assert_eq!(
        set.capture(&world).unwrap_err(),
        Error::Limit {
            resource: Limit::TagBytes,
            actual: 65
        }
    );
    let mut excess = valid;
    excess.collide_with.push(String::new());
    world.entity_mut(root).insert(excess);
    assert_eq!(
        set.capture(&world).unwrap_err(),
        Error::Limit {
            resource: Limit::CollisionTags,
            actual: 17
        }
    );
    assert_eq!(
        corrupted(&bytes, 22, &65_537_u32.to_le_bytes()),
        Error::Limit {
            resource: Limit::Objects,
            actual: 65_537
        }
    );
    let too_large = Limit::Bytes.maximum() + 1;
    assert_eq!(
        SceneState3d::from_bytes(&vec![0; too_large]).unwrap_err(),
        Error::Limit {
            resource: Limit::Bytes,
            actual: too_large
        }
    );
}

#[test]
fn rejects_cycles_already_in_destination_and_allows_legal_reparenting() {
    let (mut world, set, [root, child]) = pair();
    let snapshot = set.capture(&world).unwrap();
    world.entity_mut(root).insert(Parent3d::new(child));
    let other = world.spawn_empty().id();
    assert!(matches!(crate::set_parent_3d(&mut world,other,root),
        Err(TransformHierarchyError::Cycle{entity}) if entity==root));
    assert!(world.get::<Parent3d>(other).is_none());
    assert_eq!(set.restore(&mut world, &snapshot), Err(Error::Cycle(1)));
    assert_eq!(world.get::<Parent3d>(root).unwrap().entity(), child);
    assert!(world.get::<WorldTransform3d>(root).is_none());
    world.entity_mut(child).remove::<Parent3d>();
    set.restore(&mut world, &snapshot).unwrap();
    assert!(world.get::<Parent3d>(root).is_none());
    assert_eq!(world.get::<Parent3d>(child).unwrap().entity(), root);
    assert_eq!(set.capture(&world).unwrap().to_bytes(), snapshot.to_bytes());
}

#[test]
fn standalone_rotation_and_singular_affine_are_validated_before_commit() {
    let mut world = World::new();
    let object = world
        .spawn(Transform3d::IDENTITY.with_rotation([1.0; 4]))
        .id();
    let mut set = SceneSaveSet3d::new(&world, SCENE).unwrap();
    set.bind(7, object).unwrap();
    assert!(matches!(
        set.capture(&world),
        Err(Error::InvalidTransform { id: 7, .. })
    ));
    let mut matrix = [0.0; 16];
    matrix[15] = 1.0;
    world
        .entity_mut(object)
        .insert(LocalMatrixTransform3d::new(matrix));
    assert_eq!(
        set.capture(&world).unwrap_err(),
        Error::InvalidWorldTransform(7)
    );
}

#[test]
fn unselected_children_have_a_bounded_preflight_and_keep_local_state() {
    let mut world = World::new();
    let root = world
        .spawn(LocalTransform3d::from_translation([1.0, 0.0, 0.0]))
        .id();
    let mut set = SceneSaveSet3d::new(&world, SCENE).unwrap();
    set.bind(1, root).unwrap();
    let saved = set.capture(&world).unwrap();
    let other = world.spawn(LocalTransform3d::IDENTITY).id();
    let count = Limit::OtherParents.maximum();
    let extras = world
        .spawn_batch((0..count).map(|_| (LocalTransform3d::IDENTITY, Parent3d::new(other))))
        .count();
    assert_eq!(extras, count);
    set.restore(&mut world, &saved).unwrap();
    assert!(world.get::<WorldTransform3d>(other).is_none());
    world.entity_mut(root).insert(LocalTransform3d::IDENTITY);
    let child = world
        .spawn((LocalTransform3d::IDENTITY, Parent3d::new(root)))
        .id();
    assert_eq!(
        set.restore(&mut world, &saved),
        Err(Error::Limit {
            resource: Limit::OtherParents,
            actual: count + 1
        })
    );
    assert_eq!(
        world.get::<LocalTransform3d>(root),
        Some(&LocalTransform3d::IDENTITY)
    );
    assert!(world.get::<WorldTransform3d>(child).is_none());
}

#[test]
fn capture_stops_at_byte_limit_even_with_valid_individual_tags() {
    let mut world = World::new();
    let mut set = SceneSaveSet3d::new(&world, SCENE).unwrap();
    let flags = CollisionFlags3d {
        enabled: true,
        layer: "x".repeat(64),
        collide_with: vec!["x".repeat(64); 16],
    };
    let stride = 74 + 1 + 17 * 65;
    let count = (Limit::Bytes.maximum() - binary::HEADER_BYTES) / stride + 1;
    for id in 1..=count {
        let entity = world
            .spawn((LocalTransform3d::IDENTITY, flags.clone()))
            .id();
        set.bind(id as u128, entity).unwrap();
    }
    assert_eq!(
        set.capture(&world).unwrap_err(),
        Error::Limit {
            resource: Limit::Bytes,
            actual: binary::HEADER_BYTES + stride * count
        }
    );
}

#[test]
fn version_one_standalone_record_has_a_fixed_wire_layout() {
    // Полный эталон первого формата независимо от кода записи.
    let mut wire = [0_u8; 100];
    wire[..6].copy_from_slice(b"Y3DS\x01\x00");
    wire[21] = 0x44;
    wire[22] = 1;
    wire[41] = 0x99;
    wire[60..64].copy_from_slice(&(-2.0_f32).to_le_bytes());
    wire[64..68].copy_from_slice(&3.5_f32.to_le_bytes());
    for start in [84, 88, 92, 96] {
        wire[start..start + 4].copy_from_slice(&1.0_f32.to_le_bytes());
    }
    let mut world = World::new();
    let entity = world.spawn(Transform3d::IDENTITY).id();
    let mut set = SceneSaveSet3d::new(&world, 0x44).unwrap();
    set.bind(0x99, entity).unwrap();
    let state = SceneState3d::from_bytes(&wire).unwrap();
    set.restore(&mut world, &state).unwrap();
    assert_eq!(
        world.get::<Transform3d>(entity).unwrap().translation,
        [-2.0, 3.5, 0.0]
    );
    assert_eq!(set.capture(&world).unwrap().to_bytes(), wire);
}

#[test]
fn full_reverse_chain_round_trips_without_recursion() {
    let max = Limit::Objects.maximum();
    let mut world = World::new();
    let mut set = SceneSaveSet3d::new(&world, SCENE).unwrap();
    let mut chain = Vec::with_capacity(max);
    for n in 1..=max {
        let entity = world
            .spawn(LocalTransform3d::from_translation([1.0, 0.0, 0.0]))
            .id();
        set.bind(n as u128, entity).unwrap();
        chain.push(entity);
    }
    for pair in chain.windows(2) {
        world.entity_mut(pair[0]).insert(Parent3d::new(pair[1]));
    }
    let surplus = world.spawn_empty().id();
    assert_eq!(
        set.bind(max as u128 + 1, surplus),
        Err(Error::Limit {
            resource: Limit::Objects,
            actual: max + 1
        })
    );
    let bytes = set.capture(&world).unwrap().to_bytes();
    let decoded = SceneState3d::from_bytes(&bytes).unwrap();
    world
        .entity_mut(chain[max - 1])
        .insert(LocalTransform3d::IDENTITY);
    assert_eq!(set.restore(&mut world, &decoded).unwrap().restored, max);
    let leaf = chain[0];
    assert_eq!(
        world.get::<WorldTransform3d>(leaf).unwrap().translation(),
        [65_536.0, 0.0, 0.0]
    );
    assert_eq!(propagate_world_transforms(&mut world).unwrap().updated, max);
    assert_eq!(
        world.get::<WorldTransform3d>(leaf).unwrap().translation(),
        [65_536.0, 0.0, 0.0]
    );
}
