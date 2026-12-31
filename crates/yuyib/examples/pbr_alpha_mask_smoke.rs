//! M2.4 smoke: PBR alpha MASK discards shading fragments and shadow cutouts.
//!
//! Use a ground-only reference and isolate the cube and its shadow in
//! separate positive controls. Below-cutoff MASK must match the reference.
//!
//! ```text
//! cargo run -p yuyib --example pbr_alpha_mask_smoke
//! ```

use std::{
    error::Error,
    path::PathBuf,
    time::{SystemTime, UNIX_EPOCH},
};

use yuyib::{
    image::write_png_rgba8,
    model::MeshPrimitive,
    render::{CapturedFrameRgba8, ClearColor, OffscreenRenderer},
    render_3d::{
        Camera3d, DepthLoad, DirectionalShadowCaster3d, DirectionalShadowConfig,
        FactorShadowCasterDraw, GpuDirectionalShadow, LambertLighting3d, MeshTransform3d,
        PbrAlphaMode3d, PbrLighting3d, PbrMaterial3d, PbrMeshRenderer3d,
    },
};

const WIDTH: u32 = 320;
const HEIGHT: u32 = 240;
const CLEAR: [f64; 4] = [0.08, 0.09, 0.11, 1.0];

fn changed_pixels(a: &CapturedFrameRgba8, b: &CapturedFrameRgba8, tolerance: u8) -> usize {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    a.pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.pixels().as_chunks::<4>().0)
        .filter(|(left, right)| (0..3).any(|i| left[i].abs_diff(right[i]) > tolerance))
        .count()
}

fn shadow_pixels(lit: &CapturedFrameRgba8, shadow: &CapturedFrameRgba8) -> usize {
    lit.pixels()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(shadow.pixels().as_chunks::<4>().0)
        .filter(|(a, b)| (0..3).all(|i| a[i].saturating_sub(b[i]) > 12))
        .count()
}

fn reference_camera() -> Camera3d {
    Camera3d::new(
        [3.0, 2.4, 3.6],
        [0.0, 0.2, 0.0],
        [0.0, 1.0, 0.0],
        45.0_f32.to_radians(),
        0.05,
        64.0,
    )
}

fn capture(
    gpu: &mut OffscreenRenderer,
    surface: Option<PbrMaterial3d>,
    caster: Option<PbrMaterial3d>,
) -> Result<CapturedFrameRgba8, Box<dyn Error>> {
    let cube = MeshPrimitive::cube(0.45)?;
    let ground = MeshPrimitive::cube(2.0)?;
    let camera = reference_camera();
    let light_dir = [-0.55, -1.0, -0.15];
    let direct =
        LambertLighting3d::artistic(light_dir, [1.0, 0.98, 0.94], 2.4, [0.02, 0.022, 0.025])?;
    let lighting = PbrLighting3d::from(direct).with_specular_ibl_strength(0.0);
    let shadow_config =
        DirectionalShadowConfig::new(512, [0.0, 0.5, 0.0], [4.0, 4.0, 6.0], 0.0015)?;
    let cube_model =
        MeshTransform3d::new([0.0, 0.45, 0.0], [0.0, 0.15, 0.0], [1.0, 1.0, 1.0]).matrix()?;
    let ground_model =
        MeshTransform3d::new([0.0, -2.0, 0.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]).matrix()?;
    let ground_mat = PbrMaterial3d::new([0.62, 0.64, 0.58, 1.0], 0.0, 0.9)?;

    let mut draw_error = None;
    let captured = gpu.render_and_capture_rgba8(
        ClearColor::linear(CLEAR[0], CLEAR[1], CLEAR[2], CLEAR[3]),
        |frame| {
            let meshes = PbrMeshRenderer3d::new_for_frame(frame);
            let casters = DirectionalShadowCaster3d::new_for_frame(frame);
            let shadow =
                match GpuDirectionalShadow::create_for_frame(frame, shadow_config, light_dir) {
                    Ok(shadow) => shadow,
                    Err(error) => {
                        draw_error = Some(error.to_string());
                        return;
                    }
                };
            let gpu_cube = match meshes.upload_mesh_for_frame(frame, &cube) {
                Ok(mesh) => mesh,
                Err(error) => {
                    draw_error = Some(error.to_string());
                    return;
                }
            };
            let gpu_ground = match meshes.upload_mesh_for_frame(frame, &ground) {
                Ok(mesh) => mesh,
                Err(error) => {
                    draw_error = Some(error.to_string());
                    return;
                }
            };
            let mut draws = vec![FactorShadowCasterDraw {
                mesh: &gpu_ground,
                model_matrix: ground_model,
                base_color: ground_mat.base_color(),
                alpha_cutoff: ground_mat.alpha_mode().shader_cutoff(),
            }];
            if let Some(material) = caster {
                draws.push(FactorShadowCasterDraw {
                    mesh: &gpu_cube,
                    model_matrix: cube_model,
                    base_color: material.base_color(),
                    alpha_cutoff: material.alpha_mode().shader_cutoff(),
                });
            }
            casters.draw_casters(frame, &shadow, &draws);
            if let Err(error) = meshes.draw_with_specular_ibl(
                frame,
                camera,
                &gpu_ground,
                ground_model,
                ground_mat,
                lighting,
                DepthLoad::Clear,
                false,
                None,
                Some(&shadow),
            ) {
                draw_error = Some(error.to_string());
                return;
            }
            let Some(occluder_mat) = surface else {
                return;
            };
            if let Err(error) = meshes.draw_with_specular_ibl(
                frame,
                camera,
                &gpu_cube,
                cube_model,
                occluder_mat,
                lighting,
                DepthLoad::Load,
                false,
                None,
                Some(&shadow),
            ) {
                draw_error = Some(error.to_string());
            }
        },
    )?;
    if let Some(error) = draw_error {
        return Err(error.into());
    }
    Ok(captured)
}

fn write_debug_png(frame: &CapturedFrameRgba8, tag: &str) -> Result<PathBuf, Box<dyn Error>> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let path = std::env::temp_dir().join(format!("yuyib_pbr_alpha_mask_smoke_{tag}_{stamp}.png"));
    write_png_rgba8(&path, frame.width(), frame.height(), frame.pixels())?;
    Ok(path)
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut gpu = OffscreenRenderer::new(WIDTH, HEIGHT)?;

    let opaque = PbrMaterial3d::new([0.85, 0.82, 0.78, 1.0], 0.05, 0.35)?;
    let masked = PbrMaterial3d::new([0.85, 0.82, 0.78, 0.2], 0.05, 0.35)?
        .with_alpha_mode(PbrAlphaMode3d::mask(0.5)?);

    let floor = capture(&mut gpu, None, None)?;
    let surface = capture(&mut gpu, Some(opaque), None)?;
    let shadow = capture(&mut gpu, None, Some(opaque))?;
    let cutout = capture(&mut gpu, Some(masked), Some(masked))?;
    let boundary = PbrMaterial3d::new([0.85, 0.82, 0.78, 0.5], 0.05, 0.35)?
        .with_alpha_mode(PbrAlphaMode3d::mask(0.5)?);
    let at_cutoff = capture(&mut gpu, Some(boundary), Some(boundary))?;
    let opaque_frame = capture(&mut gpu, Some(opaque), Some(opaque))?;

    // Coverage against the clear colour counts the floor even behind a discarded cube.
    let geometry = changed_pixels(&floor, &surface, 12);
    let shade = shadow_pixels(&floor, &shadow);
    let leaks = changed_pixels(&floor, &cutout, 1);
    let missing = changed_pixels(&opaque_frame, &at_cutoff, 1);
    if geometry < 512 || shade < 64 || leaks != 0 || missing != 0 {
        for (frame, label) in [
            (&floor, "ground"),
            (&surface, "surface"),
            (&shadow, "shadow"),
            (&cutout, "masked"),
            (&at_cutoff, "boundary"),
            (&opaque_frame, "opaque"),
        ] {
            eprintln!("{label}: {}", write_debug_png(frame, label)?.display());
        }
        return Err(format!("invalid PBR mask: geometry={geometry}, shadow={shade}, below_cutoff_errors={leaks}, at_cutoff_errors={missing}").into());
    }
    println!(
        "pbr_alpha_mask_smoke OK: geometry={geometry} shadow={shade} below_cutoff_errors={leaks} at_cutoff_errors={missing}"
    );
    Ok(())
}
