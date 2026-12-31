use super::{ContourError, ContourProblem as Problem, MAX_POLYGON_POINTS, Point};

type Face = [u32; 3];
type Mesh = (Vec<Point>, Vec<Face>);

pub(super) struct Space {
    origin_px: [f64; 2],
    scale: [f64; 2],
}

impl Space {
    pub fn new(origin: [i32; 2], pixels: [u32; 2], world: Point) -> Result<Self, ContourError> {
        for axis in 0..2 {
            if pixels[axis] == 0 || !world[axis].is_finite() || world[axis] <= 0. {
                return Err(ContourError::InvalidScale(axis));
            }
        }
        Ok(Self {
            origin_px: std::array::from_fn(|i| f64::from(origin[i]) * f64::from(pixels[i])),
            scale: std::array::from_fn(|i| f64::from(world[i]) / f64::from(pixels[i])),
        })
    }

    pub fn convert(&self, position: Point, path: &[Point], closed: bool) -> Result<Mesh, Problem> {
        let mut points = Vec::with_capacity(path.len());
        // Смещения группы и слоя уже входят в position. Возвращаем начало
        // окна до округления, чтобы разные окна давали одну систему координат.
        for (vertex, relative) in path.iter().enumerate() {
            let mut point = [0.; 2];
            for axis in 0..2 {
                let base = self.origin_px[axis] + f64::from(position[axis]);
                let value = (base + f64::from(relative[axis])) * self.scale[axis];
                #[expect(
                    clippy::cast_possible_truncation,
                    reason = "checked after narrowing to world coordinates"
                )]
                let coord = value as f32;
                if !coord.is_finite() || (value != 0. && coord == 0.) {
                    return Err(Problem::Coordinate { vertex, axis });
                }
                point[axis] = coord;
            }
            points.push(point);
        }
        validate(path, closed)?;
        let area = validate(&points, closed).map_err(|error| match error {
            Problem::ZeroEdge(edge) => Problem::CollapsedEdge(edge),
            other => other,
        })?;
        let n = points.len();
        for edge in 0..n - usize::from(!closed) {
            if !usable_edge(points[edge], points[(edge + 1) % n]) {
                return Err(Problem::EdgeRange(edge));
            }
        }
        for vertex in turns(n, closed) {
            let before = turn(path, vertex);
            let after = turn(&points, vertex);
            if before != 0. && before * after <= 0. {
                return Err(Problem::LostTurn(vertex));
            }
        }
        if !closed {
            return Ok((points, Vec::new()));
        }
        if area < 0. {
            points[1..].reverse();
        }
        let triangles = triangulate(&points, area.abs())?;
        Ok((points, triangles))
    }
}

// Разности и произведения конечных координат f32 помещаются в f64.
pub(super) fn cross(a: Point, b: Point, c: Point) -> f64 {
    let [ax, ay] = a.map(f64::from);
    let [bx, by] = b.map(f64::from);
    let [cx, cy] = c.map(f64::from);
    (bx - ax) * (cy - ay) - (by - ay) * (cx - ax)
}

// Потребитель форм считает длину и ориентированную площадь в f32.
// Разных конечных координат самих по себе для этих операций недостаточно.
fn usable_edge(a: Point, b: Point) -> bool {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let length2 = dx * dx + dy * dy;
    length2.is_finite() && length2 > 0.
}

fn turns(n: usize, closed: bool) -> std::ops::Range<usize> {
    if closed { 0..n } else { 1..n - 1 }
}

fn turn(points: &[Point], i: usize) -> f64 {
    let n = points.len();
    cross(points[(i + n - 1) % n], points[i], points[(i + 1) % n])
}

fn intersects(a: Point, b: Point, c: Point, d: Point) -> bool {
    for axis in 0..2 {
        if a[axis].max(b[axis]) < c[axis].min(d[axis])
            || c[axis].max(d[axis]) < a[axis].min(b[axis])
        {
            return false;
        }
    }
    cross(a, b, c) * cross(a, b, d) <= 0. && cross(c, d, a) * cross(c, d, b) <= 0.
}

fn validate(points: &[Point], closed: bool) -> Result<f64, Problem> {
    let n = points.len();
    let edges = n - usize::from(!closed);
    for i in 0..edges {
        #[expect(
            clippy::float_cmp,
            reason = "exact equality of stored endpoints including signed zero"
        )]
        if points[i] == points[(i + 1) % n] {
            return Err(Problem::ZeroEdge(i));
        }
    }
    if closed
        && points[2..]
            .iter()
            .all(|&p| cross(points[0], points[1], p) == 0.)
    {
        return Err(Problem::ZeroArea);
    }
    for i in turns(n, closed) {
        let (a, b, c) = (points[(i + n - 1) % n], points[i], points[(i + 1) % n]);
        if cross(a, b, c) == 0.
            && (0..2).any(|axis| b[axis] < a[axis].min(c[axis]) || b[axis] > a[axis].max(c[axis]))
        {
            return Err(Problem::Backtrack(i));
        }
    }
    for i in 0..edges {
        for j in i + 2..edges {
            if closed && i == 0 && j == n - 1 {
                continue;
            }
            if intersects(points[i], points[i + 1], points[j], points[(j + 1) % n]) {
                return Err(Problem::Intersection([i, j]));
            }
        }
    }
    if !closed {
        return Ok(0.);
    }
    let area: f64 = points[1..]
        .windows(2)
        .map(|p| cross(points[0], p[0], p[1]))
        .sum();
    if area == 0. {
        return Err(Problem::ZeroArea);
    }
    Ok(area)
}

fn corner(ring: &[u32], i: usize) -> Face {
    let n = ring.len();
    [ring[(i + n - 1) % n], ring[i], ring[(i + 1) % n]]
}

// Ухо можно отсечь, только если его треугольник выпуклый и не накрывает
// другие вершины. Точка на диагонали тоже препятствует отсечению.
fn blockers(points: &[Point], face: Face) -> u64 {
    let [a, b, c] = face.map(|i| points[i as usize]);
    if cross(a, b, c) <= 0. {
        return u64::MAX;
    }
    let mut mask = 0;
    for (i, &p) in points.iter().enumerate() {
        if !face.iter().any(|&v| v as usize == i)
            && cross(a, b, p) >= 0.
            && cross(b, c, p) >= 0.
            && cross(c, a, p) >= 0.
        {
            mask |= 1_u64 << i;
        }
    }
    mask
}

fn triangulate(points: &[Point], area: f64) -> Result<Vec<Face>, Problem> {
    // По одному биту на вершину. После удаления уха меняются только два соседних
    // угла, для остальных достаточно маски живых вершин. Время O(n²), память O(n).
    const { assert!(MAX_POLYGON_POINTS <= u64::BITS as usize) }
    let count = u32::try_from(points.len()).map_err(|_| Problem::Triangulation)?;
    let mut ring: Vec<_> = (0..count).collect();
    let mut active = 0_u64;
    let mut blocked = [0; MAX_POLYGON_POINTS];
    for (i, slot) in blocked.iter_mut().take(points.len()).enumerate() {
        active |= 1_u64 << i;
        *slot = blockers(points, corner(&ring, i));
    }
    let mut triangles = Vec::with_capacity(points.len() - 2);
    let mut covered = 0.;
    loop {
        let ear = ring
            .iter()
            .position(|&i| blocked[i as usize] & active == 0)
            .ok_or(Problem::Triangulation)?;
        let face = corner(&ring, ear);
        let [a, b, c] = face.map(|i| points[i as usize]);
        let area32 = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        // AB и BC уже проверены как рёбра контура либо предыдущие диагонали.
        if !area32.is_finite() || area32 <= 0. || !usable_edge(a, c) {
            return Err(Problem::TriangleRange(triangles.len()));
        }
        covered += cross(a, b, c);
        triangles.push(face);
        if ring.len() == 3 {
            break;
        }
        active &= !(1_u64 << ring.remove(ear));
        let n = ring.len();
        for i in [(ear + n - 1) % n, ear % n] {
            blocked[ring[i] as usize] = blockers(points, corner(&ring, i));
        }
    }
    if (covered - area).abs() > 128. * f64::EPSILON * area {
        return Err(Problem::Triangulation);
    }
    Ok(triangles)
}
