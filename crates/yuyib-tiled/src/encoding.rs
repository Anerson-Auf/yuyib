//! Bounded JSON arrays and binary tile grids.

use std::io::Read;

use serde::{
    Deserialize, Deserializer,
    de::{Error, SeqAccess, Visitor},
};

use super::TiledImportError::{self, Unsupported};

const TOO_LARGE: &str = "decoded tile data exceeds map area or cell budget";

// Cap each array before growing it and avoid per-element JSON value trees.
pub(super) fn bounded_sequence<'de, T: Deserialize<'de>, A: SeqAccess<'de>>(
    mut seq: A,
    limit: usize,
    message: &'static str,
) -> Result<Vec<T>, A::Error> {
    let mut values = Vec::new();
    while let Some(value) = seq.next_element()? {
        if values.len() == limit {
            return Err(A::Error::custom(message));
        }
        values.push(value);
    }
    Ok(values)
}

pub(super) fn bounded_list<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    d: D,
    limit: usize,
    message: &'static str,
) -> Result<Option<Vec<T>>, D::Error> {
    struct List<T>(usize, &'static str, std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for List<T> {
        type Value = Vec<T>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a bounded Tiled array")
        }
        fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Self::Value, A::Error> {
            bounded_sequence(seq, self.0, self.1)
        }
    }
    d.deserialize_seq(List(limit, message, std::marker::PhantomData))
        .map(Some)
}

pub(super) fn parse_base64_gids(
    text: &str,
    compression: &str,
    limit: usize,
) -> Result<Vec<u32>, TiledImportError> {
    use base64::Engine;
    let max = limit.checked_mul(4).ok_or(Unsupported(TOO_LARGE))?;
    let trimmed: String = text.split_whitespace().collect();
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(trimmed)
        .map_err(|_| Unsupported("invalid base64 tile data"))?;
    decode_gids(&decoded, compression, max)
}

pub(super) fn decode_gids(
    decoded: &[u8],
    compression: &str,
    max: usize,
) -> Result<Vec<u32>, TiledImportError> {
    let bytes = match compression {
        "" => return words(decoded, max),
        "zlib" => {
            let mut decoder = flate2::Decompress::new(true);
            let mut out = vec![0; max + 1];
            let status = decoder
                .decompress(decoded, &mut out, flate2::FlushDecompress::Finish)
                .map_err(|_| Unsupported("invalid zlib tile data"))?;
            if decoder.total_out() > max as u64 {
                return Err(Unsupported(TOO_LARGE));
            }
            if status != flate2::Status::StreamEnd || decoder.total_in() != decoded.len() as u64 {
                return Err(Unsupported("incomplete or trailing zlib tile data"));
            }
            out.truncate(decoder.total_out() as usize);
            out
        }
        "gzip" => {
            let mut input = decoded;
            let mut out = Vec::new();
            flate2::bufread::GzDecoder::new(&mut input)
                .take(max as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| Unsupported("invalid gzip tile data"))?;
            if !input.is_empty() {
                return Err(Unsupported("trailing or oversized gzip tile data"));
            }
            out
        }
        "zstd" => decode_zstd(decoded, max)?,
        _ => {
            return Err(Unsupported(
                "only zlib/gzip/zstd tile compression is supported",
            ));
        }
    };
    words(&bytes, max)
}

fn words(bytes: &[u8], max: usize) -> Result<Vec<u32>, TiledImportError> {
    if bytes.len() > max {
        return Err(Unsupported(TOO_LARGE));
    }
    let (words, tail) = bytes.as_chunks::<4>();
    if !tail.is_empty() {
        return Err(Unsupported("tile byte length must be a multiple of 4"));
    }
    Ok(words.iter().copied().map(u32::from_le_bytes).collect())
}

fn decode_zstd(mut src: &[u8], max: usize) -> Result<Vec<u8>, TiledImportError> {
    use ruzstd::decoding::{BlockDecodingStrategy, FrameDecoder};
    let mut decoder = FrameDecoder::new();
    decoder
        .init(&mut src)
        .map_err(|_| Unsupported("invalid zstd tile header"))?;
    if decoder.content_size() > max as u64 {
        return Err(Unsupported(TOO_LARGE));
    }
    // Stop at the first block over budget, even if the frame has a large history window.
    let complete = decoder
        .decode_blocks(&mut src, BlockDecodingStrategy::UptoBytes(max + 1))
        .map_err(|_| Unsupported("invalid zstd tile data"))?;
    if !complete || decoder.can_collect() > max {
        return Err(Unsupported(TOO_LARGE));
    }
    let bytes = decoder
        .collect()
        .ok_or(Unsupported("missing zstd tile data"))?;
    if !src.is_empty()
        || (decoder.content_size() != 0 && decoder.content_size() != bytes.len() as u64)
    {
        return Err(Unsupported("incorrect length or trailing zstd tile data"));
    }
    if let Some(checksum) = decoder.get_checksum_from_data()
        && Some(checksum) != decoder.get_calculated_checksum()
    {
        return Err(Unsupported("incorrect zstd tile checksum"));
    }
    Ok(bytes)
}
