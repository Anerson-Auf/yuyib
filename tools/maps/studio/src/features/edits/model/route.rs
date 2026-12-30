use super::{Cell, Editor, Map};
use mapkit::{Route, RouteStatus};

#[derive(Default)]
pub enum RoutePreview {
    #[default]
    Empty,
    Start(Cell),
    Complete(Route),
    Failed(String),
}

impl RoutePreview {
    fn between(map: &Map, start: Cell, goal: Cell) -> Self {
        match map.route(start, goal) {
            Ok(route) => Self::Complete(route),
            Err(message) => Self::Failed(message),
        }
    }

    pub(super) fn pick(&mut self, map: &Map, cell: Cell, clear: bool) {
        *self = if clear {
            Self::Empty
        } else {
            match self {
                Self::Start(start) if map.walkable(*start) => Self::between(map, *start, cell),
                Self::Complete(route)
                    if matches!(
                        route.status,
                        RouteStatus::BlockedGoal | RouteStatus::Unreachable
                    ) =>
                {
                    Self::between(map, route.start, cell)
                }
                _ => Self::Start(cell),
            }
        };
    }

    pub(super) fn refresh(&mut self, map: &Map) {
        *self = match self {
            Self::Start(start) if map.contains(*start) => return,
            Self::Complete(route) if map.contains(route.start) && map.contains(route.goal) => {
                Self::between(map, route.start, route.goal)
            }
            _ => Self::Empty,
        };
    }
}

impl Editor {
    pub fn route_hint(&self) -> (String, bool) {
        match &self.route {
            RoutePreview::Empty => ("Выберите начало пути на полу".into(), false),
            RoutePreview::Start(c) if self.map().walkable(*c) => (
                format!("Из ({}, {})   Выберите конец пути", c.x, c.y),
                false,
            ),
            RoutePreview::Start(_) => ("Нет прохода. Выберите начало на полу".into(), true),
            RoutePreview::Complete(route) => (route.summary(), route.status != RouteStatus::Found),
            RoutePreview::Failed(reason) => (reason.clone(), true),
        }
    }
}
