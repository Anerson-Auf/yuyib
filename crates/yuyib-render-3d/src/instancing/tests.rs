use super::*;
use crate::{CAMERA_UNIFORM_RING_CAPACITY, LitMaterial3d, ModelTextureLoader};
use yuyib_2d::{Texture, TextureSize};
use yuyib_assets::Assets;
use yuyib_model::MeshPrimitive;
use yuyib_render::{ClearColor, OffscreenRenderer};
use yuyib_render_texture::{TextureCache, TextureSampler};

#[test]
fn mirrored_basis_survives_extreme_but_invertible_scales() {
    for scale in [1.0e-16_f32, 1.0e16] {
        let mut item = LitMeshInstance3d::default();
        item.model_matrix[0] = -scale;
        item.model_matrix[5] = scale;
        item.model_matrix[10] = scale;
        let uniform = LitMeshUniform::new(item.model_matrix, item.material, item.lighting).unwrap();
        assert!(uniform.normal_matrix[0] < 0.0);
        assert_eq!(
            lambert_rasterization(item.model_matrix, false),
            LambertRasterization::Mirrored
        );
        item.model_matrix[10] = -scale;
        assert_eq!(
            lambert_rasterization(item.model_matrix, true),
            LambertRasterization::DoubleSided
        );
    }
}

#[test]
fn page_ranges_disjoint_until_next_frame() {
    let mut pages = Pages::default();
    assert_eq!(pages.reserve(17, 0), None);
    assert_eq!(pages.reserve(17, PAGE + 1), None);
    assert_eq!(pages.reserve(17, 5), Some((0, 0)));
    assert_eq!(pages.reserve(17, PAGE - 6), Some((0, 5)));
    assert_eq!(pages.reserve(17, 2), Some((1, 0)));
    assert_eq!(pages.reserve(17, PAGE - 2), Some((1, 2)));
    for index in 2..MAX_PAGES {
        assert_eq!(pages.reserve(17, PAGE), Some((index, 0)));
    }
    assert_eq!(pages.reserve(17, 1), None);
    assert_eq!(pages.reserve(18, PAGE), Some((0, 0)));
}

#[test]
fn vertex_stream_and_pipeline_limits_match_the_shader() {
    let module = naga::front::wgsl::parse_str(SHADER).unwrap();
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    )
    .validate(&module)
    .unwrap();
    for name in [
        "fs_solid",
        "fs_textured",
        "fs_solid_mask",
        "fs_textured_mask",
    ] {
        assert!(
            module
                .entry_points
                .iter()
                .any(|entry| entry.stage == naga::ShaderStage::Fragment && entry.name == name)
        );
    }
    assert_eq!(STRIDE, 176);
    let tail = INSTANCE_LAYOUT.attributes.last().unwrap();
    assert_eq!(tail.format, wgpu::VertexFormat::Float32x4);
    assert_eq!(
        tail.offset,
        std::mem::offset_of!(LitMeshUniform, ambient) as u64
    );
    assert_eq!(
        tail.offset + 12,
        std::mem::offset_of!(LitMeshUniform, alpha_cutoff) as u64
    );
    assert_eq!(INSTANCE_LAYOUT.attributes.len(), 11);
    for (i, attr) in INSTANCE_LAYOUT.attributes.iter().enumerate() {
        assert_eq!(attr.shader_location, 3 + u32::try_from(i).unwrap());
        assert_eq!(attr.offset, 16 * i as u64);
    }
    let limits = wgpu::Limits {
        max_vertex_buffers: 2,
        max_vertex_attributes: 14,
        max_vertex_buffer_array_stride: 176,
        max_buffer_size: PAGE as u64 * STRIDE,
        ..Default::default()
    };
    assert!(LambertInstances::supported(&limits));
    for reduced in [
        wgpu::Limits {
            max_vertex_buffers: 1,
            ..limits.clone()
        },
        wgpu::Limits {
            max_vertex_attributes: 13,
            ..limits.clone()
        },
        wgpu::Limits {
            max_vertex_buffer_array_stride: 175,
            ..limits.clone()
        },
        wgpu::Limits {
            max_buffer_size: limits.max_buffer_size - 1,
            ..limits
        },
    ] {
        assert!(!LambertInstances::supported(&reduced));
    }
}

fn placed(x: f32, color: [f32; 4]) -> LitMeshInstance3d {
    let mut item = LitMeshInstance3d::default();
    item.model_matrix[12] = x;
    item.model_matrix[4] = 0.21;
    item.model_matrix[5] = 0.78;
    item.material = LitMaterial3d::new(color);
    item
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn invalid_tail_and_excess_camera_leave_prior_ranges_intact() {
    let mut target = OffscreenRenderer::new(64, 64).unwrap();
    let captured = target
        .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
            let renderer = LitMeshRenderer3d::new_for_frame(frame);
            let mesh = renderer
                .upload_mesh_for_frame(frame, &MeshPrimitive::cube(0.4).unwrap())
                .unwrap();
            let mut draw = |camera, instances: &[LitMeshInstance3d]| {
                renderer.draw_instances_with_depth_load(
                    frame,
                    camera,
                    &mesh,
                    instances,
                    DepthLoad::Clear,
                    false,
                )
            };
            let camera = Camera3d::default();
            assert_eq!(draw(camera, &[]).unwrap().render_passes, 0);
            let mut items = vec![LitMeshInstance3d::default(); PAGE * MAX_PAGES + 1];
            assert!(matches!(
                draw(camera, &items),
                Err(LitMeshRenderError::Mesh(MeshRenderError::BatchTooLarge {
                    requested: 65_537,
                    capacity: 65_536
                }))
            ));
            items.truncate(PAGE + 1);
            items[PAGE].model_matrix[0] = 0.0;
            assert!(matches!(
                draw(camera, &items),
                Err(LitMeshRenderError::NonInvertibleNormalMatrix)
            ));
            items[PAGE].model_matrix[0] = f32::NAN;
            assert!(matches!(
                draw(camera, &items),
                Err(LitMeshRenderError::Mesh(
                    MeshRenderError::InvalidModelMatrix
                ))
            ));
            items[PAGE] = placed(0.0, [-1.0; 4]);
            assert!(matches!(
                draw(camera, &items),
                Err(LitMeshRenderError::InvalidBaseColorFactor)
            ));
            items[PAGE].material = LitMaterial3d {
                base_color_factor: [1.0, 1.0, 1.0, 1.0_f32.next_up()],
                alpha_cutoff: Some(0.5),
            };
            assert!(matches!(
                draw(camera, &items),
                Err(LitMeshRenderError::InvalidBaseColorFactor)
            ));
            assert_eq!(renderer.instances.pages.borrow().next, 0);
            let mut invalid = camera;
            invalid.position[0] = f32::NAN;
            assert!(matches!(
                draw(invalid, &items[..2]),
                Err(LitMeshRenderError::Mesh(MeshRenderError::InvalidCamera(_)))
            ));
            let mut view = camera;
            for _ in 0..CAMERA_UNIFORM_RING_CAPACITY {
                assert_eq!(draw(view, &items[..2]).unwrap().instanced_draw_calls, 1);
                view.position[0] += 0.09;
            }
            assert!(matches!(
                draw(view, &items[..2]),
                Err(LitMeshRenderError::Mesh(MeshRenderError::UniformRingFull {
                    uniform: "camera",
                    capacity: CAMERA_UNIFORM_RING_CAPACITY
                }))
            ));
            assert_eq!(
                renderer.instances.pages.borrow().next,
                2 * CAMERA_UNIFORM_RING_CAPACITY
            );
            assert_eq!(draw(camera, &items[..2]).unwrap().draw_calls, 1);
        })
        .unwrap();
    assert!(
        captured
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[0] > 16)
    );
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn low_level_preserves_same_camera_ranges_and_depth_on_page_exhaustion() {
    let mut target = OffscreenRenderer::new(192, 96).unwrap();
    let mut renderer = None;
    let mut render = |exhausted: bool| {
        target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                let r = renderer.get_or_insert_with(|| LitMeshRenderer3d::new_for_frame(frame));
                let mesh = r
                    .upload_mesh_for_frame(frame, &MeshPrimitive::cube(0.37).unwrap())
                    .unwrap();
                let red = [1.0, 0.0, 0.0, 1.0];
                let blue = [0.0, 0.0, 1.0, 1.0];
                let mut near = vec![placed(-1.6, red), placed(-0.55, red)];
                if exhausted {
                    // Остальные кубы за границей кадра. Занимаем все страницы
                    // настоящими командами и сохраняем два видимых экземпляра.
                    near.resize(PAGE * MAX_PAGES, placed(10.0, red));
                }
                let mut far = [placed(0.55, blue), placed(1.6, blue), placed(-0.55, blue)];
                for item in &mut far {
                    item.model_matrix[0] = -1.0;
                }
                far[2].model_matrix[14] = -0.75;
                far[0].lighting =
                    LambertLighting3d::new(far[0].lighting.light(), [0.4; 3]).unwrap();
                let camera = Camera3d::default();
                let first = r
                    .draw_instances_with_depth_load(
                        frame,
                        camera,
                        &mesh,
                        &near,
                        DepthLoad::Clear,
                        false,
                    )
                    .unwrap();
                assert_eq!(first.instanced_instances, near.len() as u64);
                assert_eq!(
                    first.draw_calls,
                    if exhausted { MAX_PAGES as u64 } else { 1 }
                );
                assert_eq!(first.instance_page_writes, first.draw_calls);
                assert_eq!(first.instance_fallback_draws, 0);
                let second = r
                    .draw_instances_with_depth_load(
                        frame,
                        camera,
                        &mesh,
                        &far,
                        DepthLoad::Load,
                        true,
                    )
                    .unwrap();
                if exhausted {
                    assert_eq!(
                        (
                            second.draw_calls,
                            second.instance_fallback_draws,
                            second.instance_page_writes
                        ),
                        (3, 3, 0)
                    );
                } else {
                    assert_eq!(
                        (
                            second.draw_calls,
                            second.instanced_instances,
                            second.instance_buffer_allocations
                        ),
                        (1, 3, 0)
                    );
                    assert_eq!(r.instances.pages.borrow().next, 5);
                }
            })
            .unwrap()
    };
    let batched = render(false);
    let fallback = render(true);
    assert!(
        batched.pixels() == fallback.pixels(),
        "fallback changed the frame"
    );
    let row = &batched.pixels().as_chunks::<4>().0[48 * 192..49 * 192];
    for x in [52, 81] {
        assert!(row[x][0] > 16 && row[x][2] == 0);
    }
    for x in [111, 140] {
        assert!(row[x][2] > 16 && row[x][0] == 0);
    }
    assert!(row[111][2] > row[140][2]);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn mixed_page_respects_order_texture_raster_and_equal_depth() {
    let mut target = OffscreenRenderer::new(288, 96).unwrap();
    let mut render = |enabled| {
        target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                let renderer = LitSceneRenderer3d::new_for_frame(
                    frame,
                    ModelTextureLoader::new(env!("CARGO_MANIFEST_DIR")).unwrap(),
                )
                .with_instancing(enabled);
                let textured = &renderer.standard.textured_lit;
                let cube = MeshPrimitive::cube(0.33).unwrap();
                let uv = vec![[0.0, 0.0]; cube.positions().len()];
                let cube = cube.with_tex_coords_0(uv).unwrap();
                let mesh = textured.upload_mesh_for_frame(frame, &cube).unwrap();
                let solid = renderer
                    .standard
                    .lit
                    .upload_mesh_for_frame(frame, &cube)
                    .unwrap();
                let texture = Texture::new(TextureSize::new(1, 1).unwrap());
                let mut assets = Assets::new();
                let mut cache = TextureCache::new();
                let [red, blue] = [[255, 0, 0, 255], [0, 0, 255, 255]].map(|color| {
                    let handle = assets.insert(texture.clone());
                    cache
                        .upsert_rgba8_for_frame(
                            frame,
                            handle,
                            &texture,
                            &color,
                            TextureSampler::default(),
                        )
                        .unwrap();
                    textured.upload_material_for_frame(frame, cache.get(handle).unwrap())
                });
                let a = Geometry::Textured(&mesh, &red);
                let b = Geometry::Textured(&mesh, &blue);
                let item = |x, geometry, order, double_sided, scale| {
                    let mut instance = placed(x, [1.0; 4]);
                    instance.model_matrix[0] = scale;
                    Item {
                        geometry,
                        instance,
                        raster: lambert_rasterization(instance.model_matrix, double_sided),
                        order,
                    }
                };
                let mut green = item(4.0, Geometry::Solid(&solid), 1, true, -1.0);
                green.instance.material = LitMaterial3d::new([0.0, 1.0, 0.0, 1.0]);
                let items = [
                    item(-4.0, a, 0, false, 1.0),
                    item(-3.0, a, 0, false, 1.0),
                    item(-2.0, a, 1, false, 1.0),
                    item(-1.0, b, 1, false, 1.0),
                    item(0.0, b, 1, true, 1.0),
                    item(1.0, b, 1, true, 1.0),
                    item(2.0, b, 1, true, -1.0),
                    item(3.0, b, 1, true, -1.0),
                    green,
                    item(4.0, b, 1, true, -1.0),
                ];
                let mut stats = SceneDrawStats::default();
                renderer
                    .draw_page(frame, Camera3d::default(), &items, &mut stats)
                    .unwrap();
                assert_eq!(stats.triangles, 120);
                if enabled {
                    assert_eq!((stats.draw_calls, stats.render_passes), (7, 1));
                    assert_eq!(
                        (stats.instanced_draw_calls, stats.instanced_instances),
                        (3, 6)
                    );
                } else {
                    assert_eq!((stats.draw_calls, stats.render_passes), (10, 3));
                }
            })
            .unwrap()
    };
    let single = render(false);
    let instanced = render(true);
    assert!(
        single.pixels() == instanced.pixels(),
        "mixed geometry changed the frame"
    );
    let row = &instanced.pixels().as_chunks::<4>().0[48 * 288..49 * 288];
    for x in [33, 61, 89] {
        assert!(row[x][0] > 16 && row[x][2] == 0);
    }
    for x in [116, 144, 172, 199, 227] {
        assert!(row[x][2] > 16 && row[x][0] == 0);
    }
    assert!(row[255][1] > 16 && row[255][2] == 0);
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn prepared_textured_scene_filters_instances_and_keeps_overlays_separate() {
    use crate::{Game3dScene, Game3dSceneConfig};
    use yuyib_ecs::{ViewMask, prelude::World};
    use yuyib_game_3d::{Model3d, Transform3d};
    use yuyib_model::{Material, Model, ModelTexture, ModelTextureIndex, TextureBinding};

    let root = env!("CARGO_MANIFEST_DIR");
    let loader = ModelTextureLoader::new(root).unwrap();
    let mut models = Assets::new();
    let meshes = Model::cube(0.39).unwrap().meshes().to_vec();
    let tex = ModelTexture::decoded_rgba8(2, 1, [255, 0, 0, 255, 255, 0, 220, 255]).unwrap();
    let surface =
        Material::new().with_base_color_texture(TextureBinding::new(ModelTextureIndex::new(0), 0));
    let label = Material::new().with_base_color_factor([0.0, 1.0, 0.0, 1.0]);
    let model = models.insert(Model::new(meshes.clone(), vec![surface], vec![tex]).unwrap());
    let overlay = models.insert(Model::new(meshes, vec![label], vec![]).unwrap());
    let object = Model3d::new(model).with_mesh(0);
    let mut world = World::new();
    for x in [-2.0, -0.75, 0.75, 2.0] {
        world.spawn((
            object.with_render_order(i32::from(x > 0.0)),
            Transform3d::from_translation([x, 0.0, 0.0]),
        ));
    }
    for x in [-1.0, 1.0] {
        world.spawn((
            Model3d::new(overlay).with_overlay(true),
            Transform3d::from_translation([x, 0.0, -1.0]),
        ));
    }
    world.spawn((object.with_visible(false), Transform3d::default()));
    world.spawn((object, Transform3d::from_translation([100.0, 0.0, 0.0])));
    world.spawn((object, Transform3d::default(), ViewMask::from_bits(2)));
    let config = Game3dSceneConfig::new(9).unwrap();
    let mut scene = Game3dScene::new(root, config).unwrap();
    scene.set_view_mask(ViewMask::BASE);
    let snapshot = scene
        .extract_snapshot(&mut world, &models, [192, 96])
        .unwrap();
    assert_eq!(snapshot.models().model_count(), 4);
    assert_eq!(snapshot.overlays().model_count(), 2);
    world.clear_entities();
    let mut target = OffscreenRenderer::new(192, 96).unwrap();
    let mut capture = |enabled| {
        let mut scene = Game3dScene::new(root, config.with_instancing(enabled)).unwrap();
        let prepared = loader.prepare(models.get(model).unwrap()).unwrap();
        scene.queue_prepared_model(model, prepared);
        target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                assert!(
                    scene
                        .prepare_model_for_frame(frame, &models, model, 1)
                        .unwrap()
                );
                let stats = scene.draw_snapshot(frame, &models, &snapshot).unwrap().draw;
                assert_eq!(
                    (
                        stats.model_instances,
                        stats.primitive_draws,
                        stats.cache_misses
                    ),
                    (6, 6, 1)
                );
                if enabled {
                    assert_eq!(
                        (stats.instanced_draw_calls, stats.instanced_instances),
                        (3, 6)
                    );
                    assert_eq!((stats.draw_calls, stats.render_passes), (3, 2));
                    assert_eq!(
                        (
                            stats.instance_page_writes,
                            stats.instance_buffer_allocations
                        ),
                        (2, 1)
                    );
                } else {
                    assert_eq!((stats.draw_calls, stats.instance_page_writes), (6, 0));
                }
            })
            .unwrap()
    };
    let single = capture(false);
    let batched = capture(true);
    assert!(
        single.pixels() == batched.pixels(),
        "prepared texture or overlay changed"
    );
    let row = &batched.pixels().as_chunks::<4>().0[48 * 192..49 * 192];
    for x in [41, 151] {
        assert!(row[x][0] > 16 && row[x][1] == 0);
    }
    for x in [75, 117] {
        assert!(row[x][1] > 16 && row[x][0] == 0);
    }
    assert_eq!(row[96], [0, 0, 0, 255]);
    assert!(row[32..50].iter().any(|p| p[2] > 32));
}
