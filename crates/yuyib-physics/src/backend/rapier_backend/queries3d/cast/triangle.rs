//! Узкая фаза для одной грани TriMesh. Расстояния считаем в f64, чтобы
//! касательная к полу не превращалась в ложный наклон у стыка двух граней.

use super::{Contact, Path, Pose, QueryError, Vector};
use rapier3d::{glamx::DVec3, parry::shape::Triangle};

struct Face {
    edges: [(DVec3, DVec3); 3],
    normal: DVec3,
}

struct Pair {
    point: DVec3,
    delta: DVec3,
}

impl Face {
    fn contains_projection(&self, p: DVec3) -> bool {
        self.edges.iter().all(|&(a, edge)| {
            edge.cross(p - a).dot(self.normal) >= -f64::EPSILON * 16.0 * edge.length_squared()
        })
    }

    // Центр шара или ось капсулы против треугольника. Минимум лежит либо
    // на проекции конца оси внутрь грани, либо на паре из оси и ребра.
    fn closest(&self, center: DVec3, axis: DVec3, h: f64) -> Pair {
        let mut best = Pair {
            point: DVec3::ZERO,
            delta: DVec3::splat(f64::INFINITY),
        };
        let mut consider = |p: DVec3, q: DVec3| {
            let delta = p - q;
            if delta.length_squared() < best.delta.length_squared() {
                best = Pair { point: q, delta };
            }
        };
        let anchor = self.edges[0].0;
        for end in [center - axis * h, center + axis * h] {
            if self.contains_projection(end) {
                consider(end, end - self.normal * self.normal.dot(end - anchor));
            }
            if h == 0.0 {
                break;
            }
        }
        for (a, edge) in self.edges {
            let along = axis.dot(edge);
            let across = edge - axis * along;
            let offset = center - a;
            let mut s = 0.0;
            if h != 0.0 {
                // Сначала ближайшие точки ребра и бесконечной прямой.
                // Если проекция выходит за торец, повторно ограничиваем ребро.
                let denom = across.length_squared();
                let t = if denom > 0.0 {
                    (across.dot(offset) / denom).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                s = (along * t - offset.dot(axis)).clamp(-h, h);
            }
            let p = center + axis * s;
            let t = (edge.dot(p - a) / edge.length_squared()).clamp(0.0, 1.0);
            consider(p, a + edge * t);
        }
        best
    }
}

pub(super) fn cast(
    path: &Path<'_>,
    pose: &Pose,
    tri: &Triangle,
) -> Result<Option<Contact>, QueryError> {
    let local = path.ray.inverse_transform_by(pose);
    let origin = local.origin.as_dvec3();
    let dir = local.dir.as_dvec3();
    let [a, b, c] = [tri.a, tri.b, tri.c].map(|v| v.as_dvec3());
    let face = Face {
        edges: [(a, b - a), (b, c - b), (c, a - c)],
        normal: (b - a)
            .cross(c - a)
            .try_normalize()
            .ok_or(QueryError::InvalidContact)?,
    };
    // Уточняем до следующего представимого значения. Окончательная
    // проверка в Path::intersect сравнивает обе дистанции в публичном f32.
    let max = f64::from(path.distance.next_up());
    let hit = |t: f64, point: DVec3, normal: DVec3, penetration: f64| {
        Some(Contact {
            distance: t as f32,
            position: pose.transform_point(point.as_vec3()),
            normal: pose.rotation * normal.as_vec3(),
            penetration: penetration as f32,
        })
    };
    let rate = dir.dot(face.normal);
    let opposing = if rate > 0.0 {
        -face.normal
    } else {
        face.normal
    };
    let Some(shape) = path.moving else {
        if rate == 0.0 {
            return Ok(None);
        }
        let t = (a - origin).dot(face.normal) / rate;
        let p = origin + dir * t;
        return Ok(if (0.0..=max).contains(&t) && face.contains_projection(p) {
            hit(t, p, opposing, 0.0)
        } else {
            None
        });
    };
    let (h, radius) = if let Some(ball) = shape.as_ball() {
        (0.0, f64::from(ball.radius))
    } else {
        let caps = shape.as_capsule().ok_or(QueryError::UnsupportedShape)?;
        (f64::from(caps.segment.b.y.abs()), f64::from(caps.radius))
    };
    let axis = (pose.rotation.inverse() * Vector::Y).as_dvec3().normalize();
    // Когда сама ось уже проходит сквозь грань, выводим всю капсулу
    // за плоскость. Иначе на общем ребре пола глубина равнялась бы
    // только радиусу, а коррекция оставляла бы ось под полом.
    let vertical = face.normal.dot(axis);
    let offset = face.normal.dot(origin - a);
    if h > 0.0 && vertical != 0.0 && offset.abs() <= h * vertical.abs() {
        let point = origin - axis * (offset / vertical);
        if face.contains_projection(point) {
            let normal = if offset == 0.0 {
                opposing
            } else {
                face.normal * offset.signum()
            };
            return Ok(hit(
                0.0,
                point,
                normal,
                radius + h * vertical.abs() - offset.abs(),
            ));
        }
    }
    let mut t = 0.0;
    // Расстояние до опорной плоскости выпуклой суммы даёт нижнюю
    // границу хода до контакта. Не дискретизируем путь по длине.
    for _ in 0..40 {
        let center = origin + dir * t;
        let pair = face.closest(center, axis, h);
        let separation = pair.delta.length();
        let gap = separation - radius;
        let normal = if separation > 1.0e-12 {
            pair.delta / separation
        } else if face.normal.dot(center - a) != 0.0 {
            face.normal * face.normal.dot(center - a).signum()
        } else {
            opposing
        };
        // Координата старта и сумма полуразмеров округлены до f32.
        // Этот допуск не расширяет остальную траекторию или её конец.
        let tolerance = if t == 0.0 {
            f64::from(f32::EPSILON) * (h + radius)
        } else {
            1.0e-12 * radius
        };
        if gap <= tolerance {
            let depth = if t == 0.0 && gap < -tolerance {
                -gap
            } else {
                0.0
            };
            return Ok(hit(t, pair.point, normal, depth));
        }
        let closing = -dir.dot(normal);
        if closing <= 0.0 || t == max {
            return Ok(None);
        }
        t = (t + gap / closing).min(max);
    }
    Err(QueryError::InvalidContact)
}
