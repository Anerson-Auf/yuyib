use std::{error::Error, hint::black_box, time::Instant};

use yuyib_physics::{
    CastShape2d, RapierDynamicsWorld2d, Ray2d, ShapeCastError2d, ShapeCastOptions2d, Vec2,
};

pub(super) fn run(
    world: &RapierDynamicsWorld2d,
    origin: [f32; 2],
    cell: [f32; 2],
) -> Result<(), Box<dyn Error>> {
    let mut paths = Vec::with_capacity(1024);
    for i in 0..1024 {
        let col = 4 + 8 * (i % 128);
        let row = 4 + 8 * ((i * 37 + i / 128) % 128);
        let start = Vec2::new(
            origin[0] + col as f32 * cell[0] - 4.0,
            origin[1] + (row as f32 + 0.5) * cell[1],
        );
        paths.push(Ray2d::new(start, Vec2::new(1.0, 0.0))?);
    }
    let one = ShapeCastOptions2d {
        max_candidates: 1,
        ..Default::default()
    };
    println!(
        "1024x1024, {} colliders, 1024 casts per sample, 5 warmups, 31 samples",
        world.collider_count()
    );
    for shape in [
        CastShape2d::Circle { radius: 0.5 },
        CastShape2d::CapsuleY {
            half_height: 1.0,
            radius: 0.5,
        },
    ] {
        let mut nodes = 0;
        for &path in &paths {
            let report = world.cast_shape(path, shape, 6.0, one)?;
            assert_eq!((report.candidates, report.tested), (1, 1));
            nodes = nodes.max(report.visited_nodes);
            let hit = report.hit.ok_or("нет препятствия")?;
            assert!((hit.distance - 3.5).abs() < 0.0002);
            assert!(hit.normal.x < -0.999);
        }
        let mut samples = Vec::with_capacity(31);
        for i in 0..36 {
            let start = Instant::now();
            for &path in &paths {
                let _ = black_box(world.cast_shape(path, shape, 6.0, one)?);
            }
            let elapsed = start.elapsed();
            if i >= 5 {
                samples.push(elapsed);
            }
        }
        samples.sort_unstable();
        println!(
            "{shape:?} median {:?} p95 {:?} max_nodes={nodes} candidates=1",
            samples[15], samples[29]
        );
    }
    let long = Ray2d::new(
        Vec2::new(origin[0], origin[1] + 4.5 * cell[1]),
        Vec2::new(1.0, 0.0),
    )?;
    let run = |options| {
        world.cast_shape(
            long,
            CastShape2d::Circle { radius: 0.5 },
            1024.0 * cell[0],
            options,
        )
    };
    let all = run(ShapeCastOptions2d::default())?;
    assert_eq!((all.candidates, all.tested), (129, 129));
    assert!(all.hit.is_some());
    assert_eq!(
        run(ShapeCastOptions2d {
            max_candidates: 8,
            ..Default::default()
        }),
        Err(ShapeCastError2d::CandidateLimit { limit: 8 })
    );
    assert_eq!(
        run(ShapeCastOptions2d {
            max_nodes: 16,
            ..Default::default()
        }),
        Err(ShapeCastError2d::NodeLimit { limit: 16 })
    );
    println!(
        "long sweep {} nodes, {} candidates, rejected at 16 nodes or 8 candidates",
        all.visited_nodes, all.candidates
    );
    Ok(())
}
