//! Изменяемое состояние явного набора объектов уже загруженной сцены.

mod binary;
mod error;

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, HashMap};

use yuyib_ecs::{
    bevy_ecs::world::{EntityWorldMut, WorldId},
    prelude::*,
};

use crate::{
    CollisionFlags3d, HierarchyLocalTransform, LocalMatrixTransform3d, LocalTransform3d, Model3d,
    Parent3d, RenderFlags3d, Transform3d, TransformHierarchyError, WorldTransform3d,
    compose_world_transform, resolve_transforms, validate_local_transform, write_world_transform,
};

pub use error::{SceneStateError3d, SceneStateLimit3d};
use error::{SceneStateError3d as Error, SceneStateLimit3d as Limit};

/// Соответствие ненулевых GUID сущностям одного мира. Создавайте заново после загрузки сцены.
#[derive(Debug)]
pub struct SceneSaveSet3d {
    scene: u128,
    world: WorldId,
    entities: BTreeMap<u128, Entity>,
    ids: HashMap<Entity, u128>,
}

/// Проверенное состояние без идентификаторов ECS, дескрипторов ресурсов и данных GPU.
/// Файлами и моментом применения управляет приложение.
#[derive(Clone, Debug)]
pub struct SceneState3d {
    scene: u128,
    objects: BTreeMap<u128, ObjectState>,
    // Производные матрицы вычисляются при проверке и никогда не попадают в файл.
    resolved: HashMap<u128, WorldTransform3d>,
    encoded_len: usize,
}

/// Результат применения снимка.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SceneRestoreStats3d {
    /// Число выбранных объектов.
    pub restored: usize,
    /// Потомки вне списка, у которых пересчитана только производная трансформация.
    pub dependent_transforms: usize,
}

#[derive(Clone, Copy, Debug)]
enum Pose {
    Standalone(Transform3d),
    Local(LocalTransform3d),
    Matrix(LocalMatrixTransform3d),
}

impl Pose {
    fn read(world: &World, entity: Entity) -> Result<Self, &'static str> {
        match (
            world.get::<LocalTransform3d>(entity),
            world.get::<LocalMatrixTransform3d>(entity),
        ) {
            (Some(local), None) => Ok(Self::Local(*local)),
            (None, Some(local)) => Ok(Self::Matrix(*local)),
            (Some(_), Some(_)) => Err("conflicting local transforms"),
            (None, None) => world
                .get::<Transform3d>(entity)
                .copied()
                .map(Self::Standalone)
                .ok_or("missing transform"),
        }
    }

    fn local(self) -> HierarchyLocalTransform {
        match self {
            Self::Standalone(value) => HierarchyLocalTransform::Trs(value.into()),
            Self::Local(value) => HierarchyLocalTransform::Trs(value),
            Self::Matrix(value) => HierarchyLocalTransform::Matrix(value),
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ModelState {
    visible: bool,
    overlay: bool,
    order: i32,
}

#[derive(Clone, Debug)]
struct ObjectState {
    parent: Option<u128>,
    pose: Pose,
    model: Option<ModelState>,
    render: Option<RenderFlags3d>,
    collision: Option<CollisionFlags3d>,
    mask: Option<ViewMask>,
}

impl SceneSaveSet3d {
    /// Начинает пустой набор для GUID сцены, полученного через `as_uuid().as_u128()`.
    ///
    /// # Errors
    /// Нулевой GUID зарезервирован.
    pub fn new(world: &World, scene_guid: u128) -> Result<Self, SceneStateError3d> {
        if scene_guid == 0 {
            return Err(Error::ZeroGuid);
        }
        Ok(Self {
            scene: scene_guid,
            world: world.id(),
            entities: BTreeMap::new(),
            ids: HashMap::new(),
        })
    }

    /// Разрешает сохранение одного объекта. Родители тоже должны входить в набор.
    ///
    /// # Errors
    /// Отклоняет нулевой или повторный GUID, повторную сущность и превышение бюджета.
    pub fn bind(&mut self, guid: u128, entity: Entity) -> Result<(), SceneStateError3d> {
        if guid == 0 {
            return Err(Error::ZeroGuid);
        }
        if self.entities.contains_key(&guid) {
            return Err(Error::DuplicateId(guid));
        }
        if let Some(&first) = self.ids.get(&entity) {
            return Err(Error::DuplicateEntity {
                first,
                second: guid,
            });
        }
        Limit::Objects.check(self.entities.len() + 1)?;
        self.entities.insert(guid, entity);
        self.ids.insert(entity, guid);
        Ok(())
    }

    fn check_world(&self, world: &World) -> Result<(), Error> {
        if self.world != world.id() {
            return Err(Error::WrongWorld);
        }
        Ok(())
    }

    fn current(
        &self,
        world: &World,
        id: u128,
        entity: Entity,
    ) -> Result<(Pose, Option<u128>), Error> {
        if world.get_entity(entity).is_err() {
            return Err(Error::StaleEntity(id));
        }
        let pose =
            Pose::read(world, entity).map_err(|reason| Error::InvalidTransform { id, reason })?;
        let parent = world
            .get::<Parent3d>(entity)
            .map(|p| {
                self.ids
                    .get(&p.entity())
                    .copied()
                    .ok_or(Error::UnboundParent(id))
            })
            .transpose()?;
        Ok((pose, parent))
    }

    /// Считывает авторские трансформации, видимость, порядок, маски и флаги.
    /// Можно вызывать до очередного пересчёта иерархии.
    ///
    /// # Errors
    /// Проверяет мир, привязки, граф, итоговые матрицы и размеры до выдачи снимка.
    pub fn capture(&self, world: &World) -> Result<SceneState3d, SceneStateError3d> {
        self.check_world(world)?;
        let mut objects = BTreeMap::new();
        let mut encoded_len = binary::HEADER_BYTES;
        for (&id, &entity) in &self.entities {
            let (pose, parent) = self.current(world, id, entity)?;
            let collision = world.get::<CollisionFlags3d>(entity);
            let model = world.get::<Model3d>(entity).map(|model| ModelState {
                visible: model.visible,
                overlay: model.overlay,
                order: model.render_order,
            });
            let mask = world.get::<ViewMask>(entity).copied();
            encoded_len += binary::record_bytes(pose, model.is_some(), mask.is_some(), collision)?;
            Limit::Bytes.check(encoded_len)?;
            objects.insert(
                id,
                ObjectState {
                    pose,
                    parent,
                    model,
                    mask,
                    render: world.get::<RenderFlags3d>(entity).copied(),
                    collision: collision.cloned(),
                },
            );
        }
        SceneState3d::checked(self.scene, objects, encoded_len)
    }

    /// Применяет готовый снимок целиком. Ссылки на модели и выбор меша принадлежат
    /// текущей сцене. Потомки за пределами списка сохраняют свои локальные данные.
    ///
    /// # Errors
    /// Проверяет GUID сцены, точное совпадение набора, наличие моделей и все
    /// зависимые матрицы до первой записи. Ошибка оставляет компоненты без изменений.
    pub fn restore(
        &self,
        world: &mut World,
        state: &SceneState3d,
    ) -> Result<SceneRestoreStats3d, SceneStateError3d> {
        self.check_world(world)?;
        if state.scene != self.scene {
            return Err(Error::WrongScene {
                expected: self.scene,
                actual: state.scene,
            });
        }
        let mut different_parent = false;
        for (&id, object) in &state.objects {
            let &entity = self.entities.get(&id).ok_or(Error::UnknownObject(id))?;
            let (_, parent) = self.current(world, id, entity)?;
            different_parent |= parent.is_some() && parent != object.parent;
            if world.get::<Model3d>(entity).is_some() != object.model.is_some() {
                return Err(Error::ModelMismatch(id));
            }
        }
        if let Some(&missing) = self
            .entities
            .keys()
            .find(|id| !state.objects.contains_key(id))
        {
            return Err(Error::MissingObject(missing));
        }
        // Если текущие рёбра образуют подмножество проверенного снимка,
        // дополнительного обхода не требуется.
        if different_parent {
            resolve_transforms(
                self.entities.keys().copied(),
                |id| {
                    let (pose, parent) = self.current(world, id, self.entities[&id])?;
                    let local = validate_local_transform(pose.local())
                        .map_err(|reason| Error::InvalidTransform { id, reason })?;
                    Ok((parent, local))
                },
                Error::Cycle,
                Error::InvalidWorldTransform,
            )?;
        }
        let descendants = self.dependent_transforms(world, state)?;
        for (&id, object) in &state.objects {
            let entity = self.entities[&id];
            let parent = object.parent.map(|p| Parent3d::new(self.entities[&p]));
            object.apply(world, entity, parent, state.resolved[&id]);
        }
        for &(entity, transform) in &descendants {
            write_world_transform(world, entity, transform);
        }
        Ok(SceneRestoreStats3d {
            restored: state.objects.len(),
            dependent_transforms: descendants.len(),
        })
    }

    fn dependent_transforms(
        &self,
        world: &mut World,
        state: &SceneState3d,
    ) -> Result<Vec<(Entity, WorldTransform3d)>, Error> {
        if self.entities.is_empty() {
            return Ok(Vec::new());
        }
        let mut children = HashMap::<Entity, Vec<Entity>>::new();
        let mut edges = 0;
        for (entity, parent) in world.query::<(Entity, &Parent3d)>().iter(world) {
            if self.ids.contains_key(&entity) {
                continue;
            }
            edges += 1;
            Limit::OtherParents.check(edges)?;
            children.entry(parent.entity()).or_default().push(entity);
        }
        // У каждой вершины ровно один родитель. После исключения входящих
        // связей выбранных объектов достижимые поддеревья не пересекаются.
        let mut pending = Vec::new();
        for (&id, &entity) in &self.entities {
            if let Some(list) = children.get(&entity) {
                if matches!(state.objects[&id].pose, Pose::Standalone(_)) {
                    return Err(Error::Descendant(
                        TransformHierarchyError::MissingParentTransform {
                            child: list[0],
                            parent: entity,
                        },
                    ));
                }
                pending.push((entity, state.resolved[&id]));
            }
        }
        let mut result = Vec::new();
        while let Some((parent, transform)) = pending.pop() {
            if let Some(list) = children.get(&parent) {
                for &child in list {
                    let local = checked_descendant(world, child).map_err(Error::Descendant)?;
                    let value =
                        compose_world_transform(transform, local).ok_or(Error::Descendant(
                            TransformHierarchyError::InvalidWorldTransform { entity: child },
                        ))?;
                    result.push((child, value));
                    pending.push((child, value));
                }
            }
        }
        Ok(result)
    }
}

fn checked_descendant(
    world: &World,
    entity: Entity,
) -> Result<WorldTransform3d, TransformHierarchyError> {
    let pose = Pose::read(world, entity)
        .map_err(|reason| TransformHierarchyError::InvalidLocalTransform { entity, reason })?;
    if matches!(pose, Pose::Standalone(_)) {
        return Err(TransformHierarchyError::InvalidLocalTransform {
            entity,
            reason: "a child requires a local transform",
        });
    }
    validate_local_transform(pose.local())
        .map_err(|reason| TransformHierarchyError::InvalidLocalTransform { entity, reason })
}

fn replace_optional<T: Component>(target: &mut EntityWorldMut<'_>, value: Option<T>) {
    if let Some(value) = value {
        target.insert(value);
    } else {
        target.remove::<T>();
    }
}

impl ObjectState {
    fn apply(
        &self,
        world: &mut World,
        entity: Entity,
        parent: Option<Parent3d>,
        resolved: WorldTransform3d,
    ) {
        let mut target = world.entity_mut(entity);
        replace_optional(&mut target, parent);
        replace_optional(&mut target, self.render);
        replace_optional(&mut target, self.mask);
        replace_optional(&mut target, self.collision.clone());
        if let Some(model) = self.model {
            let mut active = target.get_mut::<Model3d>().expect("validated model");
            active.visible = model.visible;
            active.overlay = model.overlay;
            active.render_order = model.order;
        }
        match self.pose {
            Pose::Standalone(component) => {
                target.remove::<(LocalTransform3d, LocalMatrixTransform3d, WorldTransform3d)>();
                target.insert(component);
                return;
            }
            Pose::Local(component) => {
                target.remove::<LocalMatrixTransform3d>();
                target.insert(component);
            }
            Pose::Matrix(component) => {
                target.remove::<LocalTransform3d>();
                target.insert(component);
            }
        }
        write_world_transform(world, entity, resolved);
    }
}

impl SceneState3d {
    /// GUID сцены, записанный в снимке.
    #[must_use]
    pub const fn scene_guid(&self) -> u128 {
        self.scene
    }

    /// Объекты снимка по возрастанию GUID.
    pub fn object_ids(&self) -> impl ExactSizeIterator<Item = u128> + '_ {
        self.objects.keys().copied()
    }

    fn checked(
        scene: u128,
        objects: BTreeMap<u128, ObjectState>,
        encoded_len: usize,
    ) -> Result<Self, Error> {
        let resolved = resolve_transforms(
            objects.keys().copied(),
            |id| {
                let object = &objects[&id];
                if let Some(parent) = object.parent
                    && (matches!(object.pose, Pose::Standalone(_))
                        || objects
                            .get(&parent)
                            .is_none_or(|p| matches!(p.pose, Pose::Standalone(_))))
                {
                    return Err(Error::InvalidParent { child: id, parent });
                }
                let local = validate_local_transform(object.pose.local())
                    .map_err(|reason| Error::InvalidTransform { id, reason })?;
                // Отдельный Transform3d используется при извлечении напрямую,
                // без нормализации, которую выполняет иерархия.
                if let Pose::Standalone(trs) = object.pose
                    && ((trs.rotation.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() > 1.0e-4
                        || !crate::all_finite(&crate::transform_matrix(trs)))
                {
                    return Err(Error::InvalidTransform {
                        id,
                        reason: "standalone TRS requires a unit rotation and finite matrix",
                    });
                }
                Ok((object.parent, local))
            },
            Error::Cycle,
            Error::InvalidWorldTransform,
        )?;
        for id in objects.keys() {
            let m = resolved[id].column_major().map(f64::from);
            let determinant = m[0] * (m[5] * m[10] - m[9] * m[6])
                - m[4] * (m[1] * m[10] - m[9] * m[2])
                + m[8] * (m[1] * m[6] - m[5] * m[2]);
            if determinant == 0.0 {
                return Err(Error::InvalidWorldTransform(*id));
            }
        }
        Ok(Self {
            scene,
            objects,
            resolved,
            encoded_len,
        })
    }
}
