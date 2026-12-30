use super::*;

#[test]
fn cache_keeps_the_source_and_recovery_replaces_the_report() -> Result {
    let dir = fixture()?;
    let path = dir.0.join("grid.glb");
    fs::write(&path, grid::glb(2)?)?;
    let cache = CookCache::new(dir.0.join("cache"));
    let base = Game3dProfileConfig::new(&dir.0)
        .with_load(GltfSceneLoadConfig::default().with_cook_cache(cache));
    let limits = MeshSplitLimits {
        max_indices_per_part: 6,
        ..Default::default()
    };
    let mut profile = Game3dProfile::new(base.clone().with_static_mesh_split(limits))?;
    profile.start_gltf(&path)?;
    profile.wait_ready(TIMEOUT)?;
    let split = profile.take_loaded().unwrap();
    assert_eq!(split.static_mesh_split().unwrap().parts().len(), 4);
    assert!(profile.static_mesh_split().is_none());
    let mut plain = Game3dProfile::new(base.clone())?;
    plain.start_gltf(&path)?;
    let scene = plain.wait_ready(TIMEOUT)?;
    assert!(
        scene
            .diagnostics()
            .iter()
            .any(|d| d.code == "gltf-cook-cache-hit")
    );
    assert!(scene.static_mesh_split().is_none());
    assert_eq!(
        scene.models().get(scene.model()).unwrap().meshes()[0]
            .primitives()
            .len(),
        1
    );

    assert!(matches!(
        plain.start_cooked_static(&path),
        Err(yuyib_render_3d::GltfSceneLoadStartError::CookedOption(
            "with_cook_cache"
        ))
    ));
    assert!(plain.loaded().is_some());
    let mut limited = Game3dProfile::new(base.with_static_mesh_split(MeshSplitLimits {
        max_parts: 1,
        ..limits
    }))?;
    limited.start_gltf(&path)?;
    assert!(matches!(limited.wait_ready(TIMEOUT),
        Err(Game3dProfileError::LoadFailed { message }) if message.contains("max_parts")));
    assert!(limited.loaded().is_none());
    fs::write(&path, grid::glb(1)?)?;
    limited.start_gltf(&path)?;
    limited.wait_ready(TIMEOUT)?;
    let parts = limited.static_mesh_split().unwrap().parts();
    assert_eq!(parts.len(), 1);
    assert!(!parts[0].remapped);
    Ok(())
}

#[test]
fn ready_file_requires_no_source_and_limits_never_repack_it() -> Result {
    let dir = fixture()?;
    let path = dir.0.join("only.y3sp");
    let cooker = yuyib_gltf::StaticSceneCookConfig {
        split: MeshSplitLimits {
            max_indices_per_part: 6,
            ..MeshSplitLimits::default()
        },
        ..yuyib_gltf::StaticSceneCookConfig::default()
    };
    let bytes = cooker.cook(&grid::glb(2)?, None)?;
    fs::write(&path, &bytes)?;
    let base = Game3dProfileConfig::new(&dir.0);
    let mut profile = Game3dProfile::new(base.clone())?;
    profile.start_cooked_static(&path)?;
    profile.wait_ready(TIMEOUT)?;
    let report = profile.static_mesh_split().unwrap();
    assert_eq!(report.parts().len(), 4);
    assert_eq!(report.parts()[3].triangles, 6..8);
    assert_eq!(fs::read_dir(&dir.0)?.count(), 1);
    let mut denied = Game3dProfile::new(base.with_static_mesh_split(MeshSplitLimits {
        max_parts: 3,
        ..MeshSplitLimits::default()
    }))?;
    denied.start_cooked_static(&path)?;
    assert!(matches!(denied.wait_ready(TIMEOUT),
        Err(Game3dProfileError::LoadFailed { message }) if message.contains("max_parts")));
    assert!(denied.loaded().is_none());
    fs::write(&path, &bytes[..bytes.len() - 1])?;
    profile.start_cooked_static(&path)?;
    assert!(matches!(profile.wait_ready(TIMEOUT),
        Err(Game3dProfileError::LoadFailed { message }) if message.contains("checksum")));
    assert!(profile.loaded().is_none() && profile.static_mesh_split().is_none());
    fs::write(&path, bytes)?;
    profile.start_cooked_static(&path)?;
    profile.wait_ready(TIMEOUT)?;
    assert_eq!(profile.static_mesh_split().unwrap().parts().len(), 4);
    Ok(())
}

#[test]
#[ignore = "requires a native GPU"]
fn partial_and_complete_cooked_uploads_do_not_leak_into_plain_glb() -> Result {
    let dir = fixture()?;
    let raw = dir.0.join("one.glb");
    let prepared = dir.0.join("parts.y3sp");
    fs::write(&raw, grid::glb(1)?)?;
    let cooker = yuyib_gltf::StaticSceneCookConfig {
        split: MeshSplitLimits {
            max_indices_per_part: 3,
            ..MeshSplitLimits::default()
        },
        ..yuyib_gltf::StaticSceneCookConfig::default()
    };
    fs::write(&prepared, cooker.cook(&grid::glb(2)?, None)?)?;
    let mut target = OffscreenRenderer::new(32, 32)?;
    for shading in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let config = Game3dProfileConfig::new(&dir.0)
            .with_scene(Game3dSceneConfig::default().with_shading(shading))
            .with_load(GltfSceneLoadConfig::default().with_texture_preparation(false));
        let mut profile = Game3dProfile::new(config)?;
        for (cooked, frames) in [(true, 1), (false, 1), (true, 8), (false, 1)] {
            if cooked {
                profile.start_cooked_static(&prepared)?;
            } else {
                profile.start_gltf(&raw)?;
            }
            profile.wait_ready(TIMEOUT)?;
            assert_eq!(profile.static_mesh_split().is_some(), cooked);
            let parts = if cooked { 8 } else { 1 };
            for current in 1..=frames {
                let mut step = None;
                target.render_frame(yuyib_render::ClearColor::linear(0., 0., 0., 1.), |frame| {
                    step = Some(profile.prepare_for_frame(frame, gpu::BUDGET));
                });
                let progress = step.unwrap()?;
                assert_eq!(
                    (progress.completed_primitives, progress.total_primitives),
                    (current, parts)
                );
                assert_eq!(progress.ready, current == parts);
                if !cooked {
                    assert_eq!(progress.completed_geometry_bytes, 4 * 56 + 6 * 4);
                }
            }
            profile.take_loaded().unwrap();
        }
    }
    Ok(())
}

#[test]
#[ignore = "requires a native GPU"]
fn restart_does_not_inherit_partial_or_resident_geometry() -> Result {
    let dir = fixture()?;
    let path = dir.0.join("grid.glb");
    let mut target = OffscreenRenderer::new(32, 32)?;
    for shading in [Game3dShading::Lambert, Game3dShading::Pbr] {
        let config = Game3dProfileConfig::new(&dir.0)
            .with_scene(Game3dSceneConfig::default().with_shading(shading))
            .with_load(GltfSceneLoadConfig::default().with_texture_preparation(false))
            .with_static_mesh_split(MeshSplitLimits {
                max_indices_per_part: 3,
                ..Default::default()
            });
        let mut profile = Game3dProfile::new(config)?;
        for (cells, frames) in [(1, 1), (2, 8), (1, 2)] {
            fs::write(&path, grid::glb(cells)?)?;
            profile.start_gltf(&path)?;
            assert!(profile.static_mesh_split().is_none());
            profile.wait_ready(TIMEOUT)?;
            let parts = usize::from(cells).pow(2) * 2;
            assert_eq!(profile.static_mesh_split().unwrap().parts().len(), parts);
            for current in 1..=frames {
                let mut step = None;
                target.render_frame(yuyib_render::ClearColor::linear(0., 0., 0., 1.), |frame| {
                    step = Some(profile.prepare_for_frame(frame, gpu::BUDGET));
                });
                let progress = step.unwrap()?;
                assert_eq!(
                    (progress.completed_primitives, progress.total_primitives),
                    (current, parts),
                    "{shading:?}, {cells}x{cells}"
                );
                assert_eq!(progress.ready, current == parts);
            }
            if cells == 2 {
                let taken = profile.take_loaded().unwrap();
                assert!(profile.static_mesh_split().is_none());
                assert_eq!(taken.static_mesh_split().unwrap().parts().len(), parts);
            }
        }
    }
    Ok(())
}
