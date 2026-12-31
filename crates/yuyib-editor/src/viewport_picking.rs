//! Viewport ray construction and proxy-cube intersection for scene picking.

use yuyib_game_3d::{Transform3d, WorldTransform3d};
use yuyib_render_3d::Camera3d;

/// Half extent of the editor preview proxy cube (`Model::cube` in `app.rs`).
pub const PROXY_CUBE_HALF_EXTENT: f32 = 0.7;

/// Selection id for the foundation smoke cube when no authored scene is materialized.
pub const FOUNDATION_CUBE_SELECTION: &str = "editor://foundation-cube";

const EPSILON: f32 = 1.0e-6;

pub use yuyib_render_3d::ViewportRay3d as ViewportRay;

/// Intersects a ray with the horizontal plane at `y`.
#[must_use]
pub fn intersect_horizontal_plane(ray: ViewportRay, y: f32) -> Option<[f32; 3]> {
    if !y.is_finite() || ray.direction[1].abs() <= EPSILON {
        return None;
    }
    let distance = (y - ray.origin[1]) / ray.direction[1];
    if !distance.is_finite() || distance < 0.0 {
        return None;
    }
    let point = [
        ray.origin[0] + ray.direction[0] * distance,
        y,
        ray.origin[2] + ray.direction[2] * distance,
    ];
    point.iter().all(|v| v.is_finite()).then_some(point)
}

/// Builds a world-space ray through one viewport-local logical pixel.
///
/// `viewport_size` must match the physical draw region passed to
/// [`Camera3d::view_projection`]. Pointer coordinates use the same normalized
/// placement as logical viewport bounds (`x / logical_width`).
///
/// # Errors
///
/// Returns [`ViewportPickError`] for an empty viewport, invalid camera or
/// non-finite logical coordinates.
pub fn viewport_ray_from_pointer(
    camera: Camera3d,
    viewport_size: [u32; 2],
    local_x: f64,
    local_y: f64,
    logical_width: f64,
    logical_height: f64,
) -> Result<ViewportRay, ViewportPickError> {
    if viewport_size[0] == 0
        || viewport_size[1] == 0
        || !logical_width.is_finite()
        || !logical_height.is_finite()
        || logical_width <= 0.0
        || logical_height <= 0.0
    {
        return Err(ViewportPickError::EmptyViewport);
    }
    let ndc = [
        2.0 * local_x / logical_width - 1.0,
        1.0 - 2.0 * local_y / logical_height,
    ];
    if !ndc.iter().all(|n| n.is_finite()) {
        return Err(ViewportPickError::DegenerateRay);
    }
    camera
        .ray_from_ndc(viewport_size, ndc)
        .map_err(ViewportPickError::Camera)
}

/// Returns the world-space hit distance to a transformed local cube.
#[must_use]
pub fn ray_hit_proxy_aabb(
    ray: ViewportRay,
    model_matrix: [f32; 16],
    half_extent: f32,
) -> Option<f32> {
    ray.hit_box(model_matrix, [half_extent; 3])
}

/// Picks the closest target among `(selection_id, model_matrix)` pairs.
#[must_use]
pub fn pick_closest_proxy<'a>(
    ray: ViewportRay,
    targets: &'a [(&'a str, [f32; 16])],
    half_extent: f32,
) -> Option<&'a str> {
    let mut closest: Option<(&str, f32)> = None;
    for (id, matrix) in targets {
        let Some(distance) = ray_hit_proxy_aabb(ray, *matrix, half_extent) else {
            continue;
        };
        if closest.is_none_or(|(_, best)| distance < best) {
            closest = Some((*id, distance));
        }
    }
    closest.map(|(id, _)| id)
}

/// Resolves the model matrix used by preview rendering for one ECS entity.
#[must_use]
pub fn entity_model_matrix(
    world: &yuyib_ecs::prelude::World,
    entity: yuyib_ecs::bevy_ecs::entity::Entity,
) -> Option<[f32; 16]> {
    world
        .get::<WorldTransform3d>(entity)
        .map(|transform| transform.column_major())
        .or_else(|| {
            world
                .get::<Transform3d>(entity)
                .map(|transform| transform.column_major())
        })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewportPickError {
    EmptyViewport,
    DegenerateRay,
    Camera(yuyib_render_3d::MeshRenderError),
}

impl std::fmt::Display for ViewportPickError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyViewport => formatter.write_str("viewport dimensions must be positive"),
            Self::DegenerateRay => formatter.write_str("pick ray direction is degenerate"),
            Self::Camera(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for ViewportPickError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Camera(error) => Some(error),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use yuyib_ecs::prelude::World;
    use yuyib_render_3d::Camera3d;

    use super::*;

    fn orbit_camera() -> Camera3d {
        let yaw = 0.0_f32;
        let pitch: f32 = 0.2;
        let radius = 3.0;
        let target = [0.0, 0.0, 0.0];
        let (yaw_sin, yaw_cos) = yaw.sin_cos();
        let (pitch_sin, pitch_cos) = pitch.sin_cos();
        Camera3d::new(
            [
                target[0] + radius * yaw_sin * pitch_cos,
                target[1] + radius * pitch_sin,
                target[2] + radius * yaw_cos * pitch_cos,
            ],
            target,
            [0.0, 1.0, 0.0],
            std::f32::consts::FRAC_PI_3,
            0.1,
            1_000.0,
        )
    }

    #[test]
    fn logical_picking_matches_the_draw_region_at_fractional_scale() {
        let camera = orbit_camera();
        let size = [801, 511];
        let vp = yuyib_render::RenderViewport::new(415, 197, size[0], size[1]).unwrap();
        let [w, h] = [640.5, 408.25];
        let local = viewport_ray_from_pointer(camera, size, w * 0.25, h * 0.75, w, h).unwrap();
        let physical = camera
            .viewport_ray(vp, [415.0 + 801.0 * 0.25, 197.0 + 511.0 * 0.75])
            .unwrap()
            .unwrap();
        assert_eq!(local, physical);
        assert!(viewport_ray_from_pointer(camera, size, 1.0, 1.0, f64::INFINITY, h).is_err());
        assert!(viewport_ray_from_pointer(camera, size, 1.0, f64::NAN, w, h).is_err());
        let invalid = ViewportRay {
            origin: [f32::INFINITY, 1.0, 0.0],
            direction: [0.0, -1.0, 0.0],
        };
        assert_eq!(intersect_horizontal_plane(invalid, 0.0), None);
    }

    #[test]
    fn viewport_center_ray_hits_origin_proxy_cube() {
        let camera = orbit_camera();
        let viewport = [800, 600];
        let ray =
            viewport_ray_from_pointer(camera, viewport, 400.0, 300.0, 800.0, 600.0).expect("ray");
        let matrix = Transform3d::default();
        let hit = ray_hit_proxy_aabb(
            ray,
            Transform3d::column_major(matrix),
            PROXY_CUBE_HALF_EXTENT,
        );
        assert!(hit.is_some(), "center click should hit the origin cube");
    }

    #[test]
    fn viewport_corner_ray_misses_origin_proxy_cube() {
        let camera = orbit_camera();
        let viewport = [800, 600];
        let ray = viewport_ray_from_pointer(camera, viewport, 4.0, 4.0, 800.0, 600.0).expect("ray");
        let matrix = Transform3d::default();
        assert!(
            ray_hit_proxy_aabb(
                ray,
                Transform3d::column_major(matrix),
                PROXY_CUBE_HALF_EXTENT
            )
            .is_none()
        );
    }

    #[test]
    fn scaled_targets_are_compared_in_world_units() {
        let ray = ViewportRay {
            origin: [0.0, 0.0, 10.0],
            direction: [0.0, 0.0, -1.0],
        };
        let near = Transform3d::column_major(
            Transform3d::from_translation([0.0, 0.0, 8.0]).with_scale([0.125; 3]),
        );
        let far = Transform3d::column_major(
            Transform3d::from_translation([0.0, 0.0, 1.0]).with_scale([2.0, 1.0, 4.0]),
        );
        for targets in [
            [("near", near), ("far", far)],
            [("far", far), ("near", near)],
        ] {
            assert_eq!(pick_closest_proxy(ray, &targets, 0.5), Some("near"));
        }
        assert_eq!(ray_hit_proxy_aabb(ray, near, 0.5), Some(1.9375));
        assert_eq!(ray_hit_proxy_aabb(ray, far, 0.5), Some(7.0));
    }

    #[test]
    fn rotated_non_uniform_proxy_uses_the_rendered_long_axis() {
        // A 90 degree rotation around Z turns the long local X axis into Y.
        let model = [
            0.0, 6.0, 0.0, 0.0, -0.5, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 2.0, -1.0, 0.0, 1.0,
        ];
        let hit = ViewportRay {
            origin: [2.0, 1.0, 5.0],
            direction: [0.0, 0.0, -1.0],
        };
        assert_eq!(ray_hit_proxy_aabb(hit, model, 0.5), Some(4.5));
        let miss = ViewportRay {
            origin: [3.0, -1.0, 5.0],
            ..hit
        };
        assert_eq!(ray_hit_proxy_aabb(miss, model, 0.5), None);
    }

    #[test]
    fn thin_but_well_conditioned_proxy_remains_selectable() {
        let ray = ViewportRay {
            origin: [0.0, 0.0, 1.0],
            direction: [0.0, 0.0, -1.0],
        };
        let model = Transform3d::column_major(Transform3d::default().with_scale([0.002; 3]));
        let hit = ray_hit_proxy_aabb(ray, model, 0.5).expect("small cube");
        assert!((hit - 0.999).abs() < 1e-6);
    }

    #[test]
    fn invalid_proxy_rays_and_transforms_have_no_hit() {
        let ray = ViewportRay {
            origin: [0.0, 0.0, 1.0],
            direction: [0.0, 0.0, -1.0],
        };
        let mut model = Transform3d::column_major(Transform3d::default());
        let invalid = ViewportRay {
            origin: [f32::NAN, 0.0, 1.0],
            ..ray
        };
        assert_eq!(ray_hit_proxy_aabb(invalid, model, 0.5), None);
        model[12] = f32::NAN;
        assert_eq!(ray_hit_proxy_aabb(ray, model, 0.5), None);
    }

    #[test]
    fn pick_closest_prefers_nearest_materialized_proxy() {
        let camera = orbit_camera();
        let viewport = [800, 600];
        let ray =
            viewport_ray_from_pointer(camera, viewport, 400.0, 300.0, 800.0, 600.0).expect("ray");
        let near = Transform3d::column_major(Transform3d::from_translation([0.0, 0.0, 0.0]));
        let far = Transform3d::column_major(Transform3d::from_translation([0.0, 0.0, -12.0]));
        let targets = [("near", near), ("far", far)];
        let picked = pick_closest_proxy(ray, &targets, PROXY_CUBE_HALF_EXTENT);
        assert_eq!(picked, Some("near"));
    }

    #[test]
    fn entity_model_matrix_reads_transform3d() {
        let mut world = World::new();
        let entity = world
            .spawn(Transform3d::from_translation([2.0, 0.0, 0.0]))
            .id();
        let matrix = entity_model_matrix(&world, entity).expect("matrix");
        assert_eq!(&matrix[12..15], &[2.0, 0.0, 0.0]);
    }

    #[test]
    fn horizontal_plane_intersection_preserves_requested_height() {
        let ray = ViewportRay {
            origin: [0.0, 3.0, 0.0],
            direction: [0.0, -1.0, 0.0],
        };
        assert_eq!(intersect_horizontal_plane(ray, 1.5), Some([0.0, 1.5, 0.0]));
    }
}
