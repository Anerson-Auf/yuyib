//! Initial card positions in board coordinates. All indices refer to the source file.

use std::{collections::BTreeMap, ops::Range};
use yuyib::gameplay::dialogue::json::DialogueFile;

#[cfg(test)]
#[path = "layout/tests.rs"]
mod tests;

pub(super) const CARD: [f64; 2] = [216., 100.];
const DX: f64 = CARD[0] + 72.;
const DY: f64 = CARD[1] + 40.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Edge {
    pub(super) from: usize,
    pub(super) choice: usize,
    pub(super) to: usize,
}

pub(super) struct Layout {
    pub(super) at: Vec<[f64; 2]>,
    pub(super) edges: Vec<Edge>,
    pub(super) start: usize,
    pub(super) reachable: Vec<bool>,
}

#[derive(Clone, Default)]
struct Vertex {
    outgoing: Range<usize>,
    has_parent: bool,
    placed: bool,
    row_sum: u64,
    votes: u64,
}

impl Layout {
    /// The caller has validated the start, unique IDs and all choice targets.
    pub(super) fn new(file: &DialogueFile) -> Self {
        let ids: BTreeMap<_, _> = file
            .nodes
            .iter()
            .enumerate()
            .map(|(i, node)| (node.id.as_str(), i))
            .collect();
        let start = ids[file.start.as_str()];
        let mut vertices = vec![Vertex::default(); file.nodes.len()];
        let mut edges = Vec::new();
        for (from, node) in file.nodes.iter().enumerate() {
            let first = edges.len();
            for (choice, answer) in node.choices.iter().enumerate() {
                if let Some(id) = answer.next.as_deref() {
                    let to = ids[id];
                    vertices[to].has_parent |= from != to;
                    edges.push(Edge { from, choice, to });
                }
            }
            vertices[from].outgoing = first..edges.len();
        }

        let mut at = vec![[0.; 2]; vertices.len()];
        let main = columns(start, &mut vertices, &edges);
        let mut top = place(&main, &mut at, 0, 0.) + 40.;
        let reachable = vertices.iter().map(|v| v.placed).collect();

        // Pack detached branches below the story. Prefer their entry points
        // over leaves that happen to come first in the file, then handle cycles.
        let detached = vertices.iter().filter(|v| !v.placed).count();
        let wrap = main.len().max(1 + (detached / 2).isqrt());
        let mut left = 0;
        let mut height = 0_f64;
        for has_parent in [false, true] {
            for root in 0..vertices.len() {
                if vertices[root].placed || vertices[root].has_parent != has_parent {
                    continue;
                }
                let group = columns(root, &mut vertices, &edges);
                if left + group.len() > wrap {
                    top += height;
                    left = 0;
                    height = 0.;
                }
                height = height.max(place(&group, &mut at, left, top));
                left += group.len();
            }
        }
        Self {
            at,
            edges,
            start,
            reachable,
        }
    }
}

// Each column is one more answer from the root. Mark the whole frontier
// before following edges so loops and lateral links never reorder it.
fn columns(root: usize, vertices: &mut [Vertex], edges: &[Edge]) -> Vec<Vec<usize>> {
    let mut result = Vec::new();
    let mut current = vec![root];
    while !current.is_empty() {
        for &i in &current {
            vertices[i].placed = true;
        }
        let mut next = Vec::new();
        for (row, &i) in (0_u64..).zip(&current) {
            for edge in &edges[vertices[i].outgoing.clone()] {
                let child = &mut vertices[edge.to];
                if child.placed {
                    continue;
                }
                if child.votes == 0 {
                    next.push(edge.to);
                }
                child.row_sum += row;
                child.votes += 1;
            }
        }
        // Sort by mean parent row. Stable ties preserve response order.
        next.sort_by(|&a, &b| {
            let (a, b) = (&vertices[a], &vertices[b]);
            (a.row_sum * b.votes).cmp(&(b.row_sum * a.votes))
        });
        result.push(current);
        current = next;
    }
    result
}

// The validated node limit bounds all three counts to 512.
#[allow(clippy::cast_precision_loss)]
fn place(columns: &[Vec<usize>], at: &mut [[f64; 2]], left: usize, top: f64) -> f64 {
    let rows = columns.iter().map(Vec::len).max().unwrap_or(0);
    let mut x = left as f64 * DX;
    for column in columns {
        let mut y = top + (rows - column.len()) as f64 * DY / 2.;
        for &i in column {
            at[i] = [x, y];
            y += DY;
        }
        x += DX;
    }
    rows as f64 * DY
}
