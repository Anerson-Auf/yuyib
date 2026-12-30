use std::error::Error;

use yuyib_2d::{PixelPoint, Texture, TextureRegion, TextureSize};
use yuyib_assets::Assets;
use yuyib_game_2d::{
    TileLevel2d, TileLevels2d, TileMapComposer2d, TileNavGrid2d, TileNavLimits2d, TileNavOutcome2d,
    TileRapier2d, TileStamp2d,
};
use yuyib_physics::{
    BodyId2d, CastShape2d, CollisionGroups2d, DynamicsBackend2d, DynamicsWorldConfig2d,
    RapierDynamicsWorld2d, TopDownMoveOptions2d, TopDownMoveStatus2d,
};

type Cell = [u32; 2];
type Point = [f32; 2];
const ORIGIN: Point = [-1025.5, -1026.5];
const SIDE: f32 = 2.0;
const START: Cell = [500, 508];
const GOAL: Cell = [524, 508];
const WALL: TileStamp2d = TileStamp2d {
    solid: true,
    tile: None,
};

fn center(cell: Cell) -> Point {
    let [x, y] = cell.map(|c| (f32::from(u16::try_from(c).unwrap()) + 0.5) * SIDE);
    [ORIGIN[0] + x, ORIGIN[1] + y]
}

fn difference(a: Point, b: Point) -> Point {
    [a[0] - b[0], a[1] - b[1]]
}

fn near(a: Point, b: Point) {
    assert!(
        difference(a, b).iter().all(|v| v.abs() < 0.0002),
        "{a:?} {b:?}"
    );
}

fn build() -> Result<TileLevels2d, Box<dyn Error>> {
    let mut textures = Assets::new();
    let size = TextureSize::new(8, 8)?;
    let handle = textures.insert(Texture::new(size));
    let region = TextureRegion::new(handle, size, PixelPoint::default(), size)?;
    let (map, collision) = TileMapComposer2d::new([1024; 2], [SIDE; 2], vec![region])?
        .stamp([0, 0, 1024, 1024], |x, y| {
            let outer = !(504..=528).contains(&y) && x % 8 == 4 && y % 8 == 4;
            let wall = x == 512 && !matches!(y, 508 | 519..=521);
            (outer || wall || matches!(y, 504 | 528)).then_some(WALL)
        })?
        .build()?;
    let mut levels = TileLevels2d::default();
    levels.insert(TileLevel2d {
        id: "A".into(),
        name: "A".into(),
        map: map.with_position(ORIGIN),
        collision,
    })?;
    levels.activate("A")?;
    Ok(levels)
}

// Сверяем проходы под разными углами. Радиусы выбраны
// вне точного касания, которое у навигации и движения имеет разный смысл.
fn compare(
    nav: &TileNavGrid2d,
    world: &RapierDynamicsWorld2d,
    actor: BodyId2d,
) -> Result<usize, Box<dyn Error>> {
    let mut checked = 0;
    let mut clear = 0;
    let mut checks_left = 1_000_000;
    let stop = TopDownMoveOptions2d {
        slide: false,
        ..TopDownMoveOptions2d::default()
    };
    for radius in [0.39, 0.93] {
        let shape = CastShape2d::Circle {
            radius: SIDE * radius,
        };
        for y in 506..=521 {
            for z in 506..=521 {
                let (a, b) = ([500, y], [524, z]);
                let free = nav.is_segment_clear(a, b, radius, &mut checks_left)?;
                let movement = world.resolve_top_down_motion(
                    center(a),
                    shape,
                    difference(center(b), center(a)),
                    CollisionGroups2d::all(),
                    Some(actor),
                    stop,
                )?;
                assert_eq!(
                    movement.status == TopDownMoveStatus2d::Free,
                    free,
                    "{a:?} {b:?} r={radius} {movement:?}"
                );
                clear += usize::from(free);
                checked += 1;
            }
        }
    }
    assert!(clear > 0 && clear < checked);
    Ok(checked)
}

fn route(nav: &TileNavGrid2d) -> Result<TileNavOutcome2d, Box<dyn Error>> {
    Ok(nav
        .find_path_for_circle(START, GOAL, 1.0, 32_768, &mut 2_000_000)?
        .outcome)
}

fn follow(
    world: &mut RapierDynamicsWorld2d,
    actor: BodyId2d,
    nav: &TileNavGrid2d,
) -> Result<(), Box<dyn Error>> {
    let TileNavOutcome2d::Found(path) = route(nav)? else {
        return Err("нет пути для круга".into());
    };
    assert!(path.len() > 2);
    world.set_translation(actor, center(START))?;
    for edge in path.windows(2) {
        let delta = difference(center(edge[1]), center(edge[0]));
        let result =
            world.move_kinematic_top_down(actor, delta, TopDownMoveOptions2d::default())?;
        assert_eq!(result.status, TopDownMoveStatus2d::Free);
        near(result.translation, delta);
        near(result.position, center(edge[1]));
        near(world.translation(actor).unwrap(), center(edge[1]));
    }
    println!("circle route {path:?}");
    Ok(())
}

pub(super) fn run(benchmark: bool) -> Result<(), Box<dyn Error>> {
    let mut levels = build()?;
    let mut nav = TileNavGrid2d::from_active(&levels, TileNavLimits2d::default())?;
    let mut world = RapierDynamicsWorld2d::new(DynamicsWorldConfig2d::top_down_60hz())?;
    let mut walls = TileRapier2d::default();
    walls.sync_active(&mut world, &levels)?;
    println!("1024x1024, {} fixed colliders", walls.collider_count());
    let actor = world.insert_kinematic_position_ball(center(START), SIDE)?;
    let parked = [-1100.0, -1100.0];
    let capsule = world.insert_kinematic_position_capsule(parked, 1.5, 1.0)?;
    let shapes = [("circle", actor, SIDE), ("capsule", capsule, 1.0)];
    let mut count = compare(&nav, &world, actor)?;
    let options = TopDownMoveOptions2d::default();
    follow(&mut world, actor, &nav)?;

    let face = center([512, 520])[0] - SIDE * 0.5;
    for operation in ["close", "undo", "redo"] {
        let change = match operation {
            "undo" => levels.undo()?.ok_or("нет правки")?,
            "redo" => levels.redo()?.ok_or("нет повтора")?,
            _ => {
                let mut edit = levels.edit()?;
                edit.paint([512, 520], WALL)?;
                edit.commit()?
            }
        };
        let sync = walls.apply_changes(&mut world, &levels, &change)?;
        assert_eq!((sync.updated_chunks, sync.scanned_cells), (1, 1024));
        nav.apply_changes(&change)?;
        count += compare(&nav, &world, actor)?;
        if operation == "undo" {
            follow(&mut world, actor, &nav)?;
        } else {
            assert_eq!(route(&nav)?, TileNavOutcome2d::Unreachable);
        }
        let start = center([500, 520]);
        let end = center([524, 520]);
        for (name, body, radius) in shapes {
            world.set_translation(body, start)?;
            let result = world.move_kinematic_top_down(body, difference(end, start), options)?;
            if operation == "undo" {
                assert_eq!(result.status, TopDownMoveStatus2d::Free);
                near(result.position, end);
            } else {
                assert_eq!(result.status, TopDownMoveStatus2d::Stopped);
                near(result.position, [face - radius, start[1]]);
            }
            println!(
                "{operation} {name} {:?} at {:?}, 1 chunk",
                result.status, result.position
            );
            world.set_translation(body, parked)?;
        }
    }
    println!("{count} segment checks match");
    for (name, body, radius) in shapes {
        println!("{name}");
        let start = [face - radius, center([511, 510])[1]];
        super::measure::run(&mut world, body, start, benchmark)?;
        world.set_translation(body, parked)?;
    }
    walls.release(&mut world)?;
    assert_eq!(world.collider_count(), 2);
    Ok(())
}
