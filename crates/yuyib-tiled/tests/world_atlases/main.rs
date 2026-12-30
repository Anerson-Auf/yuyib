//! Runtime checks depend only on cooked `YPack` fixtures.

#[path = "../support/world_atlases.rs"]
mod demo;
mod malformed;
#[cfg(feature = "source-import")]
mod source;
mod stream;

use demo::{LOWER, UPPER};
use yuyib_2d::{Texture, TextureHandle, TextureSize};
use yuyib_assets::{Assets, YPackDecodeLimits, YPackEntry, decode_ypack, encode_ypack};
use yuyib_tiled::cook::{
    MapCookError,
    atlas::AtlasLimits,
    world::{LdtkAtlasWorldPack, LdtkWorldPack, WorldError},
};

const PACK: &[u8] = include_bytes!("../fixtures/cooked-v1/atlas-floors.ypack");
const LEGACY: &[u8] = include_bytes!("../fixtures/cooked-v1/floors.ypack");

fn entries() -> Vec<YPackEntry> {
    decode_ypack(PACK).unwrap()
}

fn textures(pack: &LdtkAtlasWorldPack) -> (Assets<Texture>, Vec<TextureHandle>) {
    let mut textures = Assets::new();
    let handles = pack
        .atlases
        .images()
        .iter()
        .map(|image| {
            let [w, h] = image.image_pixel_size;
            textures.insert(Texture::new(TextureSize::new(w, h).unwrap()))
        })
        .collect();
    (textures, handles)
}

#[test]
fn two_images_three_references_two_routes_and_the_same_frame_after_return() {
    let records = entries();
    assert_eq!(records.len(), 5);
    let mut input = PACK.to_vec();
    let pack = LdtkAtlasWorldPack::open(&input).unwrap();
    input.fill(0);
    drop(input);
    assert_eq!(pack.world.origin_px(LOWER), Some([-32, -8]));
    assert_eq!(pack.world.origin_px(UPPER), Some([-24, -8]));
    assert_eq!(pack.world.depth(LOWER), Some(-1));
    assert_eq!(pack.world.depth(UPPER), Some(0));
    let lower = pack.world.map(LOWER).unwrap();
    let upper = pack.world.map(UPPER).unwrap();
    assert_eq!(lower.tilesets().len(), 1);
    assert_eq!(upper.tilesets().len(), 2);
    let [tall, wide] = pack.atlases.images() else {
        panic!("expected two images")
    };
    assert_eq!(tall.png, records[3].artifact.bytes);
    assert_eq!(wide.png, records[4].artifact.bytes);
    assert_eq!(tall.png.len() + wide.png.len(), 251);
    assert_eq!(
        pack.atlases.get(upper.tilesets()[0].image_uri()),
        Some(tall)
    );
    for set in [&lower.tilesets()[0], &upper.tilesets()[1]] {
        assert!(std::ptr::eq(
            wide,
            pack.atlases.get(set.image_uri()).unwrap()
        ));
    }
    assert!(pack.atlases.get("Lower.ldtkl").is_none());
    assert_eq!(demo::transitions(&pack).unwrap(), [2, 3, 2]);
}

#[test]
fn standard_ypack_order_is_independent_of_floors_and_texture_order() {
    let original = LdtkAtlasWorldPack::open(PACK).unwrap();
    let mut records = entries();
    records.reverse();
    for _ in 0..records.len() {
        records.rotate_left(1);
        let pack = LdtkAtlasWorldPack::open(&encode_ypack(&records).unwrap()).unwrap();
        assert_eq!(pack.world.layout(), original.world.layout());
        assert_eq!(pack.atlases, original.atlases);
        assert_eq!(demo::transitions(&pack).unwrap(), [2, 3, 2]);
    }
    assert!(LdtkWorldPack::open(PACK).is_err());
    assert!(LdtkAtlasWorldPack::open(LEGACY).is_err());
    assert_eq!(
        LdtkWorldPack::open(LEGACY).unwrap().layout(),
        original.world.layout()
    );
    let plain = encode_ypack(&entries()[..3]).unwrap();
    let old = LdtkWorldPack::open(&plain).unwrap();
    for iid in [LOWER, UPPER] {
        assert_eq!(original.world.map(iid).unwrap(), old.map(iid).unwrap());
    }
    assert!(LdtkAtlasWorldPack::open(&plain).is_err());
}

#[test]
fn bind_checks_the_selection_and_real_texture_handles_before_replacing_a_floor() {
    let pack = LdtkAtlasWorldPack::open(PACK).unwrap();
    let (mut textures, mut handles) = textures(&pack);
    let mut live = pack
        .bind_levels(&[LOWER], &textures, &handles, [1.; 2])
        .unwrap();
    live.activate_at_px(LOWER, [4., 4.]).unwrap();
    assert_eq!(live.visual_cells(), 12);
    assert!(live.levels.get(UPPER).is_none());
    assert!(matches!(
        pack.bind_levels(&[LOWER, LOWER], &textures, &handles, [1.; 2]),
        Err(WorldError::DuplicateIid(_))
    ));
    assert!(matches!(
        pack.bind_levels(&["Upper"], &textures, &handles, [1.; 2]),
        Err(WorldError::UnknownIid(_))
    ));
    assert!(matches!(
        pack.bind_levels(&[LOWER], &textures, &handles[..1], [1.; 2]),
        Err(WorldError::Invalid(
            "expected one handle per unique world PNG"
        ))
    ));
    handles.swap(0, 1);
    assert!(matches!(
        pack.bind_levels(&[UPPER], &textures, &handles, [1.; 2]),
        Err(WorldError::Texture(_, "texture dimensions differ"))
    ));
    handles.swap(0, 1);
    textures.remove(handles[0]).unwrap();
    let attempt = (|| -> Result<(), WorldError> {
        live = pack.bind_levels(&[LOWER, UPPER], &textures, &handles, [1.; 2])?;
        Ok(())
    })();
    assert!(matches!(
        attempt,
        Err(WorldError::Texture(_, "stale or unavailable handle"))
    ));
    assert_eq!(live.levels.active().unwrap().id, LOWER);
    assert_eq!(
        live.navigation(LOWER)
            .unwrap()
            .find_path([0, 0], [3, 0])
            .unwrap()
            .len(),
        8
    );
    assert!(
        pack.bind_levels(&[LOWER], &textures, &handles, [1.; 2])
            .is_ok()
    );
}

fn expect_limit<T: std::fmt::Debug>(result: Result<T, WorldError>, expected: &str, cap: usize) {
    let error = result.unwrap_err();
    assert!(
        matches!(error, WorldError::Map(MapCookError::Limit { field, actual, limit })
        if field == expected && limit == cap && actual > cap),
        "expected {expected}, got {error:?}"
    );
}

#[test]
fn count_index_bytes_and_pixels_charge_each_unique_image_exactly_once() {
    let index = u32::from_le_bytes(PACK[8..12].try_into().unwrap()) as usize;
    let payload = PACK.len() - 12 - index;
    let exact = YPackDecodeLimits {
        max_index_bytes: index,
        max_entries: 5,
        max_artifact_bytes: payload,
    };
    let images = AtlasLimits {
        max_images: 2,
        max_png_bytes: 251,
        max_pixels: 318,
    };
    let read = LdtkAtlasWorldPack::open_with_limits;
    read(PACK, exact, images).unwrap();
    for (limits, field, cap) in [
        (
            YPackDecodeLimits {
                max_index_bytes: index - 1,
                ..exact
            },
            "pack index bytes",
            index - 1,
        ),
        (
            YPackDecodeLimits {
                max_entries: 4,
                ..exact
            },
            "world pack entries",
            4,
        ),
        (
            YPackDecodeLimits {
                max_artifact_bytes: payload - 1,
                ..exact
            },
            "world payload bytes",
            payload - 1,
        ),
    ] {
        expect_limit(read(PACK, limits, images), field, cap);
    }
    for (limits, field, cap) in [
        (
            AtlasLimits {
                max_images: 1,
                ..images
            },
            "PNG count",
            1,
        ),
        (
            AtlasLimits {
                max_png_bytes: 250,
                ..images
            },
            "total PNG bytes",
            250,
        ),
        (
            AtlasLimits {
                max_pixels: 317,
                ..images
            },
            "atlas pixels",
            317,
        ),
    ] {
        expect_limit(read(PACK, exact, limits), field, cap);
    }
    let mut broken = PACK.to_vec();
    *broken.last_mut().unwrap() ^= 1;
    expect_limit(
        read(
            &broken,
            exact,
            AtlasLimits {
                max_png_bytes: 250,
                ..images
            },
        ),
        "total PNG bytes",
        250,
    );
    broken[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
    let high = YPackDecodeLimits {
        max_index_bytes: usize::MAX,
        max_entries: usize::MAX,
        max_artifact_bytes: usize::MAX,
    };
    expect_limit(read(&broken, high, images), "pack index bytes", 512 * 1024);
}
