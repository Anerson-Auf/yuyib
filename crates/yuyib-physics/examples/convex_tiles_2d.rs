//! Наклонный тайл, датчик и падающая оболочка без окна.
//! `cargo run -p yuyib-physics --example convex_tiles_2d --features rapier2d`

#[cfg(not(feature = "rapier2d"))]
fn main() -> std::process::ExitCode {
    eprintln!("Для примера convex_tiles_2d включите --features rapier2d");
    std::process::ExitCode::from(2)
}

#[cfg(feature = "rapier2d")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use yuyib_physics::{
        CollisionGroups2d, DynamicsFixedStepper2d, DynamicsWorldConfig2d, RapierDynamicsWorld2d,
        Ray2d, Vec2,
    };

    let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::earth_60hz())?;
    let pixels_per_metre = 32.0;
    let [w, h] = [64.0, 32.0].map(|px| px / pixels_per_metre);
    let tile = world.insert_fixed_convex_hull([-w, 0.0], &[[0.0, 0.0], [w, 0.0], [w, h]])?;
    let x = -w * 0.5;
    let ray = Ray2d::new(Vec2::new(x, 1.5 * h), Vec2::new(0.0, -1.0))?;
    let groups = CollisionGroups2d::all();
    assert!(
        world
            .raycast(ray, 0.9 * h, 1, groups, None, false)?
            .is_none()
    );
    let (body, distance, normal) = world
        .raycast(ray, 2.0 * h, 1, groups, None, false)?
        .ok_or("Луч не нашёл скос")?;
    let hit = ray.point_at(distance);
    assert_eq!(body, tile);
    assert!((hit.y - 0.5 * h).abs() < 1.0e-4);

    let zone = world
        .insert_trigger_convex_hull([-w, h], &[[0.0, 0.0], [w, 0.0], [w, 0.25], [0.0, 0.25]])?;
    let object = world.insert_dynamic_convex_hull(
        [x, 2.0 * h],
        &[[0.0, -0.15], [0.15, 0.0], [0.0, 0.15], [-0.15, 0.0]],
    )?;
    let mut stepper = DynamicsFixedStepper2d::hz60();
    let mut entered = None;
    let mut landed = None;
    for tick in 1..=90 {
        assert_eq!(stepper.step_backend(&mut world, 1.0 / 60.0)?, 1);
        if world.collect_trigger_overlaps().contains(&(zone, object)) {
            entered.get_or_insert(tick);
        }
        if world.collect_contact_pairs().iter().any(|pair| {
            pair.body_a == tile && pair.body_b == object && pair.impulse_magnitude > 0.0
        }) {
            landed.get_or_insert(tick);
        }
    }
    let entered = entered.ok_or("Нет пересечения с датчиком")?;
    let landed = landed.ok_or("Нет контакта с тайлом")?;
    assert!(entered < landed);
    println!(
        "tile=64x32 hit={hit:?} normal={normal:?} sensor_tick={entered} contact_tick={landed}"
    );
    Ok(())
}
