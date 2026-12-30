#![doc = include_str!("contours/README.md")]

mod error;
mod geometry;

pub use error::{ContourError, ContourProblem};

use crate::{
    BoundTiledMap2d, ImportedTiledMap, ImportedTiledObject2d, ImportedTiledObjectLayer2d,
    MAX_POLYGON_POINTS, MAX_POLYLINE_POINTS, MAX_TILED_LAYER_OBJECTS, TiledObjectShape2d, bounds,
};

/// Жёсткий предел вершин на один запрос.
pub const MAX_VERTICES: usize = 65_536;
/// Жёсткий предел суммарного числа треугольников и отрезков открытых ломаных.
pub const MAX_PARTS: usize = 32_768;

/// Бюджет одного объектного слоя. Большие значения ограничиваются сверху.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContourLimits {
    /// Количество объектов, не более [`MAX_TILED_LAYER_OBJECTS`].
    pub max_objects: usize,
    /// Сумма вершин, не более [`MAX_VERTICES`]. Прямоугольник даёт четыре.
    pub max_vertices: usize,
    /// Сумма треугольников и открытых отрезков, не более [`MAX_PARTS`].
    pub max_parts: usize,
}

impl Default for ContourLimits {
    fn default() -> Self {
        Self {
            max_objects: 4096,
            max_vertices: MAX_VERTICES,
            max_parts: MAX_PARTS,
        }
    }
}

/// Исходная геометрия объекта.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContourKind {
    /// Прямоугольник без поворота.
    Rectangle,
    /// Простой замкнутый многоугольник без отверстий.
    Polygon,
    /// Открытая последовательность отрезков.
    Polyline,
}

type Point = [f32; 2];

/// Проверенная геометрия одного объекта в системе координат всей карты.
#[derive(Clone, Debug, PartialEq)]
pub struct Contour2d {
    layer: usize,
    object: usize,
    kind: ContourKind,
    vertices: Vec<Point>,
    triangles: Vec<[u32; 3]>,
}

impl Contour2d {
    /// Индекс в `object_layers()` карты, из которой получен контур.
    #[must_use]
    pub fn layer_index(&self) -> usize {
        self.layer
    }

    /// Индекс в `objects()` выбранного слоя текущего окна.
    #[must_use]
    pub fn object_index(&self) -> usize {
        self.object
    }

    /// Вид исходного объекта.
    #[must_use]
    pub fn kind(&self) -> ContourKind {
        self.kind
    }

    /// Вершины в мировых единицах. Начальная вершина в конце не дублируется.
    #[must_use]
    pub fn vertices(&self) -> &[[f32; 2]] {
        &self.vertices
    }

    /// Граничные отрезки без внутренних диагоналей. Ломаная не замыкается.
    pub fn segments(&self) -> impl ExactSizeIterator<Item = [[f32; 2]; 2]> + '_ {
        let n = self.vertices.len();
        let count = n - usize::from(self.kind == ContourKind::Polyline);
        (0..count).map(move |i| [self.vertices[i], self.vertices[(i + 1) % n]])
    }

    /// Индексы треугольников в [`Self::vertices`]. Для ломаной срез пуст.
    #[must_use]
    pub fn triangle_indices(&self) -> &[[u32; 3]] {
        &self.triangles
    }

    /// Выпуклые части в мировых координатах с единым направлением обхода.
    pub fn triangles(&self) -> impl ExactSizeIterator<Item = [[f32; 2]; 3]> + '_ {
        self.triangles
            .iter()
            .map(|face| face.map(|i| self.vertices[i as usize]))
    }

    /// Площадь в квадратных мировых единицах. У открытой ломаной равна нулю.
    #[must_use]
    pub fn area(&self) -> f64 {
        self.triangles()
            .map(|[a, b, c]| geometry::cross(a, b, c))
            .sum::<f64>()
            * 0.5
    }
}

impl ImportedTiledMap {
    /// Читает контуры выбранного слоя до привязки текстур. Размер тайла задан
    /// в мировых единицах по каждой оси. Начало окна учитывается автоматически.
    ///
    /// # Errors
    /// Возвращает [`ContourError`] при ошибке выбора, масштаба, геометрии или бюджета.
    pub fn physics_contours(
        &self,
        layer: &str,
        world_tile_size: [f32; 2],
    ) -> Result<Vec<Contour2d>, ContourError> {
        self.physics_contours_with_limits(layer, world_tile_size, ContourLimits::default())
    }

    /// Как [`Self::physics_contours`], с явными бюджетами на слой.
    ///
    /// # Errors
    /// Возвращает [`ContourError`] без частичного результата.
    pub fn physics_contours_with_limits(
        &self,
        layer: &str,
        world_tile_size: [f32; 2],
        limits: ContourLimits,
    ) -> Result<Vec<Contour2d>, ContourError> {
        extract(
            self.object_layers(),
            layer,
            self.tile_origin(),
            self.tile_pixel_size(),
            world_tile_size,
            limits,
        )
    }
}

impl BoundTiledMap2d {
    /// Читает контуры в масштабе привязанной карты с учётом начала окна.
    ///
    /// # Errors
    /// Возвращает [`ContourError`] при ошибке выбора, масштаба, геометрии или бюджета.
    pub fn physics_contours(&self, layer: &str) -> Result<Vec<Contour2d>, ContourError> {
        self.physics_contours_with_limits(layer, ContourLimits::default())
    }

    /// Как [`Self::physics_contours`], с явными бюджетами на слой.
    ///
    /// # Errors
    /// Возвращает [`ContourError`] без частичного результата.
    pub fn physics_contours_with_limits(
        &self,
        layer: &str,
        limits: ContourLimits,
    ) -> Result<Vec<Contour2d>, ContourError> {
        extract(
            self.object_layers(),
            layer,
            self.tile_origin(),
            self.tile_pixel_size(),
            self.world_tile_size(),
            limits,
        )
    }
}

fn limit(resource: &'static str, actual: usize, limit: usize) -> Result<(), ContourError> {
    if actual > limit {
        return Err(ContourError::Limit {
            resource,
            actual,
            limit,
        });
    }
    Ok(())
}

fn select<'a>(
    layers: &'a [ImportedTiledObjectLayer2d],
    name: &str,
) -> Result<(usize, &'a [ImportedTiledObject2d]), ContourError> {
    if name.len() > 256 || name.trim().is_empty() || name.chars().any(char::is_control) {
        return Err(ContourError::InvalidName);
    }
    limit("object layers", layers.len(), bounds::MAX_LAYERS)?;
    let mut found = layers
        .iter()
        .enumerate()
        .filter(|(_, layer)| layer.name().eq_ignore_ascii_case(name));
    let (index, layer) = found
        .next()
        .ok_or_else(|| ContourError::MissingLayer(name.to_owned()))?;
    if let Some((other, _)) = found.next() {
        return Err(ContourError::DuplicateLayer([index, other]));
    }
    if !matches!(layer.parallax(), [1.0, 1.0]) {
        return Err(ContourError::Parallax(index));
    }
    Ok((index, layer.objects()))
}

fn outline<'a>(
    object: &'a ImportedTiledObject2d,
    corners: &'a mut [Point; 4],
) -> Result<(ContourKind, &'a [Point]), ContourProblem> {
    use TiledObjectShape2d as Shape;
    let (kind, points, min, max) = match object.shape() {
        Shape::Rect => {
            let size = object.size_px();
            if let Some(axis) = size.iter().position(|v| !v.is_finite() || *v <= 0.) {
                return Err(ContourProblem::RectangleSize(axis));
            }
            *corners = [[0.; 2], [size[0], 0.], size, [0., size[1]]];
            return Ok((ContourKind::Rectangle, corners));
        }
        Shape::Polygon { points_px } => (ContourKind::Polygon, points_px, 3, MAX_POLYGON_POINTS),
        Shape::Polyline { points_px } => (ContourKind::Polyline, points_px, 2, MAX_POLYLINE_POINTS),
        Shape::Ellipse => return Err(ContourProblem::Unsupported("ellipse")),
        Shape::Point => return Err(ContourProblem::Unsupported("point")),
        Shape::Tile { .. } => return Err(ContourProblem::Unsupported("tile")),
    };
    if !(min..=max).contains(&points.len()) {
        return Err(ContourProblem::VertexCount {
            actual: points.len(),
            min,
            max,
        });
    }
    Ok((kind, points))
}

fn extract(
    layers: &[ImportedTiledObjectLayer2d],
    name: &str,
    origin: [i32; 2],
    pixels: [u32; 2],
    world: Point,
    limits: ContourLimits,
) -> Result<Vec<Contour2d>, ContourError> {
    let (layer, objects) = select(layers, name)?;
    let space = geometry::Space::new(origin, pixels, world)?;
    limit(
        "objects",
        objects.len(),
        limits.max_objects.min(MAX_TILED_LAYER_OBJECTS),
    )?;
    let at = |object, problem| ContourError::Object {
        layer,
        object,
        problem,
    };
    let mut corners = [[0.; 2]; 4];
    let (mut vertices, mut parts) = (0, 0);
    // До выделения выходных буферов ограничены и число объектов, и длина пути.
    for (index, object) in objects.iter().enumerate() {
        let (kind, points) = outline(object, &mut corners).map_err(|e| at(index, e))?;
        vertices += points.len();
        parts += points.len() - if kind == ContourKind::Polyline { 1 } else { 2 };
    }
    limit("vertices", vertices, limits.max_vertices.min(MAX_VERTICES))?;
    limit("parts", parts, limits.max_parts.min(MAX_PARTS))?;

    let mut result = Vec::with_capacity(objects.len());
    for (index, object) in objects.iter().enumerate() {
        let (kind, points) = outline(object, &mut corners).map_err(|e| at(index, e))?;
        let (vertices, triangles) = space
            .convert(object.position_px(), points, kind != ContourKind::Polyline)
            .map_err(|e| at(index, e))?;
        result.push(Contour2d {
            layer,
            object: index,
            kind,
            vertices,
            triangles,
        });
    }
    Ok(result)
}
