//! One-shot camera commands. The route and its save data never depend on zoom.
use super::{Game, LIGHTS, center};
use yuyib::prelude::MapEdgeIndicator2d;

impl Game {
    pub(super) fn frame_path(&mut self) {
        if self.route.destination().is_none() {
            return;
        }
        let hero = self.route.position().map(|n| n as f32);
        // Include each tower, not just the building at the end of the trip.
        let tops = self.route.waypoints().map(|goal| {
            let [x, y] = center(goal);
            [x, y - if LIGHTS.contains(&goal) { 2.28 } else { 0.48 }]
        });
        let points = [hero, [hero[0], hero[1] - 1.18]]
            .into_iter()
            .chain(tops)
            .chain(self.route.remaining().map(center));
        let short = self.view.width().min(self.view.height()) as f32;
        let pad = (30. * self.dpi).min(short * 0.16);
        // The best attainable framing is still useful at the island edge.
        if self
            .camera
            .frame_points(self.view, points, [pad; 4])
            .is_ok()
        {
            self.following = false;
        }
    }

    pub fn indicator_size(&self) -> f32 {
        (36. * self.dpi).clamp(24., 96.)
    }

    pub fn indicator(&self) -> Option<MapEdgeIndicator2d> {
        let goal = self.route.waypoints().next()?;
        let margin = self.indicator_size() * 0.66;
        if self.status.paused
            || self.status.won()
            || self.view.width().min(self.view.height()) as f32 <= margin * 2. + 8.
        {
            return None;
        }
        self.camera
            .edge_indicator(self.view, center(goal), [margin; 4])
            .ok()
            .flatten()
    }

    pub fn indicator_at(&self, [x, y]: [f64; 2]) -> bool {
        self.indicator().is_some_and(|arrow| {
            let [ax, ay] = arrow.position;
            (x - ax).hypot(y - ay) <= f64::from(self.indicator_size()) * 0.55
        })
    }
}
