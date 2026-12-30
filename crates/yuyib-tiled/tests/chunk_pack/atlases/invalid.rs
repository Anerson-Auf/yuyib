use super::{ChunkError, ChunkMap, EXACT, MULTI, MapCookError, Meter, PAGE, VIEW, entries};
use crate::integrity::restamp;
use std::{cell::Cell, io::Cursor};
use yuyib_assets::{YPackEntry, content_hash_blake3, encode_ypack};
use yuyib_tiled::cook::{
    atlas::MAX_PNG_BYTES,
    chunks::{MAX_ATLAS_IMAGES, MAX_ATLAS_PIXELS, MAX_ATLAS_SIDE, MAX_TOTAL_PNG_BYTES},
};

fn reject(bytes: &[u8], reason: &str) {
    let Err(err) = ChunkMap::open(Cursor::new(bytes)) else {
        panic!("accepted {reason}");
    };
    assert!(
        err.to_string().contains(reason),
        "{err} should mention {reason}"
    );
}

fn changed(edit: impl FnOnce(&mut Vec<YPackEntry>)) -> Vec<u8> {
    let mut records = entries();
    edit(&mut records);
    encode_ypack(&records).unwrap()
}

fn index_changed(bytes: &[u8], edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let start = 12 + u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let mut index: serde_json::Value = serde_json::from_slice(&bytes[12..start]).unwrap();
    edit(&mut index["entries"]);
    let index = serde_json::to_vec(&index).unwrap();
    let mut output = bytes[..8].to_vec();
    output.extend(u32::try_from(index.len()).unwrap().to_le_bytes());
    output.extend(index);
    output.extend_from_slice(&bytes[start..]);
    output
}

fn other_record(mut image: YPackEntry, n: usize) -> YPackEntry {
    image.artifact.bytes = n.to_le_bytes().to_vec();
    image.artifact.manifest.key.content_hash = content_hash_blake3(&image.artifact.bytes);
    image.relative_path = image.artifact.manifest.key.relative_path();
    image
}

#[test]
fn rejects_stale_links_even_after_recomputing_directory_and_pack_keys() {
    // Change the count, alias count, dependency slot or PNG ordinal independently.
    for (offset, bad) in [(0, 1), (1, 3), (2, 0), (3, 1), (4, 1), (5, 255)] {
        let bytes = changed(|items| {
            items[1].artifact.bytes[83 + offset] = bad;
            restamp(items, 1, 0);
        });
        reject(&bytes, "chunk atlas links");
    }
    reject(
        &changed(|items| items.swap(2, 3)),
        "PNG order or fingerprint",
    );
    reject(
        &changed(|items| {
            items.remove(3);
        }),
        "PNG record count",
    );
    reject(
        &changed(|items| items.insert(4, other_record(items[2].clone(), 1))),
        "PNG record count",
    );
    reject(
        &changed(|items| items.insert(4, items[2].clone())),
        "duplicate PNG record",
    );
    reject(
        &changed(|items| items.push(items[3].clone())),
        "unexpected or duplicate PNG",
    );
    reject(
        &changed(|items| items.push(items[1].clone())),
        "unexpected record",
    );
    reject(
        &changed(|items| {
            items[0].artifact.manifest.dependencies[3] = "vertical.tsj".into();
        }),
        "dependency order or count",
    );
    reject(
        &changed(|items| {
            items[3].artifact.manifest.key.cooker_version = "2".into();
            items[3].relative_path = items[3].artifact.manifest.key.relative_path();
        }),
        "incompatible chunk atlas manifest",
    );
    reject(
        &index_changed(MULTI, |e| e[3]["relative_path"] = "../wide.png".into()),
        "key path",
    );
    reject(
        &index_changed(MULTI, |e| e[3]["byte_offset"] = 722.into()),
        "non-contiguous",
    );
    reject(
        &index_changed(MULTI, |e| e[3]["byte_length"] = 0.into()),
        "empty chunk pack record",
    );
    reject(&MULTI[..MULTI.len() - 1], "truncated chunk pack record");
}

#[test]
fn hard_limits_reject_declared_lengths_and_count_before_png_reads() {
    let bytes = index_changed(MULTI, |e| e[3]["byte_length"] = (MAX_PNG_BYTES + 1).into());
    reject(&bytes, "PNG bytes");
    let extra = changed(|items| {
        for n in 2..=MAX_ATLAS_IMAGES {
            items.insert(n + 2, other_record(items[2].clone(), n));
        }
    });
    reject(&extra, "too many PNG records");
    let bytes = index_changed(&extra, |e| {
        let records = e.as_array_mut().unwrap();
        records.truncate(5);
        records[2]["byte_length"] = MAX_PNG_BYTES.into();
        records[3]["byte_length"] = MAX_PNG_BYTES.into();
        records[4]["byte_length"] = 1.into();
    });
    assert!(matches!(
        ChunkMap::open(Cursor::new(bytes)),
        Err(ChunkError::Map(MapCookError::Limit {
            field: "total PNG bytes", actual, limit: MAX_TOTAL_PNG_BYTES
        })) if actual == MAX_TOTAL_PNG_BYTES + 1
    ));
}

#[test]
fn stamped_template_cannot_expand_pixel_limits_or_point_to_a_missing_image() {
    let edit_template = |edit: fn(&mut [u8])| {
        changed(|items| {
            let template = &mut items[0].artifact.bytes;
            let name = b"wide.png";
            let at = template
                .windows(name.len())
                .position(|v| v == name)
                .unwrap();
            edit(&mut template[at..]);
            let body = content_hash_blake3(&template[83..]);
            template[12..83].copy_from_slice(body.as_bytes());
            let stamp = content_hash_blake3(template);
            items[1].artifact.bytes[12..83].copy_from_slice(stamp.as_bytes());
            restamp(items, 1, 0);
        })
    };
    let large = edit_template(|data| {
        data[8..12].copy_from_slice(&4096u32.to_le_bytes());
        data[12..16].copy_from_slice(&4096u32.to_le_bytes());
    });
    assert!(matches!(
        ChunkMap::open(Cursor::new(large)),
        Err(ChunkError::Map(MapCookError::Limit {
            field: "atlas pixels", actual, limit: MAX_ATLAS_PIXELS
        })) if actual == MAX_ATLAS_PIXELS + 10 * 19
    ));
    let wide = edit_template(|data| data[8..12].copy_from_slice(&8193u32.to_le_bytes()));
    assert!(matches!(
        ChunkMap::open(Cursor::new(wide)),
        Err(ChunkError::Map(MapCookError::Limit {
            field: "PNG side",
            actual: 8193,
            limit: MAX_ATLAS_SIDE
        }))
    ));
    reject(
        &edit_template(|data| data[0] = b'h'),
        "chunk atlas URI missing",
    );
}

#[test]
fn all_png_headers_and_trailers_are_checked_before_reading_any_image_body() {
    let base = MULTI.len() - 4 * PAGE - EXACT.max_png_bytes;
    for (offset, expected, probe_bytes) in [
        (0, "matching atlas size", 33),
        (132 + 19, "matching atlas size", 45 + 33),
        (132 + 24, "invalid PNG header parameters", 45 + 33),
        (132 + 119 - 1, "invalid chunk PNG end", 90),
    ] {
        let mut data = MULTI.to_vec();
        data[base + offset] ^= 1;
        let count = Cell::new(0);
        let stop = Cell::new(u64::MAX);
        let result = ChunkMap::open(Meter {
            source: Cursor::new(data.as_slice()),
            read: &count,
            fail_at: &stop,
        });
        let Err(error) = result else {
            panic!("accepted a damaged PNG probe")
        };
        assert!(error.to_string().contains(expected), "{error}");
        assert_eq!(count.get(), base + probe_bytes);
    }
    for offset in [45, 132 + 45] {
        let mut data = MULTI.to_vec();
        data[base + offset] ^= 1;
        reject(&data, "PNG checksum mismatch");
    }
    let mut data = MULTI.to_vec();
    *data.last_mut().unwrap() ^= 1;
    let mut reader = ChunkMap::open(Cursor::new(data)).unwrap();
    assert_eq!(reader.atlases().unwrap().images().len(), 2);
    assert!(matches!(
        reader.load(VIEW),
        Err(ChunkError::Chunk {
            reason: "checksum mismatch",
            ..
        })
    ));
}
