use super::*;
use malformed::{altered_upper, edited_index};
use serde_json::json;

#[test]
fn rejects_bad_directory_ranges_missing_images_and_header_budgets() {
    let Err(Error::World(WorldError::Invalid(why))) = LdtkWorldReader::open(Cursor::new(LEGACY))
    else {
        panic!("expected an explicit diagnostic for external textures");
    };
    assert!(why.contains("LdtkWorldPack"));
    for invalid in [
        PACK[..PACK.len() - 1].to_vec(),
        edited_index(|i| i["entries"][4]["byte_offset"] = json!(0)),
        edited_index(|i| i["entries"][3]["byte_length"] = json!(u64::MAX)),
        edited_index(|i| i["entries"][1]["relative_path"] = json!("../bad.ymap")),
        edited_index(|i| {
            i["entries"][2]["dependencies"]
                .as_array_mut()
                .unwrap()
                .reverse();
        }),
        edited_index(|i| i["entries"][4]["artifact_schema_version"] = json!(123)),
        edited_index(|i| i["format_version"] = json!(2)),
        edited_index(|i| {
            let hash = i["entries"][4]["artifact_hash"].clone();
            i["entries"][1]["dependency_fingerprints"][0] = hash;
        }),
    ] {
        assert!(LdtkWorldReader::open(Cursor::new(invalid)).is_err());
    }
    for i in 0..5 {
        let mut records = entries();
        records.remove(i);
        assert!(LdtkWorldReader::open(Cursor::new(encode_ypack(&records).unwrap())).is_err());
    }
    let exact = AtlasLimits {
        max_images: 2,
        max_png_bytes: 251,
        max_pixels: 318,
    };
    LdtkWorldReader::open_with_limits(Cursor::new(PACK), exact).unwrap();
    for limits in [
        AtlasLimits {
            max_images: 1,
            ..exact
        },
        AtlasLimits {
            max_png_bytes: 250,
            ..exact
        },
        AtlasLimits {
            max_pixels: 317,
            ..exact
        },
    ] {
        assert!(matches!(
            LdtkWorldReader::open_with_limits(Cursor::new(PACK), limits),
            Err(Error::World(WorldError::Map(MapCookError::Limit { .. })))
        ));
    }
    let mut invalid = PACK.to_vec();
    let width = PACK.len() - 251 + 16;
    invalid[width..width + 4].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(LdtkWorldReader::open(Cursor::new(invalid)).is_err());
}

#[test]
fn a_bad_inactive_floor_does_not_replace_the_previous_frame() {
    let corrupt = |i| {
        let mut bytes = PACK.to_vec();
        bytes[i] ^= 1;
        bytes
    };
    let bad_link = altered_upper(|bytes| {
        let i = bytes.windows(8).position(|w| w == b"wide.png").unwrap();
        bytes[i..i + 8].copy_from_slice(b"none.png");
    });
    let bad_size = altered_upper(|bytes| {
        let i = bytes.windows(8).position(|w| w == b"wide.png").unwrap() + 8;
        bytes[i..i + 4].copy_from_slice(&32u32.to_le_bytes());
    });
    let bad_regions = altered_upper(|bytes| {
        let i = bytes.windows(8).position(|w| w == b"wide.png").unwrap() + 24;
        bytes[i..i + 4].copy_from_slice(&u32::MAX.to_le_bytes());
    });
    let payload = 12 + u32::from_le_bytes(PACK[8..12].try_into().unwrap()) as usize;
    for (invalid, reason) in [
        (corrupt(payload + 310), "YMAP"),
        (corrupt(PACK.len() - 200), "world PNG checksum mismatch"),
        (bad_link, "tileset missing from level PNG dependencies"),
        (bad_size, "PNG dimensions differ from tileset"),
        (bad_regions, "atlas regions"),
    ] {
        let (mut stream, textures, _) = open(Cursor::new(invalid), Limits::default());
        select(&mut stream, &textures, &[LOWER]);
        let before = demo::frame(stream.active().unwrap()).unwrap();
        let stats = stream.stats();
        stream.request(&[UPPER, LOWER]).unwrap();
        let err = drain(&mut stream, &textures).unwrap_err();
        match err {
            Error::World(WorldError::Level(iid, MapCookError::Checksum)) => {
                assert_eq!((iid.as_str(), reason), (UPPER, "YMAP"));
            }
            Error::World(WorldError::Level(iid, MapCookError::Limit { field, .. })) => {
                assert_eq!((iid.as_str(), field), (UPPER, reason));
            }
            Error::World(WorldError::Texture(_, why)) => assert_eq!(why, reason),
            other => panic!("unexpected failure on {reason}: {other}"),
        }
        drain(&mut stream, &textures).unwrap();
        assert_eq!(stream.stats().resident_bytes, stats.resident_bytes);
        assert_eq!(stream.stats().resident_levels, 1);
        assert!(stream.level(UPPER).is_none());
        assert_eq!(demo::frame(stream.active().unwrap()).unwrap(), before);
        select(&mut stream, &textures, &[LOWER]);
        assert_eq!(
            stream.stats().level_reads,
            if reason == "YMAP" { 1 } else { 2 }
        );
        assert_eq!(stream.stats().atlas_reads, 1);
    }
}

#[test]
fn rejects_bad_handles_at_open_and_stale_handle_at_publication() {
    let read = || LdtkWorldReader::open(Cursor::new(PACK)).unwrap();
    let (mut stream, mut textures, handles) = open(Cursor::new(PACK), Limits::default());
    for invalid in [
        &handles[..1],
        &[handles[0], handles[0]],
        &[handles[1], handles[0]],
    ] {
        assert!(
            read()
                .into_stream(&textures, invalid, [1.; 2], Limits::default())
                .is_err()
        );
    }
    assert!(
        read()
            .into_stream(&textures, &handles, [1., f32::NAN], Limits::default())
            .is_err()
    );
    select(&mut stream, &textures, &[LOWER]);
    stream.request(&[UPPER]).unwrap();
    advance(&mut stream, &textures).unwrap();
    advance(&mut stream, &textures).unwrap();
    textures.remove(handles[0]).unwrap();
    assert!(matches!(
        advance(&mut stream, &textures),
        Err(Error::World(WorldError::Texture(_, _)))
    ));
    assert!(stream.level(LOWER).is_some());
    drain(&mut stream, &textures).unwrap();
    assert_eq!(stream.stats().resident_levels, 1);
}

#[test]
fn rejects_known_cost_before_io_and_stops_expansion_before_binding() {
    let (mut stream, _, _) = open(
        Cursor::new(PACK),
        Limits {
            max_bytes: 929 - 1,
            ..Limits::default()
        },
    );
    assert!(matches!(
        stream.request(&[LOWER]),
        Err(Error::World(WorldError::Map(MapCookError::Limit {
            field: "world stream bytes",
            actual: 929,
            ..
        })))
    ));
    assert!(stream.is_idle());
    assert_eq!(stream.stats().read_bytes, 0);
    let (mut stream, textures, _) = open(
        Cursor::new(PACK),
        Limits {
            max_bytes: 929,
            ..Limits::default()
        },
    );
    stream.request(&[LOWER]).unwrap();
    assert!(matches!(
        drain(&mut stream, &textures),
        Err(Error::World(WorldError::Level(
            _,
            MapCookError::Limit { .. }
        )))
    ));
    assert_eq!(stream.stats().read_bytes, 298);
    assert_eq!(stream.stats().resident_bytes, 0);
    assert!(stream.active().is_none());
}
