//! Pick the static 3D blockout, then mark the corresponding cell on the plan.
use super::{Controls, Mode, RenderViewport, ViewMask, World};
use yuyib::{
    ecs::prelude::Entity,
    game_2d::Sprite2d,
    game_3d::{Model3d, Transform3d},
    model::ModelHandle,
    two_d::TextureRegion,
};

pub(super) struct Boxes(Vec<[f32; 16]>);

impl Boxes {
    // All blockout geometry is made of the same unit cube. Capture transforms
    // once, so window input never borrows the world during a render pass.
    pub fn from_world(world: &mut World) -> Self {
        Self(
            world
                .query::<(&Model3d, &Transform3d)>()
                .iter(world)
                .map(|(_, transform)| transform.column_major())
                .collect(),
        )
    }
}

impl Controls {
    pub(super) fn pick_volume(&mut self, parent: RenderViewport, cursor: [f64; 2]) -> Option<()> {
        let volume = self.volume.viewport(parent)?;
        let camera = self.orbit.get().camera(self.size, volume);
        let ray = camera.viewport_ray(volume, cursor).ok()??;
        let (distance, model) = self
            .boxes
            .0
            .iter()
            .filter_map(|m| ray.hit_box(*m, [0.5; 3]).map(|d| (d, m)))
            .min_by(|a, b| a.0.total_cmp(&b.0))?;

        // The visible face may lie exactly on a tile edge. Bias only external
        // faces towards their own box so the neighbouring aisle isn't picked.
        let point = [0, 2].map(|i| {
            let at = ray.origin[i] + distance * ray.direction[i];
            let center = model[12 + i];
            let half = 0.5 * model[5 * i].abs();
            let inner = (half - 0.0001).max(0.0);
            at.clamp(center - inner, center + inner)
        });
        if !point
            .iter()
            .zip(self.size)
            .all(|(&p, size)| (0.0..size).contains(&p))
        {
            return None;
        }
        let changed = self.select_cell(parent, point.map(|n| n.floor() as u32));
        if self.mode == Mode::Volume {
            self.show(Mode::Split);
            return Some(());
        }
        changed.then_some(())
    }

    pub(super) fn select_cell(&mut self, parent: RenderViewport, cell: [u32; 2]) -> bool {
        let changed = self.selected.replace(Some(cell)) != Some(cell);
        let plan = if self.mode == Mode::Volume {
            self.split[1].resolve(parent)
        } else {
            self.plan.viewport(parent)
        };
        let Some(plan) = plan else { return changed };
        let mut nav = self.navigation.get();
        let zoom = nav
            .zoom()
            .max(4.0)
            .max(self.size[0].max(self.size[1]) / 12.0);
        let moved = nav.focus_at(plan, cell.map(|n| n as f32 + 0.5), zoom);
        self.navigation.set(nav);
        moved || changed
    }
}

/// Four persistent border sprites share the marker texture.
pub(super) struct Outline {
    sides: [Entity; 4],
    cell: Option<[u32; 2]>,
}

impl Outline {
    pub fn new(world: &mut World, white: TextureRegion) -> Self {
        let sides = std::array::from_fn(|i| {
            let size = if i < 2 { [1.0, 0.06] } else { [0.06, 0.88] };
            let edge = Sprite2d::new(white)
                .with_size(size)
                .with_layer(110)
                .with_tint([0.03, 0.94, 1.0, 1.0]);
            world.spawn((edge, ViewMask::NONE)).id()
        });
        Self { sides, cell: None }
    }

    // Attach after building the picking list. The frame must never intercept
    // clicks on a portal, even if the ray grazes one of its edges.
    pub fn add_volume(&self, world: &mut World, model: ModelHandle) {
        for edge in self.sides {
            world
                .entity_mut(edge)
                .insert((Model3d::new(model), Transform3d::from_translation([0.0; 3])));
        }
    }

    pub fn sync(&mut self, world: &mut World, cell: Option<[u32; 2]>) {
        if self.cell == cell {
            return;
        }
        let offsets = [[0.50, 0.03], [0.50, 0.97], [0.03, 0.50], [0.97, 0.50]];
        for (edge, [x, y]) in self.sides.into_iter().zip(offsets) {
            let mask = if let Some([col, row]) = cell {
                let at = [col as f32 + x, row as f32 + y];
                let mut sprite = world.get_mut::<Sprite2d>(edge).expect("plan outline");
                sprite.position = at;
                let [w, d] = sprite.size;
                if let Some(mut transform) = world.get_mut::<Transform3d>(edge) {
                    *transform = Transform3d::from_translation([at[0], 0.15, at[1]])
                        .with_scale([w, 0.10, d]);
                }
                ViewMask::BASE
            } else {
                ViewMask::NONE
            };
            *world.get_mut::<ViewMask>(edge).expect("outline mask") = mask;
        }
        self.cell = cell;
    }
}
