use super::*;
use crate::{LambertLighting3d, LitMeshInstance3d, MeshRenderError, PbrAlphaMode3d};
use yuyib_model::MeshPrimitive;
use yuyib_render::{ClearColor, OffscreenRenderer};

#[test]
fn columns_and_vertex_limits_cover_the_normal_matrix() {
    assert_eq!(size_of::<Transform>(), 112);
    assert_eq!(TRANSFORM_LAYOUT.attributes.len(), 7);
    for (i, attr) in TRANSFORM_LAYOUT.attributes.iter().enumerate() {
        assert_eq!(attr.shader_location, 7 + i as u32);
        assert_eq!(attr.offset, 16 * i as u64);
    }
    let mut limits = wgpu::Limits {
        max_vertex_buffers: 2,
        max_vertex_attributes: 14,
        max_vertex_buffer_array_stride: 112,
        max_buffer_size: 57_344,
        ..Default::default()
    };
    assert!(InstancePages::<Transform>::supported(&limits, 14));
    limits.max_vertex_attributes = 13;
    assert!(!InstancePages::<Transform>::supported(&limits, 14));
    limits.max_vertex_attributes = 14;
    limits.max_buffer_size -= 1;
    assert!(!InstancePages::<Transform>::supported(&limits, 14));
}

fn pass() -> OpaquePass<'static> {
    OpaquePass {
        camera: Camera3d::default(),
        lighting: LambertLighting3d::default().into(),
        depth: DepthLoad::Clear,
        ibl: None,
        shadow: None,
        instancing: true,
    }
}

fn item(mesh: &GpuPbrMesh, x: f32, red: bool) -> Item<'_> {
    let mut matrix = LitMeshInstance3d::default().model_matrix;
    matrix[12] = x;
    let color = if red {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let material = PbrMaterial3d::new([0.0, 0.0, 0.0, 1.0], 0.0, 0.7)
        .unwrap()
        .with_emissive(color)
        .unwrap();
    Item::factor((mesh, material, false), matrix, 0)
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn invalid_matrices_and_blend_never_write_an_instance_range() {
    let mut target = OffscreenRenderer::new(32, 32).unwrap();
    target.render_frame(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
        let renderer = PbrMeshRenderer3d::new_for_frame(frame);
        let mesh = renderer
            .upload_mesh_for_frame(frame, &MeshPrimitive::cube(0.1).unwrap())
            .unwrap();
        let mut draws = [item(&mesh, 0.0, true); 3];
        let mut check = |draws: &[Item<'_>]| {
            let mut stats = SceneDrawStats::default();
            let error = pass()
                .factors(&renderer, frame, draws, &mut stats)
                .unwrap_err();
            assert_eq!(stats.draw_calls, 0);
            assert_eq!(stats.instance_page_writes, 0);
            error
        };
        draws[2].matrix[0] = 0.0;
        assert!(matches!(
            check(&draws),
            PbrMeshRenderError::NonInvertibleNormalMatrix
        ));
        draws[2].matrix[0] = f32::NAN;
        assert!(matches!(
            check(&draws),
            PbrMeshRenderError::Mesh(MeshRenderError::InvalidModelMatrix)
        ));
        draws[2] = draws[0];
        draws[2].material = draws[0].material.with_alpha_mode(PbrAlphaMode3d::Blend);
        assert!(matches!(
            check(&draws),
            PbrMeshRenderError::BlendRequiresTransparentPhase
        ));
    });
}

#[test]
#[ignore = "requires a Vulkan or DX12 adapter"]
fn full_pages_do_not_alias_fallback_or_next_frame() {
    let mut target = OffscreenRenderer::new(144, 72).unwrap();
    let mut renderer = None;
    let mut capture = |exhausted: bool, enabled: bool| {
        let mut stats = SceneDrawStats::default();
        let pixels = target
            .render_and_capture_rgba8(ClearColor::linear(0.0, 0.0, 0.0, 1.0), |frame| {
                let r = renderer.get_or_insert_with(|| PbrMeshRenderer3d::new_for_frame(frame));
                let mesh = r
                    .upload_mesh_for_frame(frame, &MeshPrimitive::cube(0.3).unwrap())
                    .unwrap();
                let mut phase = pass();
                phase.instancing = enabled;
                let mut front = vec![item(&mesh, -1.5, true), item(&mesh, -0.5, true)];
                if exhausted {
                    front.resize(crate::instancing::PAGE, item(&mesh, 10.0, true));
                }
                phase.factors(r, frame, &front, &mut stats).unwrap();
                phase.depth = DepthLoad::Load;
                if exhausted {
                    front.fill(item(&mesh, 10.0, true));
                    for _ in 1..crate::LitMeshRenderer3d::MAX_INSTANCE_PAGES {
                        phase.factors(r, frame, &front, &mut stats).unwrap();
                    }
                }
                let mut other = [
                    item(&mesh, 0.5, false),
                    item(&mesh, 1.5, false),
                    item(&mesh, -0.5, false),
                ];
                other[2].matrix[14] = -0.75;
                phase.factors(r, frame, &other, &mut stats).unwrap();
            })
            .unwrap();
        (pixels.into_pixels(), stats)
    };
    let (reference, _) = capture(false, false);
    let (full, stats) = capture(true, true);
    assert_eq!(stats.instance_page_writes, 128);
    assert_eq!(stats.instanced_instances, 65_536);
    assert_eq!(stats.instance_fallback_draws, 3);
    assert_eq!(stats.draw_calls, 131);
    let (warm, stats) = capture(false, true);
    assert_eq!(stats.instance_buffer_allocations, 0);
    assert_eq!(stats.instance_fallback_draws, 0);
    assert_eq!(stats.instanced_draw_calls, 2);
    assert_eq!(stats.instanced_instances, 5);
    for color in [0, 2] {
        assert!(
            reference
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|pixel| pixel[color] > 220)
                .count()
                > 100
        );
    }
    assert!(full == reference);
    assert!(warm == reference);
}
