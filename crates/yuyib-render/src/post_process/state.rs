//! Both surface types use the same scene target, uniform updates and resolve.

use super::{ColorPostProcess, HDR_SCENE_FORMAT, PostProcessResources};
use crate::{ColorLutError, GpuColorLut, RenderDeviceId, RenderViewport, color_lut::ViewLut};
use wgpu::{CommandEncoder, Device, Queue, TextureFormat, TextureView};

#[derive(Default)]
pub(crate) struct PostProcessState {
    pub(crate) config: Option<ColorPostProcess>,
    resources: Option<PostProcessResources>,
    effects: FrameEffects,
}

#[derive(Default)]
pub(crate) struct FrameEffects {
    pub(super) lut: Option<GpuColorLut>,
    pub(crate) lut_views: Vec<ViewLut>,
    pub(super) bloom_enabled: bool,
    pub(super) bloom_views: Vec<RenderViewport>,
    pub(super) fxaa_enabled: bool,
    pub(super) fxaa_views: Vec<RenderViewport>,
}

impl FrameEffects {
    fn clear_views(&mut self) {
        self.bloom_views.clear();
        self.fxaa_views.clear();
        self.lut_views.clear();
    }
}

pub(super) fn register_view<E>(
    views: &mut Vec<RenderViewport>,
    viewport: RenderViewport,
    limit: usize,
    overlap: E,
    overflow: E,
) -> Result<(), E> {
    if views.iter().any(|&v| intersection(v, viewport).is_some()) {
        return Err(overlap);
    }
    if views.len() >= limit {
        return Err(overflow);
    }
    views.push(viewport);
    Ok(())
}

pub(super) fn intersection(a: RenderViewport, b: RenderViewport) -> Option<RenderViewport> {
    let x = a.x().max(b.x());
    let y = a.y().max(b.y());
    let right = (a.x() + a.width()).min(b.x() + b.width());
    let bottom = (a.y() + a.height()).min(b.y() + b.height());
    RenderViewport::new(x, y, right.saturating_sub(x), bottom.saturating_sub(y)).ok()
}

impl PostProcessState {
    pub(crate) const fn target_format(&self, output: TextureFormat) -> TextureFormat {
        if self.config.is_some() {
            HDR_SCENE_FORMAT
        } else {
            output
        }
    }

    pub(crate) fn configure(&mut self, config: Option<ColorPostProcess>) {
        let effects = |c: ColorPostProcess| (c.bloom().is_some(), c.fxaa().is_some());
        if self.config.map(effects) != config.map(effects) {
            self.invalidate_targets();
        }
        if config.is_none() {
            self.effects.lut = None;
        }
        self.config = config;
    }

    pub(crate) fn invalidate_targets(&mut self) {
        self.resources = None;
        self.effects.clear_views();
    }

    pub(crate) fn set_lut(
        &mut self,
        device_id: RenderDeviceId,
        lut: Option<&GpuColorLut>,
    ) -> Result<(), ColorLutError> {
        if let Some(lut) = lut {
            if self.config.is_none() {
                return Err(ColorLutError::PostProcessDisabled);
            }
            lut.check_device(device_id)?;
        }
        self.effects.lut = lut.cloned();
        Ok(())
    }

    pub(crate) fn prepare<'a>(
        &'a mut self,
        device: &Device,
        [width, height]: [u32; 2],
        format: TextureFormat,
        output: &'a TextureView,
    ) -> (&'a TextureView, Option<&'a mut FrameEffects>) {
        let Some(config) = self.config else {
            return (output, None);
        };
        self.effects.clear_views();
        let bloom = config.bloom();
        let fxaa = config.fxaa();
        if self
            .resources
            .as_ref()
            .is_some_and(|r| !r.matches(width, height, format, bloom.is_some(), fxaa.is_some()))
        {
            self.resources = None;
        }
        let resources = self.resources.get_or_insert_with(|| {
            PostProcessResources::new(device, width, height, format, bloom, fxaa)
        });
        self.effects.bloom_enabled = bloom.is_some();
        self.effects.fxaa_enabled = fxaa.is_some();
        (resources.hdr_view(), Some(&mut self.effects))
    }

    pub(crate) fn resolve(
        &mut self,
        encoder: &mut CommandEncoder,
        device: &Device,
        queue: &Queue,
        output: &TextureView,
    ) {
        if let (Some(resources), Some(config)) = (&mut self.resources, self.config) {
            resources.resolve(encoder, device, queue, output, config, &self.effects);
            self.effects.clear_views();
        }
    }
}
