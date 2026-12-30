//! Запросы к пространственному индексу в той же проекции, что и у шейдера.

use super::{
    CELL, Camera2d, Lighting2d, LightingBudget2d, LightingError2d, MAX_CELLS, PointLight2d,
    RenderViewport, ShadowRect2d, check, covered_cells,
};

/// Область возможных препятствий для одного видимого источника.
/// Включает путь от источника за краем кадра до освещаемого участка.
#[derive(Clone, Copy, Debug)]
pub struct ShadowQuery2d {
    light: PointLight2d,
    clip_min: [f64; 2],
    clip_max: [f64; 2],
}

impl ShadowQuery2d {
    /// Замкнутые границы в мировых координатах для поиска по индексу.
    #[must_use]
    pub fn bounds(self) -> ([f64; 2], [f64; 2]) {
        let world = |i: usize, delta: f64| {
            f64::from(self.light.position[i]) + delta * f64::from(self.light.radius)
        };
        (
            std::array::from_fn(|i| world(i, self.clip_min[i].min(0.0))),
            std::array::from_fn(|i| world(i, self.clip_max[i].max(0.0))),
        )
    }

    /// Проверяет пересечение с областью запроса и радиусом света.
    #[must_use]
    pub fn intersects(self, wall: ShadowRect2d) -> bool {
        self.intersects_bounds(wall.origin, wall.far())
    }

    /// Проверяет замкнутые границы чанка, не округляя повторно его размер.
    #[must_use]
    pub fn intersects_bounds(self, min: [f32; 2], max: [f32; 2]) -> bool {
        if (0..2).any(|i| !min[i].is_finite() || !max[i].is_finite() || min[i] > max[i]) {
            return false;
        }
        self.light
            .relative_bounds(min, max)
            .is_some_and(|wall| self.intersects_projected(wall))
    }

    pub(super) fn intersects_projected(self, wall: [f32; 4]) -> bool {
        // На доле t пути от источника лучи занимают прямоугольник
        // [t * clip_min, t * clip_max]. Обе оси должны пересечь стену
        // при одном и том же t. Сохраняем касания краёв и сам источник.
        let (mut lo, mut hi) = (0.0_f64, 1.0_f64);
        for i in 0..2 {
            for (slope, end) in [
                (self.clip_min[i], f64::from(wall[i + 2])),
                (-self.clip_max[i], -f64::from(wall[i])),
            ] {
                if slope > 0.0 {
                    hi = hi.min(end / slope);
                } else if slope < 0.0 {
                    lo = lo.max(end / slope);
                } else if end < 0.0 {
                    return false;
                }
            }
        }
        lo <= hi
    }
}

impl Lighting2d<'_> {
    /// Возвращает области поиска стен для видимых источников в порядке входа.
    /// Учитывает абсолютный клип, чёрные источники и переданные вручную стены.
    /// Для белого фонового света или пустого клипа список пуст.
    ///
    /// # Errors
    /// Проверяет камеру, свет, стены, число объектов, размеры и площадь клипа.
    /// Итоговые расходы по парам и пикселям проверяет [`Self::prepare`] после выборки стен.
    pub fn shadow_queries(
        self,
        camera: Camera2d,
        viewport: RenderViewport,
    ) -> Result<Vec<ShadowQuery2d>, LightingError2d> {
        let Some(view) = Projection::new(camera, viewport, self)? else {
            return Ok(Vec::new());
        };
        let mut queries = Vec::new();
        for (index, &light) in self.lights.iter().enumerate() {
            if let Some(projected) = view.project(index, light, self.occluders)? {
                queries.push(projected.query(light, view.clip));
            }
        }
        Ok(queries)
    }
}

pub(super) struct Projection {
    pub(super) clip: RenderViewport,
    pub(super) columns: u32,
    pub(super) cells: usize,
    pub(super) pixels: u64,
    pub(super) work_limit: u64,
    camera: Camera2d,
    offset: [f64; 2],
}

impl Projection {
    pub(super) fn new(
        camera: Camera2d,
        viewport: RenderViewport,
        input: Lighting2d<'_>,
    ) -> Result<Option<Self>, LightingError2d> {
        camera
            .projection([viewport.width(), viewport.height()])
            .map_err(LightingError2d::Camera)?;
        input.validate()?;
        let clip = match input.clip {
            Some(rect) => match rect.intersect(viewport) {
                Some(clip) => clip,
                None => return Ok(None),
            },
            None => viewport,
        };
        if input.ambient == [1.0; 3] {
            return Ok(None);
        }
        // Слишком большой клип отклоняем ещё до обращения к индексу карт.
        let columns = clip.width().div_ceil(CELL);
        let rows = clip.height().div_ceil(CELL);
        let cells = u64::from(columns) * u64::from(rows);
        check("screen cells", cells, MAX_CELLS)?;
        let pixels = u64::from(clip.width()) * u64::from(clip.height());
        let work_limit = input
            .budget
            .max_pixel_tests
            .min(LightingBudget2d::MAX.max_pixel_tests);
        check("pixel tests", pixels, work_limit)?;
        // Смещение зависит от полного вида. Клип меняет только сетку масок.
        Ok(Some(Self {
            camera,
            clip,
            columns,
            cells: cells as usize,
            pixels,
            work_limit,
            offset: [
                f64::from(viewport.x()) + f64::from(viewport.width()) * 0.5,
                f64::from(viewport.y()) + f64::from(viewport.height()) * 0.5,
            ],
        }))
    }

    pub(super) fn project(
        &self,
        index: usize,
        light: PointLight2d,
        walls: &[ShadowRect2d],
    ) -> Result<Option<Projected>, LightingError2d> {
        let center = std::array::from_fn(|axis| {
            let delta = f64::from(light.position[axis]) - f64::from(self.camera.position[axis]);
            (delta * f64::from(self.camera.pixels_per_unit) + self.offset[axis]) as f32
        });
        let radius = light.radius * self.camera.pixels_per_unit;
        if !radius.is_normal() || !center.into_iter().all(f32::is_finite) {
            return Err(LightingError2d::InvalidLight(index));
        }
        let Some(cells) = covered_cells(center, radius, self.clip) else {
            return Ok(None);
        };
        if light.color == [0.0; 3] || walls.iter().any(|wall| wall.contains(light.position)) {
            return Ok(None);
        }
        Ok(Some(Projected {
            center,
            radius,
            cells,
        }))
    }
}

pub(super) struct Projected {
    pub(super) center: [f32; 2],
    pub(super) radius: f32,
    pub(super) cells: [u32; 4],
}

impl Projected {
    pub(super) fn query(&self, light: PointLight2d, clip: RenderViewport) -> ShadowQuery2d {
        // Шейдер проверяет отрезки от нуля до (pixel - center) / radius.
        // Округляем наружу с запасом на деление и расширение границ в relative_bounds.
        let edge = |i: usize, pixel: u32, sign: f64| {
            let delta = f64::from(pixel) - f64::from(self.center[i]);
            let reach = delta / f64::from(self.radius);
            let margin = reach.abs() * 16.0 * f64::from(f32::EPSILON);
            (reach + sign * margin).clamp(-1.0, 1.0)
        };
        ShadowQuery2d {
            light,
            clip_min: [edge(0, clip.x(), -1.0), edge(1, clip.y(), -1.0)],
            clip_max: [
                edge(0, clip.x() + clip.width(), 1.0),
                edge(1, clip.y() + clip.height(), 1.0),
            ],
        }
    }
}
