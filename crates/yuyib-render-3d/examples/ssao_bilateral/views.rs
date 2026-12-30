//! Compare a real PBR submission with each camera rendered to its own target.

use super::{CLEAR, Result, Scene, pixels};
use yuyib_render::{
    CapturedFrameRgba8, ColorPostProcess, OffscreenRenderer, RenderFrame, RenderViewport,
    TextureReadbackFormat, read_texture_rgba8, wgpu,
};
use yuyib_render_3d::{Camera3d, SsaoPolicy};

#[derive(Clone, Copy)]
struct View {
    area: RenderViewport,
    camera: Camera3d,
    policy: Option<SsaoPolicy>,
}

impl View {
    fn draw(self, scene: &mut Scene, frame: &mut RenderFrame<'_>) -> Result<()> {
        *scene.renderer.camera_mut() = self.camera;
        scene.renderer.set_ssao(self.policy);
        scene.draw(frame)?;
        Ok(())
    }
}

struct Shot {
    color: CapturedFrameRgba8,
    depth: Vec<Vec<u8>>,
}

fn render(
    gpu: &mut OffscreenRenderer,
    scene: &mut Scene,
    views: &[View],
    depth_copy: &wgpu::RenderPipeline,
) -> Result<Shot> {
    let mut recorded: Result<Vec<wgpu::Texture>> = Err("Кадр пропущен".into());
    gpu.render_frame(CLEAR, |frame| {
        recorded = (|| {
            if let [single] = views
                && [single.area.width(), single.area.height()] == frame.draw_size()
            {
                single.draw(scene, frame)?;
                return Ok(vec![pixels::copy_depth(frame, depth_copy)]);
            }
            for view in views {
                frame.with_viewport(view.area, |f| view.draw(scene, f))??;
            }
            // Reopen both views after the last camera, in the same submission.
            // A shared depth attachment would now contain only the last camera.
            let mut textures = Vec::with_capacity(views.len());
            for view in views {
                textures
                    .push(frame.with_viewport(view.area, |f| pixels::copy_depth(f, depth_copy))?);
            }
            Ok(textures)
        })();
    });
    let [width, height] = gpu.size();
    let mut depth = Vec::new();
    for texture in recorded? {
        depth.push(gpu.with_raw_gpu(|device, queue| {
            read_texture_rgba8(
                device,
                queue,
                &texture,
                width,
                height,
                TextureReadbackFormat::Rgba8,
            )
        })?);
    }
    Ok(Shot {
        color: gpu.capture_rgba8()?,
        depth,
    })
}

struct Reference {
    viewport: CapturedFrameRgba8,
    depth: Vec<u8>,
    rounding: u8,
}

fn reference(
    gpu: &mut OffscreenRenderer,
    scene: &mut Scene,
    view: View,
    depth_copy: &wgpu::RenderPipeline,
) -> Result<Reference> {
    let area = view.area;
    let [width, height] = gpu.size();
    let raw = View {
        policy: None,
        ..view
    };
    gpu.resize(area.width(), area.height())?;
    let plain = render(gpu, scene, &[raw], depth_copy)?;
    let single = render(gpu, scene, &[view], depth_copy)?;
    if plain.color == single.color || plain.depth != single.depth {
        return Err("SSAO должен менять цвет и сохранять глубину панелей".into());
    }
    gpu.resize(width, height)?;
    let plain_shifted = render(gpu, scene, &[raw], depth_copy)?;
    let shifted = render(gpu, scene, &[view], depth_copy)?;
    let mut rounding = 0;
    for y in 0..area.height() {
        for x in 0..area.width() {
            let from = (y * area.width() + x) as usize;
            let to = ((area.y() + y) * width + area.x() + x) as usize;
            let z = single.depth[0].as_chunks::<4>().0[from];
            if z != shifted.depth[0].as_chunks::<4>().0[to] {
                return Err(
                    format!("Глубина отдельной цели отличается в {area:?}, {x}, {y}").into(),
                );
            }
            for channel in 0..4 {
                let i = from * 4 + channel;
                let j = to * 4 + channel;
                let difference = |a: &Shot, b: &Shot| {
                    i16::from(a.color.pixels()[i]) - i16::from(b.color.pixels()[j])
                };
                let delta = difference(&single, &shifted);
                // Translating PBR geometry can round a colour channel by one
                // code on DX12. Only accept that same shift without SSAO.
                if delta != 0
                    && (channel == 3
                        || delta.abs() != 1
                        || delta != difference(&plain, &plain_shifted))
                {
                    return Err(format!(
                        "Цвет отдельной цели отличается в {area:?}, {x}, {y}, канал {channel}"
                    )
                    .into());
                }
                rounding = rounding.max(u8::from(delta != 0));
            }
        }
    }
    Ok(Reference {
        viewport: shifted.color,
        depth: shifted
            .depth
            .into_iter()
            .next()
            .ok_or("Нет снимка глубины")?,
        rounding,
    })
}

// The fixture draws only opaque panels. Uncovered fragments of the last
// camera keep the earlier colour, while its own depth remains clear there.
fn composite(
    expected: &mut [[u8; 4]],
    width: u32,
    area: RenderViewport,
    depth: &[u8],
    reference: &Reference,
) -> Result<()> {
    for y in area.y()..area.y() + area.height() {
        for x in area.x()..area.x() + area.width() {
            let i = (y * width + x) as usize;
            let pixel = reference.viewport.pixels().as_chunks::<4>().0[i];
            let z = reference.depth.as_chunks::<4>().0[i];
            if depth.as_chunks::<4>().0[i] != z {
                return Err(format!("Сосед изменил глубину в {area:?}, пиксель {x}, {y}").into());
            }
            if pixel[3] == 255 {
                if !(0.0..1.0).contains(&f32::from_le_bytes(z)) {
                    return Err("Нет глубины под панелью".into());
                }
                expected[i] = pixel;
            } else if z != 1.0_f32.to_le_bytes() {
                return Err("Изменена глубина фона".into());
            }
        }
    }
    Ok(())
}

fn pair(
    gpu: &mut OffscreenRenderer,
    scene: &mut Scene,
    views: [View; 2],
    depth_copy: &wgpu::RenderPipeline,
    overlap: bool,
) -> Result<u8> {
    let refs = [
        reference(gpu, scene, views[0], depth_copy)?,
        reference(gpu, scene, views[1], depth_copy)?,
    ];
    let clear = gpu.render_and_capture_rgba8(CLEAR, |_| {})?;
    let mut forward = None;
    for order in [[0, 1], [1, 0]] {
        let shot = render(gpu, scene, &order.map(|i| views[i]), depth_copy)?;
        let mut expected = clear.pixels().as_chunks::<4>().0.to_vec();
        for (z, i) in shot.depth.iter().zip(order) {
            composite(&mut expected, clear.width(), views[i].area, z, &refs[i])?;
        }
        if shot.color.pixels() != expected.as_flattened() {
            return Err(
                format!("Две камеры не совпали с отдельными видами, порядок {order:?}").into(),
            );
        }
        if let Some(first) = &forward
            && (first != &shot.color) != overlap
        {
            return Err("Неверная зависимость цвета от порядка камер".into());
        }
        forward = Some(shot.color);
    }
    Ok(refs[0].rounding.max(refs[1].rounding))
}

pub(super) fn check(gpu: &mut OffscreenRenderer) -> Result<()> {
    let depth_copy = pixels::pipeline(gpu, "copy_z", wgpu::TextureFormat::Rgba8Unorm);
    for hdr in [false, true] {
        gpu.set_color_post_process(
            hdr.then(|| ColorPostProcess::filmic().with_alpha_preservation(true)),
        );
        let mut scene = Scene::new()?;
        let first = View {
            area: RenderViewport::new(9, 11, 401, 245)?,
            camera: *scene.renderer.camera_mut(),
            policy: Some(SsaoPolicy::new(0.9, 0.02, 0.9, 8)?.with_bilateral(0.09)?),
        };
        let second = View {
            area: RenderViewport::new(410, 19, 317, 199)?,
            camera: Camera3d {
                position: [0.0, 0.0, 0.22],
                near: 0.35,
                far: 12.0,
                vertical_fov_radians: 1.48,
                ..first.camera
            },
            policy: Some(SsaoPolicy::new(0.44, 0.01, 0.65, 16)?.with_bilateral(0.04)?),
        };
        for (width, height, area, overlap) in [
            (845, 275, second.area, false),
            (833, 287, RenderViewport::new(410, 19, 402, 246)?, false),
            (741, 271, RenderViewport::new(187, 47, 317, 199)?, true),
        ] {
            gpu.resize(width, height)?;
            let views = [first, View { area, ..second }];
            let delta = pair(gpu, &mut scene, views, &depth_copy, overlap)?;
            println!(
                "Камеры  {width} × {height}  HDR {hdr}  перекрытие {overlap}  ΔRGB с отдельной целью {delta}  влияние соседа 0  глубина совпала"
            );
        }
    }
    gpu.set_color_post_process(None);
    Ok(())
}
