use crate::{Cell, Layer, Map, Result};
use serde::Serialize;
use yuyib_game_2d::{TileCollision2d, TileNavGrid2d};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RouteStatus {
    Found,
    BlockedStart,
    BlockedGoal,
    Unreachable,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Route {
    pub start: Cell,
    pub goal: Cell,
    pub status: RouteStatus,
    pub steps: Option<usize>,
    /// Both endpoints included. Empty if there is no route.
    pub path: Vec<Cell>,
}

impl Route {
    pub fn summary(&self) -> String {
        match self.status {
            RouteStatus::Found => format!("Шагов до цели  {}", self.steps.unwrap_or(0)),
            RouteStatus::BlockedStart => "Начало пути непроходимо".into(),
            RouteStatus::BlockedGoal => "Конец пути непроходим".into(),
            RouteStatus::Unreachable => "Между клетками нет прохода".into(),
        }
    }
}

impl Map {
    /// The map profile treats every nonempty wall and every missing floor as solid.
    /// This does not depend on editor visibility or the importer's collision layer name.
    pub fn walkable(&self, cell: Cell) -> bool {
        self.tile(Layer::Floor, cell) == Some(1) && self.tile(Layer::Walls, cell) == Some(0)
    }

    /// Shortest four-connected path in tile coordinates, limited by the map's 128 × 128 bounds.
    pub fn route(&self, start: Cell, goal: Cell) -> Result<Route> {
        if !self.contains(start) || !self.contains(goal) {
            return Err("Точка маршрута за границей карты".into());
        }
        let mut route = Route {
            start,
            goal,
            status: RouteStatus::Unreachable,
            steps: None,
            path: vec![],
        };
        if !self.walkable(start) {
            route.status = RouteStatus::BlockedStart;
        } else if !self.walkable(goal) {
            route.status = RouteStatus::BlockedGoal;
        } else {
            let grid = [self.width(), self.height()];
            let solid = self.cells().map(|cell| !self.walkable(cell)).collect();
            let collision = TileCollision2d::new(grid, solid).map_err(|e| e.to_string())?;
            let nav = TileNavGrid2d::from_collision(grid, &collision).map_err(|e| e.to_string())?;
            if let Some(path) = nav.find_path([start.x, start.y], [goal.x, goal.y]) {
                route.status = RouteStatus::Found;
                route.steps = Some(path.len() - 1);
                route.path = path.into_iter().map(|[x, y]| Cell::new(x, y)).collect();
            }
        }
        Ok(route)
    }
}
