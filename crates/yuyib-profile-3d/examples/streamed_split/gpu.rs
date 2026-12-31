use std::fmt;

use yuyib_profile_3d::{Game3dProfile, Game3dProfileError};
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_render_3d::{Game3dShading, LoadedGltfSceneRenderError, ModelUploadBudget3d};

use super::{LIMIT, Result, TRIANGLES, VERTICES};

pub(super) const BUDGET: ModelUploadBudget3d = ModelUploadBudget3d {
    maximum_primitives: 1,
    target_geometry_bytes: LIMIT as u64,
    maximum_texture_slots: 1,
    target_texture_bytes: 1024,
};

pub(super) fn check_rejection(target: &mut OffscreenRenderer, profile: &mut Game3dProfile) {
    target.render_frame(ClearColor::linear(0., 0., 0., 1.), |frame| {
        assert!(matches!(
            profile.prepare_for_frame(frame, BUDGET),
            Err(Game3dProfileError::NotReady)
        ));
        assert!(matches!(
            profile.render_map(frame),
            Err(Game3dProfileError::NotReady)
        ));
    });
}

pub(super) struct Picture {
    pub rgba: Vec<u8>,
    steps: Vec<u64>,
    draws: u64,
    texture_bytes: u64,
    colored: [usize; 2],
}

impl fmt::Display for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "frames={} frame_bytes={:?} draws={} texture_bytes={} colored={:?}",
            self.steps.len(),
            self.steps,
            self.draws,
            self.texture_bytes,
            self.colored
        )
    }
}

pub(super) fn publish(
    target: &mut OffscreenRenderer,
    profile: &mut Game3dProfile,
) -> Result<Picture> {
    let parts: Vec<_> = match profile.static_mesh_split() {
        Some(report) => report.parts().iter().map(|p| p.bytes as u64).collect(),
        None => vec![(VERTICES * 56 + TRIANGLES * 3 * 4) as u64],
    };
    let split = profile.static_mesh_split().is_some();
    let mut steps = Vec::new();
    let mut texture_bytes = 0;
    let mut bytes = 0;
    let mut draws = 0;
    let mut fraction = 0.;
    let total_bytes = parts.iter().sum::<u64>();
    for (index, expected) in parts.iter().copied().enumerate() {
        let mut submitted = None;
        target.render_frame(ClearColor::linear(0., 0., 0., 1.), |frame| {
            let progress = profile.prepare_for_frame(frame, BUDGET);
            submitted = Some((progress, profile.render_map(frame)));
        });
        let (progress, result) = submitted.ok_or("frame was not recorded")?;
        let progress = progress?;
        let step = progress.completed_geometry_bytes - bytes;
        steps.push(step);
        bytes += step;
        texture_bytes += progress.uploaded_texture_bytes;
        assert_eq!(step, expected);
        assert_eq!(progress.total_geometry_bytes, total_bytes);
        assert_eq!(progress.total_primitives, parts.len());
        assert_eq!(progress.completed_primitives, index + 1);
        assert!(progress.fraction() > fraction);
        fraction = progress.fraction();
        assert_eq!(fraction == 1., progress.ready);
        assert_eq!(progress.ready, index + 1 == parts.len());
        assert_eq!(progress.uploaded_oversized_primitive, !split);
        if split {
            assert!(step <= BUDGET.target_geometry_bytes);
        }
        if !progress.ready {
            assert!(matches!(
                result,
                Err(Game3dProfileError::MapRender(
                    LoadedGltfSceneRenderError::NotGpuReady
                ))
            ));
            continue;
        }
        let stats = result?;
        assert_eq!(stats.visible_models, 2);
        assert_eq!(stats.draw.triangles, 2 * TRIANGLES as u64);
        assert_eq!(stats.draw.cache_misses, 0);
        draws = stats.draw.draw_calls;
        assert_eq!(draws, 2 * parts.len() as u64);
        let textured = stats.shading == Game3dShading::Pbr;
        assert_eq!(progress.completed_texture_slots, usize::from(textured));
        // RGBA8 включает основной уровень 2x2 и его копию 1x1.
        assert_eq!(texture_bytes, if textured { (2 * 2 + 1) * 4 } else { 0 });
    }
    let rgba = target.capture_rgba8()?.into_pixels();
    let [width, height] = target.size().map(|n| n as usize);
    assert_eq!(rgba.len(), width * height * 4);
    let pixels = rgba.as_chunks::<4>().0;
    let mut colored = [0; 2];
    for (i, pixel) in pixels.iter().enumerate() {
        if pixel[..3] != [0, 0, 0] {
            colored[(i % width) / (width / 2)] += 1;
        }
    }
    assert!(
        colored.iter().all(|count| *count > 50_000),
        "empty half of the grid: {colored:?}"
    );
    // Центры четырёх квадратов с UV 0.25 и 0.75. Один из них
    // прозрачен у PBR с маской по обе стороны от оси отражения.
    for mirrored in [false, true] {
        let visible = [(115, 173), (345, 173), (115, 403), (345, 403)]
            .into_iter()
            .filter(|&(offset, y)| {
                let x = if mirrored {
                    width / 2 - 1 - offset
                } else {
                    width / 2 + offset
                };
                pixels[y * width + x][..3] != [0, 0, 0]
            })
            .count();
        assert_eq!(visible, if texture_bytes == 0 { 4 } else { 3 });
    }
    Ok(Picture {
        rgba,
        steps,
        draws,
        texture_bytes,
        colored,
    })
}
