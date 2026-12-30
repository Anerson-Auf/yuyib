use yuyib_assets::Assets;
use yuyib_model::{Mesh, Model};
use yuyib_render::RenderFrame;

use super::{
    Game3dScene, Game3dSceneError, ModelUploadBudget3d, SnapshotUploadBudget3d,
    SnapshotUploadReport3d,
    plan::{self, Plan, Request},
};

impl SnapshotUploadBudget3d {
    pub(super) fn exhausted(self, report: &SnapshotUploadReport3d) -> bool {
        report.touched_models >= self.maximum_models
            || report.oversized_texture.is_some()
            || report.oversized_primitive.is_some()
            || report.uploaded_bytes() >= self.target_upload_bytes
    }

    fn remaining(self, used: &SnapshotUploadReport3d) -> ModelUploadBudget3d {
        let bytes = self
            .target_upload_bytes
            .saturating_sub(used.uploaded_bytes());
        let limits = self.upload;
        ModelUploadBudget3d {
            maximum_texture_slots: limits
                .maximum_texture_slots
                .saturating_sub(used.uploaded_texture_slots),
            target_texture_bytes: bytes.min(
                limits
                    .target_texture_bytes
                    .saturating_sub(used.uploaded_texture_bytes),
            ),
            maximum_primitives: limits
                .maximum_primitives
                .saturating_sub(used.uploaded_primitives),
            target_geometry_bytes: bytes.min(
                limits
                    .target_geometry_bytes
                    .saturating_sub(used.uploaded_geometry_bytes),
            ),
        }
    }

    fn texture_budget(self, used: &SnapshotUploadReport3d) -> Option<ModelUploadBudget3d> {
        // Размер следующего уникального mip-набора знает только владелец слотов.
        // Вторая модель не должна получить право превысить остаток как «первая».
        if used.uploaded_bytes() != 0
            && (self.target_upload_bytes != u64::MAX
                || self.upload.target_texture_bytes != u64::MAX)
        {
            return None;
        }
        let left = self.remaining(used);
        (left.maximum_texture_slots > 0 && left.target_texture_bytes > 0).then_some(
            ModelUploadBudget3d {
                maximum_primitives: 0,
                target_geometry_bytes: 0,
                ..left
            },
        )
    }

    fn geometry_budget(
        self,
        used: &SnapshotUploadReport3d,
        source: &Model,
        completed: usize,
    ) -> Option<ModelUploadBudget3d> {
        let left = self.remaining(used);
        if left.maximum_primitives == 0 || left.target_geometry_bytes == 0 {
            return None;
        }
        // Низкоуровневый вызов допускает один крупный примитив на модель.
        // После первой операции кадра проверяем и первый примитив следующего вызова.
        if (used.uploaded_texture_slots != 0 || used.uploaded_primitives != 0)
            && let Some(next) = source
                .meshes()
                .iter()
                .flat_map(Mesh::primitives)
                .nth(completed)
            && crate::primitive_source_geometry_bytes(next) > left.target_geometry_bytes
        {
            return None;
        }
        Some(ModelUploadBudget3d {
            maximum_texture_slots: 0,
            target_texture_bytes: 0,
            ..left
        })
    }
}

impl Game3dScene {
    pub(super) fn publish_plan(
        &mut self,
        frame: &RenderFrame<'_>,
        models: &Assets<Model>,
        plan: &Plan,
        budget: SnapshotUploadBudget3d,
    ) -> Result<SnapshotUploadReport3d, Game3dSceneError> {
        let mut report = SnapshotUploadReport3d {
            draw_records: plan.draw_records,
            required_models: plan.required.len(),
            already_resident: plan.required.len() - plan.pending.len(),
            ..Default::default()
        };
        for request in &plan.pending {
            if budget.exhausted(&report) {
                report.first_pending.get_or_insert(request.model);
                break;
            }
            if self.publish_request(frame, models, request, budget, &mut report)? {
                report.published_models += 1;
            } else {
                report.first_pending.get_or_insert(request.model);
            }
        }
        report.occupied_models = self.occupied_models();
        Ok(report)
    }

    pub(super) fn publish_request(
        &mut self,
        frame: &RenderFrame<'_>,
        models: &Assets<Model>,
        request: &Request,
        budget: SnapshotUploadBudget3d,
        report: &mut SnapshotUploadReport3d,
    ) -> Result<bool, Game3dSceneError> {
        let before = (report.touched_models, report.uploaded_bytes());
        let result = self.advance_request(frame, models, request, budget, report);
        match &result {
            Ok(ready) if report.touched_models != before.0 => self.track_upload(
                request,
                (frame.frame_serial(), before.0),
                report.uploaded_bytes() - before.1,
                *ready,
            ),
            Err(_) => self.pin_upload(request.model),
            Ok(_) => {}
        }
        result
    }

    fn advance_request(
        &mut self,
        frame: &RenderFrame<'_>,
        models: &Assets<Model>,
        request: &Request,
        budget: SnapshotUploadBudget3d,
        report: &mut SnapshotUploadReport3d,
    ) -> Result<bool, Game3dSceneError> {
        let model = request.model;
        if request.slots_left != 0 {
            let Some(textures) = budget.texture_budget(report) else {
                return Ok(false);
            };
            let after = self.publish_model(frame, models, model, textures)?;
            let remaining = after.total_texture_slots - after.completed_texture_slots;
            report.touched_models += 1;
            report.uploaded_texture_slots += request.slots_left - remaining;
            report.uploaded_texture_bytes += after.uploaded_texture_bytes;
            if after.uploaded_oversized_texture {
                report.oversized_texture = Some(model);
            }
            if remaining != 0 || after.uploaded_oversized_texture || after.ready {
                return Ok(after.ready);
            }
        }

        let source = plan::source(models, model)?;
        let Some(geometry) = budget.geometry_budget(report, source, request.previous_primitives)
        else {
            return Ok(false);
        };
        let after = self.publish_model(frame, models, model, geometry)?;
        report.touched_models += usize::from(request.slots_left == 0);
        report.uploaded_primitives += after.completed_primitives - request.previous_primitives;
        report.uploaded_geometry_bytes += after.completed_geometry_bytes - request.previous_bytes;
        if after.uploaded_oversized_primitive {
            report.oversized_primitive = Some(model);
        }
        Ok(after.ready)
    }
}
