//! Draw graph geometry in a single clipped custom control. Labels use the
//! same retained font atlas and DPI conversion as the inspector.

use super::{control::*, layout::CARD, lines, model::Board};
use yuyib::{
    ui::{Color, Rect},
    ui_render::{UiClipRect, UiPaintCanvas},
};

struct Plot<'a> {
    canvas: &'a mut UiPaintCanvas,
    area: Rect,
    left: usize,
}

impl Plot<'_> {
    fn fill(&mut self, r: [f64; 4], color: Color) {
        let [x, y, w, h] = r;
        if self.left == 0
            || x + w < 0.
            || y + h < 0.
            || x > self.area.size.width as f64
            || y > self.area.size.height as f64
        {
            return;
        }
        let local = rect(
            self.area.origin.x + x.round() as i32,
            self.area.origin.y + y.round() as i32,
            (w.round() as i32).max(1),
            (h.round() as i32).max(1),
        );
        if let Some(clip) = UiClipRect::new(self.area).intersection(local) {
            self.canvas.rectangle(clip, color);
            self.left -= 1;
        }
    }

    fn ring(&mut self, [x, y, w, h]: [f64; 4], t: f64, c: Color) {
        self.fill([x, y, w, t], c);
        self.fill([x, y + h - t, w, t], c);
        self.fill([x, y, t, h], c);
        self.fill([x + w - t, y, t, h], c);
    }

    fn grid(&mut self, b: &Board) {
        let g = &b.graph;
        let mut step = g.cam.zoom * 26.;
        let min = 24_f64.max((g.size[0] * g.size[1] / 3400.).sqrt());
        while step < min {
            step *= 2.;
        }
        while step > min * 2. {
            step *= 0.5;
        }
        let [x0, y0] = g.cam.project([0., 0.]).map(|v| v.rem_euclid(step));
        let mut y = y0;
        while y < g.size[1] {
            let mut x = x0;
            while x < g.size[0] {
                self.fill([x, y, 2., 2.], Color::rgb(28, 44, 61));
                x += step;
            }
            y += step;
        }
    }

    fn wires(&mut self, b: &Board) {
        let g = &b.graph;
        let z = g.cam.zoom;
        // Put recently followed and selected paths above the surrounding wires.
        for highlighted in [false, true] {
            for (i, e) in g.layout.edges.iter().enumerate() {
                if self.left <= 12000 && !highlighted {
                    break;
                }
                if self.left <= 6300 {
                    return;
                }
                let used = b.play.as_ref().is_some_and(|p| p.used(e.from, e.choice));
                let outgoing = e.from == b.selected
                    && b.choice.is_none_or(|c| c == e.choice)
                    && b.play
                        .as_ref()
                        .is_none_or(|p| p.visible().contains(&e.choice));
                let incoming = e.to == b.selected;
                if highlighted != (used || outgoing || incoming) {
                    continue;
                }
                let c = if used {
                    GOLD
                } else if outgoing {
                    MINT
                } else if incoming {
                    SEA
                } else if !g.layout.reachable[e.from] {
                    Color::rgb(79, 61, 73)
                } else {
                    Color::rgb(69, 96, 122)
                };
                let t = if highlighted || z > 0.67 { 2. } else { 1. };
                let mut last = None;
                for line in g.wires.points(i).windows(2) {
                    let [x, y] = g.cam.project(line[0]);
                    let [u, v] = g.cam.project(line[1]);
                    self.fill(
                        [
                            x.min(u) - t * 0.5,
                            y.min(v) - t * 0.5,
                            (x - u).abs() + t,
                            (y - v).abs() + t,
                        ],
                        c,
                    );
                    last = Some(([x, y], [u, v]));
                }
                if z >= 0.44
                    && let Some(([x, y], [u, v])) = last
                {
                    let dx = if x == u { 0. } else { (x - u).signum() };
                    let dy = if y == v { 0. } else { (y - v).signum() };
                    for k in 0..4 {
                        let j = k as f64;
                        let (w, h) = if dx != 0. {
                            (2., 2. + 2. * j)
                        } else {
                            (2. + 2. * j, 2.)
                        };
                        self.fill(
                            [
                                u + dx * (2. * j + 1.) - w / 2.,
                                v + dy * (2. * j + 1.) - h / 2.,
                                w,
                                h,
                            ],
                            c,
                        );
                    }
                }
            }
        }
    }
}

fn accent(b: &Board, i: usize) -> Color {
    if b.graph.blocked == Some(i) {
        return CORAL;
    }
    if b.linking.is_some() && (b.graph.target == Some(i) || b.graph.hover == Some(i)) {
        return GOLD;
    }
    if i == b.selected {
        return MINT;
    }
    if b.play.as_ref().is_some_and(|p| p.visits(i) > 0) {
        return GOLD;
    }
    if b.field.is_some() && b.results.contains(&i) {
        return SEA;
    }
    if !b.graph.layout.reachable[i] {
        return CORAL;
    }
    if i == b.graph.layout.start {
        return GOLD;
    }
    if b.graph.hover == Some(i) {
        return SEA;
    }
    LINE
}

pub(super) fn draw(b: &Board, area: Rect, focused: bool, canvas: &mut UiPaintCanvas) {
    let g = &b.graph;
    let [w, h] = CARD.map(|v| v * g.cam.zoom);
    canvas.fill(SKY);
    let mut plot = Plot {
        canvas,
        area,
        left: 55_000,
    };
    plot.grid(b);
    plot.wires(b);
    let dragged = g.dragging();
    if let Some((_, at)) = dragged {
        let [x, y] = g.cam.project(at);
        plot.ring([x, y, w, h], 1., MUTED);
    }
    for i in (0..g.layout.at.len())
        .filter(|&i| Some(i) != dragged.map(|d| d.0))
        .chain(dragged.map(|d| d.0))
    {
        let [x, y, w, h] = g.screen_card(g.layout.at[i]);
        let c = accent(b, i);
        let bg = if i == b.selected {
            Color::rgb(22, 58, 66)
        } else if g.hover == Some(i) {
            BUTTON
        } else if !g.layout.reachable[i] {
            Color::rgb(51, 37, 51)
        } else {
            SURFACE
        };
        if w < 14. || h < 10. {
            plot.fill([x, y, w, h], c);
            continue;
        }
        let edge = if i == b.selected || g.hover == Some(i) {
            2.
        } else {
            1.
        };
        plot.fill([x + 3., y + 5., w, h], Color::rgba(0, 4, 12, 135));
        plot.fill([x, y, w, h], bg);
        plot.ring([x, y, w, h], edge, c);
        let mark = if i == g.layout.start {
            GOLD
        } else if i == b.selected {
            MINT
        } else if !g.layout.reachable[i] {
            CORAL
        } else if b.file().nodes[i].choices.is_empty() {
            LILAC
        } else {
            SEA
        };
        plot.fill([x, y, 3_f64.min(w * 0.12), h], mark);
        if w >= 96. && h >= 61. {
            plot.fill(
                [x + 12., y + h * 0.33, w - 23., 1.],
                if i == b.selected {
                    Color::rgb(47, 93, 94)
                } else {
                    LINE
                },
            );
        }
    }
    if let Some(map) = &g.atlas {
        plot.fill(map.bounds, PANEL);
        plot.ring(map.bounds, 1., LINE);
        for (i, &r) in map.cards.iter().enumerate() {
            let c = accent(b, i);
            plot.fill(r, if c == LINE { MUTED } else { c });
        }
        if let Some(r) = map.window {
            plot.fill(r, Color::rgba(102, 231, 198, 28));
            plot.ring(r, 1., MINT);
        }
    }
    if focused {
        plot.ring([0., 0., g.size[0], g.size[1]], 1., SEA);
    }
}

pub(super) fn labels(deck: &mut Deck, b: &Board, area: Rect) {
    let g = &b.graph;
    let [w, h] = CARD.map(|v| (v * g.cam.zoom).round() as i32);
    if w < 54 || h < 25 {
        return;
    }
    let px = (15. * g.cam.zoom).round().clamp(11., 20.) as u16;
    let height = i32::from(px) + 5;
    let clip = UiClipRect::new(area);
    let ghost = g.dragging().map(|(index, _)| {
        let [x, y, w, h] = g.screen_card(g.layout.at[index]);
        (
            index,
            UiClipRect::new(rect(
                area.origin.x + x as i32,
                area.origin.y + y as i32,
                w as i32,
                h as i32,
            )),
        )
    });
    for (i, &at) in g.layout.at.iter().enumerate() {
        let [x, y] = g.cam.project(at).map(|p| p.round() as i32);
        let x = x + area.origin.x;
        let y = y + area.origin.y;
        let card = rect(x, y, w, h);
        if ghost.is_some_and(|(index, drag)| index != i && drag.intersection(card).is_some()) {
            continue;
        }
        let Some(visible) = clip.intersection(card) else {
            continue;
        };
        if visible.size.width < 54 {
            continue;
        }
        let n = &b.file().nodes[i];
        let first = i == g.layout.start;
        let color = if first {
            GOLD
        } else if !g.layout.reachable[i] {
            CORAL
        } else if i == b.selected {
            MINT
        } else if n.choices.is_empty() {
            LILAC
        } else {
            SEA
        };
        let visits = b.play.as_ref().map_or(0, |p| p.visits(i));
        let code = if visits != 0 {
            format!("{:02} ×{visits}", i + 1)
        } else if first {
            format!("{:02}  СТАРТ", i + 1)
        } else if !g.layout.reachable[i] {
            format!("{:02}  ВНЕ", i + 1)
        } else if n.choices.is_empty() {
            format!("{:02}  ФИНАЛ", i + 1)
        } else {
            format!("{:02}", i + 1)
        };
        let side = (w / 16).clamp(6, 16);
        let usable = w - 2 * side;
        let mut label = |r: Rect, s: &str, sz: u16, c: Color| {
            let Some(mut v) = clip.intersection(r) else {
                return;
            };
            if v.origin != r.origin || v.size.height != r.size.height || v.size.width < 18 {
                return;
            }
            if let Some(atlas) = &g.atlas {
                let [l, t, w, h] = atlas.bounds.map(|a| a.round() as i32);
                if let Some(overlap) =
                    UiClipRect::new(rect(area.origin.x + l, area.origin.y + t, w, h))
                        .intersection(v)
                {
                    let left = overlap.origin.x - v.origin.x - 3;
                    if left < 18 {
                        return;
                    }
                    v.size.width = left as u32;
                }
            }
            deck.label(v, s, sz, c);
        };
        if h < 42 {
            label(
                rect(x + side, y + (h - 18) / 2, usable, 18),
                &code,
                12,
                color,
            );
            continue;
        }
        if h < 61 {
            let top = y + (h - 2 * height) / 2;
            label(
                rect(x + side, top, usable, height),
                &format!("{:02}   {}", i + 1, n.speaker.as_deref().unwrap_or(&n.id)),
                px,
                color,
            );
            let [first, rest] = lines::excerpt(&n.text, usable as u32, px);
            let line = if rest.is_empty() {
                first
            } else {
                format!("{first}…")
            };
            label(
                rect(x + side, top + height, usable, height),
                &line,
                px,
                PAPER,
            );
            continue;
        }
        let title = px.saturating_sub(1).max(10);
        let top = y + (h / 3 - i32::from(title) - 5) / 2;
        let tag = ((code.chars().count() as i32 + 1) * i32::from(title) * 3 / 5).min(usable - 30);
        label(
            rect(x + side, top, tag, i32::from(title) + 5),
            &code,
            title,
            color,
        );
        label(
            rect(x + side + tag, top, usable - tag, i32::from(title) + 5),
            n.speaker.as_deref().unwrap_or(&n.id),
            title,
            if i == b.selected { PAPER } else { MUTED },
        );
        let rows = lines::excerpt(&n.text, usable as u32, px);
        let row = y + h / 3 + ((h * 2 / 3 - height * 2) / 2).max(2);
        for (k, line) in rows.iter().enumerate() {
            if !line.is_empty() {
                label(
                    rect(x + side, row + k as i32 * height, usable, height),
                    line,
                    px,
                    PAPER,
                );
            }
        }
    }
}
