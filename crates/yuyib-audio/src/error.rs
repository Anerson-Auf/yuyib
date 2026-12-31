use std::{error::Error, fmt};

/// Invalid mixer configuration, input or operation. A rejected operation
/// never steals a voice or advances an output cursor.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MixError {
    /// A mixer limit is zero, too large or incompatible with another limit.
    InvalidLimit {
        /// Field on [`crate::MixerLimits`].
        field: &'static str,
        /// Requested value.
        actual: usize,
        /// Largest accepted value.
        maximum: usize,
    },
    /// Input and output rates must be in 8,000..=192,000 Hz.
    InvalidSampleRate(u32),
    /// The prepared sound belongs to a different sample rate.
    RateMismatch {
        /// Rate of the destination mixer.
        expected: u32,
        /// Rate of the source buffer.
        actual: u32,
    },
    /// Only mono and stereo streams can be prepared.
    UnsupportedChannels(u16),
    /// The decoder changed channels or sample rate during preparation.
    FormatChanged,
    /// The decoder ended between left and right samples.
    IncompleteFrame,
    /// A voice needs at least one sample frame.
    EmptySource,
    /// PCM input must be finite and normalized to -1..=1.
    InvalidSample(f32),
    /// Linear volume must be finite and in 0..=4.
    InvalidVolume(f32),
    /// Source or listener coordinates are not finite.
    InvalidPosition,
    /// Updating position requires a voice with attenuation radii.
    NotSpatial,
    /// Zero, non-finite or collinear listener axes.
    InvalidOrientation,
    /// Attenuation requires finite distances with 0 <= near < far.
    InvalidDistance,
    /// Empty, oversized, untrimmed or control-character bus name.
    InvalidBusName,
    /// This name is already in use, including the reserved master bus.
    DuplicateBus,
    /// The named bus has not been added.
    UnknownBus,
    /// Maximum number of named buses, excluding master.
    BusLimit(usize),
    /// Maximum number of simultaneous voices, including paused ones.
    VoiceLimit(usize),
    /// Maximum number of frames in one prepared source.
    SourceFrameLimit(usize),
    /// Maximum sum of source lengths over all active voices.
    ActiveFrameLimit(usize),
    /// Maximum number of frames per render call.
    BlockFrameLimit(usize),
    /// The voice was stopped or finished naturally.
    InactiveVoice,
    /// No more unique voice identifiers can be issued by this mixer.
    VoiceIdExhausted,
    /// The output was dropped and can no longer consume audio.
    OutputClosed,
    /// The internal control state is no longer usable after a panic.
    StatePoisoned,
}

impl fmt::Display for MixError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLimit {
                field,
                actual,
                maximum,
            } => write!(
                f,
                "audio limit {field} must be in 1..={maximum}, got {actual}"
            ),
            Self::InvalidSampleRate(rate) => {
                write!(f, "audio rate {rate} Hz is outside 8000..=192000")
            }
            Self::RateMismatch { expected, actual } => {
                write!(f, "mixer expects {expected} Hz, got {actual} Hz")
            }
            Self::UnsupportedChannels(n) => write!(f, "expected mono or stereo, got {n} channels"),
            Self::FormatChanged => f.write_str("audio format changed within a source"),
            Self::IncompleteFrame => f.write_str("incomplete stereo frame"),
            Self::EmptySource => f.write_str("empty audio source"),
            Self::InvalidSample(v) => write!(f, "PCM sample {v} is outside -1..=1"),
            Self::InvalidVolume(v) => write!(f, "audio volume {v} is outside 0..=4"),
            Self::InvalidPosition => f.write_str("non-finite audio position"),
            Self::NotSpatial => f.write_str("audio voice has no spatial source"),
            Self::InvalidOrientation => f.write_str("invalid listener orientation"),
            Self::InvalidDistance => f.write_str("expected finite distances with 0 <= near < far"),
            Self::InvalidBusName => f.write_str("invalid audio bus name"),
            Self::DuplicateBus => f.write_str("audio bus already exists"),
            Self::UnknownBus => f.write_str("unknown audio bus"),
            Self::BusLimit(n) => write!(f, "named audio bus limit of {n} reached"),
            Self::VoiceLimit(n) => write!(f, "audio voice limit of {n} reached"),
            Self::SourceFrameLimit(n) => write!(f, "audio source exceeds {n} frames"),
            Self::ActiveFrameLimit(n) => write!(f, "active audio sources exceed {n} frames"),
            Self::BlockFrameLimit(n) => write!(f, "audio block exceeds {n} frames"),
            Self::InactiveVoice => f.write_str("audio voice has ended"),
            Self::VoiceIdExhausted => f.write_str("audio voice IDs exhausted"),
            Self::OutputClosed => f.write_str("audio mixer output has closed"),
            Self::StatePoisoned => f.write_str("audio control state poisoned"),
        }
    }
}

impl Error for MixError {}
