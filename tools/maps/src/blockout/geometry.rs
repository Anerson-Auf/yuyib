use crate::Map;

pub(super) const HEIGHT: f32 = 1.44;

type Point = [f32; 3];

/// Four vertices per visible rectangle, each with position, normal and UV.
#[derive(Default)]
pub(super) struct Surface {
    pub vertices: Vec<[f32; 8]>,
}

impl Surface {
    pub fn floor(map: &Map) -> Self {
        let mut mesh = Self::default();
        mesh.horizontal(0., 0., 0., map.width as f32, map.height as f32);
        mesh
    }

    fn quad(&mut self, corners: [Point; 4], normal: Point, u: f32, v: f32) {
        let [nx, ny, nz] = normal;
        for ([x, y, z], [s, t]) in corners
            .into_iter()
            .zip([[0., 0.], [0., v], [u, v], [u, 0.]])
        {
            self.vertices.push([x, y, z, nx, ny, nz, s, t]);
        }
    }

    fn horizontal(&mut self, x: f32, y: f32, z: f32, w: f32, h: f32) {
        self.quad(
            [[x, y, z], [x, y, z + h], [x + w, y, z + h], [x + w, y, z]],
            [0., 1., 0.],
            w,
            h,
        );
    }

    fn side(&mut self, [x, z]: [f32; 2], [xx, zz]: [f32; 2], normal: Point) {
        let length = (xx - x).abs() + (zz - z).abs();
        self.quad(
            [[x, HEIGHT, z], [x, 0., z], [xx, 0., zz], [xx, HEIGHT, zz]],
            normal,
            length,
            1.,
        );
    }

    pub fn walls(map: &Map) -> Self {
        let (w, h) = (map.width as usize, map.height as usize);
        let mut mesh = Self::default();
        let solid = |x: usize, z: usize| map.walls[z * w + x] == 2;
        for z in 0..h {
            let y = z as f32;
            runs(
                w,
                |x| solid(x, z),
                |a, b| {
                    mesh.horizontal(a, HEIGHT, y, b - a, 1.);
                },
            );
            runs(
                w,
                |x| solid(x, z) && (z == 0 || !solid(x, z - 1)),
                |a, b| {
                    mesh.side([b, y], [a, y], [0., 0., -1.]);
                },
            );
            runs(
                w,
                |x| solid(x, z) && (z + 1 == h || !solid(x, z + 1)),
                |a, b| {
                    mesh.side([a, y + 1.], [b, y + 1.], [0., 0., 1.]);
                },
            );
        }
        for x in 0..w {
            let u = x as f32;
            runs(
                h,
                |z| solid(x, z) && (x == 0 || !solid(x - 1, z)),
                |a, b| {
                    mesh.side([u, a], [u, b], [-1., 0., 0.]);
                },
            );
            runs(
                h,
                |z| solid(x, z) && (x + 1 == w || !solid(x + 1, z)),
                |a, b| {
                    mesh.side([u + 1., b], [u + 1., a], [1., 0., 0.]);
                },
            );
        }
        mesh
    }
}

// One strip per consecutive run. UVs repeat once per tile along the strip.
fn runs(length: usize, exposed: impl Fn(usize) -> bool, mut emit: impl FnMut(f32, f32)) {
    let mut start = None;
    for i in 0..=length {
        if i < length && exposed(i) {
            start.get_or_insert(i);
        } else if let Some(first) = start.take() {
            emit(first as f32, i as f32);
        }
    }
}
