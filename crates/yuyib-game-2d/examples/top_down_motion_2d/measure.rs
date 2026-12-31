use std::{error::Error, hint::black_box, time::Instant};

use yuyib_physics::{
    BodyId2d, DynamicsBackend2d, RapierDynamicsWorld2d, TopDownMoveError2d, TopDownMoveOptions2d,
    TopDownMoveStatus2d,
};

pub(super) fn run(
    world: &mut RapierDynamicsWorld2d,
    actor: BodyId2d,
    start: [f32; 2],
    benchmark: bool,
) -> Result<(), Box<dyn Error>> {
    let options = TopDownMoveOptions2d::default();
    world.set_translation(actor, start)?;
    let limited = TopDownMoveOptions2d {
        max_iterations: 1,
        ..options
    };
    assert_eq!(
        world.move_kinematic_top_down(actor, [1.0, 0.125], limited),
        Err(TopDownMoveError2d::IterationLimit { limit: 1 })
    );
    assert_eq!(world.translation(actor), Some(start));

    let mut times = Vec::with_capacity(31);
    let mut steps = Vec::with_capacity(1024);
    let mut candidates = 0;
    let mut worst = 0.0_f32;
    let repeats = if benchmark { 36 } else { 1 };
    for pass in 0..repeats {
        steps.clear();
        let now = Instant::now();
        for tick in 0..1024 {
            let dy = if tick % 64 < 32 { 0.125 } else { -0.125 };
            steps.push(black_box(world.move_kinematic_top_down(
                actor,
                [1.0, dy],
                options,
            )?));
        }
        let elapsed = now.elapsed();
        if pass >= 5 {
            times.push(elapsed);
        }
        let mut y = start[1];
        for (tick, step) in steps.iter().enumerate() {
            y += if tick % 64 < 32 { 0.125 } else { -0.125 };
            assert_eq!(step.status, TopDownMoveStatus2d::Slid, "{tick} {step:?}");
            assert_eq!((step.iterations, step.hits.len()), (2, 1));
            candidates = candidates.max(step.candidates);
            worst = worst
                .max((step.position[0] - start[0]).abs())
                .max((step.position[1] - y).abs());
        }
        assert!(worst <= 0.0002);
    }
    println!("1024 wall slides, max position error {worst}, max candidates {candidates}");
    if benchmark {
        times.sort_unstable();
        println!(
            "5 warmups, 31 samples of 1024 moves, median {:?}, p95 {:?}",
            times[15], times[29]
        );
    }
    world.set_translation(actor, [-1_000_000.0, start[1]])?;
    let fast = world.move_kinematic_top_down(actor, [2_000_000.0, 0.0], options)?;
    assert_eq!(fast.status, TopDownMoveStatus2d::Stopped);
    assert!((0.0..0.2).contains(&(start[0] - fast.position[0])));
    println!(
        "2000000 units, stopped at {:?}, {} candidates",
        fast.position, fast.candidates
    );
    Ok(())
}
