//! Два вида анимированной сетки и карты теней на GPU без окна и файлов.

mod depth;
mod reference;
mod rig;
#[cfg(test)]
mod tests;
mod world;

use yuyib_gltf::{AnimationClipIndex, AnimationSnapshot, ImportedAsset, sample_animation};
use yuyib_model::AlphaMode;
use yuyib_model_assets::ModelTextureLoader;
use yuyib_render::{ClearColor, OffscreenRenderer, RenderViewport};
use yuyib_render_3d::{Camera3d, DepthLoad, GltfAnimationPreviewGpu, ModelUploadBudget3d};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

const W: u32 = 256;
const H: u32 = 224;
const CLEAR: ClearColor = ClearColor::linear(0.0, 0.0, 0.0, 1.0);

fn camera(i: usize) -> Camera3d {
    Camera3d::new(
        if i == 0 {
            [1.6, 3.8, 5.0]
        } else {
            [-2.2, 3.4, 4.7]
        },
        [0.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
        0.79,
        0.1,
        50.0,
    )
}

fn viewport(i: usize) -> RenderViewport {
    RenderViewport::new(if i == 0 { 0 } else { W }, 0, W, H).unwrap()
}

struct Fixture {
    target: OffscreenRenderer,
    asset: ImportedAsset,
    poses: [AnimationSnapshot; 2],
    gpu: GltfAnimationPreviewGpu,
}

impl Fixture {
    fn new(mode: AlphaMode) -> Result<Self> {
        let asset = rig::rig(mode)?;
        let clip = AnimationClipIndex::new(0);
        let poses = [
            sample_animation(&asset.scene, clip, 0.0)?,
            sample_animation(&asset.scene, clip, 1.0)?,
        ];
        assert_ne!(poses[0].skin_palettes(), poses[1].skin_palettes());
        let mut target = OffscreenRenderer::new(2 * W, H)?;
        let gpu = Self::prepare(&mut target, &asset)?;
        Ok(Self {
            target,
            asset,
            poses,
            gpu,
        })
    }

    fn prepare(
        target: &mut OffscreenRenderer,
        asset: &ImportedAsset,
    ) -> Result<GltfAnimationPreviewGpu> {
        let loader = ModelTextureLoader::new(env!("CARGO_MANIFEST_DIR"))?;
        let mut gpu = GltfAnimationPreviewGpu::new(loader.prepare(&asset.model)?).with_lighting(
            yuyib_render_3d::LambertLighting3d::artistic(
                [0.6, -1.0, -0.5],
                [1.0; 3],
                0.65,
                [0.35; 3],
            )?,
        );
        target.render_and_capture_rgba8(CLEAR, |frame| {
            assert!(
                gpu.prepare_for_frame(
                    frame,
                    &asset.model,
                    &asset.scene,
                    ModelUploadBudget3d::default()
                )
                .unwrap()
            );
        })?;
        Ok(gpu)
    }

    fn preview(&mut self, order: &[usize]) -> Result<Vec<u8>> {
        let result = self.target.render_and_capture_rgba8(CLEAR, |frame| {
            for &i in order {
                frame
                    .with_viewport(viewport(i), |view| {
                        self.gpu
                            .draw(
                                view,
                                camera(i),
                                &self.asset.scene,
                                &self.poses[i],
                                DepthLoad::Clear,
                            )
                            .unwrap();
                    })
                    .unwrap();
            }
        })?;
        Ok(result.into_pixels())
    }
}

fn joined(left: &[u8], right: &[u8]) -> Vec<u8> {
    let stride = W as usize * 4;
    let mut both = left.to_vec();
    for (row, other) in both
        .chunks_exact_mut(2 * stride)
        .zip(right.chunks_exact(2 * stride))
    {
        row[stride..].copy_from_slice(&other[stride..]);
    }
    both
}

fn assert_same(a: &[u8], b: &[u8]) {
    assert_eq!(a.len(), b.len());
    let errors = a
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.as_chunks::<4>().0)
        .filter(|(l, r)| l != r)
        .count();
    assert_eq!(errors, 0, "different GPU pixels");
}

fn verify_preview(fixture: &mut Fixture) -> Result<()> {
    let expected = joined(&fixture.preview(&[0])?, &fixture.preview(&[1])?);
    assert!(
        expected
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 128)
            .count()
            > 200
    );
    assert!(
        expected
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > 128)
            .count()
            > 200
    );
    for order in [[0, 1], [1, 0]] {
        assert_same(&fixture.preview(&order)?, &expected);
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut fixture = Fixture::new(AlphaMode::Mask { cutoff: 0.5 })?;
    verify_preview(&mut fixture)?;
    world::verify(&mut fixture)?;
    if std::env::args_os().skip(1).any(|arg| arg == "--bench") {
        world::measure(&mut fixture)?;
    }
    Ok(())
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn skin_preview_preserves_both_poses_and_cameras() -> Result<()> {
    let mut fixture = Fixture::new(AlphaMode::Mask { cutoff: 0.5 })?;
    verify_preview(&mut fixture)
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn skinned_poses_reach_both_shadow_layers_and_receivers() -> Result<()> {
    let mut fixture = Fixture::new(AlphaMode::Mask { cutoff: 0.5 })?;
    world::verify(&mut fixture)
}
