//! Восстановление отчёта без повторного разбиения или копирования вершин.

use super::{
    MeshPrimitive, MeshPrimitiveRef, MeshSplitError, MeshSplitLimits, MeshSplitPart,
    MeshSplitReport, MeshSplitSource, Model, Plan, check, stream_bytes, sum, validated_stride,
};

impl MeshSplitReport {
    /// Восстанавливает диапазоны треугольников и проверяет готовые части в модели.
    ///
    /// Передайте записи [`Self::sources`] из той же сборки. Порядок обхода
    /// мешей и исходных примитивов сохраняется. Более строгий лимит отклоняет
    /// часть целиком. Метод не перепаковывает потоки и не меняет модель.
    /// Число различных исходных индексов на стыках известно только сборщику.
    ///
    /// # Errors
    ///
    /// [`MeshSplitError`] при несовпадении карты, нарушении лимита или
    /// некорректной геометрии.
    pub fn from_cooked_layout(
        model: &Model,
        sources: &[MeshSplitSource],
        limits: MeshSplitLimits,
    ) -> Result<Self, MeshSplitError> {
        model.validate().map_err(MeshSplitError::InvalidModel)?;
        let mut plan = Plan::new(limits);
        for (mesh, input) in model.meshes.iter().enumerate() {
            if input.primitives.is_empty() {
                return Err(MeshSplitError::EmptyMesh(mesh));
            }
            let mut first = 0;
            let mut primitive = 0;
            while first < input.primitives.len() {
                let source = MeshPrimitiveRef::new(mesh, primitive);
                let source_index = plan.report.sources.len();
                let invalid = MeshSplitError::InvalidLayout { source_index };
                let Some(&entry) = sources.get(source_index) else {
                    return Err(invalid);
                };
                if entry.parts == 0 || entry.retained == 0 || entry.retained > entry.vertices {
                    return Err(invalid);
                }
                plan.check_part(source, entry.parts)?;
                let end = sum(first, entry.parts)?;
                let parts = input.primitives.get(first..end).ok_or(invalid)?;
                plan.restore(source, first, parts, entry)?;
                primitive += 1;
                first = end;
            }
        }
        if plan.report.sources.len() != sources.len() {
            return Err(MeshSplitError::InvalidLayout {
                source_index: plan.report.sources.len(),
            });
        }
        Ok(plan.report)
    }
}

impl Plan {
    fn restore(
        &mut self,
        source: MeshPrimitiveRef,
        first: usize,
        parts: &[MeshPrimitive],
        entry: MeshSplitSource,
    ) -> Result<(), MeshSplitError> {
        let limits = self.limits;
        let invalid = || MeshSplitError::InvalidLayout {
            source_index: self.report.sources.len(),
        };
        let mut indices = 0;
        let mut emitted = 0;
        for part in parts {
            if part.positions.len() > entry.retained || !same_streams(&parts[0], part) {
                return Err(invalid());
            }
            indices = sum(indices, part.indices.len())?;
            emitted = sum(emitted, part.positions.len())?;
        }
        let duplicates = emitted.checked_sub(entry.retained).ok_or_else(invalid)?;
        self.add_source(source, entry.vertices, indices)?;
        let remapped = entry.parts > 1 || entry.vertices != entry.retained;
        let mut start = 0;
        for (offset, part) in parts.iter().enumerate() {
            self.check_part(source, offset + 1)?;
            let vertices = part.positions.len();
            check(
                source,
                "max_vertices_per_part",
                vertices,
                limits.max_vertices_per_part,
            )?;
            check(
                source,
                "max_indices_per_part",
                part.indices.len(),
                limits.max_indices_per_part,
            )?;
            part.validate()
                .map_err(|error| MeshSplitError::InvalidPrimitive {
                    primitive: source,
                    error,
                })?;
            let stride = validated_stride(source, part)?;
            if offset == 0 {
                let original = stream_bytes(entry.vertices, stride, indices)?;
                self.report.source_bytes = sum(self.report.source_bytes, original)?;
            }
            let bytes = stream_bytes(vertices, stride, part.indices.len())?;
            check(
                source,
                "max_bytes_per_part",
                bytes,
                limits.max_bytes_per_part,
            )?;
            if remapped && !compact_indices(part) {
                return Err(MeshSplitError::InvalidLayout {
                    source_index: self.report.sources.len(),
                });
            }
            let end = start + part.indices.len() / 3;
            self.record(
                MeshSplitPart {
                    source,
                    output: MeshPrimitiveRef::new(source.mesh, first + offset),
                    triangles: start..end,
                    vertices,
                    bytes,
                    remapped,
                },
                if offset == 0 { duplicates } else { 0 },
            )?;
            start = end;
        }
        self.report.removed_vertices += entry.vertices - entry.retained;
        self.keep_layout(entry)
    }
}

fn same_streams(a: &MeshPrimitive, b: &MeshPrimitive) -> bool {
    a.material == b.material
        && a.normals.is_some() == b.normals.is_some()
        && a.tangents.is_some() == b.tangents.is_some()
        && a.texture_blend_weights.is_some() == b.texture_blend_weights.is_some()
        && a.tex_coords
            .iter()
            .zip(&b.tex_coords)
            .all(|(a, b)| a.is_some() == b.is_some())
}

// В локальных индексах каждое новое значение идёт сразу после предыдущего.
fn compact_indices(part: &MeshPrimitive) -> bool {
    let mut next = 0;
    for &index in &part.indices {
        if index as usize > next {
            return false;
        }
        next += usize::from(index as usize == next);
    }
    next == part.positions.len()
}
