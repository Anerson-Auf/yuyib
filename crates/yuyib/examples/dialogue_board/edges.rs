//! Orthogonal wires in board coordinates. Automatic columns have 72 units
//! between them and at least 40 between cards in a column.

use super::layout::{CARD, Layout};
use yuyib::gameplay::dialogue::json::{DialogueFile, MAX_NODES};

#[cfg(test)]
#[path = "edges/tests.rs"]
mod tests;

type Point = [f64; 2];

pub(super) struct Wires {
    path: Vec<Point>,
    offsets: Vec<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

use Side::{Bottom, Left, Right, Top};

impl Side {
    fn axis(self) -> usize {
        usize::from(matches!(self, Top | Bottom))
    }

    fn sign(self) -> f64 {
        if matches!(self, Left | Top) { -1. } else { 1. }
    }

    fn port(self, at: Point, slot: f64) -> Point {
        let axis = self.axis();
        let mut p = at;
        if self.sign() > 0. {
            p[axis] += CARD[axis];
        }
        p[1 - axis] += CARD[1 - axis] * (0.5 + 0.36 * slot);
        p
    }
}

struct End {
    wire: usize,
    end: usize,
    neighbour: f64,
    order: usize,
}

impl Wires {
    pub(super) fn new(file: &DialogueFile, layout: &Layout) -> Self {
        let lanes = Lanes::new(&layout.at);
        let count = layout.edges.len();
        let mut sides = Vec::with_capacity(count);
        let mut ports: Vec<[Vec<End>; 4]> = (0..file.nodes.len())
            .map(|_| [const { Vec::new() }; 4])
            .collect();
        for (wire, edge) in layout.edges.iter().enumerate() {
            let nodes = [edge.from, edge.to];
            let a = layout.at[edge.from];
            let b = layout.at[edge.to];
            // Dragging a node onto another can temporarily collapse a link.
            let self_loop =
                edge.from == edge.to || ((a[0] - b[0]).abs() < 1. && (a[1] - b[1]).abs() < 1.);
            let pair = if self_loop {
                [Right, Top]
            } else {
                lanes.sides(a, b, edge.choice)
            };
            for (end, side) in pair.into_iter().enumerate() {
                // Reserve the upper-right corner for loops. Nest parallel
                // turns by reversing port order on the way back in.
                let neighbour = if self_loop {
                    [f64::NEG_INFINITY, f64::INFINITY][end]
                } else {
                    layout.at[nodes[1 - end]][1 - side.axis()]
                };
                let reverse = end == 1 && (self_loop || pair[0] == pair[1]);
                ports[nodes[end]][side as usize].push(End {
                    wire,
                    end,
                    neighbour,
                    order: if reverse { usize::MAX - wire } else { wire },
                });
            }
            sides.push(pair);
        }

        // Share each side between all arrivals and departures. Port order
        // follows the opposite card, with file order breaking parallel ties.
        let mut slots = vec![[0.; 2]; count];
        for group in ports.iter_mut().flatten() {
            if group.len() < 2 {
                continue;
            }
            group.sort_unstable_by(|a, b| {
                a.neighbour
                    .total_cmp(&b.neighbour)
                    .then(a.order.cmp(&b.order))
            });
            let span = f64::from(u32::try_from(group.len() - 1).unwrap());
            for (rank, port) in (0_u32..).zip(group) {
                slots[port.wire][port.end] = (2. * f64::from(rank) - span) / span.max(3.);
            }
        }

        let mut path = Vec::with_capacity(count * 6);
        let mut offsets = Vec::with_capacity(count + 1);
        offsets.push(0);
        for (i, edge) in layout.edges.iter().enumerate() {
            let [out, input] = sides[i];
            let a = out.port(layout.at[edge.from], slots[i][0]);
            let b = input.port(layout.at[edge.to], slots[i][1]);
            path.push(a);
            lanes.bends(&mut path, a, b, sides[i], slots[i]);
            path.push(b);
            offsets.push(path.len());
        }
        Self { path, offsets }
    }

    pub(super) fn points(&self, index: usize) -> &[Point] {
        match self.offsets.get(index..) {
            Some(&[start, end, ..]) => &self.path[start..end],
            _ => &[],
        }
    }
}

// Only skip a bend for exactly aligned coordinates. An epsilon comparison
// here could turn a nearly horizontal segment into a diagonal.
#[allow(clippy::float_cmp)]
impl Lanes {
    fn sides(&self, a: Point, b: Point, choice: usize) -> [Side; 2] {
        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        if dx >= CARD[0] + 24. {
            return [Right, Left];
        }
        if dx <= -CARD[0] - 24. {
            // Return above or below aligned cards without retracing a forward link.
            if dy.abs() < 1. {
                let mask = self.between(b[0] + CARD[0], a[0]);
                let order = if choice.is_multiple_of(2) {
                    [Top, Bottom]
                } else {
                    [Bottom, Top]
                };
                for side in order {
                    let y = if side == Top {
                        a[1].min(b[1]) - 20.
                    } else {
                        a[1].max(b[1]) + CARD[1] + 20.
                    };
                    if self.blocked(&mask, y).is_none() {
                        return [side; 2];
                    }
                }
            }
            return [Left, Right];
        }
        // Vertical neighbours can connect directly. Longer jumps run along
        // the outside edge of their column, clear of intermediate cards.
        if dy.abs() < CARD[1] && dx.abs() >= CARD[0] {
            // Dragging two cards side by side can squeeze out the arrow gap.
            [Top; 2]
        } else if (24.0..=60.0).contains(&(dy.abs() - CARD[1])) {
            if dy > 0. {
                [Bottom, Top]
            } else {
                [Top, Bottom]
            }
        } else if dy >= 0. {
            [Right; 2]
        } else {
            [Left; 2]
        }
    }

    fn bends(
        &self,
        path: &mut Vec<Point>,
        a: Point,
        b: Point,
        [out, input]: [Side; 2],
        slots: Point,
    ) {
        let axis = out.axis();
        let cross = 1 - axis;
        let nesting = slots[0].midpoint(-slots[1]);
        if out.axis() != input.axis() {
            // Self-loop, right to top.
            let pad = 20. + 7. * nesting;
            path.extend([
                [a[0] + pad, a[1]],
                [a[0] + pad, b[1] - pad],
                [b[0], b[1] - pad],
            ]);
        } else if out == input {
            let pad = 20. + 7. * nesting * (a[cross] - b[cross]).signum();
            let sign = out.sign();
            let outer = sign * ((sign * a[axis]).max(sign * b[axis]) + pad);
            dogleg(path, a, b, axis, outer);
        } else {
            let gap = b[axis] - a[axis];
            if axis == 0 && gap.abs() > 72. && self.cross_columns(path, a, b, slots) {
                return;
            }
            if a[cross] == b[cross] {
                return;
            }
            let lane = slots[0].midpoint(slots[1]);
            let spread = (gap.abs() / 2. - 10.).min(21.);
            let shift = (b[cross] - a[cross]).signum() * lane * spread;
            dogleg(
                path,
                a,
                b,
                axis,
                a[axis].midpoint(b[axis]) - gap.signum() * shift,
            );
        }
    }

    fn cross_columns(&self, path: &mut Vec<Point>, a: Point, b: Point, slots: Point) -> bool {
        let mask = self.between(a[0].min(b[0]), a[0].max(b[0]));
        if mask == [0; WORDS] {
            return false;
        }
        // Prefer continuing straight from one of the ports. Only add the
        // second pair of bends if neither horizontal run is free.
        let y = if self.blocked(&mask, a[1]).is_none() {
            a[1]
        } else if self.blocked(&mask, b[1]).is_none() {
            b[1]
        } else {
            self.nearest(&mask, a[1].midpoint(b[1])) + 6. * slots[0]
        };
        let sign = (b[0] - a[0]).signum();
        if y != a[1] {
            let x = a[0] + sign * (20. + 7. * slots[0]);
            path.extend([[x, a[1]], [x, y]]);
        }
        if y != b[1] {
            let x = b[0] - sign * (20. + 7. * slots[1]);
            path.extend([[x, y], [x, b[1]]]);
        }
        true
    }
}

fn dogleg(path: &mut Vec<Point>, mut a: Point, mut b: Point, axis: usize, turn: f64) {
    a[axis] = turn;
    b[axis] = turn;
    path.extend([a, b]);
}

// Each card contributes two vertical boundaries. One bit describes the
// interval between successive boundaries, with room for nearby parallel wires.
const WORDS: usize = (2 * MAX_NODES).div_ceil(64);
type Mask = [u64; WORDS];

struct Lanes {
    x: Vec<f64>,
    levels: Vec<f64>,
    tree: Vec<Mask>,
}

impl Lanes {
    fn new(at: &[Point]) -> Self {
        let mut cards = at.to_vec();
        cards.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
        let x = cards.iter().map(|p| p[0]).collect();
        let bounds = |y: f64| [y - 16., y + CARD[1] + 16.];
        let mut levels: Vec<_> = cards.iter().flat_map(|p| bounds(p[1])).collect();
        levels.sort_unstable_by(f64::total_cmp);
        levels.dedup();

        // Segment tree over x. A range union touches logarithmically many
        // masks even for a wire spanning the entire board.
        let n = cards.len();
        let mut tree = vec![[0; WORDS]; 2 * n];
        for (mask, p) in tree[n..].iter_mut().zip(cards) {
            let [lo, hi] = bounds(p[1]).map(|y| levels.partition_point(|v| *v < y));
            if lo < hi {
                mask[lo / 64..=(hi - 1) / 64].fill(u64::MAX);
                mask[lo / 64] &= u64::MAX << (lo % 64);
                mask[(hi - 1) / 64] &= u64::MAX >> (63 - (hi - 1) % 64);
            }
        }
        for i in (1..n).rev() {
            tree[i] = std::array::from_fn(|w| tree[2 * i][w] | tree[2 * i + 1][w]);
        }
        Self { x, levels, tree }
    }

    fn between(&self, left: f64, right: f64) -> Mask {
        let mut first = self.x.len() + self.x.partition_point(|&x| x + CARD[0] <= left);
        let mut end = self.x.len() + self.x.partition_point(|&x| x < right);
        let mut result = [0; WORDS];
        let mut include = |i: usize| {
            for (dest, word) in result.iter_mut().zip(self.tree[i]) {
                *dest |= word;
            }
        };
        while first < end {
            if first % 2 == 1 {
                include(first);
                first += 1;
            }
            if end % 2 == 1 {
                end -= 1;
                include(end);
            }
            first /= 2;
            end /= 2;
        }
        result
    }

    fn blocked(&self, mask: &Mask, y: f64) -> Option<usize> {
        let i = self
            .levels
            .partition_point(|&level| level <= y)
            .checked_sub(1)?;
        (mask[i / 64] & (1 << (i % 64)) != 0).then_some(i)
    }

    // Skip whole words in a solid stack and exit at its nearest boundary.
    fn nearest(&self, mask: &Mask, y: f64) -> f64 {
        let Some(i) = self.blocked(mask, y) else {
            return y;
        };
        let mut start = i + 1;
        while start > 0 {
            let bit = start - 1;
            let run = (mask[bit / 64] << (63 - bit % 64)).leading_ones() as usize;
            if run == 0 {
                break;
            }
            start -= run;
        }
        let mut end = i;
        while end < self.levels.len() - 1 {
            let run = (mask[end / 64] >> (end % 64)).trailing_ones() as usize;
            if run == 0 {
                break;
            }
            end += run;
        }
        let (above, below) = (self.levels[start], self.levels[end]);
        if y - above <= below - y { above } else { below }
    }
}
