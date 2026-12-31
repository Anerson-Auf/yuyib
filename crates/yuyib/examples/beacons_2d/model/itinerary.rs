//! Snapshot small enough to tag a pending pointer or gamepad action.
//! The route owns the queue. Snapshots never advance independently of it.

use super::{Cell, Game, MAX_WAYPOINTS, TileRouteOutcome2d};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stops {
    cells: [Cell; MAX_WAYPOINTS],
    count: usize,
}

impl Stops {
    pub fn as_slice(&self) -> &[Cell] {
        &self.cells[..self.count]
    }

    fn push(&mut self, goal: Cell) -> Result<(), &'static str> {
        if self.as_slice().last() == Some(&goal) {
            return Err("Это уже последняя точка");
        }
        let Some(next) = self.cells.get_mut(self.count) else {
            return Err("В пути уже четыре точки");
        };
        *next = goal;
        self.count += 1;
        Ok(())
    }
}

/// Binds input to the exact order seen at press time. Advancing within
/// a leg preserves it. Finishing a leg or changing the order retires it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OrderKey {
    stops: Stops,
    session: u64,
    extending: bool,
    choosing: bool,
    paused: bool,
}

impl Game {
    pub fn order_key(&self) -> OrderKey {
        OrderKey {
            stops: self.stops(),
            session: self.session,
            extending: self.extending(),
            choosing: self.status.appending,
            paused: self.status.paused,
        }
    }

    #[cfg(feature = "gamepad-2d")]
    pub fn session(&self) -> Option<u64> {
        self.route.destination().map(|_| self.session)
    }

    pub fn stops(&self) -> Stops {
        let mut stops = Stops::default();
        for goal in self.route.waypoints() {
            stops.push(goal).expect("bounded island itinerary");
        }
        stops
    }

    /// The button lets the player aim without racing the last step. Shift
    /// leaves movement live, for chaining orders without opening a mode.
    pub fn extending(&self) -> bool {
        (self.status.appending || self.shift) && self.moving()
    }

    pub fn travelling(&self) -> bool {
        self.moving() && !self.status.appending
    }

    pub(super) fn toggle_append(&mut self) {
        if !self.moving() {
            return;
        }
        if !self.status.appending && self.route.waypoints().len() >= MAX_WAYPOINTS {
            self.status.message = "В пути уже четыре точки";
            return;
        }
        self.status.appending = !self.status.appending;
        self.fresh = true;
        self.map.cancel_pointer();
        self.status.message = if self.status.appending {
            "Выберите следующую точку"
        } else {
            "В пути"
        };
    }

    pub(super) fn request_stops(&self, goal: Cell) -> Result<Stops, &'static str> {
        let mut stops = if self.extending() {
            self.stops()
        } else {
            Stops::default()
        };
        stops.push(goal)?;
        Ok(stops)
    }

    pub(super) fn undo_last(&mut self) {
        if !self.moving() {
            return;
        }
        if self.route.pop_waypoint().is_none() {
            self.status.message = "Осталась одна точка";
            return;
        }
        // Editing the tail must not cancel a saved detour or a manual camera.
        self.fresh |= self.status.appending;
        self.status.appending = false;
        self.status.target = self.route.destination();
        self.session = self.session.wrapping_add(1);
        if let Some(goal) = self.status.target {
            self.map.set_cursor(goal);
        }
        self.status.message = "Точка убрана";
    }

    pub(super) fn set_course(&mut self, stops: Stops, success: &'static str) {
        let goals = stops.as_slice();
        let Some(&goal) = goals.last() else { return };
        let allowed = |p| self.fog.is_explored(p);
        let result = if goals.len() > 1 {
            self.route.append_where(&self.nav, goal, allowed)
        } else {
            self.route.move_to_where(&self.nav, goal, allowed)
        };
        let Ok(plan) = result else {
            self.status.message = "Не удалось проложить путь";
            return;
        };
        self.status.message = match plan.outcome {
            TileRouteOutcome2d::Ready(n) => {
                self.fresh |= self.status.appending;
                self.status.appending = false;
                self.follow_target(goal);
                if n == 0 {
                    "Вы уже здесь"
                } else {
                    success
                }
            }
            TileRouteOutcome2d::Unreachable => "Сюда не пройти",
            TileRouteOutcome2d::BudgetExhausted => "Выберите цель поближе",
        };
    }
}
