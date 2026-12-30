use super::super::body_id_from_handle;
use super::{Filter, Hit, InitialContact, Limits, QueryError, QueryResult, SceneQueries};
use crate::{BodyId3d, Ray3d, Vec3};
use rapier3d::{
    parry::{
        bounding_volume::Aabb,
        partitioning::{Bvh, TraversalAction},
        query::{self, PointQuery, Ray, RayCast, ShapeCastOptions, ShapeCastStatus},
        shape::{Ball, Capsule, Cuboid, Shape},
    },
    prelude::{Pose, Vector},
};

mod triangle;

impl SceneQueries<'_> {
    /// Ближайшее пересечение с двух сторон треугольника или с твёрдым телом.
    /// Дистанция в метрах включает обе границы.
    ///
    /// # Errors
    ///
    /// Возвращает [`QueryError`] при неверной длине, фильтре или исчерпании бюджета.
    pub fn raycast(
        &self,
        ray: Ray3d,
        max_distance: f32,
        filter: Filter,
    ) -> Result<QueryResult, QueryError> {
        self.cast(ray, max_distance, filter, None, None)
    }

    /// Перемещает шар вдоль луча. Начало луча задаёт центр шара.
    ///
    /// # Errors
    ///
    /// Кроме ошибок [`Self::raycast`] отклоняет неверный радиус и неподдерживаемые формы.
    pub fn sweep_ball(
        &self,
        ray: Ray3d,
        radius: f32,
        max_distance: f32,
        filter: Filter,
    ) -> Result<QueryResult, QueryError> {
        self.sweep_upright(ray, 0., radius, max_distance, filter, None)
    }

    /// Перемещает вертикальную капсулу без вращения. Начало луча задаёт центр.
    /// Полная высота равна `2 * (half_height + radius)`.
    ///
    /// # Errors
    ///
    /// Кроме ошибок [`Self::sweep_ball`] отклоняет неположительную или нечисловую полудлину.
    pub fn sweep_capsule_y(
        &self,
        ray: Ray3d,
        half_height: f32,
        radius: f32,
        max_distance: f32,
        filter: Filter,
    ) -> Result<QueryResult, QueryError> {
        if half_height == 0.0 {
            validate_radius(radius)?;
            return Err(QueryError::InvalidHalfHeight);
        }
        self.sweep_upright(ray, half_height, radius, max_distance, filter, None)
    }

    /// Общий проход вертикальной капсулы или шара при `half_height = 0`.
    /// При переносе платформой можно исключить её на время этого прохода,
    /// сохранив собственное тело персонажа в [`Filter::exclude`].
    ///
    /// # Errors
    ///
    /// Ошибки [`Self::sweep_ball`], неверная полудлина или неизвестная опора.
    pub fn sweep_upright(
        &self,
        ray: Ray3d,
        half_height: f32,
        radius: f32,
        max_distance: f32,
        filter: Filter,
        skip_support: Option<BodyId3d>,
    ) -> Result<QueryResult, QueryError> {
        validate_radius(radius)?;
        if !half_height.is_finite() || half_height < 0.0 {
            return Err(QueryError::InvalidHalfHeight);
        }
        if let Some(id) = skip_support {
            self.body_handle(id)?;
        }
        if half_height == 0.0 {
            return self.cast(
                ray,
                max_distance,
                filter,
                Some(&Ball::new(radius)),
                skip_support,
            );
        }
        self.cast(
            ray,
            max_distance,
            filter,
            Some(&Capsule::new_y(half_height, radius)),
            skip_support,
        )
    }

    fn cast(
        &self,
        ray: Ray3d,
        distance: f32,
        filter: Filter,
        moving: Option<&dyn Shape>,
        skip_support: Option<BodyId3d>,
    ) -> Result<QueryResult, QueryError> {
        if !distance.is_finite() || distance < 0.0 {
            return Err(QueryError::InvalidDistance);
        }
        let ray = Ray::new(vector(ray.origin()), vector(ray.direction()));
        let extent = moving.map_or(Vector::ZERO, |s| s.compute_local_aabb().half_extents());
        let end = ray.point_at(distance);
        if !(ray.origin.abs() + extent).length_squared().is_finite()
            || !(end.abs() + extent).length_squared().is_finite()
        {
            return Err(QueryError::InvalidBounds);
        }
        let pipe = self.pipeline(filter)?;
        let path = Path {
            ray,
            distance,
            moving,
            initial: filter.initial,
        };
        let mut work = Work {
            limits: self.limits,
            result: QueryResult::default(),
        };
        work.walk(pipe.bvh, ray, extent, distance, |work, index, inside| {
            let (collider, handle) = pipe
                .colliders
                .get_unknown_gen(index)
                .ok_or(QueryError::InvalidBounds)?;
            if !collider.is_enabled() || !pipe.filter.test(pipe.bodies, handle, collider) {
                return Ok(());
            }
            let target = Target {
                pose: collider.position(),
                body: body_id_from_handle(collider.parent().ok_or(QueryError::InvalidBounds)?),
                sensor: collider.is_sensor(),
                triangle: None,
                shape: collider.shape(),
            };
            if skip_support == Some(target.body) {
                return Ok(());
            }
            work.result.stats.colliders += 1;
            if let Some(mesh) = target.shape.as_trimesh() {
                let local = ray.inverse_transform_by(target.pose);
                let local_extent = moving.map_or(Vector::ZERO, |s| {
                    let rotation = Pose::from_rotation(target.pose.rotation.inverse());
                    s.compute_aabb(&rotation).half_extents()
                });
                work.walk(
                    mesh.bvh(),
                    local,
                    local_extent,
                    distance,
                    |work, id, inside| {
                        let face = mesh.triangle(id);
                        work.test(
                            &path,
                            Target {
                                shape: &face,
                                triangle: Some(id),
                                ..target
                            },
                            inside,
                        )
                    },
                )
            } else {
                work.test(&path, target, inside)
            }
        })?;
        Ok(work.result)
    }
}

fn validate_radius(radius: f32) -> Result<(), QueryError> {
    if radius.is_finite() && radius > 0.0 {
        Ok(())
    } else {
        Err(QueryError::InvalidRadius)
    }
}

pub(super) fn vector(v: Vec3) -> Vector {
    Vector::new(v.x, v.y, v.z)
}

pub(super) fn vec3(v: Vector) -> Vec3 {
    Vec3::new(v.x, v.y, v.z)
}

struct Work {
    limits: Limits,
    result: QueryResult,
}

impl Work {
    // Расширяем каждый узел на полуразмеры формы. Длинный наклонный
    // проход отсекает узлы вдоль луча, а не только по общему AABB.
    fn walk(
        &mut self,
        bvh: &Bvh,
        ray: Ray,
        extent: Vector,
        distance: f32,
        mut visit: impl FnMut(&mut Self, u32, bool) -> Result<(), QueryError>,
    ) -> Result<(), QueryError> {
        let mut outcome = Ok(());
        bvh.traverse(|node| {
            if self.result.stats.nodes >= self.limits.nodes {
                outcome = Err(QueryError::NodeLimit(self.limits.nodes));
                return TraversalAction::EarlyExit;
            }
            self.result.stats.nodes += 1;
            let bounds = node.aabb();
            // Округление расширенной оболочки и деления в тесте луча
            // не должно отбрасывать точное касание на конце отрезка.
            let expanded = Aabb::new(
                (bounds.mins - extent).map(f32::next_down),
                (bounds.maxs + extent).map(f32::next_up),
            );
            if expanded
                .cast_local_ray(&ray, distance.next_up().next_up(), true)
                .is_none()
            {
                return TraversalAction::Prune;
            }
            if let Some(id) = node.leaf_data() {
                let inside =
                    expanded.mins.cmple(ray.origin).all() && expanded.maxs.cmpge(ray.origin).all();
                if let Err(error) = visit(self, id, inside) {
                    outcome = Err(error);
                    return TraversalAction::EarlyExit;
                }
            }
            TraversalAction::Continue
        });
        outcome
    }

    fn test(
        &mut self,
        path: &Path<'_>,
        target: Target<'_>,
        inside: bool,
    ) -> Result<(), QueryError> {
        if self.result.stats.tests >= self.limits.tests {
            return Err(QueryError::TestLimit(self.limits.tests));
        }
        self.result.stats.tests += 1;
        self.result.stats.triangles += usize::from(target.triangle.is_some());
        let Some(hit) = path.intersect(target, inside)? else {
            return Ok(());
        };
        if self.result.hit.is_none_or(|current| nearer(hit, current)) {
            self.result.hit = Some(hit);
        }
        Ok(())
    }
}

fn nearer(a: Hit, b: Hit) -> bool {
    let key = |h: Hit| (h.body.index(), h.body.generation(), h.triangle);
    a.distance < b.distance || (a.distance == b.distance && key(a) < key(b))
}

struct Path<'a> {
    ray: Ray,
    distance: f32,
    moving: Option<&'a dyn Shape>,
    initial: InitialContact,
}

#[derive(Clone, Copy)]
struct Target<'a> {
    pose: &'a Pose,
    shape: &'a dyn Shape,
    body: BodyId3d,
    triangle: Option<u32>,
    sensor: bool,
}

struct Contact {
    distance: f32,
    position: Vector,
    normal: Vector,
    penetration: f32,
}

impl Path<'_> {
    fn intersect(&self, target: Target<'_>, inside: bool) -> Result<Option<Hit>, QueryError> {
        let contact = match (self.moving, target.shape.as_triangle()) {
            (_, Some(face)) => triangle::cast(self, target.pose, face)?,
            (None, _) => self.ray_hit(target, inside),
            (Some(shape), _) => self.sweep(target, shape, inside)?,
        };
        let Some(c) = contact else { return Ok(None) };
        let normal = c.normal.try_normalize().ok_or(QueryError::InvalidContact)?;
        if !c.position.is_finite()
            || !c.penetration.is_finite()
            || !c.distance.is_finite()
            || c.distance < 0.0
        {
            return Err(QueryError::InvalidContact);
        }
        if c.distance > self.distance
            || c.distance == 0.0
                && match self.initial {
                    InitialContact::Report => false,
                    InitialContact::Ignore => true,
                    InitialContact::IgnoreSeparating => normal.dot(self.ray.dir) >= -1.0e-5,
                }
        {
            return Ok(None);
        }
        Ok(Some(Hit {
            body: target.body,
            triangle: target.triangle,
            distance: c.distance.max(0.0),
            normal: vec3(normal),
            position: vec3(c.position),
            penetration: c.penetration,
            sensor: target.sensor,
        }))
    }

    fn ray_hit(&self, target: Target<'_>, inside: bool) -> Option<Contact> {
        // Луч с поверхности наружу может не иметь входного пересечения.
        if inside && target.shape.contains_point(target.pose, self.ray.origin) {
            let origin = target.pose.inverse_transform_point(self.ray.origin);
            let (point, normal) = if let Some(ball) = target.shape.as_ball() {
                // В центре сферы любое направление наружу равноценно.
                let normal = origin.try_normalize().unwrap_or(Vector::X);
                (normal * ball.radius, normal)
            } else if let Some(capsule) = target.shape.as_capsule() {
                let center = capsule.segment.project_local_point(origin, true).point;
                let normal = (origin - center).try_normalize().unwrap_or(Vector::X);
                (center + normal * capsule.radius, normal)
            } else {
                let (surface, id) = target.shape.project_local_point_and_get_feature(origin);
                let normal = (surface.point - origin)
                    .try_normalize()
                    .or_else(|| target.shape.feature_normal_at_point(id, surface.point))
                    .unwrap_or_else(|| target.pose.rotation.inverse() * -self.ray.dir);
                (surface.point, normal)
            };
            return Some(Contact {
                distance: 0.0,
                position: target.pose.transform_point(point),
                normal: target.pose.rotation * normal,
                penetration: point.distance(origin),
            });
        }
        let hit =
            target
                .shape
                .cast_ray_and_get_normal(target.pose, &self.ray, self.distance, true)?;
        Some(Contact {
            distance: hit.time_of_impact,
            position: self.ray.point_at(hit.time_of_impact),
            normal: hit.normal.try_normalize().unwrap_or(-self.ray.dir),
            penetration: 0.0,
        })
    }

    fn sweep(
        &self,
        target: Target<'_>,
        shape: &dyn Shape,
        inside: bool,
    ) -> Result<Option<Contact>, QueryError> {
        if let Some(block) = target.shape.as_cuboid()
            && let Some(contact) = self.block_face(target.pose, block, shape)
        {
            return Ok(Some(contact));
        }
        let start = Pose::from_translation(self.ray.origin);
        if inside && let Some(contact) = initial_contact(target, &start, shape)? {
            return Ok(Some(Contact {
                distance: 0.0,
                position: contact.point1,
                normal: contact.normal1,
                penetration: (-contact.dist).max(0.0),
            }));
        }
        if self.ray.dir.x == 0.
            && self.ray.dir.z == 0.
            && target.pose.rotation.x == 0.
            && target.pose.rotation.z == 0.
            && let Some(block) = target.shape.as_cuboid()
        {
            return self.vertical_block(target.pose, block, shape);
        }
        let options = ShapeCastOptions::with_max_time_of_impact(self.distance);
        let Some(hit) = query::cast_shapes(
            target.pose,
            Vector::ZERO,
            target.shape,
            &start,
            self.ray.dir,
            shape,
            options,
        )
        .map_err(|_| QueryError::UnsupportedShape)?
        else {
            return Ok(None);
        };
        if matches!(
            hit.status,
            ShapeCastStatus::OutOfIterations | ShapeCastStatus::Failed
        ) {
            return Err(QueryError::InvalidContact);
        }
        // В отличие от contact, cast_shapes возвращает локальные данные обеих форм.
        Ok(Some(Contact {
            distance: hit.time_of_impact,
            position: target.pose.transform_point(hit.witness1),
            normal: target.pose.rotation * hit.normal1,
            penetration: 0.0,
        }))
    }

    // На наклонной плоской грани ошибка общего поиска сравнима с зазором
    // опоры. Проверяем время входа в плоскость по ближайшему концу оси
    // капсулы. За границей грани остаётся обычный запрос к рёбрам и углам.
    fn block_face(&self, pose: &Pose, block: &Cuboid, shape: &dyn Shape) -> Option<Contact> {
        let (height, radius) = upright_dimensions(shape)?;
        let local = self.ray.inverse_transform_by(pose);
        let up = pose.rotation.inverse() * Vector::Y;
        let half = block.half_extents;
        for i in 0..3 {
            if local.dir[i] == 0. {
                continue;
            }
            let sign = -local.dir[i].signum();
            let gap = sign * local.origin[i] - half[i] - height * up[i].abs() - radius;
            if gap < 0. {
                continue;
            }
            let distance = gap / local.dir[i].abs();
            if !distance.is_finite() {
                continue;
            }
            let mut normal = Vector::ZERO;
            normal[i] = sign;
            // Если ось капсулы параллельна грани, выбираем середину вместо
            // произвольного конца. Это исключает ложный момент при ударе.
            let mut point = local.point_at(distance);
            if up[i] != 0. {
                point -= up * (height * (sign * up[i]).signum());
            }
            point[i] = sign * half[i];
            if point.abs().cmple(half).all() {
                return Some(Contact {
                    distance,
                    position: pose.transform_point(point),
                    normal: pose.rotation * normal,
                    penetration: 0.,
                });
            }
        }
        None
    }

    // У почти касающихся форм общий поиск иногда пропускает плоскую
    // грань повёрнутого блока. При вертикальном ходе расстояние до его
    // проекции в XZ постоянно, в том числе у рёбер и углов.
    fn vertical_block(
        &self,
        pose: &Pose,
        block: &Cuboid,
        shape: &dyn Shape,
    ) -> Result<Option<Contact>, QueryError> {
        let (height, radius) = upright_dimensions(shape).ok_or(QueryError::UnsupportedShape)?;
        let half = block.half_extents;
        let local = pose.inverse_transform_point(self.ray.origin);
        let nearest = local.clamp(-half, half);
        let side = Vector::new(local.x - nearest.x, 0., local.z - nearest.z);
        let rise2 = radius * radius - side.length_squared();
        if rise2 < 0. {
            return Ok(None);
        }
        let rise = rise2.sqrt();
        let sign = -self.ray.dir.y.signum();
        let face = pose.translation.y + sign * half.y;
        let gap = sign * (self.ray.origin.y - face) - height - rise;
        if gap < 0. {
            return Ok(None);
        }
        let horizontal = pose.rotation * side;
        Ok(Some(Contact {
            distance: gap / self.ray.dir.y.abs(),
            position: Vector::new(
                self.ray.origin.x - horizontal.x,
                face,
                self.ray.origin.z - horizontal.z,
            ),
            normal: (horizontal + Vector::Y * (sign * rise)) / radius,
            penetration: 0.,
        }))
    }
}

fn upright_dimensions(shape: &dyn Shape) -> Option<(f32, f32)> {
    if let Some(ball) = shape.as_ball() {
        return Some((0., ball.radius));
    }
    let capsule = shape.as_capsule()?;
    Some((capsule.segment.b.y.abs(), capsule.radius))
}

fn initial_contact(
    target: Target<'_>,
    start: &Pose,
    moving: &dyn Shape,
) -> Result<Option<query::Contact>, QueryError> {
    if let Some(block) = target.shape.as_cuboid()
        && let Some(capsule) = moving.as_capsule()
        && ((target.pose.rotation.x == 0. && target.pose.rotation.z == 0.)
            || (target.pose.rotation * Vector::Y).abs() == Vector::Y)
    {
        // Перенос оси вертикальной капсулы в размеры блока сводит задачу
        // к проекции центра шара без дрожания нормали при касании опоры.
        let half = block.half_extents;
        let expanded = Cuboid::new(half + Vector::Y * capsule.segment.b.y.abs());
        let ball = Ball::new(capsule.radius);
        let mut contact = query::contact(target.pose, &expanded, start, &ball, 0.0)
            .map_err(|_| QueryError::UnsupportedShape)?;
        if let Some(c) = &mut contact {
            let local = target.pose.inverse_transform_point(c.point1);
            c.point1 = target.pose.transform_point(local.clamp(-half, half));
        }
        return Ok(contact);
    }
    query::contact(target.pose, target.shape, start, moving, 0.0)
        .map_err(|_| QueryError::UnsupportedShape)
}
