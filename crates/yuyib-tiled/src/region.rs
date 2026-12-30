/// Half-open rectangle in signed Tiled tile coordinates, increasing right and down.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TiledRegion {
    /// Top-left tile, included.
    pub origin: [i32; 2],
    /// Width and height in tiles.
    pub size: [u32; 2],
}

impl TiledRegion {
    /// Defines a window. The reader validates dimensions against its limits.
    #[must_use]
    pub const fn new(origin: [i32; 2], size: [u32; 2]) -> Self {
        Self { origin, size }
    }

    pub(super) fn last_tile(self) -> Option<[i32; 2]> {
        Some([
            self.origin[0].checked_add_unsigned(self.size[0].checked_sub(1)?)?,
            self.origin[1].checked_add_unsigned(self.size[1].checked_sub(1)?)?,
        ])
    }

    /// Покрывает видимую часть карты целыми тайлами. Все аргументы в одних
    /// мировых единицах, ось Y направлена вниз.
    ///
    /// # Errors
    /// Размеры должны быть положительными, границы представимы в координатах тайлов.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "rounded bounds and positive span are range checked"
    )]
    pub fn from_camera(
        center: [f64; 2],
        viewport: [f64; 2],
        tile_size: [f64; 2],
    ) -> Result<Self, &'static str> {
        let mut view = TiledRegion::new([0; 2], [0; 2]);
        for axis in 0..2 {
            let (c, v, t) = (center[axis], viewport[axis], tile_size[axis]);
            if !c.is_finite() || !v.is_finite() || !t.is_finite() || v <= 0.0 || t <= 0.0 {
                return Err("invalid Tiled camera geometry");
            }
            let start = ((c - v * 0.5) / t).floor();
            let end = ((c + v * 0.5) / t).ceil();
            if start < f64::from(i32::MIN)
                || end > f64::from(i32::MAX) + 1.0
                || end <= start
                || end - start > f64::from(u32::MAX)
            {
                return Err("Tiled camera exceeds tile coordinates");
            }
            view.origin[axis] = start as i32;
            view.size[axis] = (end - start) as u32;
        }
        Ok(view)
    }
}
