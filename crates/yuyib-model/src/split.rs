//! Ограниченное разбиение индексированных треугольников на CPU.

mod build;
mod plan;

#[cfg(test)]
mod tests;

use std::{collections::TryReserveError, error::Error, fmt, ops::Range};

use crate::{
    AttributeKind, MeshPrimitive, MeshPrimitiveRef, MeshValidationError, Model,
    ModelValidationError,
};

/// Бюджеты одного вызова. Любой предел включителен. Ноль запрещает расход.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MeshSplitLimits {
    /// Число позиций во всех исходных примитивах, включая неиспользуемые.
    pub max_source_vertices: usize,
    /// Число индексов на входе и выходе. Каждый треугольник даёт три индекса.
    pub max_indices: usize,
    /// Максимум частей из одного исходного примитива.
    pub max_parts_per_primitive: usize,
    /// Максимум локальных вершин в одной части.
    pub max_vertices_per_part: usize,
    /// Максимум индексов в одной части. Остаток от деления на три не используется.
    pub max_indices_per_part: usize,
    /// Максимум байт всех потоков вершин и индексов в одной части.
    pub max_bytes_per_part: usize,
    /// Максимум выходных примитивов, включая неизменённые.
    pub max_parts: usize,
    /// Число выходных вершин с учётом копий на границах.
    pub max_output_vertices: usize,
    /// Сумма повторных включений исходной вершины в следующие части.
    pub max_duplicate_vertices: usize,
    /// Суммарный размер выходных потоков геометрии в байтах.
    pub max_output_bytes: usize,
}

impl Default for MeshSplitLimits {
    fn default() -> Self {
        Self {
            max_source_vertices: 16 * 1024 * 1024,
            max_indices: 48 * 1024 * 1024,
            max_parts_per_primitive: 4096,
            max_vertices_per_part: 65_535,
            max_indices_per_part: 3 * 131_072,
            max_bytes_per_part: 8 * 1024 * 1024,
            max_parts: 65_536,
            max_output_vertices: 20 * 1024 * 1024,
            max_duplicate_vertices: 4 * 1024 * 1024,
            max_output_bytes: 1024 * 1024 * 1024,
        }
    }
}

/// Связь между исходным и выходным примитивом. Все номера считаются с нуля.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MeshSplitPart {
    /// Меш и примитив до вызова.
    pub source: MeshPrimitiveRef,
    /// Меш и примитив после вызова.
    pub output: MeshPrimitiveRef,
    /// Непрерывный диапазон треугольников в исходном примитиве.
    pub triangles: Range<usize>,
    /// Число локальных вершин.
    pub vertices: usize,
    /// Размер потоков вершин и индексов в байтах.
    pub bytes: usize,
    /// Вершины перенумерованы в порядке первого появления в индексах.
    pub remapped: bool,
}

/// Данные исходного примитива, которые нельзя вывести из готовых частей.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MeshSplitSource {
    /// Все исходные вершины, включая неиспользуемые.
    pub vertices: usize,
    /// Сколько разных исходных вершин осталось во всех частях вместе.
    pub retained: usize,
    /// Число последовательных частей внутри одного меша.
    pub parts: usize,
}

/// Сводка по всей модели либо по одному примитиву.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MeshSplitReport {
    parts: Vec<MeshSplitPart>,
    sources: Vec<MeshSplitSource>,
    /// Исходное число примитивов.
    pub source_primitives: usize,
    /// Исходное число вершин.
    pub source_vertices: usize,
    /// Суммарный размер исходных потоков геометрии в байтах.
    pub source_bytes: usize,
    /// Число индексов до и после разбиения.
    pub indices: usize,
    /// Сумма размеров всех выходных потоков геометрии в байтах.
    pub output_bytes: usize,
    /// Число вершин во всех частях.
    pub output_vertices: usize,
    /// Повторные копии на границах частей, посчитанные по исходным индексам.
    pub duplicate_vertices: usize,
    /// Неиспользуемые вершины, исключённые при перенумерации.
    pub removed_vertices: usize,
}

impl MeshSplitReport {
    /// По записи на исходный примитив в порядке обхода мешей.
    #[must_use]
    pub fn sources(&self) -> &[MeshSplitSource] {
        &self.sources
    }

    /// Все части в порядке обхода выходной модели.
    #[must_use]
    pub fn parts(&self) -> &[MeshSplitPart] {
        &self.parts
    }

    /// Части исходного примитива или пустой срез для неизвестного адреса.
    #[must_use]
    pub fn parts_for(&self, source: MeshPrimitiveRef) -> &[MeshSplitPart] {
        let start = self.parts.partition_point(|part| {
            (part.source.mesh, part.source.primitive) < (source.mesh, source.primitive)
        });
        let tail = &self.parts[start..];
        &tail[..tail.partition_point(|part| part.source == source)]
    }

    /// Исходный адрес и диапазон для выходного примитива.
    #[must_use]
    pub fn part(&self, output: MeshPrimitiveRef) -> Option<&MeshSplitPart> {
        self.parts
            .binary_search_by_key(&(output.mesh, output.primitive), |part| {
                (part.output.mesh, part.output.primitive)
            })
            .ok()
            .map(|index| &self.parts[index])
    }
}

/// Причина отказа до изменения модели.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MeshSplitError {
    /// Нарушены ссылки модели на материалы или текстуры, либо модель пуста.
    InvalidModel(ModelValidationError),
    /// В указанном меше нет примитивов.
    EmptyMesh(usize),
    /// Карта исходных примитивов не соответствует готовой геометрии.
    InvalidLayout {
        /// Номер записи в плоском списке исходных примитивов.
        source_index: usize,
    },
    /// Неверные индексы или длины потоков.
    InvalidPrimitive {
        /// Адрес до разбиения.
        primitive: MeshPrimitiveRef,
        /// Нарушенное условие.
        error: MeshValidationError,
    },
    /// Поток содержит бесконечность или NaN.
    NonFinite {
        /// Адрес до разбиения.
        primitive: MeshPrimitiveRef,
        /// Для позиции возвращается `None`.
        attribute: Option<AttributeKind>,
        /// Номер вершины в потоке.
        vertex: usize,
    },
    /// Треугольник не помещается даже в пустую часть.
    TriangleTooLarge {
        /// Адрес до разбиения.
        primitive: MeshPrimitiveRef,
        /// Номер треугольника, начиная с нуля.
        triangle: usize,
        /// Число различных индексов треугольника.
        vertices: usize,
        /// Размер его геометрии вместе с тремя индексами.
        bytes: usize,
    },
    /// Для продолжения потребовалось бы превысить бюджет.
    LimitExceeded {
        /// Первый примитив, для которого превышен предел.
        primitive: MeshPrimitiveRef,
        /// Имя поля в [`MeshSplitLimits`].
        resource: &'static str,
        /// Требуемое количество на момент отказа.
        required: usize,
        /// Заданный предел.
        limit: usize,
    },
    /// Размер не представим в `usize` или локальный индекс не помещается в `u32`.
    SizeOverflow,
    /// Не удалось зарезервировать память.
    Allocation,
}

impl fmt::Display for MeshSplitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidModel(error) => error.fmt(f),
            Self::EmptyMesh(mesh) => write!(f, "empty mesh {mesh}"),
            Self::InvalidLayout { source_index } => {
                write!(f, "invalid split layout at source {source_index}")
            }
            Self::InvalidPrimitive { primitive, error } => write!(f, "{primitive:?} {error}"),
            Self::NonFinite {
                primitive,
                attribute,
                vertex,
            } => {
                let name = attribute.map_or_else(|| "positions".into(), |kind| kind.to_string());
                write!(f, "{primitive:?} non-finite {name} at vertex {vertex}")
            }
            Self::TriangleTooLarge {
                primitive,
                triangle,
                vertices,
                bytes,
            } => write!(
                f,
                "{primitive:?} triangle {triangle} requires {vertices} vertices, 3 indices and {bytes} bytes"
            ),
            Self::LimitExceeded {
                primitive,
                resource,
                required,
                limit,
            } => {
                write!(
                    f,
                    "{primitive:?} {resource} requires {required}, limit {limit}"
                )
            }
            Self::SizeOverflow => f.write_str("mesh split size overflow"),
            Self::Allocation => f.write_str("cannot allocate mesh split buffers"),
        }
    }
}

impl Error for MeshSplitError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::InvalidModel(error) => Some(error),
            Self::InvalidPrimitive { error, .. } => Some(error),
            _ => None,
        }
    }
}

impl From<TryReserveError> for MeshSplitError {
    fn from(_: TryReserveError) -> Self {
        Self::Allocation
    }
}

fn reserved<T>(count: usize) -> Result<Vec<T>, MeshSplitError> {
    let mut buffer = Vec::new();
    buffer.try_reserve_exact(count)?;
    Ok(buffer)
}

impl MeshPrimitive {
    /// Возвращает независимые части и карту треугольников. Исходный адрес в
    /// отчёте равен `(0, 0)`. Примитив в пределах лимитов копируется как есть.
    ///
    /// ```
    /// use yuyib_model::{MeshPrimitive, MeshSplitLimits};
    ///
    /// let input = MeshPrimitive::cube(1.0)?;
    /// let limits = MeshSplitLimits { max_indices_per_part: 6, ..Default::default() };
    /// let (faces, report) = input.split_triangles(limits)?;
    /// assert_eq!(faces.len(), 6);
    /// assert_eq!(report.parts()[1].triangles, 2..4);
    /// assert_eq!(report.duplicate_vertices, 0);
    /// # Ok::<(), Box<dyn std::error::Error>>(())
    /// ```
    ///
    /// # Errors
    ///
    /// [`MeshSplitError`] при неверных данных, нехватке памяти или превышении лимита.
    pub fn split_triangles(
        &self,
        limits: MeshSplitLimits,
    ) -> Result<(Vec<Self>, MeshSplitReport), MeshSplitError> {
        let report = plan::primitive(self, limits)?;
        let parts = build::primitive(self, &report)?;
        Ok((parts, report))
    }
}

impl Model {
    #[doc = include_str!("split/guide.md")]
    pub fn split_static_primitives(
        &mut self,
        limits: MeshSplitLimits,
    ) -> Result<MeshSplitReport, MeshSplitError> {
        let report = plan::model(self, limits)?;
        build::apply(self, &report)?;
        Ok(report)
    }
}
