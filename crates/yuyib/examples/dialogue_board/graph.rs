//! All positions here are local to the graph viewport, in logical pixels.

use super::{
    atlas::Atlas,
    camera::Camera,
    edges::Wires,
    layout::{CARD, Layout},
    model::{Action, Board},
};
use yuyib::{
    gameplay::dialogue::json::DialogueFile,
    ui::{UiCustomEvent, UiCustomPointerEventKind as Kind},
};

#[derive(Clone, Copy)]
enum Drag {
    Map,
    Canvas {
        origin: [f64; 2],
        camera: Camera,
        fitted: bool,
    },
    Card {
        index: usize,
        origin: [f64; 2],
        at: [f64; 2],
    },
}

pub(super) struct Graph {
    pub layout: Layout,
    pub wires: Wires,
    pub cam: Camera,
    pub size: [f64; 2],
    pub target: Option<usize>,
    pub hover: Option<usize>,
    pub atlas: Option<Atlas>,
    drag: Option<Drag>,
    pub blocked: Option<usize>,
    pub moved: bool,
    fitted: bool,
}

fn sub(a: [f64; 2], b: [f64; 2]) -> [f64; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

impl Graph {
    pub(super) fn new(file: &DialogueFile) -> Self {
        let layout = Layout::new(file);
        Self {
            wires: Wires::new(file, &layout),
            layout,
            cam: Camera::default(),
            size: [0., 0.],
            target: None,
            hover: None,
            atlas: None,
            drag: None,
            blocked: None,
            moved: false,
            fitted: true,
        }
    }
    pub(super) fn arrange(&mut self, file: &DialogueFile) {
        self.abort();
        self.layout = Layout::new(file);
        self.wires = Wires::new(file, &self.layout);
        self.fit();
    }
    pub(super) fn resize(&mut self, size: [f64; 2]) {
        if self.size == size {
            return;
        }
        let delta = sub(size, self.size);
        self.size = size;
        self.abort();
        if self.fitted {
            self.cam.fit(&self.layout.at, size);
        } else {
            self.cam.pan(delta.map(|v| v * 0.5));
        }
        self.update_atlas();
    }
    pub(super) fn fit(&mut self) {
        self.abort();
        self.cam.fit(&self.layout.at, self.size);
        self.fitted = true;
        self.update_atlas();
    }
    pub(super) fn reveal(&mut self, index: usize) {
        self.abort();
        self.cam.reveal(self.layout.at[index], self.size);
        self.fitted = false;
        self.update_atlas();
        // Keep the inspected card out from under the overview.
        if let Some(atlas) = &self.atlas {
            let at = self.cam.project(self.layout.at[index]);
            let [x, y, _, _] = atlas.bounds;
            if at[0] + CARD[0] * self.cam.zoom > x && at[1] + CARD[1] * self.cam.zoom > y {
                self.cam
                    .pan([0., y - at[1] - CARD[1] * self.cam.zoom - 12.]);
                self.update_atlas();
            }
        }
    }
    pub(super) fn zoom(&mut self, step: i8) {
        self.zoom_at(self.size.map(|v| v * 0.5), 1.25_f64.powi(i32::from(step)));
    }
    pub(super) fn zoom_at(&mut self, at: [f64; 2], amount: f64) {
        if self.drag.is_some() {
            return;
        }
        self.cam.zoom_at(at, amount);
        self.fitted = false;
        self.update_atlas();
        self.hover = self.hit(at);
    }

    fn update_atlas(&mut self) {
        self.atlas = Atlas::new(&self.layout.at, &self.cam, self.size);
    }
    // Both the painter and the pointer use logical pixels. A long graph can
    // make each card smaller than a single pixel before rounding.
    pub(super) fn screen_card(&self, at: [f64; 2]) -> [f64; 4] {
        let [x, y] = self.cam.project(at).map(f64::round);
        let [w, h] = CARD.map(|v| (v * self.cam.zoom).round().max(1.));
        [x, y, w, h]
    }

    fn hit(&self, p: [f64; 2]) -> Option<usize> {
        if self.atlas.as_ref().and_then(|a| a.world(p)).is_some() {
            return None;
        }
        self.layout.at.iter().rposition(|&at| {
            let [x, y, w, h] = self.screen_card(at);
            (x..x + w).contains(&p[0]) && (y..y + h).contains(&p[1])
        })
    }

    pub(super) fn abort(&mut self) -> bool {
        self.hover = None;
        self.blocked = None;
        self.moved = false;
        match self.drag.take() {
            Some(Drag::Card { index, at, .. }) => self.layout.at[index] = at,
            Some(Drag::Canvas { camera, fitted, .. }) => {
                self.cam = camera;
                self.fitted = fitted;
            }
            Some(Drag::Map) => {}
            None => return false,
        }
        self.update_atlas();
        true
    }
}

impl Graph {
    fn center_map(&mut self, local: [f64; 2]) {
        if let Some(point) = self.atlas.as_ref().and_then(|a| a.world(local)) {
            self.cam
                .pan(sub(self.size.map(|v| v * 0.5), self.cam.project(point)));
            self.fitted = false;
            self.update_atlas();
        }
    }

    fn motion(&mut self, local: [f64; 2]) {
        let Some(drag) = self.drag else {
            return;
        };
        let origin = match drag {
            Drag::Canvas { origin, .. } | Drag::Card { origin, .. } => origin,
            Drag::Map => {
                self.center_map(local);
                return;
            }
        };
        let [dx, dy] = sub(local, origin);
        if !self.moved && dx * dx + dy * dy < 16.0 {
            return;
        }
        self.moved = true;
        match drag {
            Drag::Canvas { camera, .. } => {
                self.cam = camera;
                self.cam.pan([dx, dy]);
                self.fitted = false;
                self.update_atlas();
            }
            Drag::Card { index, at, .. } => {
                let delta = sub(self.cam.world(local), self.cam.world(origin));
                let x = (at[0] + delta[0]).clamp(-1e6, 1e6);
                let y = (at[1] + delta[1]).clamp(-1e6, 1e6);
                self.layout.at[index] = [x, y];
                self.blocked = self
                    .layout
                    .at
                    .iter()
                    .enumerate()
                    .any(|(i, p)| {
                        i != index
                            && (x - p[0]).abs() < CARD[0] + 8.
                            && (y - p[1]).abs() < CARD[1] + 8.
                    })
                    .then_some(index);
            }
            Drag::Map => {}
        }
    }

    pub(super) fn dragging(&self) -> Option<(usize, [f64; 2])> {
        if self.moved
            && let Some(Drag::Card { index, at, .. }) = self.drag
        {
            Some((index, at))
        } else {
            None
        }
    }
}

impl Board {
    pub(super) fn pointer(&mut self, event: UiCustomEvent) {
        if self.field.is_some() || self.confirm.is_some() {
            return;
        }
        let UiCustomEvent::Pointer(event) = event else {
            if self.play.is_none() {
                if let Some(i) = self.graph.target {
                    self.perform(Action::Select(i));
                } else if self.linking.is_none() {
                    self.perform(Action::Write(super::model::Field::Text));
                }
            }
            return;
        };
        let local = event.local_position();
        let p = [f64::from(local.x), f64::from(local.y)];
        let g = &mut self.graph;
        match event.kind() {
            Kind::Press => {
                let index = g.hit(p);
                g.moved = false;
                if g.atlas.as_ref().and_then(|a| a.world(p)).is_some() {
                    g.drag = Some(Drag::Map);
                    g.center_map(p);
                } else if let Some(index) = index
                    && self.play.is_none()
                {
                    g.drag = Some(Drag::Card {
                        index,
                        at: g.layout.at[index],
                        origin: p,
                    });
                } else {
                    g.drag = Some(Drag::Canvas {
                        origin: p,
                        camera: g.cam,
                        fitted: g.fitted,
                    });
                }
            }
            Kind::Enter | Kind::Move => {
                g.hover = g.hit(p);
                if g.drag.is_none() {
                    return;
                }
                g.motion(p);
            }
            Kind::Release => {
                g.motion(p);
                let selected = g.hit(p);
                let drag = g.drag.take();
                let moved = std::mem::take(&mut g.moved);
                if let Some(Drag::Card { index, at, .. }) = drag {
                    let inside = event.bounds().contains(event.position());
                    if moved {
                        if g.blocked.take().is_some() || !inside || self.linking.is_some() {
                            g.layout.at[index] = at;
                        } else {
                            g.wires = Wires::new(self.history.file(), &g.layout);
                            g.fitted = false;
                            self.message = "Позиции хранятся до следующей раскладки".into();
                            self.warning = false;
                        }
                        g.update_atlas();
                    } else if inside && selected == Some(index) {
                        if self.linking.is_none() && g.cam.zoom < 0.58 {
                            g.reveal(index);
                        }
                        self.perform(Action::Select(index));
                        return;
                    }
                }
            }
            Kind::Leave => {
                g.hover = None;
                return;
            }
            Kind::Click => return,
        }
        self.touch();
    }
}
