//! Interleaved colour, texture and host-supplied glyph runs.

use std::{collections::BTreeSet, ops::Range};

use super::{
    RenderFrame, ScissorRect, UiClipRect, UiCustomPaintRegistry, UiDrawList, UiImageDrawList,
    UiImageError, UiImageId, UiImageQuad, UiImages, UiInputRenderOptions, UiLayout, UiRectangle,
    UiRenderError, UiRenderLimits, UiRenderStats, UiRenderer, UiTokens, Vertex, Widget, WidgetId,
    bounded_scissor, color_to_linear, extract_geometry, intersect_rectangles, pixel_to_ndc,
    push_image_quad, wgpu,
};
use wgpu::util::DeviceExt;
use yuyib_ui::{Point, Rect, Size};

/// Physical pixels per UI unit. Both edges are rounded independently, so
/// adjacent quads share an edge even at fractional DPI.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiScale(f64);

impl Default for UiScale {
    fn default() -> Self {
        Self(1.0)
    }
}

impl UiScale {
    /// Validates a UI-to-physical pixel scale.
    ///
    /// # Errors
    ///
    /// Returns [`UiRenderError::InvalidScale`] for non-positive or non-finite values.
    pub fn new(factor: f64) -> Result<Self, UiRenderError> {
        if factor.is_finite() && factor > 0.0 {
            Ok(Self(factor))
        } else {
            Err(UiRenderError::InvalidScale)
        }
    }

    /// The physical pixel ratio.
    #[must_use]
    pub const fn factor(self) -> f64 {
        self.0
    }

    /// Logical viewport covering the physical target, including a partial final unit.
    ///
    /// # Errors
    ///
    /// Returns [`UiRenderError::InvalidScale`] for unrepresentable dimensions.
    pub fn logical_size(self, size: Size) -> Result<Size, UiRenderError> {
        let extent = |value| {
            let pixels = (f64::from(value) / self.0).ceil();
            if pixels > f64::from(i32::MAX) {
                return Err(UiRenderError::InvalidScale);
            }
            Ok(pixels as u32)
        };
        Ok(Size::new(extent(size.width)?, extent(size.height)?))
    }

    /// Maps signed layout coordinates and clip bounds into physical pixels.
    ///
    /// # Errors
    ///
    /// Returns [`UiRenderError::InvalidScale`] when a scaled edge overflows.
    pub fn physical_rect(self, rect: Rect) -> Result<Rect, UiRenderError> {
        if self.0 == 1.0 {
            return Ok(rect);
        }
        let edge = |value: f64| {
            let scaled = (value * self.0).round();
            if !(f64::from(i32::MIN)..=f64::from(i32::MAX)).contains(&scaled) {
                return Err(UiRenderError::InvalidScale);
            }
            Ok(scaled as i32)
        };
        let x = f64::from(rect.origin.x);
        let y = f64::from(rect.origin.y);
        let left = edge(x)?;
        let top = edge(y)?;
        let right = edge(x + f64::from(rect.size.width))?;
        let bottom = edge(y + f64::from(rect.size.height))?;
        Ok(Rect {
            origin: Point::new(left, top),
            size: Size::new(right.abs_diff(left), bottom.abs_diff(top)),
        })
    }
}

/// Counts one ordered pass, excluding any host-supplied text draws.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UiPaintStats {
    /// Solid rectangle count and combined triangle and draw-call totals.
    pub geometry: UiRenderStats,
    /// Visible sampled quads, including repeated uses of one texture.
    pub images: u32,
    /// Distinct images published during this draw.
    pub uploads: usize,
    /// Bytes of new image data written to the queue during this draw.
    pub uploaded_bytes: usize,
}

enum Slot {
    Image(usize),
    Text(WidgetId),
}

#[derive(Default)]
pub(super) struct Slots {
    images: UiImageDrawList,
    // At each boundary, earlier rectangles are already painted. This also
    // positions post-order scroll thumbs and the final outline correctly.
    positions: Vec<(usize, Slot)>,
}

impl Slots {
    pub(super) fn image_count(&self) -> usize {
        self.images.quads.len()
    }

    pub(super) fn image(
        &mut self,
        quad: UiImageQuad,
        after: usize,
        limits: UiRenderLimits,
    ) -> Result<(), UiRenderError> {
        let index = self.image_count();
        push_image_quad(quad, limits, &mut self.images)?;
        if self.image_count() != index {
            self.positions.push((after, Slot::Image(index)));
        }
        Ok(())
    }

    pub(super) fn record(
        &mut self,
        widget: &Widget,
        bounds: Rect,
        clip: Option<UiClipRect>,
        after: usize,
        limits: UiRenderLimits,
    ) -> Result<(), UiRenderError> {
        if let Some(image) = widget.image_id() {
            self.image(
                UiImageQuad {
                    widget: widget.id(),
                    image,
                    bounds,
                    clip,
                },
                after,
                limits,
            )?;
        } else if widget.text().is_some() && clip.is_none_or(|c| c.intersection(bounds).is_some()) {
            self.positions.push((after, Slot::Text(widget.id())));
        }
        Ok(())
    }
}

/// Retained paint order for backgrounds, images, text slots, custom paint,
/// scroll thumbs and the final focus outline.
#[derive(Default)]
pub struct UiPaintList {
    rectangles: UiDrawList,
    slots: Slots,
    clip: Option<UiClipRect>,
    limits: UiRenderLimits,
}

impl UiPaintList {
    /// Extracts one ordered list. Custom paint callbacks run exactly once.
    ///
    /// # Errors
    ///
    /// Returns a missing layout entry or a rectangle or image limit violation.
    pub fn extract(
        root: &Widget,
        layout: &UiLayout,
        tokens: UiTokens,
        options: UiInputRenderOptions<'_>,
        custom: Option<&mut UiCustomPaintRegistry>,
    ) -> Result<Self, UiRenderError> {
        let mut slots = Slots::default();
        let rectangles = extract_geometry(root, layout, tokens, options, custom, Some(&mut slots))?;
        Ok(Self {
            rectangles,
            slots,
            clip: options.clip,
            limits: options.limits,
        })
    }

    /// Solid fills and decorations in their relative order.
    #[must_use]
    pub fn rectangles(&self) -> &UiDrawList {
        &self.rectangles
    }

    /// Source keys and cropped destination rectangles in their relative order.
    #[must_use]
    pub fn images(&self) -> &UiImageDrawList {
        &self.slots.images
    }

    /// Appends a foreground decoration under the same clip and rectangle
    /// budget as the extracted list.
    ///
    /// # Errors
    ///
    /// Returns [`UiRenderError::TooManyRectangles`] when the list is full.
    pub fn push_overlay(&mut self, mut rectangle: UiRectangle) -> Result<(), UiRenderError> {
        if let Some(clip) = self.clip {
            rectangle.clip = match rectangle.clip {
                Some(own) => {
                    let Some(bounds) = clip.intersection(own.bounds()) else {
                        return Ok(());
                    };
                    Some(UiClipRect::new(bounds))
                }
                None => Some(clip),
            };
        }
        super::push_rectangle(rectangle, self.limits, &mut self.rectangles.rectangles)
    }
}

struct Batch {
    scissor: ScissorRect,
    image: Option<UiImageId>,
    vertices: Range<u32>,
}

#[derive(Default)]
struct TextRun {
    after: usize,
    ids: Range<usize>,
}

struct Geometry {
    scale: UiScale,
    extent: [u32; 2],
    max_vertices: usize,
    vertices: Vec<Vertex>,
    batches: Vec<Batch>,
    visible: BTreeSet<UiImageId>,
    labels: Vec<WidgetId>,
    runs: Vec<TextRun>,
    stats: UiPaintStats,
}

impl Geometry {
    fn new(frame: &RenderFrame<'_>, scale: UiScale) -> Result<Self, UiRenderError> {
        let extent = frame.draw_size();
        if extent.contains(&0) {
            return Err(UiRenderError::ZeroSurfaceSize);
        }
        let buffer_limit = frame.device().limits().max_buffer_size / size_of::<Vertex>() as u64;
        Ok(Self {
            scale,
            extent,
            max_vertices: buffer_limit.min(u64::from(u32::MAX)) as usize,
            vertices: Vec::new(),
            batches: Vec::new(),
            visible: BTreeSet::new(),
            labels: Vec::new(),
            runs: Vec::new(),
            stats: UiPaintStats::default(),
        })
    }

    fn label(&mut self, id: WidgetId) {
        let after = self.batches.len();
        let index = self.labels.len();
        self.labels.push(id);
        if let Some(last) = self.runs.last_mut()
            && last.after == after
        {
            last.ids.end += 1;
        } else {
            self.runs.push(TextRun {
                after,
                ids: index..index + 1,
            });
        }
    }

    fn rectangle(&mut self, rect: &UiRectangle) -> Result<(), UiRenderError> {
        self.quad(
            rect.bounds,
            rect.clip,
            None,
            [color_to_linear(rect.color); 4],
        )
    }

    fn image(&mut self, list: &UiImageDrawList, index: usize) -> Result<(), UiRenderError> {
        let quad = list.quads[index];
        // Draw the *original* quad behind a tight scissor. Interpolation retains
        // the original UV interval even when a nested scroll crops both edges.
        let original = list.original[index];
        self.quad(
            original,
            quad.clip,
            Some(quad.image),
            [
                [0.0, 0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
                [1.0, 1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
            ],
        )
    }

    fn quad(
        &mut self,
        bounds: Rect,
        clip: Option<UiClipRect>,
        image: Option<UiImageId>,
        data: [[f32; 4]; 4],
    ) -> Result<(), UiRenderError> {
        let rect = self.scale.physical_rect(bounds)?;
        let clip = clip
            .map(|c| self.scale.physical_rect(c.bounds()))
            .transpose()?;
        let Some(scissor) = bounded_scissor(clip.map(UiClipRect::new), self.extent) else {
            return Ok(());
        };
        let area = Rect {
            origin: Point::new(scissor.x as i32, scissor.y as i32),
            size: Size::new(scissor.width, scissor.height),
        };
        if intersect_rectangles(rect, area).is_none() {
            return Ok(());
        }
        let start = self.vertices.len();
        if start.saturating_add(6) > self.max_vertices {
            return Err(UiRenderError::TooManyVertices);
        }
        let x = rect.origin.x;
        let y = rect.origin.y;
        let left = pixel_to_ndc(x, self.extent[0], false)?;
        let right = pixel_to_ndc(
            x.saturating_add_unsigned(rect.size.width),
            self.extent[0],
            false,
        )?;
        let top = pixel_to_ndc(y, self.extent[1], true)?;
        let bottom = pixel_to_ndc(
            y.saturating_add_unsigned(rect.size.height),
            self.extent[1],
            true,
        )?;
        let positions = [[left, top], [right, top], [right, bottom], [left, bottom]];
        self.vertices.extend([0, 1, 2, 0, 2, 3].map(|i| Vertex {
            position: positions[i],
            color: data[i],
        }));
        let end = self.vertices.len() as u32;
        let follows_text = self
            .runs
            .last()
            .is_some_and(|run| run.after == self.batches.len());
        if let Some(batch) = self.batches.last_mut()
            && !follows_text
            && batch.image == image
            && batch.scissor == scissor
        {
            batch.vertices.end = end;
        } else {
            self.batches.push(Batch {
                scissor,
                image,
                vertices: start as u32..end,
            });
            self.stats.geometry.draw_calls += 1;
        }
        if let Some(id) = image {
            self.visible.insert(id);
            self.stats.images += 1;
        } else {
            self.stats.geometry.rectangles += 1;
        }
        self.stats.geometry.triangles += 2;
        Ok(())
    }

    fn append(
        &mut self,
        list: &UiPaintList,
        images: bool,
        text: bool,
    ) -> Result<(), UiRenderError> {
        let mut next = 0;
        for &(after, ref slot) in &list.slots.positions {
            for rect in &list.rectangles.rectangles[next..after] {
                self.rectangle(rect)?;
            }
            next = after;
            match slot {
                Slot::Image(index) if images => self.image(&list.slots.images, *index)?,
                Slot::Text(id) if text => self.label(*id),
                _ => {}
            }
        }
        for rect in &list.rectangles.rectangles[next..] {
            self.rectangle(rect)?;
        }
        Ok(())
    }
}

impl UiRenderer {
    /// Number of live GPU bindings after the last textured pass.
    #[must_use]
    pub fn resident_images(&self) -> usize {
        self.images.len()
    }

    /// Retires all GPU bindings. CPU sources and current frame budgets remain
    /// unchanged. Visible sources are uploaded again on the next draw.
    pub fn invalidate_images(&mut self) {
        self.images.invalidate();
    }

    /// Draws only an existing image list, preserving source UVs and order.
    /// The origin is local to the frame's current viewport.
    ///
    /// # Errors
    ///
    /// Rejects missing visible images, invalid dimensions, exceeded budgets
    /// and incompatible targets before recording any draw.
    pub fn draw_images(
        &mut self,
        frame: &mut RenderFrame<'_>,
        list: &UiImageDrawList,
        images: &UiImages,
        scale: UiScale,
    ) -> Result<UiPaintStats, UiRenderError> {
        let mut geometry = Geometry::new(frame, scale)?;
        for index in 0..list.quads.len() {
            geometry.image(list, index)?;
        }
        self.record(frame, geometry, Some(images), |_, _| Ok(()))
    }

    /// Draws an ordered retained list without glyphs. Pass `None` to keep
    /// background-only image widgets in a host with no registered textures.
    ///
    /// # Errors
    ///
    /// Returns the same validation errors as [`Self::draw_images`].
    pub fn draw_paint_list<'a>(
        &mut self,
        frame: &mut RenderFrame<'_>,
        list: &UiPaintList,
        images: impl Into<Option<&'a UiImages>>,
        scale: UiScale,
    ) -> Result<UiPaintStats, UiRenderError> {
        let images = images.into();
        let mut geometry = Geometry::new(frame, scale)?;
        geometry.append(list, images.is_some(), false)?;
        self.record(frame, geometry, images, |_, _| Ok(()))
    }

    /// Draws ordered geometry and invokes the host's text renderer between
    /// runs. The callback receives adjacent text widget keys in paint order.
    /// Passing no registry explicitly selects background-only image widgets.
    ///
    /// # Errors
    ///
    /// Propagates [`Self::draw_images`] failures and text callback errors.
    pub fn draw_paint_list_with_text<E: From<UiRenderError>>(
        &mut self,
        frame: &mut RenderFrame<'_>,
        list: &UiPaintList,
        images: Option<&UiImages>,
        scale: UiScale,
        draw_text: impl FnMut(&mut RenderFrame<'_>, &[WidgetId]) -> Result<(), E>,
    ) -> Result<UiPaintStats, E> {
        let mut geometry = Geometry::new(frame, scale)?;
        geometry.append(list, images.is_some(), true)?;
        self.record(frame, geometry, images, draw_text)
    }

    fn record<E: From<UiRenderError>>(
        &mut self,
        frame: &mut RenderFrame<'_>,
        mut geometry: Geometry,
        images: Option<&UiImages>,
        mut draw_text: impl FnMut(&mut RenderFrame<'_>, &[WidgetId]) -> Result<(), E>,
    ) -> Result<UiPaintStats, E> {
        if !self.matches_frame(frame) {
            return Err(UiRenderError::IncompatibleTarget.into());
        }
        if let Some(images) = images {
            (geometry.stats.uploads, geometry.stats.uploaded_bytes) =
                self.images.prepare(frame, images, &geometry.visible)?;
        }
        let buffer = (!geometry.vertices.is_empty()).then(|| {
            frame
                .device()
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("UI ordered geometry"),
                    contents: bytemuck::cast_slice(&geometry.vertices),
                    usage: wgpu::BufferUsages::VERTEX,
                })
        });
        let mut first = 0;
        for run in &geometry.runs {
            self.draw_batches(frame, buffer.as_ref(), &geometry.batches[first..run.after])?;
            draw_text(frame, &geometry.labels[run.ids.clone()])?;
            first = run.after;
        }
        self.draw_batches(frame, buffer.as_ref(), &geometry.batches[first..])?;
        Ok(geometry.stats)
    }

    fn draw_batches(
        &self,
        frame: &mut RenderFrame<'_>,
        buffer: Option<&wgpu::Buffer>,
        batches: &[Batch],
    ) -> Result<(), UiRenderError> {
        let Some(buffer) = buffer.filter(|_| !batches.is_empty()) else {
            return Ok(());
        };
        let viewport = frame.viewport();
        let mut result = Ok(());
        frame.with_surface_pass(wgpu::LoadOp::Load, |pass| {
            pass.set_vertex_buffer(0, buffer.slice(..));
            for batch in batches {
                if let Some(id) = batch.image {
                    let Some((pipeline, binding)) = self.images.binding(id) else {
                        result = Err(UiImageError::Missing(id).into());
                        return;
                    };
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, binding, &[]);
                } else {
                    pass.set_pipeline(&self.pipeline);
                }
                let s = batch.scissor;
                pass.set_scissor_rect(viewport.x() + s.x, viewport.y() + s.y, s.width, s.height);
                pass.draw(batch.vertices.clone(), 0..1);
            }
        });
        result
    }
}
