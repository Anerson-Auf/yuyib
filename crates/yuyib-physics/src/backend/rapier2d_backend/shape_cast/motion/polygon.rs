//! Устойчивый запрос Rapier для длинных рёбер выпуклой стены.

use rapier2d::parry::{
    query::{ShapeCastOptions, cast_shapes},
    shape::{ConvexPolygon, HalfSpace, Shape},
};
use rapier2d::prelude::{Pose, Vector};

use super::super::{BodyId2d, ShapeCastError2d, Sweep};

pub(in super::super) enum PolygonCast {
    Clear,
    Face {
        distance: f32,
        point: Vector,
        normal: Vector,
    },
    CheckShape,
}

impl Sweep {
    pub(in super::super) fn cast_polygon(
        &self,
        probe: &dyn Shape,
        polygon: &ConvexPolygon,
        pose: &Pose,
        body: BodyId2d,
    ) -> Result<PolygonCast, ShapeCastError2d> {
        let origin = self.ray.origin.as_dvec2() - pose.translation.as_dvec2();
        let dir = self.ray.dir.as_dvec2();
        let radius = f64::from(self.extent.x);
        let half = probe
            .as_capsule()
            .map_or(0.0, |c| f64::from(c.half_height()));
        let points = polygon.points();
        let vertex = |p: Vector| (pose.rotation * p).as_dvec2() - origin;
        let mut a = vertex(points[points.len() - 1]);
        let mut result = PolygonCast::CheckShape;
        for &p in points {
            let b = vertex(p);

            // На пологом входе общий GJK может пропустить длинную грань.
            // Если до контакта фигура вне опорной полуплоскости, первый удар
            // о конечное ребро совпадает с ударом об эту полуплоскость.
            let edge = b - a;
            let n = -edge.perp().normalize();
            let height = -a.dot(n);
            let gap = height - (radius + half * n.y.abs());
            if gap >= 0.0 {
                let approach = -dir.dot(n);
                if approach <= 0.0 || gap > approach * f64::from(self.distance) {
                    return Ok(PolygonCast::Clear);
                }
                let normal = n.as_vec2();
                let center = n * height;
                if let Some(hit) = cast_shapes(
                    &Pose::IDENTITY,
                    Vector::ZERO,
                    &HalfSpace::new(normal),
                    &Pose::from_translation(center.as_vec2()),
                    self.ray.dir,
                    probe,
                    ShapeCastOptions::with_max_time_of_impact(self.distance),
                )
                .map_err(|_| ShapeCastError2d::Unsupported(body))?
                {
                    let point = hit.witness1.as_dvec2() - center;
                    if (0.0..=edge.length_squared()).contains(&(point - a).dot(edge)) {
                        result = PolygonCast::Face {
                            distance: hit.time_of_impact,
                            point: (point + origin).as_vec2(),
                            normal,
                        };
                    }
                }
            }
            a = b;
        }
        Ok(result)
    }
}
