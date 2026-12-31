mod layout;

use super::{
    MeshSplitError, MeshSplitLimits, MeshSplitPart, MeshSplitReport, MeshSplitSource, reserved,
};
use crate::{AttributeKind, MeshPrimitive, MeshPrimitiveRef, Model, Vec2, Vec3, Vec4};

pub(super) fn model(
    model: &Model,
    limits: MeshSplitLimits,
) -> Result<MeshSplitReport, MeshSplitError> {
    model.validate().map_err(MeshSplitError::InvalidModel)?;
    let mut plan = Plan::new(limits);
    for (mesh, input) in model.meshes.iter().enumerate() {
        if input.primitives.is_empty() {
            return Err(MeshSplitError::EmptyMesh(mesh));
        }
        let start = plan.report.parts.len();
        for (index, primitive) in input.primitives.iter().enumerate() {
            plan.add(MeshPrimitiveRef::new(mesh, index), primitive, start)?;
        }
    }
    Ok(plan.report)
}

pub(super) fn primitive(
    primitive: &MeshPrimitive,
    limits: MeshSplitLimits,
) -> Result<MeshSplitReport, MeshSplitError> {
    let mut plan = Plan::new(limits);
    plan.add(MeshPrimitiveRef::mesh(0), primitive, 0)?;
    Ok(plan.report)
}

struct Plan {
    limits: MeshSplitLimits,
    report: MeshSplitReport,
}

fn check(
    primitive: MeshPrimitiveRef,
    resource: &'static str,
    required: usize,
    limit: usize,
) -> Result<(), MeshSplitError> {
    if required > limit {
        return Err(MeshSplitError::LimitExceeded {
            primitive,
            resource,
            required,
            limit,
        });
    }
    Ok(())
}

fn sum(a: usize, b: usize) -> Result<usize, MeshSplitError> {
    a.checked_add(b).ok_or(MeshSplitError::SizeOverflow)
}

fn stream_bytes(vertices: usize, stride: usize, indices: usize) -> Result<usize, MeshSplitError> {
    let attributes = vertices
        .checked_mul(stride)
        .ok_or(MeshSplitError::SizeOverflow)?;
    sum(
        attributes,
        indices
            .checked_mul(size_of::<u32>())
            .ok_or(MeshSplitError::SizeOverflow)?,
    )
}

impl MeshSplitLimits {
    fn fits(self, vertices: usize, indices: usize, bytes: usize) -> bool {
        vertices <= self.max_vertices_per_part
            && indices <= self.max_indices_per_part
            && bytes <= self.max_bytes_per_part
    }
}

impl Plan {
    fn new(limits: MeshSplitLimits) -> Self {
        Self {
            limits,
            report: MeshSplitReport::default(),
        }
    }

    fn add(
        &mut self,
        source: MeshPrimitiveRef,
        primitive: &MeshPrimitive,
        mesh_start: usize,
    ) -> Result<(), MeshSplitError> {
        let vertices = primitive.positions.len();
        let indices = primitive.indices.len();
        self.add_source(source, vertices, indices)?;
        let start = self.report.parts.len();
        let removed = self.report.removed_vertices;
        self.prepare(source, primitive, mesh_start)?;
        self.keep_layout(MeshSplitSource {
            vertices,
            retained: vertices - (self.report.removed_vertices - removed),
            parts: self.report.parts.len() - start,
        })
    }

    fn keep_layout(&mut self, layout: MeshSplitSource) -> Result<(), MeshSplitError> {
        self.report.sources.try_reserve(1)?;
        self.report.sources.push(layout);
        Ok(())
    }

    fn add_source(
        &mut self,
        source: MeshPrimitiveRef,
        vertices: usize,
        indices: usize,
    ) -> Result<(), MeshSplitError> {
        let limits = self.limits;
        let report = &mut self.report;
        report.source_primitives = sum(report.source_primitives, 1)?;
        report.source_vertices = sum(report.source_vertices, vertices)?;
        report.indices = sum(report.indices, indices)?;
        check(
            source,
            "max_source_vertices",
            report.source_vertices,
            limits.max_source_vertices,
        )?;
        check(source, "max_indices", report.indices, limits.max_indices)?;
        self.check_part(source, 1)
    }

    fn prepare(
        &mut self,
        source: MeshPrimitiveRef,
        primitive: &MeshPrimitive,
        mesh_start: usize,
    ) -> Result<(), MeshSplitError> {
        let vertices = primitive.positions.len();
        let indices = primitive.indices.len();
        // Serde может создать примитив в обход проверок конструктора.
        primitive
            .validate()
            .map_err(|error| MeshSplitError::InvalidPrimitive {
                primitive: source,
                error,
            })?;
        let stride = validated_stride(source, primitive)?;
        let bytes = stream_bytes(vertices, stride, indices)?;
        self.report.source_bytes = sum(self.report.source_bytes, bytes)?;
        let output = MeshPrimitiveRef::new(source.mesh, self.report.parts.len() - mesh_start);
        if self.limits.fits(vertices, indices, bytes) {
            return self.record(
                MeshSplitPart {
                    source,
                    output,
                    triangles: 0..indices / 3,
                    vertices,
                    bytes,
                    remapped: false,
                },
                0,
            );
        }

        self.partition(source, output, primitive, stride)
    }

    fn check_part(&self, source: MeshPrimitiveRef, number: usize) -> Result<(), MeshSplitError> {
        check(
            source,
            "max_parts",
            sum(self.report.parts.len(), 1)?,
            self.limits.max_parts,
        )?;
        check(
            source,
            "max_parts_per_primitive",
            number,
            self.limits.max_parts_per_primitive,
        )
    }

    fn partition(
        &mut self,
        source: MeshPrimitiveRef,
        output: MeshPrimitiveRef,
        primitive: &MeshPrimitive,
        stride: usize,
    ) -> Result<(), MeshSplitError> {
        let first = self.report.parts.len();
        let vertices = primitive.positions.len();
        // Два бита на исходную вершину. До проверки бюджета всей модели
        // храним только эти метки и по одной записи на часть.
        let mut marks = reserved(vertices.div_ceil(64))?;
        marks.resize(vertices.div_ceil(64), Marks::default());
        let triangles = primitive.indices.as_chunks::<3>().0;
        let mut start = 0;
        let mut used = 0;
        while start < triangles.len() {
            let count = self.report.parts.len() - first;
            if count > 0 {
                self.check_part(source, count + 1)?;
            }
            let mut end = start;
            let mut local = 0;
            let mut duplicates = 0;
            for &triangle in &triangles[start..] {
                let next = local + additional(&marks, triangle);
                let next_indices = (end - start + 1) * 3;
                let next_bytes = stream_bytes(next, stride, next_indices)?;
                if !self.limits.fits(next, next_indices, next_bytes) {
                    if start == end {
                        return Err(MeshSplitError::TriangleTooLarge {
                            primitive: source,
                            triangle: start,
                            vertices: next,
                            bytes: next_bytes,
                        });
                    }
                    break;
                }
                for index in triangle {
                    let mark = &mut marks[index as usize / 64];
                    let bit = 1_u64 << (index % 64);
                    duplicates += usize::from(mark.part & bit == 0 && mark.used & bit != 0);
                    mark.part |= bit;
                    mark.used |= bit;
                }
                local = next;
                end += 1;
            }
            used += local - duplicates;
            let part = MeshSplitPart {
                source,
                output: MeshPrimitiveRef::new(source.mesh, output.primitive + count),
                triangles: start..end,
                vertices: local,
                bytes: stream_bytes(local, stride, (end - start) * 3)?,
                remapped: true,
            };
            self.record(part, duplicates)?;
            // Сбрасываем только затронутые слова. При малых частях полный
            // проход по буферу для каждого диапазона стал бы квадратичным.
            if end < triangles.len() {
                for &index in triangles[start..end].as_flattened() {
                    marks[index as usize / 64].part = 0;
                }
            }
            start = end;
        }
        self.report.removed_vertices += vertices - used;
        Ok(())
    }

    fn record(&mut self, part: MeshSplitPart, duplicates: usize) -> Result<(), MeshSplitError> {
        let report = &mut self.report;
        report.output_vertices = sum(report.output_vertices, part.vertices)?;
        report.duplicate_vertices = sum(report.duplicate_vertices, duplicates)?;
        report.output_bytes = sum(report.output_bytes, part.bytes)?;
        check(
            part.source,
            "max_output_vertices",
            report.output_vertices,
            self.limits.max_output_vertices,
        )?;
        check(
            part.source,
            "max_duplicate_vertices",
            report.duplicate_vertices,
            self.limits.max_duplicate_vertices,
        )?;
        check(
            part.source,
            "max_output_bytes",
            report.output_bytes,
            self.limits.max_output_bytes,
        )?;
        report.parts.try_reserve(1)?;
        report.parts.push(part);
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
struct Marks {
    used: u64,
    part: u64,
}

fn additional(marks: &[Marks], [a, b, c]: [u32; 3]) -> usize {
    let missing = |index: u32| marks[index as usize / 64].part & (1_u64 << (index % 64)) == 0;
    usize::from(missing(a))
        + usize::from(b != a && missing(b))
        + usize::from(c != a && c != b && missing(c))
}

fn validated_stride(
    primitive: MeshPrimitiveRef,
    input: &MeshPrimitive,
) -> Result<usize, MeshSplitError> {
    let mut stride = 0;
    let mut stream = |attribute, width, values: &[f32]| {
        if let Some(i) = values.iter().position(|v| !v.is_finite()) {
            return Err(MeshSplitError::NonFinite {
                primitive,
                attribute,
                vertex: i / (width / size_of::<f32>()),
            });
        }
        stride += width;
        Ok(())
    };
    stream(None, size_of::<Vec3>(), input.positions.as_flattened())?;
    if let Some(normals) = &input.normals {
        stream(
            Some(AttributeKind::Normals),
            size_of::<Vec3>(),
            normals.as_flattened(),
        )?;
    }
    if let Some(tangents) = &input.tangents {
        stream(
            Some(AttributeKind::Tangents),
            size_of::<Vec4>(),
            tangents.as_flattened(),
        )?;
    }
    for (set, values) in (0_u8..).zip(&input.tex_coords) {
        if let Some(uv) = values {
            stream(
                Some(AttributeKind::TexCoords(set)),
                size_of::<Vec2>(),
                uv.as_flattened(),
            )?;
        }
    }
    if let Some(weights) = &input.texture_blend_weights {
        stream(
            Some(AttributeKind::TextureBlendWeights),
            size_of::<f32>(),
            weights,
        )?;
    }
    Ok(stride)
}
