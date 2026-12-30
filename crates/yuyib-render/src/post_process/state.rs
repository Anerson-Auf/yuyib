//! Both surface types use the same scene target, uniform updates and resolve.

use super::{ColorPostProcess, HDR_SCENE_FORMAT, PostProcessResources};
use crate::{ColorLutError, GpuColorLut, RenderDeviceId, color_lut::ViewLut};
use wgpu::{CommandEncoder, Device, Queue, TextureFormat, TextureView};

#[derive(Default)]
pub(crate) struct PostProcessState {
    pub(crate) config: Option<ColorPostProcess>,
    resources: Option<PostProcessResources>,
    lut: Option<GpuColorLut>,
    views: Vec<ViewLut>,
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
            self.lut = None;
        }
        self.config = config;
    }

    pub(crate) fn invalidate_targets(&mut self) {
        self.resources = None;
        self.views.clear();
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
        self.lut = lut.cloned();
        Ok(())
    }

    pub(crate) fn prepare<'a>(
        &'a mut self,
        device: &Device,
        queue: &Queue,
        [width, height]: [u32; 2],
        format: TextureFormat,
        output: &'a TextureView,
    ) -> (&'a TextureView, Option<&'a mut Vec<ViewLut>>) {
        let Some(config) = self.config else {
            return (output, None);
        };
        self.views.clear();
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
        resources.write_parameters(queue, config);
        (resources.hdr_view(), Some(&mut self.views))
    }

    pub(crate) fn resolve(
        &mut self,
        encoder: &mut CommandEncoder,
        device: &Device,
        output: &TextureView,
    ) {
        if let Some(resources) = &self.resources {
            resources.resolve(encoder, device, output, self.lut.as_ref(), &self.views);
            self.views.clear();
        }
    }
}
