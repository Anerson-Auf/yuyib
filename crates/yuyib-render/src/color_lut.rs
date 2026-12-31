//! Offline colour tables. The bytes are also the upload layout of the 3D texture.

mod gpu;
#[cfg(test)]
mod tests;

use std::{error::Error, fmt};

pub use gpu::GpuColorLut;
pub(crate) use gpu::ViewLut;

/// Version of the little-endian YLUT file format.
pub const COLOR_LUT_VERSION: u16 = 1;
/// Largest supported cube side. The smallest is two samples per axis.
pub const MAX_COLOR_LUT_EDGE: u32 = 64;
/// Maximum complete YLUT file size, including the header.
pub const MAX_COLOR_LUT_BYTES: usize = HEADER + TEXEL * (MAX_COLOR_LUT_EDGE as usize).pow(3);
/// Maximum scoped look overrides per frame, in addition to the global look.
pub const MAX_COLOR_LUT_VIEWS: usize = 4;

const HEADER: usize = 16;
const TEXEL: usize = 8;
const MAGIC: &[u8; 4] = b"YLUT";
const DISPLAY_LINEAR: u8 = 1;
const RGBA16_FLOAT: u8 = 1;
const ONE: u16 = 0x3c00;

/// Validated RGB cube in display-linear space, indexed red first, then green, then blue.
/// The fourth half-float lane is always one. It never replaces the scene alpha.
#[derive(PartialEq, Eq)]
pub struct CookedColorLut {
    edge: u32,
    bytes: Box<[u8]>,
}

impl fmt::Debug for CookedColorLut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CookedColorLut")
            .field("edge", &self.edge)
            .field("byte_len", &self.bytes.len())
            .finish()
    }
}

impl CookedColorLut {
    /// Samples a transform on the closed unit cube, without accessing a device.
    ///
    /// # Errors
    ///
    /// Returns an error before sampling if the edge is outside 2..=64, or at the
    /// first non-finite or out-of-range channel. Clamp a deliberate overshoot in
    /// the transform before returning it.
    pub fn bake(
        edge: u32,
        mut transform: impl FnMut([f32; 3]) -> [f32; 3],
    ) -> Result<Self, ColorLutError> {
        let len = file_len(edge)?;
        let mut bytes = Vec::with_capacity(len);
        bytes.extend_from_slice(MAGIC);
        bytes.extend_from_slice(&COLOR_LUT_VERSION.to_le_bytes());
        bytes.extend_from_slice(&[DISPLAY_LINEAR, RGBA16_FLOAT]);
        bytes.extend_from_slice(&edge.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        let n = u16::try_from(edge).map_err(|_| ColorLutError::InvalidEdge(edge))?;
        let normalized = |i| f32::from(i) / f32::from(n - 1);
        for b in 0..n {
            for g in 0..n {
                for r in 0..n {
                    let rgb = transform([normalized(r), normalized(g), normalized(b)]);
                    for (channel, value) in rgb.into_iter().enumerate() {
                        if !(0.0..=1.0).contains(&value) {
                            return Err(ColorLutError::InvalidSample {
                                index: (bytes.len() - HEADER) / TEXEL,
                                channel,
                            });
                        }
                        bytes.extend_from_slice(&unit_half(value).to_le_bytes());
                    }
                    bytes.extend_from_slice(&ONE.to_le_bytes());
                }
            }
        }
        let crc = crc32(&bytes[HEADER..]);
        bytes[12..HEADER].copy_from_slice(&crc.to_le_bytes());
        Ok(Self {
            edge,
            bytes: bytes.into_boxed_slice(),
        })
    }

    /// Bakes an identity transform at the requested resolution.
    ///
    /// # Errors
    ///
    /// Returns [`ColorLutError::InvalidEdge`] for sides outside 2..=64.
    pub fn identity(edge: u32) -> Result<Self, ColorLutError> {
        Self::bake(edge, std::convert::identity)
    }

    /// Parses one complete YLUT file. Checks the entire payload before copying it.
    ///
    /// # Errors
    ///
    /// Rejects unrecognised headers, inconsistent lengths, corruption, non-unit
    /// samples, negative encodings and padding other than binary16 one.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, ColorLutError> {
        let Some((header, payload)) = bytes.split_first_chunk::<HEADER>() else {
            return Err(ColorLutError::TruncatedHeader);
        };
        if &header[..4] != MAGIC {
            return Err(ColorLutError::BadMagic);
        }
        let version = u16::from_le_bytes([header[4], header[5]]);
        if version != COLOR_LUT_VERSION {
            return Err(ColorLutError::UnsupportedVersion(version));
        }
        if header[6] != DISPLAY_LINEAR || header[7] != RGBA16_FLOAT {
            return Err(ColorLutError::UnsupportedEncoding {
                domain: header[6],
                format: header[7],
            });
        }
        let edge = u32::from_le_bytes([header[8], header[9], header[10], header[11]]);
        let expected = file_len(edge)?;
        if bytes.len() != expected {
            return Err(ColorLutError::InvalidLength {
                expected,
                actual: bytes.len(),
            });
        }
        if header[12..] != crc32(payload).to_le_bytes() {
            return Err(ColorLutError::ChecksumMismatch);
        }
        for (index, texel) in payload.as_chunks::<TEXEL>().0.iter().enumerate() {
            for (channel, pair) in texel.as_chunks::<2>().0.iter().enumerate() {
                let bits = u16::from_le_bytes(*pair);
                if bits > ONE || (channel == 3 && bits != ONE) {
                    return Err(ColorLutError::InvalidSample { index, channel });
                }
            }
        }
        Ok(Self {
            edge,
            bytes: bytes.into(),
        })
    }

    /// Returns the complete portable file including the header.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Number of samples on each axis.
    #[must_use]
    pub const fn edge(&self) -> u32 {
        self.edge
    }
}

fn file_len(edge: u32) -> Result<usize, ColorLutError> {
    if !(2..=MAX_COLOR_LUT_EDGE).contains(&edge) {
        return Err(ColorLutError::InvalidEdge(edge));
    }
    Ok(HEADER + TEXEL * (edge as usize).pow(3))
}

// Only for validated [0,1] inputs. Adding 0.5 rounds subnormals to the
// binary16 quantum 2^-24. Normal values round the low 13 bits to even.
fn unit_half(v: f32) -> u16 {
    let bits = if v < f32::from_bits(113 << 23) {
        (v + 0.5).to_bits() - 0.5_f32.to_bits()
    } else {
        let biased = v.to_bits() - (112 << 23);
        (biased + 0x0fff + ((biased >> 13) & 1)) >> 13
    };
    u16::try_from(bits).expect("unit binary16")
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & (crc & 1).wrapping_neg());
        }
    }
    !crc
}

/// Failure while baking, parsing, uploading or selecting a colour cube.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorLutError {
    /// Fewer than 16 bytes.
    TruncatedHeader,
    /// Missing YLUT signature.
    BadMagic,
    /// Unknown file version.
    UnsupportedVersion(u16),
    /// Unknown colour domain or texel representation.
    UnsupportedEncoding {
        /// Domain identifier.
        domain: u8,
        /// Texel encoding identifier.
        format: u8,
    },
    /// Side outside the supported range.
    InvalidEdge(u32),
    /// Incomplete payload or unexpected trailing bytes.
    InvalidLength {
        /// Exact required byte count.
        expected: usize,
        /// Supplied byte count.
        actual: usize,
    },
    /// Payload CRC-32 mismatch.
    ChecksumMismatch,
    /// Invalid binary16 value or non-unit output from the transform.
    InvalidSample {
        /// Zero-based index in red-fastest order.
        index: usize,
        /// Red, green, blue or padding (0..=3).
        channel: usize,
    },
    /// Requested side exceeds the active device's 3D texture limit.
    DeviceLimit {
        /// Requested cube side.
        edge: u32,
        /// Device limit.
        limit: u32,
    },
    /// Attempted to use a handle uploaded on a different device.
    WrongDevice,
    /// Target has no colour resolve pass.
    PostProcessDisabled,
    /// The frame already contains [`MAX_COLOR_LUT_VIEWS`] overrides.
    TooManyViews,
}

impl fmt::Display for ColorLutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TruncatedHeader => f.write_str("expected a 16-byte YLUT header"),
            Self::BadMagic => f.write_str("missing YLUT signature"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported YLUT version {v}"),
            Self::UnsupportedEncoding { domain, format } => write!(
                f,
                "unsupported YLUT colour domain {domain} or format {format}"
            ),
            Self::InvalidEdge(n) => write!(f, "YLUT edge {n} outside 2..={MAX_COLOR_LUT_EDGE}"),
            Self::InvalidLength { expected, actual } => {
                write!(f, "expected {expected} YLUT bytes, got {actual}")
            }
            Self::ChecksumMismatch => f.write_str("YLUT payload checksum mismatch"),
            Self::InvalidSample { index, channel } => {
                write!(f, "invalid YLUT sample {index}, channel {channel}")
            }
            Self::DeviceLimit { edge, limit } => write!(
                f,
                "YLUT edge {edge} exceeds device 3D texture limit {limit}"
            ),
            Self::WrongDevice => f.write_str("colour LUT belongs to another device"),
            Self::PostProcessDisabled => f.write_str("target has no colour post-process resolve"),
            Self::TooManyViews => write!(
                f,
                "at most {MAX_COLOR_LUT_VIEWS} LUT view overrides per frame"
            ),
        }
    }
}

impl Error for ColorLutError {}
