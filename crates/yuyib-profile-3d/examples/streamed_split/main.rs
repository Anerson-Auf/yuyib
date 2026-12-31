//! Сравнение исходного GLB, кэша импорта и готовых частей по `1 МиБ`.

mod gpu;
#[path = "../../../yuyib-gltf/examples/split_static/grid.rs"]
mod grid;
mod static_file;
#[cfg(test)]
mod tests;

use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use yuyib_assets::CookCache;
use yuyib_game_3d::SceneBounds3d;
use yuyib_gltf::{
    ImportOptions, MeshSplitLimits, MeshSplitReport, cook_key_for_gltf_source,
    decode_imported_asset,
};
use yuyib_model::MeshPrimitiveRef;
use yuyib_physics::{Ray3d, TriangleMeshRayHit3d, Vec3};
use yuyib_profile_3d::{Game3dProfile, Game3dProfileConfig, Game3dProfileError};
use yuyib_render::OffscreenRenderer;
use yuyib_render_3d::{
    Camera3d, Game3dSceneConfig, Game3dShading, GltfSceneColliderLayer3d,
    GltfSceneColliderLayerId3d, GltfSceneCollisionConfig3d, GltfSceneCollisionNameMatch3d,
    GltfSceneCollisionPredicate3d, GltfSceneCollisionSelector3d, GltfSceneLoadConfig,
    LoadedGltfScene,
};

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;
const LIMIT: usize = 1024 * 1024;
const CELLS: u16 = 256;
const VERTICES: usize = 257 * 257;
const TRIANGLES: usize = 256 * 256 * 2;
const TIMEOUT: Duration = Duration::from_secs(60);

struct Fixture(PathBuf);

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture() -> Result<Fixture> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let root = std::env::temp_dir().join(format!("yuyib-streamed-{}-{stamp}", std::process::id()));
    fs::create_dir(&root)?;
    Ok(Fixture(root))
}

fn main() -> Result {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    match args.as_slice() {
        [] => {
            let fixture = fixture()?;
            run(&fixture.0, false)
        }
        [mode, dir] if mode == "--write" => {
            let root = Path::new(dir);
            fs::create_dir(root)?;
            for case in static_file::GRIDS {
                case.build(root, &case.source()?)?;
            }
            Ok(())
        }
        [mode, dir] if mode == "--read" => run(Path::new(dir), true),
        _ => Err("usage: streamed_split [--write NEW_DIR | --read DIR]".into()),
    }
}

fn run(root: &Path, cooked_only: bool) -> Result {
    let mut gpu = OffscreenRenderer::new(1024, 576)?;
    let info = gpu.with_raw_gpu(|device, _| device.adapter_info());
    println!(
        "backend={:?} type={:?} limit={LIMIT}",
        info.backend, info.device_type
    );
    for case in static_file::GRIDS {
        let config = profile_config(root, case.shading, case.material)?;
        if cooked_only {
            case.load(&mut gpu, root, config)?;
        } else {
            check(&mut gpu, root, case, config)?;
        }
    }
    Ok(())
}

fn profile_config(
    root: &Path,
    shading: Game3dShading,
    material: &str,
) -> Result<Game3dProfileConfig> {
    let camera = Camera3d::new(
        [-5., 160., 132.],
        [-5., 0., 132.],
        [0., 0., -1.],
        std::f32::consts::FRAC_PI_2,
        0.1,
        600.,
    );
    let layer = GltfSceneColliderLayer3d::new(
        GltfSceneColliderLayerId3d::new("floor")?,
        GltfSceneCollisionSelector3d::all([GltfSceneCollisionPredicate3d::MaterialName(
            GltfSceneCollisionNameMatch3d::exact(material)?,
        )]),
    );
    Ok(Game3dProfileConfig::new(root)
        .with_scene(
            Game3dSceneConfig::default()
                .with_camera(camera)
                .with_shading(shading),
        )
        .with_load(
            GltfSceneLoadConfig::default()
                .with_semantic_collision(GltfSceneCollisionConfig3d::new([layer])?),
        ))
}

fn check(
    gpu: &mut OffscreenRenderer,
    root: &Path,
    case: static_file::Grid,
    base: Game3dProfileConfig,
) -> Result {
    let glb = case.source()?;
    let path = root.join("grid.glb");
    fs::write(&path, &glb)?;
    let shading = case.shading;
    let mut config = base.clone();
    config.load = config.load.with_material_policy(case.policy());
    println!("{shading:?} glb_bytes={} vertices={VERTICES}", glb.len());
    let original = capture(gpu, &path, config.clone(), "original")?;
    assert!(original.report.is_none());
    let cache = CookCache::new(root.join("cache"));
    let key = cook_key_for_gltf_source(&glb, &ImportOptions::default());
    config.load = config.load.with_cook_cache(cache.clone());
    let limits = static_file::limits();
    let split = config.clone().with_static_mesh_split(limits);

    let cold = capture(gpu, &path, split.clone(), "cold")?;
    let cooked = cache.get(&key)?.ok_or("missing source cache entry")?.bytes;
    let asset = decode_imported_asset(&cooked)?;
    assert_eq!(asset.model.meshes()[0].primitives().len(), 1);
    assert_eq!(
        asset
            .model
            .material_usage()
            .users_of_named("surface")
            .unwrap()
            .len(),
        1
    );
    let warm = capture(gpu, &path, split, "warm")?;
    let report = cold.report.as_ref().ok_or("missing split report")?;
    assert_eq!(warm.report, cold.report);
    assert_eq!(report.source_vertices, VERTICES);
    assert_eq!(report.parts_for(MeshPrimitiveRef::mesh(0)).len(), 6);
    assert_eq!(report.parts().last().unwrap().triangles.end, TRIANGLES);

    case.build(root, &glb)?;
    let prebuilt = case.load(gpu, root, base)?;
    assert_eq!(prebuilt.report, cold.report);
    for other in [&cold, &warm, &prebuilt] {
        assert_eq!(original.bounds, other.bounds);
        assert!(original.hits == other.hits, "ray hits changed");
        assert_eq!(original.rgba.len(), other.rgba.len());
        let changed = original
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .zip(other.rgba.as_chunks::<4>().0)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(changed, 0);
    }
    let parts = report.parts().len();
    let mut denied = Game3dProfile::new(config.with_static_mesh_split(MeshSplitLimits {
        max_parts: parts - 1,
        ..limits
    }))?;
    denied.start_gltf(&path)?;
    let Err(Game3dProfileError::LoadFailed { message }) = denied.wait_ready(TIMEOUT) else {
        return Err("expected a part limit error".into());
    };
    assert!(message.contains("max_parts"), "{message}");
    assert!(denied.loaded().is_none() && denied.static_mesh_split().is_none());
    gpu::check_rejection(gpu, &mut denied);
    assert!(cache.get(&key)?.unwrap().bytes == cooked);
    println!(
        "changed_pixels=0 rays={} bounds=equal cooked_bytes={} duplicates={} rejected_max_parts={}",
        warm.hits.len(),
        cooked.len(),
        report.duplicate_vertices,
        parts - 1
    );
    Ok(())
}

struct Capture {
    report: Option<MeshSplitReport>,
    bounds: SceneBounds3d,
    hits: Vec<[TriangleMeshRayHit3d; 2]>,
    rgba: Vec<u8>,
}

fn capture(
    gpu: &mut OffscreenRenderer,
    path: &Path,
    config: Game3dProfileConfig,
    label: &str,
) -> Result<Capture> {
    let mut profile = Game3dProfile::new(config)?;
    let start = Instant::now();
    if label == "cooked" {
        profile.start_cooked_static(path)?;
    } else {
        profile.start_gltf(path)?;
    }
    let scene = profile.wait_ready(TIMEOUT)?;
    let ms = start.elapsed().as_secs_f64() * 1000.;
    let hit = scene
        .diagnostics()
        .iter()
        .any(|d| d.code == "gltf-cook-cache-hit");
    assert_eq!(hit, label == "warm");
    let cooked = scene
        .diagnostics()
        .iter()
        .any(|d| d.code == "gltf-static-cooked");
    let split = scene
        .diagnostics()
        .iter()
        .any(|d| d.code == "gltf-static-mesh-split");
    assert_eq!(cooked, label == "cooked");
    assert_eq!(split, matches!(label, "warm" | "cold"));
    let bounds = scene.bounds().bounds().ok_or("missing scene bounds")?;
    assert_eq!(bounds.minimum(), [-261., 0., 4.]);
    assert_eq!(bounds.maximum(), [251., 0., 260.]);
    let hits = rays(scene)?;
    let report = profile.static_mesh_split().cloned();
    let frame = gpu::publish(gpu, &mut profile)?;
    println!("{label} hit={hit} load_ms={ms:.2} {frame}");
    Ok(Capture {
        report,
        bounds,
        hits,
        rgba: frame.rgba,
    })
}

fn rays(scene: &LoadedGltfScene) -> Result<Vec<[TriangleMeshRayHit3d; 2]>> {
    let world = scene.collider().ok_or("missing collider")?;
    let layer = scene
        .collider_layer(&GltfSceneColliderLayerId3d::new("floor")?)
        .ok_or("missing layer")?;
    for collider in [world, layer] {
        assert_eq!(collider.triangle_count(), 2 * TRIANGLES);
        let outside = Ray3d::new(Vec3::new(252., 10., 5.), Vec3::new(0., -1., 0.))?;
        assert!(collider.mesh().raycast(outside, 20.)?.is_none());
    }

    let mut hits = Vec::new();
    for row in 0..CELLS {
        let x = f32::from((row * 67) % CELLS) + 0.25;
        for side in [-1., 1.] {
            let at = Vec3::new(-5. + side * x, 10., 4.375 + f32::from(row));
            let ray = Ray3d::new(at, Vec3::new(0., -1., 0.))?;
            let hit = world.mesh().raycast(ray, 20.)?.ok_or("ray missed grid")?;
            assert_eq!(hit.position, Vec3::new(at.x, 0., at.z));
            let semantic = layer.mesh().raycast(ray, 20.)?.ok_or("ray missed layer")?;
            // Слой обходит узлы glTF, общий коллайдер обходит сущности.
            // Глобальные номера сверяем для каждого коллайдера с его исходной версией.
            assert_eq!(hit.triangle % TRIANGLES, semantic.triangle % TRIANGLES);
            assert_eq!(hit.position, semantic.position);
            assert_eq!(hit.normal, semantic.normal);
            assert_eq!(hit.distance, semantic.distance);
            hits.push([hit, semantic]);
        }
    }
    Ok(hits)
}
