use super::*;
use crate::{TextureMipmapPolicy, TextureSamplingPreset};
use yuyib_2d::TextureColorSpace;

fn tile(w: u32, h: u32) -> Texture {
    Texture::new(TextureSize::new(w, h).unwrap())
}

fn invalid(layers: &[(&Texture, &[u8])], limits: TextureArrayLimits) -> TextureArrayError {
    PreparedTextureArrayUpload::rgba8(layers, TextureSampler::default(), limits)
        .err()
        .expect("invalid input must not produce an upload")
}

#[test]
fn rejects_empty_and_incompatible_layers_before_packing() {
    let limits = TextureArrayLimits::default();
    let first = tile(2, 1);
    let bytes = &[255; 8][..];
    assert_eq!(invalid(&[], limits), TextureArrayError::Empty);
    for other in [
        tile(1, 2),
        tile(2, 1).with_color_space(TextureColorSpace::Linear),
        tile(2, 1).with_alpha_mode(TextureAlphaMode::Opaque),
    ] {
        assert_eq!(
            invalid(&[(&first, bytes), (&other, bytes)], limits),
            TextureArrayError::MetadataMismatch {
                layer: 1,
                expected: first.clone(),
                actual: other
            },
        );
    }
    for bad in [&bytes[..7], &[255; 9][..]] {
        assert_eq!(
            invalid(&[(&first, bytes), (&first, bad)], limits),
            TextureArrayError::LengthMismatch {
                layer: 1,
                expected: 8,
                actual: bad.len()
            },
        );
    }
    let premultiplied = first.with_alpha_mode(TextureAlphaMode::Premultiplied);
    assert_eq!(
        invalid(&[(&premultiplied, bytes)], limits),
        TextureArrayError::PremultipliedAlpha
    );
}

#[test]
fn limits_include_odd_tail_levels_and_each_aligned_layer_row() {
    let meta = tile(5, 3);
    let layers = [(&meta, &[0; 60][..]); 2];
    let limits = TextureArrayLimits {
        max_dimension: 5,
        max_layers: 2,
        max_bytes: (5 * 3 + 2 + 1) * 4 * 2,
        max_aligned_bytes: (3 + 1 + 1) * 256 * 2,
    };
    let prepared =
        PreparedTextureArrayUpload::rgba8(&layers, TextureSampler::default(), limits).unwrap();
    assert_eq!(prepared.metadata(), &meta);
    assert_eq!((prepared.layer_count(), prepared.mip_level_count()), (2, 3));
    assert_eq!(
        (prepared.resident_bytes(), prepared.aligned_bytes()),
        (144, 2560)
    );
    assert_eq!(
        invalid(
            &layers,
            TextureArrayLimits {
                max_layers: 1,
                ..limits
            }
        ),
        TextureArrayError::LayerLimit {
            layers: 2,
            maximum: 1
        }
    );
    assert_eq!(
        invalid(
            &layers,
            TextureArrayLimits {
                max_dimension: 4,
                ..limits
            }
        ),
        TextureArrayError::DimensionLimit {
            size: meta.size(),
            maximum: 4
        }
    );
    assert_eq!(
        invalid(
            &layers,
            TextureArrayLimits {
                max_bytes: 143,
                ..limits
            }
        ),
        TextureArrayError::ByteLimit {
            required: 144,
            maximum: 143
        }
    );
    assert_eq!(
        invalid(
            &layers,
            TextureArrayLimits {
                max_aligned_bytes: 2559,
                ..limits
            }
        ),
        TextureArrayError::AlignedByteLimit {
            required: 2560,
            maximum: 2559
        }
    );
    let pixel = PreparedTextureArrayUpload::rgba8(
        &layers,
        TextureSamplingPreset::PixelArt.sampler(),
        TextureArrayLimits {
            max_bytes: 120,
            max_aligned_bytes: 1536,
            ..limits
        },
    )
    .unwrap();
    assert_eq!(pixel.mip_level_count(), 1);
    assert_eq!((pixel.resident_bytes(), pixel.aligned_bytes()), (120, 1536));
}

#[test]
fn huge_inputs_return_errors_before_multiplication_or_allocation() {
    let huge = tile(u32::MAX, u32::MAX);
    let limits = TextureArrayLimits {
        max_dimension: u32::MAX,
        ..Default::default()
    };
    let overflow = TextureUploadError::ByteSizeOverflow {
        width: u32::MAX,
        height: u32::MAX,
    };
    assert_eq!(
        PreparedTextureUpload::rgba8(&huge, &[], TextureSampler::default()).err(),
        Some(overflow.clone())
    );
    assert_eq!(
        invalid(&[(&huge, &[])], limits),
        TextureArrayError::Layout(overflow)
    );
    let wide = tile(u32::MAX, 1);
    assert!(matches!(
        invalid(&[(&wide, &[])], limits),
        TextureArrayError::Layout(
            TextureUploadError::RowPitchOverflow { .. }
                | TextureUploadError::ByteSizeOverflow { .. }
        )
    ));
    assert_eq!(
        footprint(tile(1024, u32::MAX).size(), u32::MAX, 2),
        Err(TextureArrayError::SizeOverflow)
    );
    assert_eq!(
        footprint(tile(1, 1 << 24).size(), u32::MAX, 1),
        Err(TextureArrayError::SizeOverflow)
    );
}

#[test]
fn long_single_row_keeps_its_final_texel_without_coordinate_overflow() {
    let meta = tile(131_073, 1).with_color_space(TextureColorSpace::Linear);
    let mut pixels = vec![255; 131_073 * 4];
    pixels[131_072 * 4] = 0;
    let prepared =
        PreparedTextureUpload::rgba8_owned(&meta, pixels, TextureSampler::default()).unwrap();
    assert_eq!(prepared.mip_level_count(), 18);
    assert_eq!(
        prepared.mip_levels[1].pixels.last_chunk::<4>().unwrap(),
        &[170, 255, 255, 255]
    );
}

#[test]
fn filtering_respects_colour_space_alpha_and_layer_boundaries() {
    let checker = &[0, 0, 0, 255, 255, 255, 255, 255][..];
    let translucent = &[240, 16, 8, 255, 0, 255, 0, 0][..];
    let hidden = &[255, 0, 255, 0, 255, 255, 0, 0][..];
    for (space, gray) in [
        (TextureColorSpace::Srgb, 188),
        (TextureColorSpace::Linear, 128),
    ] {
        let meta = tile(2, 1).with_color_space(space);
        let upload = PreparedTextureArrayUpload::rgba8(
            &[(&meta, checker), (&meta, translucent), (&meta, hidden)],
            TextureSampler::default(),
            TextureArrayLimits::default(),
        )
        .unwrap();
        assert_eq!(
            upload.prepared.mip_levels[1].pixels,
            [gray, gray, gray, 255, 240, 16, 8, 128, 0, 0, 0, 0]
        );
        let opaque = meta.with_alpha_mode(TextureAlphaMode::Opaque);
        let fixed = PreparedTextureArrayUpload::rgba8(
            &[(&opaque, hidden)],
            TextureSampler::default(),
            TextureArrayLimits::default(),
        )
        .unwrap();
        assert_eq!(
            fixed.prepared.mip_levels[0].pixels,
            [255, 0, 255, 255, 255, 255, 0, 255]
        );
        assert_eq!(fixed.prepared.mip_levels[1].pixels, [255, gray, gray, 255]);
    }
}

#[test]
fn shared_srgb_table_matches_small_direct_conversions_for_all_channel_values() {
    let meta = tile(2, 2);
    let bytes: Vec<_> = (0..=u8::MAX)
        .map(|v| [v, 255 - v, v, 255, 0, v, 255, 33, v, 17, 0, v, 128, v, v, 0])
        .collect();
    let layers: Vec<_> = bytes
        .iter()
        .map(|pixels| (&meta, pixels.as_slice()))
        .collect();
    let sampler = TextureSampler::default();
    let batch =
        PreparedTextureArrayUpload::rgba8(&layers, sampler, TextureArrayLimits::default()).unwrap();
    let expected: Vec<_> = layers
        .iter()
        .flat_map(|&(tile, pixels)| {
            let single = PreparedTextureUpload::rgba8(tile, pixels, sampler).unwrap();
            single.mip_levels.into_iter().nth(1).unwrap().pixels
        })
        .collect();
    assert_eq!(batch.prepared.mip_levels[1].pixels, expected);
}

#[test]
fn each_packed_mip_matches_independent_uploads_for_odd_and_thin_tiles() {
    for (width, height) in [(1, 1), (1, 33), (17, 1), (7, 9), (34, 3), (64, 65)] {
        for policy in [TextureMipmapPolicy::Disabled, TextureMipmapPolicy::Generate] {
            let metadata = tile(width, height);
            let sampler = TextureSampler::default().with_mipmaps(policy);
            let len = rgba8_len(metadata.size()).unwrap();
            let tiles: Vec<Vec<u8>> = (0..5)
                .map(|k| {
                    (0..len)
                        .map(|i| u8::try_from((i * 13 + k * 71) % 256).unwrap())
                        .collect()
                })
                .collect();
            let layers: Vec<_> = tiles
                .iter()
                .map(|pixels| (&metadata, pixels.as_slice()))
                .collect();
            let packed =
                PreparedTextureArrayUpload::rgba8(&layers, sampler, TextureArrayLimits::default())
                    .unwrap();
            for (layer, pixels) in tiles.iter().enumerate() {
                let single = PreparedTextureUpload::rgba8(&metadata, pixels, sampler).unwrap();
                assert_eq!(single.mip_level_count(), packed.mip_level_count());
                assert_eq!(single.resident_bytes() * 5, packed.resident_bytes());
                for (level, expected) in single.mip_levels.iter().enumerate() {
                    let actual = &packed.prepared.mip_levels[level];
                    assert_eq!(
                        (actual.width, actual.height),
                        (expected.width, expected.height)
                    );
                    let stride = expected.pixels.len();
                    assert_eq!(
                        &actual.pixels[layer * stride..(layer + 1) * stride],
                        &expected.pixels
                    );
                }
            }
        }
    }
}
