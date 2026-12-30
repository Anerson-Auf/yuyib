//! Пакетное обновление неподвижных прямоугольников, без зависимости от формата карты.

use std::{fmt, sync::Arc};

use rapier2d::prelude::{ColliderBuilder, RigidBodyBuilder, RigidBodyHandle, Vector};

use crate::StaticAabb2d;

use super::RapierDynamicsWorld2d;

#[derive(Default)]
pub(super) struct WorldChunks {
    identity: Arc<()>,
    live: usize,
    // Rapier освобождает очередь удалённых коллайдеров при следующем шаге.
    pub(super) retired: usize,
}

impl RapierDynamicsWorld2d {
    /// Число живых тел во всём мире, включая неподвижные.
    #[must_use]
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// Число живых коллайдеров во всём мире, включая датчики.
    #[must_use]
    pub fn collider_count(&self) -> usize {
        self.colliders.len()
    }
}

/// Отказ до изменения первого тела в [`RapierFixedChunks2d`].
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RapierFixedError2d {
    /// Набор уже привязан к другому живому или уничтоженному миру.
    WrongWorld,
    /// Индекс за границей, повтор или нарушение порядка.
    InvalidChunk(usize),
    /// Превышен [`RapierFixedChunks2d::MAX_CHUNKS`].
    ChunkLimit,
    /// В сумме все наборы мира превысят [`RapierFixedChunks2d::MAX_COLLIDERS`].
    ColliderLimit,
    /// Очередь изменений заполнена. Повторите после шага симуляции.
    StepRequired,
    /// Границы вырождены в f32 или за пределами допустимых координат.
    InvalidGeometry {
        /// Индекс чанка.
        chunk: usize,
        /// Ключ прямоугольника из входного набора.
        key: u64,
    },
    /// Не удалось зарезервировать таблицу чанков.
    Allocation,
}

impl fmt::Display for RapierFixedError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::WrongWorld => f.write_str("fixed chunks belong to another Rapier world"),
            Self::InvalidChunk(index) => write!(f, "invalid or unordered fixed chunk {index}"),
            Self::ChunkLimit => f.write_str("Rapier fixed chunk limit exceeded"),
            Self::ColliderLimit => f.write_str("Rapier fixed collider limit exceeded"),
            Self::StepRequired => f.write_str("step Rapier before adding more fixed colliders"),
            Self::InvalidGeometry { chunk, key } => {
                write!(f, "invalid fixed rectangle {key} in chunk {chunk}")
            }
            Self::Allocation => f.write_str("cannot allocate Rapier fixed chunks"),
        }
    }
}

impl std::error::Error for RapierFixedError2d {}

/// Владеет только созданными этим набором телами. Один непустой чанк задаёт
/// одно неподвижное тело, каждый прямоугольник задаёт отдельный коллайдер.
/// Идентификаторы тел изменённых чанков теряют силу. Перед удалением набора
/// из работающего мира вызовите [`Self::release`].
#[derive(Debug, Default)]
#[must_use]
pub struct RapierFixedChunks2d {
    owner: Option<Arc<()>>,
    slots: Vec<Option<(RigidBodyHandle, usize)>>,
    colliders: usize,
}

impl RapierFixedChunks2d {
    /// Предел таблицы одного набора, с учётом пустых чанков.
    pub const MAX_CHUNKS: usize = 65_536;
    /// Общий предел живых коллайдеров всех наборов одного мира.
    /// Вместе с удалёнными до следующего шага допускается удвоенный предел.
    pub const MAX_COLLIDERS: usize = 131_072;

    /// Число прямоугольников в наборе.
    #[must_use]
    pub const fn collider_count(&self) -> usize {
        self.colliders
    }

    /// Число прямоугольников одного чанка. За пределами таблицы возвращает ноль.
    #[must_use]
    pub fn chunk_len(&self, index: usize) -> usize {
        self.slots
            .get(index)
            .copied()
            .flatten()
            .map_or(0, |(_, n)| n)
    }

    /// Проверяет принадлежность, включая пустой набор после первой привязки.
    ///
    /// # Errors
    ///
    /// [`RapierFixedError2d::WrongWorld`] при несовпадении экземпляров мира.
    pub fn check_world(&self, world: &RapierDynamicsWorld2d) -> Result<(), RapierFixedError2d> {
        if self
            .owner
            .as_ref()
            .is_some_and(|id| !Arc::ptr_eq(id, &world.fixed_chunks.identity))
        {
            return Err(RapierFixedError2d::WrongWorld);
        }
        Ok(())
    }

    /// Применяет чанки в порядке возрастания индекса. `Some(n)` заменяет всю
    /// таблицу на `n` чанков, пропущенные позиции пусты. `None` меняет только
    /// перечисленные позиции. Пустой список прямоугольников убирает стену.
    /// Координаты мировые. Ключ [`StaticAabb2d`] используется для диагностики.
    ///
    /// # Errors
    ///
    /// До первого удаления проверяет мир, индексы, бюджеты и границы всех форм.
    pub fn replace(
        &mut self,
        world: &mut RapierDynamicsWorld2d,
        reset_size: Option<usize>,
        updates: &[(usize, Vec<StaticAabb2d>)],
    ) -> Result<(), RapierFixedError2d> {
        self.check_world(world)?;
        let size = reset_size.unwrap_or(self.slots.len());
        if size > Self::MAX_CHUNKS {
            return Err(RapierFixedError2d::ChunkLimit);
        }
        let mut removed = if reset_size.is_some() {
            self.colliders
        } else {
            0
        };
        let mut added = 0;
        let mut previous = None;
        for (index, rects) in updates {
            if *index >= size || previous.is_some_and(|i| i >= *index) {
                return Err(RapierFixedError2d::InvalidChunk(*index));
            }
            previous = Some(*index);
            if reset_size.is_none() {
                removed += self.chunk_len(*index);
            }
            if rects.len() > Self::MAX_COLLIDERS - added {
                return Err(RapierFixedError2d::ColliderLimit);
            }
            added += rects.len();
            for rect in rects {
                let c = rect.center();
                let h = rect.aabb().half_extents();
                for (center, half) in [(c.x, h.x), (c.y, h.y)] {
                    let limit = RapierDynamicsWorld2d::MAX_GEOMETRY_COORDINATE;
                    if center - half < -limit
                        || center + half > limit
                        || center - half >= center + half
                    {
                        return Err(RapierFixedError2d::InvalidGeometry {
                            chunk: *index,
                            key: rect.key(),
                        });
                    }
                }
            }
        }
        let counts = &world.fixed_chunks;
        if counts.live - removed + added > Self::MAX_COLLIDERS {
            return Err(RapierFixedError2d::ColliderLimit);
        }
        if counts.live + counts.retired + added > 2 * Self::MAX_COLLIDERS {
            return Err(RapierFixedError2d::StepRequired);
        }

        // Rapier повторно выдаёт слоты в обратном порядке. Снимаем чанки
        // с конца, чтобы при возврате на этаж листья BVH оставались рядом
        // со старой позицией до следующего шага и пересчёта границ дерева.
        if reset_size.is_some() {
            self.slots
                .try_reserve_exact(size.saturating_sub(self.slots.len()))
                .map_err(|_| RapierFixedError2d::Allocation)?;
            for (handle, _) in self.slots.drain(..).rev().flatten() {
                remove_body(world, handle);
            }
            self.slots.resize(size, None);
        } else {
            for (index, _) in updates.iter().rev() {
                if let Some((handle, _)) = self.slots[*index].take() {
                    remove_body(world, handle);
                }
            }
        }
        for (index, rects) in updates {
            if rects.is_empty() {
                continue;
            }
            let handle = world.bodies.insert(RigidBodyBuilder::fixed());
            for rect in rects {
                let c = rect.center();
                let h = rect.aabb().half_extents();
                let shape = ColliderBuilder::cuboid(h.x, h.y)
                    .translation(Vector::new(c.x, c.y))
                    .density(0.0);
                world.attach_collider(handle, shape);
            }
            self.slots[*index] = Some((handle, rects.len()));
        }
        self.owner = Some(Arc::clone(&world.fixed_chunks.identity));
        self.colliders = self.colliders - removed + added;
        world.fixed_chunks.live = world.fixed_chunks.live - removed + added;
        world.fixed_chunks.retired += removed;
        Ok(())
    }

    /// Снимает все свои тела и освобождает привязку. Допускает повторный вызов.
    ///
    /// # Errors
    ///
    /// Чужой мир отклоняется без удаления тел.
    pub fn release(&mut self, world: &mut RapierDynamicsWorld2d) -> Result<(), RapierFixedError2d> {
        self.replace(world, Some(0), &[])?;
        *self = Self::default();
        Ok(())
    }
}

fn remove_body(world: &mut RapierDynamicsWorld2d, handle: RigidBodyHandle) {
    world.bodies.remove(
        handle,
        &mut world.islands,
        &mut world.colliders,
        &mut world.impulse_joints,
        &mut world.multibody_joints,
        true,
    );
}
