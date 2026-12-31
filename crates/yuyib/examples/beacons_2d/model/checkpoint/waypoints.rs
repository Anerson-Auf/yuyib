use super::*;
use serde_json::{Value, json};

const A: Cell = [16, 14];
const B: Cell = [17, 14];
const C: Cell = [18, 14];

fn game() -> Game {
    Game::new(
        RenderViewport::new(0, 0, 800, 540).unwrap(),
        UiImages::default(),
    )
    .unwrap()
}

fn via(goals: &[Cell]) -> Game {
    let mut game = game();
    game.route
        .move_via_where(&game.nav, goals, |p| game.fog.is_explored(p))
        .unwrap();
    assert!(game.route.waypoints().eq(goals.iter().copied()));
    game.status.target = game.route.destination();
    game.tick(Duration::ZERO).unwrap();
    game
}

// Keep the checksum valid even when deliberately crossing versions or editing JSON.
fn slot(header: &[u8], body: &str) -> Vec<u8> {
    let mut bytes = header.to_vec();
    bytes.extend_from_slice(body.as_bytes());
    bytes.extend_from_slice(&checksum(&bytes));
    bytes
}

fn json_body(bytes: &[u8]) -> Value {
    serde_json::from_slice(&bytes[HEADER_V1.len()..bytes.len() - 8]).unwrap()
}

#[test]
fn ordinary_trips_keep_the_original_v1_bytes() {
    let mut original = game();
    original.travel(A);
    let fog = original.fog.save_exploration(MAX_FOG_BYTES).unwrap();
    let body = [
        r#"{"cell":[15,14],"route":[[16,14]],"elapsed":{"secs":0,"nanos":0},"#,
        r#""lit":[false,false,false],"raised":false,"paused":false,"steps":0,"#,
        r#""time":{"secs":0,"nanos":0},"explored":"#,
        &serde_json::to_string(&fog).unwrap(),
        "}",
    ]
    .concat();
    let legacy = slot(b"YBCN\x01\x00\x01\x00", &body);
    assert_eq!(original.checkpoint().unwrap(), legacy);
    let mut loaded = game();
    loaded.restore(&legacy).unwrap();
    assert!(loaded.route.waypoints().eq([A]));
    assert_eq!(loaded.checkpoint().unwrap(), legacy);
}

#[test]
fn partial_step_round_trips_until_only_the_final_goal_remains() {
    for goals in [&[A, B][..], &[A, B, A, C][..]] {
        let mut original = via(goals);
        original.tick(STEP / 2).unwrap();
        let saved = original.checkpoint().unwrap();
        assert!(saved.starts_with(b"YBCN\x02\x00\x01\x00"));
        let mut loaded = game();
        loaded.restore(&saved).unwrap();
        assert!(loaded.route.waypoints().eq(goals.iter().copied()));
        assert!(loaded.route.remaining().eq(original.route.remaining()));
        assert_eq!(loaded.route.segment_elapsed(), STEP / 2);
        loaded.tick(Duration::MAX).unwrap();
        assert_eq!(loaded.checkpoint().unwrap(), saved);
        loaded.tick(STEP - STEP / 2).unwrap();
        assert_eq!(loaded.route.cell(), A);
        assert!(loaded.route.waypoints().eq(goals[1..].iter().copied()));
        let next = loaded.checkpoint().unwrap();
        if goals.len() == 2 {
            assert!(next.starts_with(HEADER_V1));
            assert!(json_body(&next).get("waypoints").is_none());
            original.restore(&next).unwrap();
            assert!(original.route.waypoints().eq([B]));
        } else {
            assert!(next.starts_with(HEADER_V2));
        }
    }
}

#[test]
fn malformed_goals_and_version_mismatches_preserve_the_live_fade_and_chart() {
    let mut live = via(&[B, C]);
    live.tick(STEP).unwrap();
    assert!(live.fade.is_active());
    let fade = live.fade.remaining();
    let before = live.checkpoint().unwrap();
    let pixels: Vec<_> = cells()
        .map(|p| {
            let [x, y] = p.map(|v| i32::try_from(v).unwrap());
            (Point::new(x, y), live.pixel(p))
        })
        .collect();
    let mut reject = |header: &[u8], payload: &Value| {
        let bytes = slot(header, &payload.to_string());
        assert!(
            live.restore(&bytes).is_err(),
            "{header:?} {:?}",
            payload["waypoints"]
        );
        assert_eq!(live.checkpoint().unwrap(), before);
        assert_eq!(live.fade.remaining(), fade);
        assert_eq!(live.images.patch_pixels_rgba8(CHART, &pixels), Ok(0));
    };

    let end = [20, 14];
    let saved = via(&[A, end]).checkpoint().unwrap();
    let mut payload = json_body(&saved);
    assert_eq!(payload["waypoints"], json!([A, end]));
    reject(HEADER_V1, &payload);
    payload["extra"] = json!(true);
    reject(HEADER_V2, &payload);
    payload.as_object_mut().unwrap().remove("extra");
    payload.as_object_mut().unwrap().remove("waypoints");
    reject(HEADER_V2, &payload);
    for bad in [Value::Null, json!([]), json!([end])] {
        payload["waypoints"] = bad;
        reject(HEADER_V1, &payload);
        reject(HEADER_V2, &payload);
    }
    for bad in [
        json!([A, B, C, [19, 14], end]),
        json!([A, A, end]),
        json!([B, A, end]),
        json!([A, B]),
    ] {
        payload["waypoints"] = bad;
        reject(HEADER_V2, &payload);
    }
    // The final goal was already reached before the trailing loop.
    payload["route"] = json!([A, B, C, B]);
    payload["waypoints"] = json!([A, B]);
    reject(HEADER_V2, &payload);
}

#[test]
fn the_cell_limit_applies_to_the_whole_queue_on_save_and_load() {
    let mut game = game();
    // Valid backtracking keeps both goals reachable only at the end.
    let mut route: Vec<_> = [A, START]
        .into_iter()
        .cycle()
        .take(game.tiles.len() - 2)
        .collect();
    let goals = [[15, 15], [15, 16]];
    route.extend(goals);
    game.route
        .resume_via_where(&game.nav, &route, Duration::ZERO, &goals, |p| {
            game.fog.is_explored(p)
        })
        .unwrap();
    let full = game.checkpoint().unwrap();
    game.restore(&full).unwrap();
    assert_eq!(game.route.remaining().len(), game.tiles.len());
    let mut padded = json_body(&full).to_string();
    padded.push_str(&" ".repeat(MAX_SLOT_BYTES - HEADER_V2.len() - 8 - padded.len()));
    game.restore(&slot(HEADER_V2, &padded)).unwrap();
    padded.push(' ');
    assert!(game.restore(&slot(HEADER_V2, &padded)).is_err());

    route.push([15, 17]);
    let goals = [[15, 15], [15, 17]];
    game.route
        .resume_via_where(&game.nav, &route, Duration::ZERO, &goals, |p| {
            game.fog.is_explored(p)
        })
        .unwrap();
    assert!(game.checkpoint().is_err());
    let mut too_long = Checkpoint::decode(&full).unwrap();
    too_long.route = route;
    too_long.waypoints = Some(goals.to_vec());
    let bytes = too_long.encode().unwrap();
    assert!(game.restore(&bytes).is_err());
}
