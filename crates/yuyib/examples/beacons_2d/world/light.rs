//! Light the terrain before drawing the route, lamps and keeper. The same
//! expedition time drives the sweep at every frame rate, including pauses.
use super::{DRAWBRIDGE, Game, LIGHTS, Tile, TileVisibility2d, art, cells, center, index};
use yuyib::{
    prelude::{
        DaylightCycle2d, LightCone2d, LightRenderer2d, Lighting2d, LightingError2d,
        LightingStats2d, PointLight2d, ShadowRect2d,
    },
    render::RenderFrame,
    render_2d::Camera2d,
    render_2d::SpriteDraw,
};

#[derive(Default)]
pub(super) struct IslandLight {
    cycle: DaylightCycle2d,
    ambient: [f32; 3],
    lights: Vec<PointLight2d>,
    cones: Vec<Option<LightCone2d>>,
    walls: Vec<ShadowRect2d>,
}

impl IslandLight {
    // False skips both the shader and the split sprite run at full daylight.
    pub(super) fn update(&mut self, game: &Game) -> bool {
        let sample = self.cycle.sample(game.sky_time());
        // Even in remembered terrain, keep the coast and the path legible
        // by moonlight. Only the terrain receives this small blue fill.
        self.ambient = std::array::from_fn(|i| {
            let channel = sample.ambient[i];
            channel + (1. - channel) * [0.12, 0.16, 0.19][i] * sample.intensity
        });
        self.lights.clear();
        self.cones.clear();
        self.walls.clear();
        if sample.intensity == 0. {
            return self.ambient != [1.; 3];
        }

        let lamp = |rgb: [f32; 3]| rgb.map(|c| c * sample.intensity);
        let [x, y] = game.route.position().map(|n| n as f32);
        self.add([x, y - 0.4], 5.3, lamp([1., 0.85, 0.5]), None);
        // Keep the angle well-conditioned even after loading a long game.
        let phase = (game.time.as_millis() % 8000) as f32 * (std::f32::consts::TAU / 8000.);
        for (i, cell) in LIGHTS.into_iter().enumerate() {
            if game.status.lit[i] {
                let [x, y] = center(cell);
                let top = [x, y - 1.23];
                let axis = [0.35, 2.85, 3.65][i] + 0.46 * (phase + i as f32 * 2.1).sin();
                self.add(top, 4.3, lamp([1., 0.72, 0.35]), None);
                self.add(
                    top,
                    14.5,
                    lamp([1., 0.82, 0.48]),
                    Some(LightCone2d::new(axis, 0.085, 0.24)),
                );
            }
        }
        // Include offscreen casters between a source and the visible edge,
        // never the silhouette of a tree the player has not discovered.
        for cell in cells() {
            let width = match game.tiles[index(cell)] {
                Tile::Pine => 0.38,
                Tile::Rock => 0.66,
                _ => continue,
            };
            if game.fog.visibility(cell) == Some(TileVisibility2d::Visible) {
                let [x, y] = center(cell);
                self.walls
                    .push(ShadowRect2d::new([x - width / 2., y - 0.16], [width, 0.35]));
            }
        }
        if game.status.raised && game.fog.visibility(DRAWBRIDGE) == Some(TileVisibility2d::Visible)
        {
            // Match the two striped beams of art::RAISED. The water between them stays open.
            let [x, y] = DRAWBRIDGE.map(|n| n as f32);
            let texel = 1.0 / art::TILE as f32;
            for left in [0.0, 19.0] {
                self.walls.push(ShadowRect2d::new(
                    [x + left * texel, y + texel],
                    [5.0 * texel, 21.0 * texel],
                ));
            }
        }
        true
    }

    fn add(&mut self, at: [f32; 2], radius: f32, color: [f32; 3], cone: Option<LightCone2d>) {
        self.lights.push(PointLight2d::new(at, radius, color));
        self.cones.push(cone);
    }

    pub(super) fn draw(
        &self,
        renderer: &mut LightRenderer2d,
        frame: &mut RenderFrame<'_>,
        camera: Camera2d,
    ) -> Result<LightingStats2d, LightingError2d> {
        self.fit(|scene, cones| renderer.draw_with_cones(frame, camera, scene, cones))
    }

    // One 8192² pass fits both the 32-pixel grid and, with just the
    // lantern, the default fragment budget. On even larger surfaces we
    // can still tint the entire terrain without allocating a lighting grid.
    pub(super) fn tint_if_oversized(&self, game: &Game, terrain: &mut [SpriteDraw]) -> bool {
        if game.view.width().max(game.view.height()) <= 8192 {
            return false;
        }
        for sprite in terrain {
            for (channel, light) in sprite.tint.iter_mut().zip(self.ambient) {
                *channel *= light;
            }
        }
        true
    }

    fn fit(
        &self,
        mut draw: impl FnMut(
            Lighting2d<'_>,
            &[Option<LightCone2d>],
        ) -> Result<LightingStats2d, LightingError2d>,
    ) -> Result<LightingStats2d, LightingError2d> {
        // Preparation checks the work budget before submitting a pass. At
        // extreme zoom / DPI, keep the beams first, then just the lantern.
        let mut scene = Lighting2d::new(self.ambient, &self.lights, &self.walls);
        loop {
            let pass = draw(scene, &self.cones[..scene.lights.len()]);
            if !matches!(pass, Err(LightingError2d::BudgetExceeded { .. })) {
                return pass;
            }
            if !scene.occluders.is_empty() {
                scene.occluders = &[];
            } else if scene.lights.len() > 1 {
                scene.lights = &self.lights[..1];
            } else {
                return pass;
            }
        }
    }
}

#[cfg(test)]
#[path = "light/tests.rs"]
mod tests;
