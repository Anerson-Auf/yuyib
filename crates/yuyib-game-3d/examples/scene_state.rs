//! Два запуска с явным путём к файлу и отдельное измерение без файлового ввода.
//! `cargo run -p yuyib-game-3d --example scene_state -- write target/scene.y3ds`
//! `cargo run -p yuyib-game-3d --example scene_state -- read target/scene.y3ds`
//! `cargo run --release -p yuyib-game-3d --example scene_state -- bench 10000`

use std::{
    env,
    error::Error,
    fs::File,
    io::{Read, Write},
    time::{Duration, Instant},
};

use yuyib_assets::Assets;
use yuyib_ecs::prelude::*;
use yuyib_game_3d::{
    CollisionFlags3d, LocalTransform3d, Model3d, Parent3d, RenderFlags3d, SceneSaveSet3d,
    SceneState3d, SceneStateLimit3d, WorldTransform3d, extract_models,
    extract_models_for_static_collision, extract_models_for_view, propagate_world_transforms,
};
use yuyib_model::{Model, ModelHandle};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const SCENE: u128 = 0x5cf0a501_942f_42ab_8ae7_4ba6c3300f12;
const OBJECT_BASE: u128 = 0xc13e3992_1725_4137_bec0_03a9f6300000;
const FILE_OBJECTS: usize = 8;

struct Scene {
    world: World,
    set: SceneSaveSet3d,
    objects: Vec<Entity>,
    assets: Assets<Model>,
    model: ModelHandle,
}

#[derive(Clone, Copy, Debug)]
enum Shape {
    Chain,
    Wide,
}

impl Scene {
    fn new(count: usize, order: usize) -> Result<Self> {
        let mut world = World::new();
        let mut assets = Assets::new();
        for _ in 0..order {
            world.spawn_empty();
            assets.insert(Model::cube(0.125)?);
        }
        let model = assets.insert(Model::cube(0.25)?);
        let mut set = SceneSaveSet3d::new(&world, SCENE)?;
        let mut objects = vec![Entity::PLACEHOLDER; count];
        for i in 0..count {
            let index = match order {
                0 => i,
                1 => count - 1 - i,
                _ => (i + count / 2) % count,
            };
            let entity = world
                .spawn((LocalTransform3d::IDENTITY, Model3d::new(model)))
                .id();
            set.bind(OBJECT_BASE + index as u128 + 1, entity)?;
            objects[index] = entity;
        }
        Ok(Self {
            world,
            set,
            objects,
            assets,
            model,
        })
    }

    fn change(&mut self, shape: Shape) -> Result<()> {
        let root = self.objects.len() - 1;
        for (i, &entity) in self.objects.iter().enumerate() {
            let mut object = self.world.entity_mut(entity);
            object.insert((
                LocalTransform3d::from_translation([1.0, 0.0, 0.0]),
                Model3d::new(self.model)
                    .with_visible(i % 5 != 4)
                    .with_render_order(i32::try_from(i)?),
                RenderFlags3d::new(i % 7 != 6),
                CollisionFlags3d {
                    enabled: i % 3 != 2,
                    ..CollisionFlags3d::solid()
                },
                ViewMask::from_bits(1 << (i % 2)),
            ));
            if i != root {
                let parent = match shape {
                    Shape::Chain => i + 1,
                    Shape::Wide => root,
                };
                object.insert(Parent3d::new(self.objects[parent]));
            }
        }
        Ok(())
    }

    fn verify(&mut self, shape: Shape) -> Result<usize> {
        let count = self.objects.len();
        let expected = match shape {
            Shape::Chain => count,
            Shape::Wide => 2,
        };
        let matrix = self
            .world
            .get::<WorldTransform3d>(self.objects[0])
            .ok_or("missing world transform")?;
        if matrix.translation() != [expected as f32, 0.0, 0.0] {
            return Err("unexpected world transform".into());
        }
        let draws = extract_models(&mut self.world);
        if draws.model_count() != (0..count).filter(|i| i % 5 != 4 && i % 7 != 6).count() {
            return Err("unexpected visibility".into());
        }
        let draw = draws.batches()[0].draws()[0];
        assert_eq!(draw.model, self.model);
        assert!(self.assets.get(draw.model).is_some());
        if draw.model_matrix[12] != expected as f32
            || extract_models_for_view(&mut self.world, ViewMask::BASE).model_count()
                != (0..count)
                    .filter(|i| i % 2 == 0 && i % 5 != 4 && i % 7 != 6)
                    .count()
            || extract_models_for_static_collision(&mut self.world).model_count()
                != (0..count).filter(|i| i % 3 != 2).count()
        {
            return Err("unexpected extraction for sample scene".into());
        }
        propagate_world_transforms(&mut self.world)?;
        assert_eq!(extract_models(&mut self.world), draws);
        Ok(draws.model_count())
    }
}

fn measure(count: usize, shape: Shape) -> Result<()> {
    let mut source = Scene::new(count, 0)?;
    source.change(shape)?;
    let mut samples = Vec::new();
    let mut bytes_len = 0;
    for _ in 0..5 {
        let mut target = Scene::new(count, 1)?;
        let start = Instant::now();
        let saved = source.set.capture(&source.world)?;
        let captured = Instant::now();
        let bytes = saved.to_bytes();
        let encoded = Instant::now();
        let state = SceneState3d::from_bytes(&bytes)?;
        let decoded = Instant::now();
        let report = target.set.restore(&mut target.world, &state)?;
        let restored = Instant::now();
        let extracted = extract_models(&mut target.world);
        let end = Instant::now();
        samples.push([
            captured - start,
            encoded - captured,
            decoded - encoded,
            restored - decoded,
            end - restored,
        ]);
        bytes_len = bytes.len();
        assert_eq!(report.restored, count);
        assert_eq!(target.verify(shape)?, extracted.model_count());
        assert!(target.set.capture(&target.world)?.to_bytes() == bytes);
    }
    let median = |index: usize| {
        let mut timings: Vec<Duration> = samples.iter().map(|sample| sample[index]).collect();
        timings.sort_unstable();
        timings[timings.len() / 2].as_secs_f64() * 1000.0
    };
    println!(
        "{shape:?} n={count} bytes={bytes_len} median_ms(5) capture={:.3} encode={:.3} decode={:.3} restore={:.3} extract={:.3}",
        median(0),
        median(1),
        median(2),
        median(3),
        median(4)
    );
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    let argument = args
        .next()
        .ok_or("expected write <path>, read <path> or bench <count>")?;
    if args.next().is_some() {
        return Err("unexpected extra argument".into());
    }
    match command.as_deref().and_then(|v| v.to_str()) {
        Some("write") => {
            let mut scene = Scene::new(FILE_OBJECTS, 0)?;
            scene.change(Shape::Chain)?;
            let bytes = scene.set.capture(&scene.world)?.to_bytes();
            let mut file = File::create_new(argument)?;
            file.write_all(&bytes)?;
            file.sync_all()?;
            println!("write objects={FILE_OBJECTS} bytes={}", bytes.len());
        }
        Some("read") => {
            let mut bytes = Vec::new();
            File::open(argument)?
                .take(SceneStateLimit3d::Bytes.maximum() as u64 + 1)
                .read_to_end(&mut bytes)?;
            let state = SceneState3d::from_bytes(&bytes)?;
            for order in [1, 2] {
                let mut fresh = Scene::new(FILE_OBJECTS, order)?;
                let stats = fresh.set.restore(&mut fresh.world, &state)?;
                let visible = fresh.verify(Shape::Chain)?;
                assert_eq!(
                    fresh.set.capture(&fresh.world)?.to_bytes(),
                    state.to_bytes()
                );
                println!(
                    "read order={order} restored={} visible={visible} verified",
                    stats.restored
                );
            }
        }
        Some("bench") => {
            let count = argument.to_str().ok_or("invalid count")?.parse::<usize>()?;
            if !(2..=SceneStateLimit3d::Objects.maximum()).contains(&count) {
                return Err("expected 2..=65536 objects".into());
            }
            measure(count, Shape::Wide)?;
            measure(count, Shape::Chain)?;
        }
        _ => return Err("expected write, read or bench".into()),
    }
    Ok(())
}
