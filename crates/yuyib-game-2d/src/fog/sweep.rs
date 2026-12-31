use super::{Mask, TileVision2d};

// In each quadrant, scan diagonals x + y = d outwards. A cell centre
// projects to x / d. Its square shadows exactly [(2x-1)/2d, (2x+1)/2d].
// Disjoint cells on a diagonal cannot hide each other's centres. Merge
// shadows *after* visiting that diagonal. No floating point or per-target
// ray tracing. Radius is u16 so all cross products fit u64.
#[derive(Clone, Copy)]
struct Angle(u32, u32);

impl Angle {
    fn before(self, other: Self) -> bool {
        u64::from(self.0) * u64::from(other.1) < u64::from(other.0) * u64::from(self.1)
    }
}

#[derive(Clone, Copy)]
struct Shadow {
    start: Angle,
    end: Angle,
}

fn append(spans: &mut Vec<Shadow>, next: Shadow) {
    if let Some(last) = spans.last_mut()
        && !last.end.before(next.start)
    {
        if last.end.before(next.end) {
            last.end = next.end;
        }
    } else {
        spans.push(next);
    }
}

#[derive(Default)]
pub(super) struct Sweep {
    shadows: Vec<Shadow>,
    walls: Vec<Shadow>,
    merged: Vec<Shadow>,
}

impl Sweep {
    // Both streams are sorted by angle, so even a row of alternating
    // blockers and gaps takes a single merge pass.
    fn finish_row(&mut self) {
        if self.walls.is_empty() {
            return;
        }
        let mut old = self.shadows.iter().copied().peekable();
        self.merged.clear();
        for wall in self.walls.drain(..) {
            while let Some(previous) = old.next_if(|s| s.start.before(wall.start)) {
                append(&mut self.merged, previous);
            }
            append(&mut self.merged, wall);
        }
        for previous in old {
            append(&mut self.merged, previous);
        }
        std::mem::swap(&mut self.shadows, &mut self.merged);
    }

    pub(super) fn cast(
        &mut self,
        grid: [u32; 2],
        source: TileVision2d,
        output: &mut Mask,
        budget: &mut usize,
        opaque: &mut impl FnMut([u32; 2]) -> bool,
    ) -> bool {
        if *budget == 0 {
            return false;
        }
        *budget -= 1;
        let [cx, cy] = source.cell;
        let index = |x: u32, y: u32| y as usize * grid[0] as usize + x as usize;
        output.mark(index(cx, cy));
        let r = u32::from(source.radius);
        for (left, up) in [(false, false), (true, false), (true, true), (false, true)] {
            let width = r.min(if left { cx } else { grid[0] - 1 - cx });
            let height = r.min(if up { cy } else { grid[1] - 1 - cy });
            self.shadows.clear();
            self.walls.clear();
            for d in 1..=width + height {
                let mut cursor = 0;
                for x in d.saturating_sub(height)..=d.min(width) {
                    if *budget == 0 {
                        return false;
                    }
                    *budget -= 1;
                    let y = d - x;
                    if x * x > r * r - y * y {
                        continue;
                    }
                    let cell = [
                        if left { cx - x } else { cx + x },
                        if up { cy - y } else { cy + y },
                    ];
                    let ray = Angle(x, d);
                    while self.shadows.get(cursor).is_some_and(|s| s.end.before(ray)) {
                        cursor += 1;
                    }
                    if self.shadows.get(cursor).is_none_or(|s| ray.before(s.start)) {
                        output.mark(index(cell[0], cell[1]));
                    }
                    // A hidden centre may still have a corner in the light.
                    if opaque(cell) {
                        append(
                            &mut self.walls,
                            Shadow {
                                start: Angle((2 * x).saturating_sub(1), 2 * d),
                                end: Angle((2 * x + 1).min(2 * d), 2 * d),
                            },
                        );
                    }
                }
                self.finish_row();
                if let [s] = self.shadows.as_slice()
                    && s.start.0 == 0
                    && s.end.0 == s.end.1
                {
                    break;
                }
            }
        }
        true
    }
}
