//! Save only game data. Atlas resources, UI focus and transient input stay local.

use super::*;
use serde::{Deserialize, Serialize};

#[cfg(test)]
#[path = "checkpoint/limits.rs"]
mod limits;
#[cfg(test)]
#[path = "checkpoint/prefix.rs"]
mod prefix;
#[cfg(test)]
#[path = "checkpoint/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "checkpoint/waypoints.rs"]
mod waypoints;

pub const MAX_SLOT_BYTES: usize = 16 * 1024;
// Both formats use island revision 1. Revise it if the paths, bridges,
// sight rules, timing or beacon order change.
const HEADER_V1: &[u8; 8] = b"YBCN\x01\x00\x01\x00";
const HEADER_V2: &[u8; 8] = b"YBCN\x02\x00\x01\x00";
const MAX_FOG_BYTES: usize = 1024;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Checkpoint {
    cell: Cell,
    route: Vec<Cell>,
    elapsed: Duration,
    lit: [bool; 3],
    raised: bool,
    paused: bool,
    steps: usize,
    time: Duration,
    explored: Vec<u8>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_waypoints"
    )]
    waypoints: Option<Vec<Cell>>,
}

// Only an absent field means v1. Explicit null and empty arrays are invalid.
fn read_waypoints<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<Vec<Cell>>, D::Error> {
    let goals = Vec::<Cell>::deserialize(input)?;
    if !(2..=MAX_WAYPOINTS).contains(&goals.len()) {
        return Err(serde::de::Error::custom("неверное число целей маршрута"));
    }
    Ok(Some(goals))
}

// FNV-1a, like the YFOG terrain block. Detects accidental damage only.
fn checksum(bytes: &[u8]) -> [u8; 8] {
    bytes
        .iter()
        .fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
        .to_le_bytes()
}

impl Checkpoint {
    fn encode(&self) -> Result<Vec<u8>> {
        let header = if self.waypoints.is_some() {
            HEADER_V2
        } else {
            HEADER_V1
        };
        let mut bytes = header.to_vec();
        serde_json::to_writer(&mut bytes, self)?;
        bytes.extend_from_slice(&checksum(&bytes));
        if bytes.len() > MAX_SLOT_BYTES {
            return Err("снимок слишком велик".into());
        }
        Ok(bytes)
    }

    fn decode(bytes: &[u8]) -> Result<Self> {
        let v2 = bytes.starts_with(HEADER_V2);
        if bytes.len() > MAX_SLOT_BYTES
            || bytes.len() < HEADER_V1.len() + 8
            || !(v2 || bytes.starts_with(HEADER_V1))
        {
            return Err("неподходящий формат или версия острова".into());
        }
        let (body, expected) = bytes.split_at(bytes.len() - 8);
        if checksum(body) != expected {
            return Err("повреждённое сохранение".into());
        }
        let saved: Self = serde_json::from_slice(&body[HEADER_V1.len()..])?;
        if saved.waypoints.is_some() != v2 {
            return Err("маршрут не соответствует версии сохранения".into());
        }
        Ok(saved)
    }
}

impl Game {
    pub fn checkpoint(&self) -> Result<Vec<u8>> {
        let route = self.route.remaining();
        let goals = self.route.waypoints();
        if route.len() > self.tiles.len() || goals.len() > MAX_WAYPOINTS {
            return Err("слишком длинный маршрут".into());
        }
        Checkpoint {
            cell: self.route.cell(),
            route: route.collect(),
            elapsed: self.route.segment_elapsed(),
            lit: self.status.lit,
            raised: self.status.raised,
            paused: self.status.paused,
            steps: self.steps,
            time: self.time,
            explored: self.fog.save_exploration(MAX_FOG_BYTES)?,
            waypoints: (goals.len() > 1).then(|| goals.collect()),
        }
        .encode()
    }

    pub fn restore(&mut self, bytes: &[u8]) -> Result<()> {
        let saved = Checkpoint::decode(bytes)?;
        let mut next = Self::island(self.view, self.images.clone())?;
        if saved.route.len() > next.tiles.len() {
            return Err("слишком длинный маршрут".into());
        }
        let mut fog = TileFog2d::new(GRID, Default::default())?;
        fog.restore_exploration(&saved.explored, MAX_FOG_BYTES)?;
        if cells().any(|c| next.fog.is_explored(c) && !fog.is_explored(c)) {
            return Err("в сохранении пропала исходная карта".into());
        }
        next.fog = fog;
        if saved.raised {
            next.toggle_bridge();
        }
        next.route = TileRoute2d::new(
            &next.nav,
            saved.cell,
            TileRouteConfig2d {
                step: STEP,
                ..Default::default()
            },
        )?;
        let explored = |p| next.fog.is_explored(p);
        if let Some(goals) = &saved.waypoints {
            next.route
                .resume_via_where(&next.nav, &saved.route, saved.elapsed, goals, explored)?;
        } else {
            next.route
                .resume_where(&next.nav, &saved.route, saved.elapsed, explored)?;
        }
        next.status.lit = saved.lit;
        next.status.paused = saved.paused;
        next.status.target = next.route.destination();
        next.status.message = if next.status.target.is_some() {
            "В пути"
        } else {
            "На месте"
        };
        let distance = saved.cell[0].abs_diff(START[0]) + saved.cell[1].abs_diff(START[1]);
        let minimum = STEP.as_nanos() * saved.steps as u128 + saved.elapsed.as_nanos();
        if saved.steps < distance as usize
            // After saturation, a valid move still changes the cell parity.
            || (saved.steps != usize::MAX && !(saved.steps - distance as usize).is_multiple_of(2))
            || saved.time.as_nanos() < minimum
            || LIGHTS
                .into_iter()
                .zip(saved.lit)
                .any(|(p, lit)| p == saved.cell && !lit)
            || (next.status.won()
                && (saved.paused || next.status.target.is_some() || !LIGHTS.contains(&saved.cell)))
        {
            return Err("несовместимые данные экспедиции".into());
        }
        next.steps = saved.steps;
        next.time = saved.time;
        next.reveal(saved.cell)?;
        if next.fog.stats().discovered != 0 {
            return Err("в сохранении отсутствует видимая часть карты".into());
        }
        next.map
            .set_cursor(next.status.target.unwrap_or(saved.cell));
        if next.status.won() {
            next.command(Command::Overview);
        } else {
            next.focus();
        }
        // Do not advance by the time the window was idle. Rebuild the entire
        // chart once: updating observers has replaced the restore deltas.
        next.fresh = true;
        next.publish_chart()?;
        // Loading retires a live gesture but keeps the player's lighting
        // preference. It is not part of the expedition or the save format.
        self.daylight.cancel_pointer();
        next.daylight.set_value(self.daylight.value());
        next.clock = self.clock;
        *self = next;
        Ok(())
    }
}
