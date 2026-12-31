use super::{MeshSplitError, MeshSplitPart, MeshSplitReport, reserved};
use crate::{MeshPrimitive, Model};

pub(super) fn primitive(
    input: &MeshPrimitive,
    report: &MeshSplitReport,
) -> Result<Vec<MeshPrimitive>, MeshSplitError> {
    let mut output = reserved(report.parts.len())?;
    if report.parts[0].remapped {
        let mut remap = Remap::new(input.positions.len(), report)?;
        for part in &report.parts {
            output.push(remap.build(input, part)?);
        }
    } else {
        output.push(copy_primitive(
            input,
            None,
            copy_stream(&input.indices, None)?,
        )?);
    }
    Ok(output)
}

struct PendingMesh {
    mesh: usize,
    chunks: Vec<(usize, MeshPrimitive)>,
    output: Vec<MeshPrimitive>,
}

pub(super) fn apply(model: &mut Model, report: &MeshSplitReport) -> Result<(), MeshSplitError> {
    let input =
        |part: &MeshSplitPart| &model.meshes[part.source.mesh].primitives[part.source.primitive];
    let Some(max_vertices) = report
        .parts
        .iter()
        .filter(|part| part.remapped)
        .map(|part| input(part).positions.len())
        .max()
    else {
        return Ok(());
    };

    let mut remap = Remap::new(max_vertices, report)?;
    let mut pending = Vec::new();
    for parts in report.parts.chunk_by(|a, b| a.source.mesh == b.source.mesh) {
        let changes = parts.iter().filter(|part| part.remapped);
        let count = changes.clone().count();
        if count == 0 {
            continue;
        }
        let mut chunks = reserved(count)?;
        for part in changes {
            chunks.push((part.source.primitive, remap.build(input(part), part)?));
        }
        pending.try_reserve(1)?;
        pending.push(PendingMesh {
            mesh: parts[0].source.mesh,
            chunks,
            output: reserved(parts.len())?,
        });
    }

    // Все проверки, выделения памяти и копирование атрибутов завершены.
    // Переносим целые потоки соседних примитивов без клонирования.
    for PendingMesh {
        mesh,
        chunks,
        mut output,
    } in pending
    {
        let primitives = &mut model.meshes[mesh].primitives;
        let mut chunks = chunks.into_iter().peekable();
        for (index, original) in primitives.drain(..).enumerate() {
            if chunks.peek().is_some_and(|(source, _)| *source == index) {
                while let Some((_, part)) = chunks.next_if(|(source, _)| *source == index) {
                    output.push(part);
                }
            } else {
                output.push(original);
            }
        }
        *primitives = output;
    }
    Ok(())
}

struct Remap {
    local: Vec<u32>,
    original: Vec<u32>,
}

impl Remap {
    fn new(vertices: usize, report: &MeshSplitReport) -> Result<Self, MeshSplitError> {
        let mut local = reserved(vertices)?;
        local.resize(vertices, 0);
        let largest = report
            .parts
            .iter()
            .filter(|part| part.remapped)
            .map(|part| part.vertices)
            .max()
            .unwrap_or_default();
        Ok(Self {
            local,
            original: reserved(largest)?,
        })
    }

    fn build(
        &mut self,
        input: &MeshPrimitive,
        part: &MeshSplitPart,
    ) -> Result<MeshPrimitive, MeshSplitError> {
        self.original.clear();
        let triangles = &input.indices.as_chunks::<3>().0[part.triangles.clone()];
        let mut indices = reserved(triangles.len() * 3)?;
        for &global in triangles.as_flattened() {
            let slot = &mut self.local[global as usize];
            // Обратная ссылка отличает текущий номер от записи предыдущей
            // части без очистки всей таблицы и без сравнения координат.
            if self.original.get(*slot as usize) != Some(&global) {
                *slot =
                    u32::try_from(self.original.len()).map_err(|_| MeshSplitError::SizeOverflow)?;
                self.original.push(global);
            }
            indices.push(*slot);
        }
        debug_assert_eq!(self.original.len(), part.vertices);
        copy_primitive(input, Some(&self.original), indices)
    }
}

fn copy_stream<T: Copy>(values: &[T], order: Option<&[u32]>) -> Result<Vec<T>, MeshSplitError> {
    let mut output = reserved(order.map_or(values.len(), <[u32]>::len))?;
    if let Some(indices) = order {
        output.extend(indices.iter().map(|&index| values[index as usize]));
    } else {
        output.extend_from_slice(values);
    }
    Ok(output)
}

fn copy_primitive(
    source: &MeshPrimitive,
    order: Option<&[u32]>,
    indices: Vec<u32>,
) -> Result<MeshPrimitive, MeshSplitError> {
    let mut tex_coords = std::array::from_fn(|_| None);
    for (out, input) in tex_coords.iter_mut().zip(&source.tex_coords) {
        *out = input
            .as_ref()
            .map(|uv| copy_stream(uv, order))
            .transpose()?;
    }
    Ok(MeshPrimitive {
        positions: copy_stream(&source.positions, order)?,
        indices,
        normals: source
            .normals
            .as_ref()
            .map(|v| copy_stream(v, order))
            .transpose()?,
        tangents: source
            .tangents
            .as_ref()
            .map(|v| copy_stream(v, order))
            .transpose()?,
        tex_coords,
        texture_blend_weights: source
            .texture_blend_weights
            .as_ref()
            .map(|v| copy_stream(v, order))
            .transpose()?,
        material: source.material,
    })
}
