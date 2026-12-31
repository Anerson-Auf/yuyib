use std::collections::HashSet;

use yuyib_assets::Assets;
use yuyib_game_3d::{ExtractedModels, ModelDrawBatch};
use yuyib_model::{Mesh, Model, ModelHandle};
use yuyib_model_assets::PreparedModelTextures;

use crate::{LitSceneRenderError, PbrSceneRenderError, StandardMaterial3d, StandardRenderError};

use super::{
    Game3dScene, Game3dSceneError, Game3dShading, ModelUploadProgress3d, SceneSnapshot3d,
    SnapshotUploadError3d as Fault,
};

pub(super) const MAX_VIEWS: usize = 64;
pub(super) const MAX_DRAWS: usize = 1_048_576;
pub(super) const MAX_MODELS: usize = 65_536;
pub(super) const MAX_RESOURCES: usize = 1_048_576;
pub(super) const MAX_MODEL_PRIMITIVES: usize = 65_536;

pub(super) struct Plan {
    pub draw_records: usize,
    pub required: HashSet<ModelHandle>,
    pub demand: usize,
    pub resources: usize,
    pub pending: Vec<Request>,
}

pub(super) struct Request {
    pub model: ModelHandle,
    pub fresh: bool,
    pub slots_left: usize,
    pub previous_primitives: usize,
    pub previous_bytes: u64,
}

fn pbr_uses_texture(model: &Model, part: &yuyib_model::MeshPrimitive) -> bool {
    let Some(material) = part.material().and_then(|i| model.materials().get(i.get())) else {
        return false;
    };
    [
        material.base_color_texture(),
        material
            .normal_texture()
            .map(yuyib_model::NormalTextureBinding::binding),
        material.metallic_roughness_texture(),
        material.emissive_texture(),
    ]
    .into_iter()
    .flatten()
    .any(|binding| part.tex_coords(binding.tex_coord_set()).is_some())
}

impl Plan {
    pub(super) fn check_buffers(
        &self,
        models: &Assets<Model>,
        shading: Game3dShading,
        maximum: u64,
    ) -> Result<(), Fault> {
        for request in &self.pending {
            let model = request.model;
            check_buffers(model, source(models, model)?, shading, maximum)?;
        }
        Ok(())
    }
}

fn check_buffers(
    model: ModelHandle,
    source: &Model,
    shading: Game3dShading,
    maximum: u64,
) -> Result<(), Fault> {
    for (mesh, geometry) in source.meshes().iter().enumerate() {
        for (primitive, part) in geometry.primitives().iter().enumerate() {
            let stride = match shading {
                Game3dShading::Lambert => match (part.normals(), part.tex_coords_0()) {
                    (Some(_), Some(_)) => crate::TEXTURED_LIT_VERTEX_LAYOUT.array_stride,
                    (Some(_), None) => crate::LIT_VERTEX_LAYOUT.array_stride,
                    (None, Some(_)) => crate::TEXTURED_VERTEX_LAYOUT.array_stride,
                    (None, None) => crate::POSITION_VERTEX_LAYOUT.array_stride,
                },
                Game3dShading::Pbr
                    if !source.textures().is_empty() && pbr_uses_texture(source, part) =>
                {
                    crate::pbr::TEXTURED_PBR_VERTEX_LAYOUT.array_stride
                }
                _ => crate::LIT_VERTEX_LAYOUT.array_stride,
            };
            let vertices = (part.positions().len() as u64).saturating_mul(stride);
            let indices = std::mem::size_of_val(part.indices()) as u64;
            let required = vertices.max(indices);
            if required > maximum {
                return Err(Fault::BufferLimit {
                    model,
                    mesh,
                    primitive,
                    maximum,
                    required,
                });
            }
        }
    }
    Ok(())
}

pub(super) fn groups(views: &[SceneSnapshot3d]) -> impl Iterator<Item = &ExtractedModels> {
    views
        .iter()
        .map(SceneSnapshot3d::models)
        .chain(views.iter().map(SceneSnapshot3d::overlays))
        .chain(
            views
                .iter()
                .filter_map(|s| s.casters.as_ref().map(|(_, set)| set)),
        )
}

pub(super) fn source(models: &Assets<Model>, model: ModelHandle) -> Result<&Model, Fault> {
    models.get(model).ok_or_else(|| Fault::Unavailable {
        model,
        state: models.state(model),
    })
}

enum Stage<'a> {
    Cold,
    Decoded(&'a PreparedModelTextures),
    Textures(&'a PreparedModelTextures),
    Geometry(ModelUploadProgress3d),
}

impl Stage<'_> {
    fn slots(&self) -> Option<&PreparedModelTextures> {
        match self {
            Self::Textures(slots) | Self::Decoded(slots) => Some(slots),
            _ => None,
        }
    }

    fn request(&self, model: ModelHandle) -> Request {
        let (previous_primitives, previous_bytes) = match self {
            Self::Geometry(p) => (p.completed_primitives, p.completed_geometry_bytes),
            _ => (0, 0),
        };
        Request {
            model,
            fresh: matches!(self, Self::Cold | Self::Decoded(_)),
            slots_left: self.slots().map_or(0, PreparedModelTextures::remaining),
            previous_primitives,
            previous_bytes,
        }
    }
}

impl Game3dScene {
    fn stage(&self, model: ModelHandle) -> Stage<'_> {
        if let Some(slots) = self.pending_prepared_models.get(&model) {
            return Stage::Decoded(slots);
        }
        let (slots, upload) = match self.shading() {
            Game3dShading::Lambert => self.lambert.as_ref().map(|r| {
                (
                    r.prepared_models.get(&model),
                    r.preparing_models.get(&model).map(|p| p.progress(false)),
                )
            }),
            Game3dShading::Pbr => self.pbr.as_ref().map(|r| {
                (
                    r.prepared_models.get(&model),
                    r.preparing_models.get(&model).map(|p| p.progress(false)),
                )
            }),
            Game3dShading::Unlit => None,
        }
        .unwrap_or_default();
        match (slots, upload) {
            (Some(slots), _) => Stage::Textures(slots),
            (_, Some(progress)) => Stage::Geometry(progress),
            _ => Stage::Cold,
        }
    }

    /// Прогресс модели в текущем режиме без создания GPU-ресурсов.
    /// У подготовленных текстур учитываются только используемые слоты.
    ///
    /// # Errors
    ///
    /// Отклоняет Unlit, устаревшие дескрипторы и отсутствие декодированных текстур.
    pub fn model_upload_progress(
        &self,
        models: &Assets<Model>,
        model: ModelHandle,
    ) -> Result<ModelUploadProgress3d, Game3dSceneError> {
        self.check_shading()?;
        let source = source(models, model)?;
        let stage = self.stage(model);
        if let Stage::Decoded(slots) = stage {
            check_slots(&stage, model, source)?;
            let (total_primitives, total_geometry_bytes) = crate::model_geometry_totals(source);
            return Ok(ModelUploadProgress3d {
                total_texture_slots: slots.len(),
                total_primitives,
                total_geometry_bytes,
                ..Default::default()
            });
        }
        if matches!(stage, Stage::Cold) && !source.textures().is_empty() && !self.cached(model) {
            return Err(Fault::MissingPreparation(model).into());
        }
        match self.shading() {
            Game3dShading::Lambert if let Some(renderer) = &self.lambert => {
                return Ok(renderer.model_upload_progress(models, model)?);
            }
            Game3dShading::Pbr if let Some(renderer) = &self.pbr => {
                return Ok(renderer.model_upload_progress(models, model)?);
            }
            _ => {}
        }
        let (total_primitives, total_geometry_bytes) = crate::model_geometry_totals(source);
        Ok(ModelUploadProgress3d {
            total_primitives,
            total_geometry_bytes,
            ..Default::default()
        })
    }

    pub(super) fn check_views(&self, views: &[SceneSnapshot3d]) -> Result<(), Game3dSceneError> {
        self.check_shading()?;
        if views.len() > MAX_VIEWS {
            return Err(Fault::TooManyViews(views.len()).into());
        }
        if views.iter().any(|view| !self.accepts_snapshot(view)) {
            return Err(Game3dSceneError::IncompatibleSnapshot);
        }
        Ok(())
    }

    pub(super) fn plan_snapshots(
        &self,
        models: &Assets<Model>,
        views: &[SceneSnapshot3d],
        capacity: usize,
    ) -> Result<Plan, Game3dSceneError> {
        self.collect_plan(models, views, Some(capacity))
    }

    // В управляемом режиме свободные места считаем после отбора всех камер.
    pub(super) fn collect_plan(
        &self,
        models: &Assets<Model>,
        views: &[SceneSnapshot3d],
        strict_capacity: Option<usize>,
    ) -> Result<Plan, Game3dSceneError> {
        self.check_views(views)?;
        let maximum = strict_capacity.unwrap_or(MAX_MODELS).min(MAX_MODELS);
        let mut required = self.occupied_models();
        if strict_capacity.is_some() && required > maximum {
            return Err(Fault::ResidencyLimit { maximum, required }.into());
        }
        let mut draw_records = 0_usize;
        let mut resources = 0_usize;
        let mut checked_meshes = HashSet::new();
        let mut seen = HashSet::new();
        let mut pending = Vec::new();
        for batch in groups(views).flat_map(ExtractedModels::batches) {
            // После раскрытия мешей model_count по-прежнему считает сущности.
            draw_records = draw_records.saturating_add(batch.len());
            if draw_records > MAX_DRAWS {
                return Err(Fault::TooManyDraws(draw_records).into());
            }
            let model = batch.model();
            let source = source(models, model)?;
            if let Some(mesh) = batch
                .draws()
                .iter()
                .filter_map(|d| d.mesh)
                .find(|&index| index >= source.meshes().len())
            {
                return Err(Fault::MissingMesh { model, mesh }.into());
            }
            let first = seen.insert(model);
            if seen.len() > MAX_MODELS {
                return Err(Fault::ResidencyLimit {
                    maximum,
                    required: seen.len(),
                }
                .into());
            }
            let cached = first && self.cached(model);
            if first {
                count_geometry(&mut resources, model, source, cached)?;
            }
            if self.shading() == Game3dShading::Lambert {
                check_lambert_streams(source, batch, first, &mut checked_meshes)?;
            }
            if !first || cached {
                continue;
            }
            let stage = self.stage(model);
            if matches!(stage, Stage::Cold | Stage::Decoded(_)) {
                required += 1;
            }
            if strict_capacity.is_some() && required > MAX_MODELS {
                return Err(Fault::ResidencyLimit { maximum, required }.into());
            }
            count_resources(&mut resources, check_slots(&stage, model, source)?)?;
            pending.push(stage.request(model));
        }
        if strict_capacity.is_some() && required > maximum {
            return Err(Fault::ResidencyLimit { maximum, required }.into());
        }
        Ok(Plan {
            draw_records,
            required: seen,
            demand: required,
            resources,
            pending,
        })
    }

    pub(super) fn zone_request(
        &self,
        models: &Assets<Model>,
        model: ModelHandle,
        resources: &mut usize,
        maximum: usize,
        max_buffer_size: u64,
    ) -> Result<Request, Game3dSceneError> {
        let source = source(models, model)?;
        let stage = self.stage(model);
        if matches!(stage, Stage::Cold | Stage::Decoded(_)) && self.occupied_models() >= maximum {
            return Err(Fault::ResidencyLimit {
                maximum,
                required: self.occupied_models() + 1,
            }
            .into());
        }
        count_geometry(resources, model, source, false)?;
        count_resources(resources, check_slots(&stage, model, source)?)?;
        self.check_bindings(model, source, true)?;
        check_buffers(model, source, self.shading(), max_buffer_size)?;
        Ok(stage.request(model))
    }

    // У камеры потоки выбранных мешей проверены при обходе снимка.
    // Для фоновой модели любой меш может понадобиться следующим.
    pub(super) fn check_bindings(
        &self,
        model: ModelHandle,
        source: &Model,
        all_streams: bool,
    ) -> Result<(), Game3dSceneError> {
        let policy = self.config.unbound_material_policy;
        for (mesh_index, mesh) in source.meshes().iter().enumerate() {
            if all_streams && self.shading() == Game3dShading::Lambert {
                check_mesh(source, mesh)?;
            }
            for (primitive_index, part) in mesh.primitives().iter().enumerate() {
                let binding = part
                    .material()
                    .and_then(|i| source.materials().get(i.get()));
                let material = policy.resolve(binding);
                if self.shading() == Game3dShading::Lambert {
                    let material = material.map_err(|()| LitSceneRenderError::UnboundMaterial {
                        model,
                        mesh_index,
                        primitive_index,
                    })?;
                    StandardMaterial3d::from_model_material_for_lambert(material).map_err(
                        |source| LitSceneRenderError::Material {
                            model,
                            mesh_index,
                            primitive_index,
                            source,
                        },
                    )?;
                } else {
                    let material = material.map_err(|()| PbrSceneRenderError::UnboundMaterial {
                        model,
                        mesh: mesh_index,
                        primitive: primitive_index,
                    })?;
                    if material.specular_glossiness().is_some() {
                        return Err(PbrSceneRenderError::SpecularGlossinessUnsupported {
                            model,
                            mesh: mesh_index,
                            primitive: primitive_index,
                        }
                        .into());
                    }
                }
            }
        }
        Ok(())
    }
}

fn count_resources(resources: &mut usize, count: usize) -> Result<(), Fault> {
    *resources = resources.saturating_add(count);
    if *resources > MAX_RESOURCES {
        return Err(Fault::TooManyResources(*resources));
    }
    Ok(())
}

fn count_geometry(
    resources: &mut usize,
    model: ModelHandle,
    source: &Model,
    cached: bool,
) -> Result<(), Fault> {
    let before = *resources;
    for mesh in source.meshes() {
        count_resources(resources, mesh.primitives().len())?;
    }
    let actual = *resources - before;
    if !cached && actual > MAX_MODEL_PRIMITIVES {
        return Err(Fault::TooManyPrimitives { model, actual });
    }
    Ok(())
}

fn check_slots(stage: &Stage<'_>, model: ModelHandle, source: &Model) -> Result<usize, Fault> {
    match stage {
        Stage::Cold if !source.textures().is_empty() => {
            return Err(Fault::MissingPreparation(model));
        }
        Stage::Decoded(slots)
            if slots.remaining() != slots.len() || slots.len() > source.textures().len() =>
        {
            return Err(Fault::InvalidPreparation(model));
        }
        _ => {}
    }
    Ok(match stage {
        Stage::Geometry(progress) => progress.total_texture_slots,
        _ => stage.slots().map_or(0, PreparedModelTextures::len),
    })
}

// StandardMesh3d допускает геометрию Unlit. В Lambert отсутствие потока
// проявилось бы только при draw, когда план уже сообщил бы о готовности.
fn check_lambert_streams(
    source: &Model,
    batch: &ModelDrawBatch,
    first: bool,
    checked: &mut HashSet<(ModelHandle, Option<usize>)>,
) -> Result<(), LitSceneRenderError> {
    if let [mesh] = source.meshes() {
        return if first {
            check_mesh(source, mesh)
        } else {
            Ok(())
        };
    }
    for draw in batch.draws() {
        if !checked.insert((batch.model(), draw.mesh)) {
            continue;
        }
        let selected = match draw.mesh {
            Some(index) => std::slice::from_ref(&source.meshes()[index]),
            None => source.meshes(),
        };
        for mesh in selected {
            check_mesh(source, mesh)?;
        }
    }
    Ok(())
}

fn check_mesh(source: &Model, mesh: &Mesh) -> Result<(), LitSceneRenderError> {
    for primitive in mesh.primitives() {
        if primitive.normals().is_none() {
            return Err(LitSceneRenderError::StandardRender(
                StandardRenderError::MissingNormals,
            ));
        }
        if primitive.tex_coords_0().is_none()
            && primitive
                .material()
                .and_then(|i| source.materials().get(i.get()))
                .is_some_and(|m| m.base_color_texture().is_some())
        {
            return Err(LitSceneRenderError::StandardRender(
                StandardRenderError::MissingTexCoords0,
            ));
        }
    }
    Ok(())
}
