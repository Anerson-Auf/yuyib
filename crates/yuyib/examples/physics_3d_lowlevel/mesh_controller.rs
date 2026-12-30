//! Адаптер примера. Ввод, прыжок и гравитация остаются у CharacterController3d.
//! Положение контроллера соответствует центру нижней полусферы.

use super::{
    CharacterCollisionError3d, CharacterCollisionResolution3d, CharacterController3d,
    CharacterControllerConfig3d, CharacterInput3d, DynamicsBackend3d, DynamicsWorldConfig3d, Error,
    RapierDynamicsWorld3d, Ray3d, TriangleMesh3d, Vec3,
};
use yuyib::physics::{
    BodyId3d, Vec2,
    queries3d::{Bodies, Filter, Hit, InitialContact, Limits, SceneQueries},
};

#[path = "checks.rs"]
mod checks;
pub(super) use checks::demo;

const UP: Vec3 = Vec3::new(0., 1., 0.);
const SKIN: f32 = 0.001;
const STEP: f32 = 0.26;
const SNAP: f32 = 0.12;

struct Walker {
    controller: CharacterController3d,
    half_height: f32,
    support: Option<BodyId3d>,
}

struct Probe<'a, 'world> {
    queries: &'a SceneQueries<'world>,
    radius: f32,
    half_height: f32,
    min_up: f32,
}

type Movement = Result<(Vec3, Option<BodyId3d>, usize), CharacterCollisionError3d>;

impl Walker {
    fn new(position: Vec3, half_height: f32) -> Result<Self, Box<dyn Error>> {
        let config = CharacterControllerConfig3d {
            move_speed: 6.,
            fixed_delta_seconds: 1. / 60.,
            gravity_y: -20.,
            radius: 0.3,
            max_walkable_slope_radians: std::f32::consts::FRAC_PI_4,
            ..Default::default()
        };
        Ok(Self {
            controller: CharacterController3d::new(config, position)?,
            half_height,
            support: None,
        })
    }

    fn step(
        &mut self,
        queries: &SceneQueries<'_>,
        input: CharacterInput3d,
        platform: Option<(BodyId3d, Vec3)>,
    ) -> Result<(), Box<dyn Error>> {
        let start = self.controller.position();
        let grounded = self.controller.is_grounded();
        let min_up = self.controller.config().max_walkable_slope_radians.cos();
        let mut landed = None;
        self.controller
            .step_with_collision(input, |desired, radius| {
                let probe = Probe {
                    queries,
                    radius,
                    half_height: self.half_height,
                    min_up,
                };
                let mut base = start;
                if let Some((id, shift)) = platform
                    && Some(id) == self.support
                    && shift != Vec3::ZERO
                {
                    if probe.cast(start, shift, Some(id))?.is_some() {
                        return Err(CharacterCollisionError3d::custom("blocked platform carry"));
                    }
                    base = base + shift;
                }
                let (position, support, contacts) =
                    probe.resolve(base, desired - start, grounded)?;
                landed = support;
                Ok(CharacterCollisionResolution3d {
                    position,
                    grounded: support.is_some(),
                    contacts,
                })
            })?;
        self.support = landed;
        Ok(())
    }
}

impl Probe<'_, '_> {
    fn cast(
        &self,
        at: Vec3,
        delta: Vec3,
        exclude: Option<BodyId3d>,
    ) -> Result<Option<Hit>, CharacterCollisionError3d> {
        let filter = Filter {
            bodies: Bodies::FixedAndKinematic,
            initial: InitialContact::IgnoreSeparating,
            exclude,
            ..Default::default()
        };
        let length = delta.length_squared().sqrt();
        if length == 0. {
            return Ok(None);
        }
        let ray = Ray3d::new(at + UP * self.half_height, delta * length.recip())
            .map_err(|e| CharacterCollisionError3d::custom(e.to_string()))?;
        let cast = if self.half_height == 0. {
            self.queries.sweep_ball(ray, self.radius, length, filter)
        } else {
            self.queries
                .sweep_capsule_y(ray, self.half_height, self.radius, length, filter)
        };
        let hit = cast
            .map_err(|e| CharacterCollisionError3d::custom(e.to_string()))?
            .hit;
        if hit.is_some_and(|h| h.penetration > SKIN) {
            return Err(CharacterCollisionError3d::custom("initial penetration"));
        }
        Ok(hit)
    }

    fn resolve(&self, mut at: Vec3, delta: Vec3, grounded: bool) -> Movement {
        let across = Vec3::new(delta.x, 0., delta.z);
        let mut contacts = 0;
        if across != Vec3::ZERO {
            if let Some(block) = self.cast(at, across, None)? {
                // На подъёме проверяем запас над головой, весь горизонтальный
                // проход и пригодную для опоры поверхность под точкой посадки.
                let raised = at + UP * STEP;
                if grounded
                    && delta.y <= 0.
                    && self.cast(at, UP * STEP, None)?.is_none()
                    && self.cast(raised, across, None)?.is_none()
                    && let Some(floor) = self.cast(raised + across, UP * -(STEP + SNAP), None)?
                    && floor.normal.y >= self.min_up
                    && floor.distance >= SKIN
                {
                    let end = raised + across - UP * (floor.distance - SKIN);
                    return Ok((end, Some(floor.body), 2));
                }
                at = at + across.normalized_or_zero() * (block.distance - SKIN).max(0.);
                contacts += 1;
            } else {
                at = at + across;
            }
        }
        let rising = delta.y > 0.;
        let snap = if grounded { SNAP } else { 2. * SKIN };
        let vertical = if rising { delta.y } else { delta.y - snap };
        if let Some(hit) = self.cast(at, UP * vertical, None)? {
            let support = (!rising && hit.normal.y >= self.min_up).then_some(hit.body);
            let end = at + UP * (vertical.signum() * (hit.distance - SKIN).max(0.));
            return Ok((end, support, contacts + 1));
        }
        Ok((at + UP * delta.y, None, contacts))
    }
}
