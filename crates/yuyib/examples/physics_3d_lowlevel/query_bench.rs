//! Измерения пакетных запросов на одном потоке без файлов уровня.

use super::{
    DynamicsBackend3d, DynamicsWorldConfig3d, Error, RapierDynamicsWorld3d, Ray3d, TriangleMesh3d,
    Vec3,
};
use std::{
    hint::black_box,
    time::{Duration, Instant},
};
use yuyib::{
    character_3d::CharacterInput3d,
    physics::{
        Vec2,
        queries3d::{Filter, KinematicPose, KinematicTransform, Limits, QueryResult, SceneQueries},
    },
    profile_3d::RapierImpulseConfig3d,
};

const SIDE: u32 = 128;
const DOWN: Vec3 = Vec3::new(0., -1., 0.);

fn level() -> Result<(RapierDynamicsWorld3d, TriangleMesh3d), Box<dyn Error>> {
    let mut vertices = Vec::new();
    let mut faces = Vec::new();
    for z in 0..=SIDE {
        for x in 0..=SIDE {
            let i = vertices.len() as u32;
            vertices.push([x as f32, (2 * x + z) as f32 / 32., z as f32]);
            if x < SIDE && z < SIDE {
                let j = i + SIDE + 1;
                faces.extend([[i, j + 1, i + 1], [i, j, j + 1]]);
            }
        }
    }
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
    scene.insert_fixed_trimesh(&vertices, &faces)?;
    for i in 0..10_000 {
        scene.insert_fixed_cuboid([160. + (i % 100) as f32, 0., (i / 100) as f32], [0.4; 3])?;
    }
    let reference = TriangleMesh3d::from_indexed(
        &vertices
            .into_iter()
            .map(|[x, y, z]| Vec3::new(x, y, z))
            .collect::<Vec<_>>(),
        faces.as_flattened(),
    )?;
    Ok((scene, reference))
}

fn median(mut run: impl FnMut()) -> f64 {
    let mut ns = [0; 7];
    for elapsed in &mut ns {
        let start = Instant::now();
        run();
        *elapsed = start.elapsed().as_nanos();
    }
    ns.sort_unstable();
    ns[ns.len() / 2] as f64
}

fn measure(label: &str, paths: &[Ray3d], cast: impl Fn(Ray3d) -> QueryResult) {
    let mut max_nodes = 0;
    let mut max_tests = 0;
    for &path in paths {
        let result = cast(path);
        assert!(result.hit.is_some());
        max_nodes = max_nodes.max(result.stats.nodes);
        max_tests = max_tests.max(result.stats.tests);
    }
    let ns = median(|| {
        for &path in paths {
            black_box(cast(black_box(path)));
        }
    }) / paths.len() as f64;
    println!("{label} {ns:.0} ns/query, max nodes {max_nodes}, max tests {max_tests}");
}

fn characters(q: &SceneQueries<'_>) -> Result<(), Box<dyn Error>> {
    let mut actors = Vec::new();
    let offset = 0.3 * (1.0_f32 + 5. / 1024.).sqrt() + 0.001;
    for i in 0..256 {
        let x = 1.25 + 6. * (i % 16) as f32;
        let z = 2.625 + 7. * (i / 16) as f32;
        let p = Vec3::new(x, (2. * x + z) / 32. + offset, z);
        let mut actor = super::mesh_controller::character(p, 0.5)?;
        actor.step_with_queries(CharacterInput3d::idle(), q)?;
        actors.push(actor);
    }
    let input = CharacterInput3d::new(Vec2::new(1., 0.), false)?;
    let mut max_casts = 0;
    let mut max_tests = 0;
    let mut max_error = 0.0_f32;
    let mut batch = actors.clone();
    let ns = median(|| {
        batch.clone_from(&actors);
        for _ in 0..60 {
            for actor in &mut batch {
                let result = actor.step_with_queries(input, q).unwrap();
                assert!(result.support.is_some());
                max_casts = max_casts.max(result.casts);
                max_tests = max_tests.max(result.stats.tests);
                let p = actor.controller().position();
                max_error = max_error.max((p.y - (2. * p.x + p.z) / 32. - offset).abs());
            }
        }
    });
    for (before, after) in actors.iter().zip(&batch) {
        assert!(
            (after.controller().position().x - before.controller().position().x - 6.).abs() < 0.001
        );
    }
    assert!(max_error < 0.0001, "{max_error}");
    println!(
        "256 capsules x 60 ticks, {:.0} ns/character, {:.3} ms/tick, max {max_casts} casts, {max_tests} tests, height error {max_error:.8} m",
        ns / (256. * 60.),
        ns / 60_000_000.
    );
    Ok(())
}

fn turntable(tilt: f32) -> Result<(), Box<dyn Error>> {
    let mut scene = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d::earth_60hz())?;
    let deck = scene.insert_kinematic_position_cuboid([0., -0.1, 0.], [8., 0.1, 8.])?;
    let mut riders = Vec::new();
    let idle = CharacterInput3d::idle();
    let q = scene.queries(Limits::default())?;
    for i in 0_u16..256 {
        let at = Vec3::new(f32::from(i % 16) - 7.5, 0.301, f32::from(i / 16) - 7.5);
        let mut actor = super::mesh_controller::character(at, 0.5)?;
        assert_eq!(actor.step_with_queries(idle, &q)?.support, Some(deck));
        riders.push((actor, at));
    }
    let mut max_error = 0.0_f32;
    let mut max_casts = 0;
    let mut batch = riders.clone();
    let ns = median(|| {
        batch.clone_from(&riders);
        for tick in 1_u16..=60 {
            let yaw = std::f32::consts::TAU * f32::from(tick % 60) / 60.;
            let roll = yaw.sin() * tilt;
            let translation = Vec3::new(0., -0.1, 0.);
            if tilt == 0. {
                scene
                    .set_next_kinematic_pose(
                        deck,
                        KinematicPose {
                            translation,
                            yaw_radians: yaw,
                        },
                    )
                    .unwrap();
            } else {
                let (sy, cy) = (0.5 * yaw).sin_cos();
                let (sr, cr) = (0.5 * roll).sin_cos();
                scene
                    .set_next_kinematic_transform(
                        deck,
                        KinematicTransform {
                            translation,
                            rotation_xyzw: [sy * sr, sy * cr, cy * sr, cy * cr],
                        },
                    )
                    .unwrap();
            }
            scene.step(None).unwrap();
            let q = scene.queries(Limits::default()).unwrap();
            let (s, c) = yaw.sin_cos();
            let (sr, cr) = roll.sin_cos();
            for (rider, at) in &mut batch {
                let frame = rider.step_with_queries(idle, &q).unwrap();
                assert_eq!(frame.support, Some(deck));
                max_casts = max_casts.max(frame.casts);
                let height = at.y - translation.y;
                let x = cr * at.x - sr * height;
                let expected = translation
                    + Vec3::new(c * x + s * at.z, sr * at.x + cr * height, c * at.z - s * x);
                max_error = max_error.max(
                    (rider.controller().position() - expected)
                        .length_squared()
                        .sqrt(),
                );
            }
        }
    });
    let tolerance = if tilt == 0. { 0.0001 } else { 0.001 };
    assert!(max_error < tolerance, "{max_error}");
    println!(
        "turntable, tilt {tilt} rad, 256 capsules x 60 ticks, {:.3} ms/tick including world step, max {max_casts} casts, position error {max_error:.8} m",
        ns / 60_000_000.
    );
    Ok(())
}

fn impulse_sample() -> Result<(Duration, usize, u8), Box<dyn Error>> {
    let mut world = RapierDynamicsWorld3d::new(DynamicsWorldConfig3d {
        gravity: [0.; 3],
        ..DynamicsWorldConfig3d::earth_60hz()
    })?;
    let floor = world.insert_fixed_cuboid([0., -0.1, 0.], [8., 0.1, 260.])?;
    let input = CharacterInput3d::new(Vec2::new(1., 0.), false)?;
    let mut pairs = Vec::new();
    let options = RapierImpulseConfig3d {
        mass: 1.,
        ..Default::default()
    };
    for i in 0_u16..256 {
        let z = 2. * f32::from(i) - 255.;
        let pos = [0.85, 0.801, z];
        let cube = world.insert_dynamic_cuboid(pos, [0.5; 3])?;
        let actor = super::mesh_controller::character(Vec3::new(0., 0.301, z), 0.5)?;
        pairs.push((actor, cube));
    }
    world.step(None)?;
    let queries = world.queries(Limits::default())?;
    for (actor, _) in &mut pairs {
        assert_eq!(
            actor
                .step_with_queries(CharacterInput3d::idle(), &queries)?
                .support,
            Some(floor)
        );
    }
    let mut peak = 0;
    let mut transfers = 0;
    let start = Instant::now();
    for tick in 0..60 {
        world.step(None)?;
        for (actor, cube) in &mut pairs {
            let result = actor.step_with_impulses(input, &mut world, options)?;
            assert_eq!(result.motion.support, Some(floor));
            peak = peak.max(result.motion.casts);
            if let Some(exchange) = result.exchange {
                assert_eq!(exchange.hit.body, *cube);
                transfers += usize::from(exchange.body_impulse.x > 0.);
            }
            if tick == 0 {
                assert!((world.dynamic_motion(*cube)?.linear_velocity.x - 3.).abs() < 1e-4);
            }
        }
    }
    let elapsed = start.elapsed();
    for (actor, cube) in &pairs {
        assert!(actor.controller().position().x > 5.7);
        assert!(world.translation(*cube).unwrap()[0] > 6.5);
        let motion = world.dynamic_motion(*cube)?;
        assert!(
            motion.angular_velocity.length_squared() < 1e-6,
            "{motion:?}"
        );
    }
    Ok((elapsed, transfers, peak))
}

fn impulses() -> Result<(), Box<dyn Error>> {
    let mut times = [Duration::ZERO; 7];
    let mut previous = None;
    for elapsed in &mut times {
        let (duration, transfers, peak) = impulse_sample()?;
        *elapsed = duration;
        if let Some(expected) = previous {
            assert_eq!(expected, (transfers, peak));
        }
        previous = Some((transfers, peak));
    }
    times.sort_unstable();
    let (transfers, peak) = previous.unwrap();
    println!(
        "impulses, 256 capsule-cube pairs x 60 ticks, {:.3} ms/tick including world step, {transfers} transfers, max {peak} casts",
        times[times.len() / 2].as_secs_f64() * 1000. / 60.
    );
    Ok(())
}

fn contact_groups() -> Result<(), Box<dyn Error>> {
    let mut times = [Duration::ZERO; 7];
    let mut peak = 0;
    for t in &mut times {
        let (elapsed, casts) = super::mesh_controller::contact_sample(128)?;
        *t = elapsed;
        peak = peak.max(casts);
    }
    times.sort_unstable();
    println!(
        "contacts, 128 capsules x 4 sliding cubes, {:.3} ms/tick including world step, 512 transfers, max {peak} casts",
        times[times.len() / 2].as_secs_f64() * 1000.
    );
    peak = 0;
    for t in &mut times {
        let (elapsed, casts) = super::mesh_controller::ccd_sample(256)?;
        *t = elapsed;
        peak = peak.max(casts);
    }
    times.sort_unstable();
    println!(
        "CCD, 256 capsules x 1 moving sphere, {:.3} ms/tick including world step and motion index, 256 transfers, max {peak} casts",
        times[times.len() / 2].as_secs_f64() * 1000.
    );
    Ok(())
}

pub(super) fn run() -> Result<(), Box<dyn Error>> {
    let (mut scene, reference) = level()?;
    let rays = (0..4096)
        .map(|k| {
            let x = (k % SIDE) as f32 + 0.25;
            let z = (4 * (k / SIDE)) as f32 + 0.625;
            Ray3d::new(Vec3::new(x, 30., z), DOWN).unwrap()
        })
        .collect::<Vec<_>>();
    let blocks = (0..4096)
        .map(|k| {
            Ray3d::new(
                Vec3::new(160. + (k % 100) as f32, 5., (k / 100) as f32),
                DOWN,
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let limits = Limits {
        colliders: 10_001,
        nodes: 128,
        tests: 8,
    };
    let f = Filter::default();
    println!("32768 triangles, 10000 blocks, median of 7 batches, 4096 queries per batch");
    for indexed in [false, true] {
        if indexed {
            scene.step(None)?;
        }
        // Заимствование готового дерева короче одного отсчёта таймера.
        let preparations = if indexed { 16384 } else { 1 };
        let build_ns = median(|| {
            for _ in 0..preparations {
                black_box(black_box(&scene).queries(limits).unwrap());
            }
        }) / f64::from(preparations);
        let q = scene.queries(limits)?;
        assert_eq!(q.uses_simulation_index(), indexed);
        println!("simulation index {indexed}, prepare {build_ns:.1} ns/batch");
        let mut max_error = 0.0_f32;
        for &ray in &rays {
            let expected = reference.raycast(ray, 32.)?.unwrap();
            let point = q.raycast(ray, 32., f)?.hit.unwrap();
            let sphere = q.sweep_ball(ray, 0.25, 32., f)?.hit.unwrap();
            let capsule = q.sweep_capsule_y(ray, 0.5, 0.25, 32., f)?.hit.unwrap();
            assert_eq!(point.triangle, Some(expected.triangle as u32));
            for (hit, drop) in [
                (point, 0.),
                (sphere, 0.25 / expected.normal.y),
                (capsule, 0.5 + 0.25 / expected.normal.y),
            ] {
                assert!((hit.normal - expected.normal).length_squared() < 1.0e-8);
                max_error = max_error.max((hit.distance + drop - expected.distance).abs());
            }
        }
        assert!(max_error < 0.0001);
        for &path in &blocks {
            let hit = q.raycast(path, 6., f)?.hit.unwrap();
            let origin = path.origin();
            assert_eq!(scene.translation(hit.body), Some([origin.x, 0., origin.z]));
            assert!(hit.triangle.is_none() && (hit.distance - 4.6).abs() < 0.0001);
        }
        println!(
            "matched 4096 static rays and analytical offsets, max distance error {max_error:.8} m"
        );
        measure("ray", &rays, |p| q.raycast(p, 32., f).unwrap());
        measure("ball", &rays, |p| q.sweep_ball(p, 0.25, 32., f).unwrap());
        measure("capsule", &rays, |p| {
            q.sweep_capsule_y(p, 0.5, 0.25, 32., f).unwrap()
        });
        measure("block ray", &blocks, |p| q.raycast(p, 6., f).unwrap());
        if indexed {
            characters(&q)?;
        }
    }
    turntable(0.)?;
    turntable(0.55)?;
    impulses()?;
    contact_groups()
}
