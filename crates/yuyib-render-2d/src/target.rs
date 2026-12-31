//! Внеэкранная цель для спрайтов и света с явной сменой размера.

use std::{error::Error, fmt};

use crate::FrameDevice2d;

use yuyib_render::{
    ClearColor, FrameRenderTarget, FrameRenderTargetError, MAX_OFFSCREEN_DIMENSION, RenderFrame,
    wgpu,
};

/// Отказ до записи команд в цель.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SpriteTargetError2d {
    /// Нулевая сторона или несовместимый формат вложенного кадра.
    Frame(FrameRenderTargetError),
    /// Превышен предел устройства или [`MAX_OFFSCREEN_DIMENSION`].
    DimensionLimit {
        /// Запрошенные ширина и высота.
        size: [u32; 2],
        /// Максимум для каждой стороны в физических пикселях.
        limit: u32,
    },
    /// Цель превышает заданный приложением бюджет площади.
    PixelLimit {
        /// Площадь запроса в пикселях.
        required: u64,
        /// Разрешённое число пикселей.
        limit: u64,
    },
    /// Цель создана на другом устройстве.
    IncompatibleDevice,
}

impl fmt::Display for SpriteTargetError2d {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Frame(error) => error.fmt(f),
            Self::DimensionLimit {
                size: [w, h],
                limit,
            } => {
                write!(f, "2D target {w}x{h} exceeds dimension limit {limit}")
            }
            Self::PixelLimit { required, limit } => {
                write!(f, "2D target needs {required} pixels, limit is {limit}")
            }
            Self::IncompatibleDevice => f.write_str("2D target belongs to another device"),
        }
    }
}

impl Error for SpriteTargetError2d {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Frame(error) => Some(error),
            _ => None,
        }
    }
}

fn extent(
    size: [u32; 2],
    device_limit: u32,
    max_pixels: u64,
) -> Result<wgpu::Extent3d, SpriteTargetError2d> {
    let [width, height] = size;
    if size.contains(&0) {
        return Err(SpriteTargetError2d::Frame(FrameRenderTargetError::Empty {
            size,
        }));
    }
    let limit = device_limit.min(MAX_OFFSCREEN_DIMENSION);
    if width.max(height) > limit {
        return Err(SpriteTargetError2d::DimensionLimit { size, limit });
    }
    let required = u64::from(width) * u64::from(height);
    if required > max_pixels {
        return Err(SpriteTargetError2d::PixelLimit {
            required,
            limit: max_pixels,
        });
    }
    Ok(wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    })
}

/// Текстура цвета и совместимая глубина для [`RenderFrame::with_render_target`].
/// Размер задаётся в физических пикселях независимо от размера родительского кадра.
/// После смены размера обновите привязки, использующие [`Self::view`].
/// После смены устройства, перемещения хоста или смены формата создайте новую цель.
///
/// ```no_run
/// # use yuyib_render::{ClearColor, RenderFrame};
/// # use yuyib_render_2d::{SpriteTarget2d, SpriteTargetError2d};
/// # fn example(frame: &mut RenderFrame<'_>) -> Result<(), SpriteTargetError2d> {
/// let mut target = SpriteTarget2d::new_for_frame(frame, [1920, 1080], 1920 * 1080)?;
/// let clear = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
/// target.resize([962, 542])?;
/// target.record(frame, clear, |scene| {
///     assert_eq!(scene.draw_size(), [962, 542]);
/// })?;
/// # Ok(())
/// # }
/// ```
pub struct SpriteTarget2d {
    owner: FrameDevice2d,
    max_pixels: u64,
    color: wgpu::Texture,
    view: wgpu::TextureView,
    depth: wgpu::TextureView,
    depth_format: wgpu::TextureFormat,
}

impl SpriteTarget2d {
    /// Использует устройство и форматы кадра. Бюджет относится к одной цели,
    /// без учёта старых текстур, удерживаемых командами или привязками.
    ///
    /// # Errors
    ///
    /// Отклоняет нулевую сторону, превышение лимита размера или площади до выделения текстур.
    pub fn new_for_frame(
        frame: &RenderFrame<'_>,
        size: [u32; 2],
        max_pixels: u64,
    ) -> Result<Self, SpriteTargetError2d> {
        Self::allocate(
            FrameDevice2d::new(frame),
            frame.surface_format(),
            frame.depth_format(),
            size,
            max_pixels,
        )
    }

    fn allocate(
        owner: FrameDevice2d,
        color_format: wgpu::TextureFormat,
        depth_format: wgpu::TextureFormat,
        size: [u32; 2],
        max_pixels: u64,
    ) -> Result<Self, SpriteTargetError2d> {
        let device = &owner.device;
        let size = extent(size, device.limits().max_texture_dimension_2d, max_pixels)?;
        let texture = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let color = texture(
            "2D target color",
            color_format,
            attachment | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let depth = texture("2D target depth", depth_format, attachment);
        Ok(Self {
            owner,
            max_pixels,
            view: color.create_view(&Default::default()),
            color,
            depth: depth.create_view(&Default::default()),
            depth_format,
        })
    }

    /// Ширина и высота текущей цели.
    #[must_use]
    pub fn size(&self) -> [u32; 2] {
        [self.color.width(), self.color.height()]
    }

    /// Меняет обе текстуры. При том же размере возвращает `false` без выделений.
    ///
    /// # Errors
    ///
    /// При отказе по размеру или бюджету сохраняет прежнюю цель и её содержимое.
    pub fn resize(&mut self, size: [u32; 2]) -> Result<bool, SpriteTargetError2d> {
        if size == self.size() {
            return Ok(false);
        }
        *self = Self::allocate(
            self.owner.clone(),
            self.color.format(),
            self.depth_format,
            size,
            self.max_pixels,
        )?;
        Ok(true)
    }

    /// Цвет для копирования. Чтение через [`yuyib_render::read_texture_rgba8`]
    /// для форматов RGBA8 и BGRA8 выполняйте после отправки родительского кадра.
    #[must_use]
    pub fn texture(&self) -> &wgpu::Texture {
        &self.color
    }

    /// Цвет для выборки в последующем проходе.
    #[must_use]
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// Очищает цвет и записывает вложенный кадр с полным viewport цели.
    /// Возвращает результат функции без отдельного submit и ожидания GPU.
    ///
    /// # Errors
    ///
    /// Если устройство или форматы отличаются, функция рисования не вызывается.
    pub fn record<R>(
        &self,
        frame: &mut RenderFrame<'_>,
        clear: ClearColor,
        draw: impl FnOnce(&mut RenderFrame<'_>) -> R,
    ) -> Result<R, SpriteTargetError2d> {
        if !self.owner.accepts(frame) {
            return Err(SpriteTargetError2d::IncompatibleDevice);
        }
        let target = FrameRenderTarget::new(
            &self.view,
            &self.depth,
            self.size(),
            self.color.format(),
            self.depth_format,
        )
        .map_err(SpriteTargetError2d::Frame)?;
        frame
            .with_render_target(target, |scene| {
                scene.with_surface_pass(wgpu::LoadOp::Clear(clear.into()), |_| {});
                draw(scene)
            })
            .map_err(SpriteTargetError2d::Frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_and_work_limits_precede_allocation() {
        let max = MAX_OFFSCREEN_DIMENSION;
        for size in [[0, 1], [1, 0], [0, 0]] {
            assert_eq!(
                extent(size, max, 0),
                Err(SpriteTargetError2d::Frame(FrameRenderTargetError::Empty {
                    size
                }))
            );
        }
        for (size, device_limit, limit) in [
            ([1, 257], 256, 256),
            ([u32::MAX; 2], u32::MAX, max),
            ([max + 1, 1], u32::MAX, max),
        ] {
            assert_eq!(
                extent(size, device_limit, u64::MAX),
                Err(SpriteTargetError2d::DimensionLimit { size, limit })
            );
        }
        let pixels = 1920 * 1080;
        assert_eq!(
            extent([1920, 1080], max, pixels - 1),
            Err(SpriteTargetError2d::PixelLimit {
                required: pixels,
                limit: pixels - 1,
            })
        );
        assert_eq!(extent([1920, 1080], max, pixels).unwrap().height, 1080);
    }

    #[test]
    #[ignore = "requires a DX12 or Vulkan adapter"]
    fn offscreen_resize_retains_pending_passes_and_rejects_foreign_devices() {
        use yuyib_render::{OffscreenRenderer, TextureReadbackFormat, read_texture_rgba8};

        let black = ClearColor::linear(0.0, 0.0, 0.0, 1.0);
        let mut host = OffscreenRenderer::new(1, 1).unwrap();
        let mut captures = Vec::new();
        let mut saved = None;
        host.render_frame(black, |frame| {
            let mut target = SpriteTarget2d::new_for_frame(frame, [5, 3], 15).unwrap();
            for (size, color, expected) in [
                (
                    [5, 3],
                    ClearColor::linear(1.0, 0.0, 0.0, 1.0),
                    [255, 0, 0, 255],
                ),
                (
                    [3, 2],
                    ClearColor::linear(0.0, 1.0, 0.0, 1.0),
                    [0, 255, 0, 255],
                ),
                (
                    [5, 3],
                    ClearColor::linear(0.0, 0.0, 1.0, 1.0),
                    [0, 0, 255, 255],
                ),
            ] {
                target.resize(size).unwrap();
                target
                    .record(frame, color, |pass| {
                        assert_eq!(pass.draw_size(), size);
                        pass.with_surface_pass_with_depth(
                            wgpu::LoadOp::Load,
                            wgpu::LoadOp::Clear(1.0),
                            |_| {},
                        );
                    })
                    .unwrap();
                assert_eq!(frame.draw_size(), [1, 1]);
                captures.push((target.texture().clone(), size, expected));
            }
            saved = Some(target);
        });
        host.with_raw_gpu(|device, queue| {
            for (texture, [width, height], color) in captures {
                let bytes = read_texture_rgba8(
                    device,
                    queue,
                    &texture,
                    width,
                    height,
                    TextureReadbackFormat::Rgba8,
                )
                .unwrap();
                assert_eq!(bytes, color.repeat((width * height) as usize));
            }
        });
        let target = saved.unwrap();
        OffscreenRenderer::new(1, 1)
            .unwrap()
            .render_frame(black, |frame| {
                assert_eq!(
                    target.record(frame, black, |_| panic!("foreign frame")),
                    Err::<(), _>(SpriteTargetError2d::IncompatibleDevice)
                );
            });
    }
}
