use crate::MixError;

type Vector = [f64; 3];

fn position(point: [f32; 3]) -> Result<Vector, MixError> {
    if point.into_iter().all(f32::is_finite) {
        Ok(point.map(f64::from))
    } else {
        Err(MixError::InvalidPosition)
    }
}

fn dot(a: Vector, b: Vector) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(axis: Vector) -> Result<Vector, MixError> {
    let len = dot(axis, axis).sqrt();
    if len == 0.0 || !len.is_finite() {
        return Err(MixError::InvalidOrientation);
    }
    Ok(axis.map(|v| v / len))
}

/// Listener in a right-handed world. Only the normalized right direction
/// is needed for stereo panning. The default looks down -Z with +Y up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AudioListener {
    position: Vector,
    right: Vector,
}

impl Default for AudioListener {
    fn default() -> Self {
        Self {
            position: [0.0; 3],
            right: [1.0, 0.0, 0.0],
        }
    }
}

impl AudioListener {
    /// Places a listener on the XY plane with an explicit right direction.
    pub fn new_2d([x, y]: [f32; 2], [rx, ry]: [f32; 2]) -> Result<Self, MixError> {
        Ok(Self {
            position: position([x, y, 0.0])?,
            right: unit([f64::from(rx), f64::from(ry), 0.0])?,
        })
    }

    /// Builds the normalized right axis as forward cross up.
    /// Both directions must be finite, non-zero and non-collinear.
    pub fn new_3d(point: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> Result<Self, MixError> {
        // Widen before products and subtraction, including at the extremes of f32.
        let [fx, fy, fz] = forward.map(f64::from);
        let [ux, uy, uz] = up.map(f64::from);
        Ok(Self {
            position: position(point)?,
            right: unit([fy * uz - fz * uy, fz * ux - fx * uz, fx * uy - fy * ux])?,
        })
    }

    /// Moves the listener while preserving its orientation.
    pub fn at(self, point: [f32; 3]) -> Result<Self, MixError> {
        Ok(Self {
            position: position(point)?,
            ..self
        })
    }
}

/// A point source with linear attenuation between the near and far radii.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialSource {
    position: Vector,
    near: f64,
    far: f64,
}

impl SpatialSource {
    /// Places the source on the same XY plane as [`AudioListener::new_2d`].
    pub fn new_2d([x, y]: [f32; 2], near: f32, far: f32) -> Result<Self, MixError> {
        Self::new_3d([x, y, 0.0], near, far)
    }

    /// Creates a source with finite coordinates and 0 <= near < far.
    pub fn new_3d(point: [f32; 3], near: f32, far: f32) -> Result<Self, MixError> {
        if !near.is_finite() || !far.is_finite() || near < 0.0 || near >= far {
            return Err(MixError::InvalidDistance);
        }
        Ok(Self {
            position: position(point)?,
            near: near.into(),
            far: far.into(),
        })
    }

    /// Moves the source without changing the attenuation radii.
    pub fn at(self, point: [f32; 3]) -> Result<Self, MixError> {
        Ok(Self {
            position: position(point)?,
            ..self
        })
    }

    /// Equal-power left and right gains. A coincident source is centered.
    /// Positions at or beyond the far radius are silent.
    #[must_use]
    pub fn gains(self, listener: AudioListener) -> [f32; 2] {
        let delta = std::array::from_fn(|i| self.position[i] - listener.position[i]);
        let distance = dot(delta, delta).sqrt();
        let pan = if distance == 0.0 {
            0.0
        } else {
            (dot(delta, listener.right) / distance).clamp(-1.0, 1.0)
        };
        let level = ((self.far - distance) / (self.far - self.near)).clamp(0.0, 1.0);
        [1.0 - pan, 1.0 + pan].map(|power| (level * (0.5 * power).sqrt()) as f32)
    }
}
