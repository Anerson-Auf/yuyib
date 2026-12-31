use super::*;
use crate::{ImportOptions, import_scene_bytes_embedded};

fn sample() -> ImportedAsset {
    import_scene_bytes_embedded(
        &crate::tests::triangle_and_line_fixture_glb(),
        ImportOptions::skeletal_preview(),
    )
    .unwrap()
}

fn encoded() -> Vec<u8> {
    encode(&sample()).unwrap()
}

fn assert_malformed(bytes: &[u8]) {
    assert!(matches!(decode(bytes), Err(CookError::Decode(_))));
}

#[test]
fn topology_tags_follow_gltf_and_keep_the_original_mesh_indices() {
    let mut asset = sample();
    let modes = [
        (0, Mode::Points),
        (1, Mode::Lines),
        (2, Mode::LineLoop),
        (3, Mode::LineStrip),
        (5, Mode::TriangleStrip),
        (6, Mode::TriangleFan),
    ];
    asset.report.primitives = modes
        .iter()
        .enumerate()
        .map(|(i, &(_, mode))| SkippedPrimitive {
            mesh: i / 2,
            primitive: i % 2,
            mode,
        })
        .collect();
    let bytes = encode(&asset).unwrap();
    assert_eq!(&bytes[..8], &[2, 0, 0, 0, 6, 0, 0, 0]);
    for (i, (tag, _)) in modes.into_iter().enumerate() {
        let start = HEADER_BYTES + i * ENTRY_BYTES;
        assert_eq!(bytes[start + 8], tag);
    }
    assert_eq!(
        &bytes[HEADER_BYTES + 27..HEADER_BYTES + 36],
        &[1, 0, 0, 0, 1, 0, 0, 0, 3]
    );
    assert_eq!(decode(&bytes).unwrap(), asset);
    asset.report.primitives[0].mode = Mode::Triangles;
    assert!(matches!(encode(&asset), Err(CookError::Encode(_))));
}

#[test]
fn rejects_every_truncation_and_trailing_bytes_including_inside_the_payload() {
    let mut bytes = encoded();
    for end in 0..bytes.len() {
        assert_malformed(&bytes[..end]);
    }
    bytes.push(0);
    assert_malformed(&bytes);
    let fake_len = (bytes.len() - HEADER_BYTES - ENTRY_BYTES) as u64;
    bytes[8..16].copy_from_slice(&fake_len.to_le_bytes());
    assert_malformed(&bytes);
    bytes[8..16].copy_from_slice(&u64::MAX.to_le_bytes());
    assert_malformed(&bytes);
}

#[test]
fn rejects_unknown_modes_triangles_duplicate_and_out_of_order_records() {
    let mut asset = sample();
    asset.report.primitives.push(SkippedPrimitive {
        mesh: 0,
        primitive: 2,
        mode: Mode::Points,
    });
    let mut bytes = encode(&asset).unwrap();
    let start = HEADER_BYTES + ENTRY_BYTES;
    for tag in [4, 7, 127, 255] {
        bytes[start + 8] = tag;
        assert_eq!(
            decode(&bytes).unwrap_err(),
            CookError::Decode(format!("invalid skipped glTF mode {tag}"))
        );
    }
    bytes[start + 8] = 0;
    bytes[start + 4..start + 8].fill(0);
    assert_malformed(&bytes);
    bytes[HEADER_BYTES + 4] = 1;
    assert_malformed(&bytes);
}

#[test]
fn largest_report_round_trips_and_one_more_entry_fails() {
    let mut asset = sample();
    asset.report.primitives = (0..=MAX_SKIPPED)
        .map(|primitive| SkippedPrimitive {
            mesh: 0,
            primitive,
            mode: Mode::Points,
        })
        .collect();
    assert_eq!(
        encode(&asset).unwrap_err(),
        CookError::Encode(LIMIT_ERROR.into())
    );
    asset.report.primitives.pop();
    let mut bytes = encode(&asset).unwrap();
    drop(asset);
    let decoded = decode(&bytes).unwrap();
    assert_eq!(decoded.report.skipped_primitive_count(), MAX_SKIPPED);
    assert_eq!(
        decoded
            .report
            .skipped_primitives()
            .last()
            .unwrap()
            .primitive(),
        MAX_SKIPPED - 1
    );
    drop(decoded);
    bytes[HEADER_BYTES + MAX_SKIPPED * ENTRY_BYTES - 1] = 255;
    assert_malformed(&bytes);
}

#[test]
fn checks_declared_count_before_reserving_space() {
    let mut bytes = encoded();
    for count in [0, 2, MAX_SKIPPED as u32, MAX_SKIPPED as u32 + 1, u32::MAX] {
        bytes[4..8].copy_from_slice(&count.to_le_bytes());
        assert_malformed(&bytes);
        if count as usize > MAX_SKIPPED {
            assert_eq!(
                decode(&bytes).unwrap_err(),
                CookError::Decode(LIMIT_ERROR.into())
            );
        }
    }
}

#[cfg(target_pointer_width = "64")]
#[test]
fn source_indices_are_never_narrowed_silently() {
    let mut asset = sample();
    asset.report.primitives[0].mesh = usize::MAX;
    assert!(matches!(encode(&asset), Err(CookError::Encode(_))));
    asset.report.primitives[0].mesh = 0;
    asset.report.primitives[0].primitive = usize::MAX;
    assert!(matches!(encode(&asset), Err(CookError::Encode(_))));
}
