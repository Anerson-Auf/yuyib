//! One atlas, with an optional lighting pass between terrain and markers.
//! A resized surface does not invalidate the atlas, a replacement device does.

use yuyib::{
    assets::Assets,
    prelude::{LightRenderer2d, TileVisibility2d},
    render::{RenderDeviceId, RenderFrame, wgpu::TextureFormat},
    render_2d::{GpuSpriteTexture, SpriteDraw, SpriteRenderer},
    two_d::{PixelPoint, Texture, TextureColorSpace, TextureHandle, TextureRegion, TextureSize},
    ui::{Point, Rect, Size},
};

use super::{
    Result, art,
    markers::MarkerLayout,
    model::Game,
    terrain::{Cell, DRAWBRIDGE, GRID, LIGHTS, Tile, cells, center, index, seed},
};

#[path = "world/light.rs"]
mod light;

#[cfg(test)]
#[path = "world/tests.rs"]
mod tests;

struct Gpu {
    key: (RenderDeviceId, TextureFormat),
    renderer: SpriteRenderer,
    texture: GpuSpriteTexture,
    lights: Option<LightRenderer2d>,
}

pub struct World {
    textures: Assets<Texture>,
    handle: TextureHandle,
    pixels: Vec<u8>,
    regions: Vec<TextureRegion>,
    draws: Vec<SpriteDraw>,
    light: light::IslandLight,
    gpu: Option<Gpu>,
}

fn ground(game: &Game, [x, y]: Cell) -> u32 {
    let mask = |test: fn(Tile) -> bool| {
        [[0, -1], [1, 0], [0, 1], [-1, 0]]
            .into_iter()
            .enumerate()
            .fold(0, |bits, (i, [dx, dy])| {
                let p = [x.wrapping_add_signed(dx), y.wrapping_add_signed(dy)];
                // Unknown and off-map neighbours cannot shape the visible tile.
                if game.fog.is_explored(p) && test(game.tiles[index(p)]) {
                    bits | 1 << i
                } else {
                    bits
                }
            })
    };
    match game.tiles[index([x, y])] {
        Tile::Trail => mask(Tile::path),
        Tile::Bridge => art::BRIDGE,
        Tile::Sea => art::WATER + mask(|t| t != Tile::Sea && t != Tile::Bridge),
        _ => art::GRASS + seed([x, y]) % 4,
    }
}

impl World {
    pub fn new() -> Result<Self> {
        let size = TextureSize::new(art::EDGE, art::EDGE)?;
        let tile = TextureSize::new(art::TILE, art::TILE)?;
        let mut textures = Assets::new();
        let handle =
            textures.insert(Texture::new(size).with_color_space(TextureColorSpace::Linear));
        let mut regions = Vec::new();
        for key in 0..=art::LAST {
            let at = PixelPoint {
                x: key % art::SIDE * art::TILE,
                y: key / art::SIDE * art::TILE,
            };
            regions.push(TextureRegion::new(handle, size, at, tile)?);
        }
        Ok(Self {
            textures,
            handle,
            regions,
            pixels: art::atlas(),
            draws: Vec::with_capacity(1500),
            light: light::IslandLight::default(),
            gpu: None,
        })
    }

    pub fn render(&mut self, game: &Game, frame: &mut RenderFrame<'_>) -> Result<()> {
        let key = (frame.device_id(), frame.surface_format());
        if self.gpu.as_ref().is_none_or(|gpu| gpu.key != key) {
            let renderer = SpriteRenderer::new_for_frame(frame);
            let meta = self.textures.get(self.handle).expect("retained texture");
            let texture =
                renderer.upload_pixels_for_frame(frame, self.handle, meta, &self.pixels)?;
            self.gpu = Some(Gpu {
                key,
                renderer,
                texture,
                lights: None,
            });
        }
        let camera = game.camera.camera(game.view);
        let (origin, size) = camera.viewport([game.view.width(), game.view.height()])?;
        // Overscan by the tallest sprite. Otherwise the top of a pine pops
        // out when its root leaves the view.
        let range = |i: usize| {
            let start = (origin[i].floor() - 2.) as u32;
            let end = (origin[i] + size[i]).ceil() as u32;
            start..GRID[i].min(end.saturating_add(2))
        };
        let visible = || range(1).flat_map(|y| range(0).map(move |x| [x, y]));
        self.draws.clear();
        let sprite = |key: u32, at, size| {
            SpriteDraw::new(self.regions[key as usize])
                .with_position(at)
                .with_size(size)
        };
        let tint = |light: f32| {
            [
                0.46 + light * 0.54,
                0.55 + light * 0.45,
                0.73 + light * 0.27,
                1.,
            ]
        };
        for p in visible() {
            if game.fog.is_explored(p) {
                let raised = p == DRAWBRIDGE && game.status.raised;
                let tile = if raised { art::RAISED } else { ground(game, p) };
                let light = game.visibility_amount(p);
                let color = if raised { [1.; 4] } else { tint(light) };
                self.draws
                    .push(sprite(tile, center(p), [1.; 2]).with_tint(color));
                // Soften the chart edge only on already known land. Never
                // sample or reveal the terrain behind the fog.
                for (i, [dx, dy]) in [[0, -1], [1, 0], [0, 1], [-1, 0]].into_iter().enumerate() {
                    let next = [p[0].wrapping_add_signed(dx), p[1].wrapping_add_signed(dy)];
                    let alpha = match game.fog.visibility(next) {
                        Some(TileVisibility2d::Unknown) => 1.,
                        Some(state) if !raised && light > 0. => {
                            let shade = light - game.fade.amount(next, state);
                            if shade <= 0. {
                                continue;
                            }
                            0.44 * shade
                        }
                        _ => continue,
                    };
                    self.draws.push(
                        sprite(art::HAZE, center(p), [1.; 2])
                            .with_rotation(i as f32 * std::f32::consts::FRAC_PI_2)
                            .with_tint([1., 1., 1., alpha]),
                    );
                }
            } else {
                self.draws
                    .push(sprite(art::MIST + seed(p) % 4, center(p), [1.; 2]));
            }
        }
        for p in visible().filter(|&p| game.fog.is_explored(p)) {
            let [x, y] = center(p);
            let (key, size, offset) = match game.tiles[index(p)] {
                Tile::Pine => (art::PINE, 1.58, -0.43),
                Tile::Rock => (art::STONE, 1.1, -0.16),
                _ => continue,
            };
            self.draws
                .push(sprite(art::SHADOW, [x + 0.12, y + 0.14], [1.32, 0.58]));
            self.draws.push(
                sprite(key, [x, y + offset], [size; 2]).with_tint(tint(game.visibility_amount(p))),
            );
        }
        let terrain_end = self.draws.len();
        for p in game.route.remaining() {
            self.draws.push(sprite(art::DOT, center(p), [0.29; 2]));
        }
        // Arrows on segment midpoints leave the active route's gold dots
        // visible even where both paths cross the same cell.
        let mut last = game.route.cell();
        for p in game.preview_cells() {
            let a = center(last);
            let b = center(p);
            let mid = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
            let angle = (b[1] - a[1]).atan2(b[0] - a[0]);
            self.draws
                .push(sprite(art::CHEVRON, mid, [0.48; 2]).with_rotation(angle));
            last = p;
        }
        if let Some(p) = game.route.destination() {
            self.draws
                .push(sprite(art::DESTINATION, center(p), [0.96; 2]));
        }
        for (lit, p) in game.status.lit.into_iter().zip(LIGHTS) {
            let [x, y] = center(p);
            self.draws
                .push(sprite(art::SHADOW, [x, y + 0.13], [1.7, 0.63]));
            if lit {
                self.draws.push(sprite(art::GLOW, [x, y - 0.8], [5.; 2]));
            }
            self.draws.push(sprite(
                art::TOWER + u32::from(lit),
                [x, y - 0.68],
                [2.12; 2],
            ));
            if lit {
                self.draws.push(sprite(art::GLOW, [x, y - 1.23], [2.7; 2]));
            } else {
                self.draws.push(sprite(art::STAR, [x, y - 1.94], [0.61; 2]));
            }
        }
        if let Some(p) = game.preview_goal().or(game.hover).or(game.map.hovered()) {
            let mut cursor = sprite(art::HOVER, center(p), [1.; 2]);
            if !game.fog.is_explored(p)
                || game.tiles[index(p)].solid()
                || (p == DRAWBRIDGE && game.status.raised)
            {
                cursor.tint = [1., 0.46, 0.37, 1.];
            }
            self.draws.push(cursor);
        }
        let [x, y] = game.route.position().map(|v| v as f32);
        let pose = if game.travelling() {
            1 + (game.time.as_millis() / 115 % 2) as u32
        } else {
            0
        };
        let offset = if pose == 2 { 0.06 } else { 0. };
        let facing = if game
            .route
            .remaining()
            .next()
            .is_some_and(|p| p[0] < game.route.cell()[0])
        {
            -1.
        } else {
            1.
        };
        self.draws.push(sprite(art::GLOW, [x, y - 0.4], [2.6; 2]));
        self.draws
            .push(sprite(art::SHADOW, [x, y + 0.13], [1.05, 0.48]));
        self.draws.push(sprite(
            art::HERO + pose,
            [x, y - 0.45 - offset],
            [1.44 * facing, 1.44],
        ));

        // A return stop can coincide with the current cell. Keep its
        // number legible above the keeper and lantern glow.
        if game.route.waypoints().len() > 1 {
            let surface = [game.view.width(), game.view.height()];
            let edge = (21. * game.dpi).round().clamp(16., 56.) as u32;
            let mut pins = MarkerLayout::new(
                Rect {
                    origin: Point::default(),
                    size: Size::new(surface[0], surface[1]),
                },
                edge,
            );
            let span = edge as f32 / camera.pixels_per_unit;
            for (i, goal) in game.route.waypoints().enumerate() {
                let point = camera.world_to_screen(center(goal), surface)?;
                let lift = if LIGHTS.contains(&goal) { 2.24 } else { 0.26 };
                if let Some(pin) = pins.place_world(point, camera.pixels_per_unit * lift) {
                    let middle = |p: i32| p as f32 + 0.5 * edge as f32;
                    let at = camera
                        .screen_to_world([middle(pin.origin.x), middle(pin.origin.y)], surface)?;
                    self.draws
                        .push(sprite(art::WAYPOINT + i as u32, at, [span; 2]));
                }
            }
        }

        // Draw last in the unlit marker run. Keep both the click target
        // and the symbol the same physical size at every camera zoom.
        if let Some(arrow) = game.indicator()
            && let Some(local) = game
                .view
                .local_position(arrow.position[0], arrow.position[1])
        {
            let at = camera.screen_to_world(
                local.map(|v| v as f32),
                [game.view.width(), game.view.height()],
            )?;
            let key = if game.indicator_hot {
                art::COURSE_HOVER
            } else {
                art::COURSE
            };
            let [dx, dy] = arrow.direction;
            let width = game.indicator_size() / camera.pixels_per_unit;
            self.draws
                .push(sprite(key, at, [width; 2]).with_rotation(dy.atan2(dx) as f32));
        }

        let gpu = self.gpu.as_mut().expect("uploaded");
        let shade = self.light.update(game)
            && !self
                .light
                .tint_if_oversized(game, &mut self.draws[..terrain_end]);
        let mut sprites = self.draws.as_slice();
        frame.with_viewport(game.view, |sub| -> Result<()> {
            if shade {
                let (terrain, markers) = sprites.split_at(terrain_end);
                let batch = gpu.texture.prepare_ordered_run(terrain)?;
                gpu.renderer.draw(sub, camera, &gpu.texture, &batch)?;
                let lights = gpu
                    .lights
                    .get_or_insert_with(|| LightRenderer2d::new_for_frame(sub));
                self.light.draw(lights, sub, camera)?;
                sprites = markers;
            }
            let batch = gpu.texture.prepare_ordered_run(sprites)?;
            gpu.renderer.draw(sub, camera, &gpu.texture, &batch)?;
            Ok(())
        })??;
        Ok(())
    }
}
