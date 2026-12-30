use std::{error::Error, fmt};

/// Причина отказа для конкретного объекта. Индексы идут от нуля в порядке
/// исходного контура, до нормализации обхода. Номер ребра равен номеру его начала.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContourProblem {
    /// Фигура не задаёт прямоугольник, полигон или ломаную.
    Unsupported(&'static str),
    /// Размер прямоугольника по указанной оси не положителен или не конечен.
    RectangleSize(usize),
    /// Число вершин вне допустимого диапазона.
    VertexCount {
        /// Получено вершин.
        actual: usize,
        /// Минимум для этой фигуры.
        min: usize,
        /// Максимум для этой фигуры.
        max: usize,
    },
    /// Нечисловая координата или переполнение при переходе в мир.
    Coordinate {
        /// Индекс вершины.
        vertex: usize,
        /// Ось X или Y.
        axis: usize,
    },
    /// Соседние вершины совпадают в исходных данных.
    ZeroEdge(usize),
    /// Ребро схлопнулось при округлении координат мира до `f32`.
    CollapsedEdge(usize),
    /// Квадрат длины ребра в координатах мира обнулился или переполнился.
    EdgeRange(usize),
    /// Номер выходного треугольника, потерявшего площадь или диагональ в f32.
    TriangleRange(usize),
    /// В указанной вершине контур идёт назад по предыдущему ребру.
    Backtrack(usize),
    /// Несмежные рёбра пересекаются или касаются.
    Intersection([usize; 2]),
    /// Замкнутая фигура не имеет площади.
    ZeroArea,
    /// Преобразование в координаты мира изменило направление поворота.
    LostTurn(usize),
    /// Не удалось получить проверенное разбиение без вырожденных треугольников.
    Triangulation,
}

impl fmt::Display for ContourProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(kind) => write!(f, "unsupported contour shape {kind}"),
            Self::RectangleSize(axis) => write!(f, "invalid rectangle size on axis {axis}"),
            Self::VertexCount { actual, min, max } => {
                write!(f, "expected {min}..={max} vertices, got {actual}")
            }
            Self::Coordinate { vertex, axis } => {
                write!(
                    f,
                    "unrepresentable coordinate at vertex {vertex}, axis {axis}"
                )
            }
            Self::ZeroEdge(edge) => write!(f, "zero-length edge {edge}"),
            Self::CollapsedEdge(edge) => write!(f, "edge {edge} collapsed in world coordinates"),
            Self::EdgeRange(edge) => {
                write!(f, "squared length of edge {edge} is outside f32 range")
            }
            Self::TriangleRange(index) => {
                write!(f, "triangle {index} has an invalid f32 area or diagonal")
            }
            Self::Backtrack(vertex) => write!(f, "overlapping edges at vertex {vertex}"),
            Self::Intersection([a, b]) => write!(f, "edges {a} and {b} intersect or touch"),
            Self::ZeroArea => f.write_str("polygon has zero area"),
            Self::LostTurn(vertex) => {
                write!(f, "lost turn at vertex {vertex} in world coordinates")
            }
            Self::Triangulation => f.write_str("cannot triangulate contour while preserving area"),
        }
    }
}

impl Error for ContourProblem {}

/// Ошибка извлечения контуров. Частичный набор не выдаётся.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ContourError {
    /// Пустое имя, управляющий символ или более 256 байт UTF-8.
    InvalidName,
    /// Нет объектного слоя с таким именем.
    MissingLayer(String),
    /// Индексы первых двух совпадений среди объектных слоёв.
    DuplicateLayer([usize; 2]),
    /// Слой с параллаксом нельзя поместить в неподвижную систему координат.
    Parallax(usize),
    /// Размер тайла на этой оси не положителен или не конечен.
    InvalidScale(usize),
    /// Превышен бюджет обработки.
    Limit {
        /// Название ресурса.
        resource: &'static str,
        /// Накопленное количество.
        actual: usize,
        /// Действующий предел.
        limit: usize,
    },
    /// Индексы внутри текущей карты или окна и точная причина отказа.
    Object {
        /// Индекс в `object_layers()`.
        layer: usize,
        /// Индекс в `objects()`.
        object: usize,
        /// Причина отказа.
        problem: ContourProblem,
    },
}

impl fmt::Display for ContourError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => f.write_str("expected a nonblank object layer name without control characters (up to 256 bytes)"),
            Self::MissingLayer(name) => write!(f, "missing object layer {name:?}"),
            Self::DuplicateLayer([a, b]) => write!(f, "ambiguous object layer at indices {a} and {b}"),
            Self::Parallax(layer) => write!(f, "object layer {layer} requires unit parallax"),
            Self::InvalidScale(axis) => write!(f, "invalid tile size on axis {axis}"),
            Self::Limit { resource, actual, limit } => write!(f, "contour {resource} {actual} exceeds limit {limit}"),
            Self::Object { layer, object, problem } => write!(f, "object layer {layer}, object {object}: {problem}"),
        }
    }
}

impl Error for ContourError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Object { problem, .. } => Some(problem),
            _ => None,
        }
    }
}
