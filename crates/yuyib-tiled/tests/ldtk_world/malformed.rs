use yuyib_assets::{YPackEntry, content_hash_blake3};

use super::*;

fn change(project: &Value, pointer: &str, value: Value) -> Value {
    let mut next = project.clone();
    *next.pointer_mut(pointer).unwrap() = value;
    next
}

#[test]
fn rejects_duplicate_or_missing_ids_bad_links_unknown_layouts_and_invalid_extents() {
    let root = embedded();
    assert!(matches!(
        build(&change(&root, "/levels/1/iid", json!(LOWER))),
        Err(WorldError::DuplicateIid(id)) if id == LOWER
    ));
    for (field, value) in [
        ("/levels", json!([])),
        ("/levels/0/iid", json!("  ")),
        ("/levels/0/identifier", json!("bad\nname")),
        ("/levels/0/worldX", Value::Null),
        ("/levels/1/worldY", json!(i32::MAX)),
        ("/levels/0/pxWid", json!(0)),
        ("/levels/1/pxHei", json!(25)),
        ("/levels/0/__neighbours/0/levelIid", json!(LOWER)),
        ("/levels/0/__neighbours/0/levelIid", json!("absent")),
        ("/levels/1/__neighbours/0/dir", json!("north")),
        ("/worldLayout", json!("Other")),
        ("/defs/tilesets/1/uid", json!(1)),
        ("/defs/tilesets/1/relPath", json!("lower.png")),
    ] {
        assert!(build(&change(&root, field, value)).is_err(), "{field}");
    }
    let mut project = root.clone();
    let links = project["levels"][0]["__neighbours"].as_array_mut().unwrap();
    links.push(links[0].clone());
    assert!(build(&project).is_err());
    let mut project = root;
    project["worlds"] = json!([{}]);
    assert!(build(&project).is_err());
}

#[test]
fn external_levels_must_be_present_unambiguous_and_match_their_references() {
    assert!(matches!(
        level_failure(cook(ROOT, &inputs()[..3]), UPPER),
        MapCookError::MissingDependency(image) if image == "upper.png"
    ));
    let mut files = inputs().to_vec();
    files.push(files[1]);
    assert!(matches!(
        cook(ROOT, &files),
        Err(WorldError::Map(MapCookError::DuplicateDependency(uri))) if uri == "Upper.ldtkl"
    ));
    files.remove(1);
    files.pop();
    assert!(matches!(
        level_failure(cook(ROOT, &files), UPPER),
        MapCookError::Import(_)
    ));
    let mut mixed = doc(ROOT);
    mixed["levels"][1]["layerInstances"] = doc(LAST)["layerInstances"].take();
    assert!(cook(&serde_json::to_vec(&mixed).unwrap(), &inputs()).is_err());
    for (field, value) in [
        ("/iid", json!(LOWER)),
        ("/identifier", json!("Moved")),
        ("/worldDepth", json!(-1)),
        ("/worldX", json!(-23)),
        ("/worldY", json!(1)),
        ("/pxWid", json!(31)),
        ("/pxHei", json!(23)),
        ("/layerInstances", Value::Null),
    ] {
        let external = serde_json::to_vec(&change(&doc(LAST), field, value)).unwrap();
        let mut files = inputs();
        files[1] = ImportSource::new("Upper.ldtkl", &external);
        assert!(
            matches!(
                level_failure(cook(ROOT, &files), UPPER),
                MapCookError::Import(_)
            ),
            "{field}"
        );
    }
    let mut files = inputs();
    files[1] = ImportSource::new("Upper.ldtkl", &LAST[..LAST.len() / 2]);
    assert!(matches!(
        level_failure(cook(ROOT, &files), UPPER),
        MapCookError::Import(_)
    ));
    assert!(cook(&ROOT[..ROOT.len() / 2], &inputs()).is_err());
}

#[test]
fn offsets_keep_entity_positions_but_invalid_or_ambiguous_grid_data_is_rejected() {
    let mut project = embedded();
    project["levels"][1]["layerInstances"][0]["__pxTotalOffsetX"] = json!(-6);
    project["levels"][1]["layerInstances"][0]["__pxTotalOffsetY"] = json!(1);
    let upper = open(&project).map(UPPER).unwrap();
    assert_eq!(
        upper.object_layers()[0].objects()[0].position_px(),
        [-2., 5.]
    );
    for (key, value) in [
        ("__pxTotalOffsetX", json!(1)),
        ("intGridCsv", json!([0, 0, 1])),
        ("autoLayerTiles", json!([{"px": [0, 0], "src": [0, 0]}])),
    ] {
        let mut bad = project.clone();
        bad["levels"][0]["layerInstances"][0][key] = value;
        assert!(build(&bad).is_err(), "{key}");
    }
    let tile = "/levels/0/layerInstances/1/gridTiles/0";
    for (key, value) in [
        ("f", json!(4)),
        ("px", json!([24, 16])),
        ("src", json!([16, 0])),
    ] {
        assert!(
            build(&change(&project, &format!("{tile}/{key}"), value)).is_err(),
            "{key}"
        );
    }
    project["levels"][0]["layerInstances"][1]["__pxTotalOffsetX"] = json!(8);
    let pack = open(&project);
    assert_eq!(
        pack.map(LOWER).unwrap().visual_layers()[0].offset_px(),
        [8., 0.]
    );
    let (textures, handles) = textures();
    let result = pack.bind_levels(&[LOWER], &textures, &handles, [1.; 2]);
    assert!(matches!(
        level_failure(result, LOWER),
        MapCookError::Invalid(_)
    ));
}

#[test]
fn bad_selection_scale_texture_or_bounds_cannot_replace_the_active_set() {
    let pack = LdtkWorldPack::open(&bytes()).unwrap();
    let (mut textures, handles) = textures();
    let select = |ids: &[&str], scale| pack.bind_levels(ids, &textures, &handles, scale);
    assert!(select(&[], [1.; 2]).is_err());
    assert!(matches!(
        select(&[LOWER, LOWER], [1.; 2]),
        Err(WorldError::DuplicateIid(_))
    ));
    assert!(matches!(
        select(&[LOWER, "absent"], [1.; 2]),
        Err(WorldError::UnknownIid(_))
    ));
    for scale in [0., -1., f32::NAN, f32::INFINITY, f32::MAX] {
        assert!(select(&[LOWER], [1., scale]).is_err());
    }
    let mut live = select(&[LOWER], [1.; 2]).unwrap();
    live.levels.activate(LOWER).unwrap();
    let mut reload =
        |textures: &Assets<Texture>, list: &[(&str, TextureHandle)]| -> Result<(), WorldError> {
            live = pack.bind_levels(&[LOWER, UPPER], textures, list, [1.; 2])?;
            Ok(())
        };
    assert!(matches!(
        reload(&textures, &handles[..1]),
        Err(WorldError::Texture(_, "missing handle"))
    ));
    assert!(matches!(
        reload(&textures, &[handles[0]; 2]),
        Err(WorldError::Texture(_, "ambiguous URI"))
    ));
    let wrong = [handles[0], ("upper.png", handles[0].1)];
    assert!(matches!(
        reload(&textures, &wrong),
        Err(WorldError::Texture(_, "texture dimensions differ"))
    ));
    textures.remove(handles[1].1).unwrap();
    assert!(matches!(
        reload(&textures, &handles),
        Err(WorldError::Texture(_, "stale or unavailable handle"))
    ));
    assert_eq!(live.levels.active().unwrap().id, LOWER);
    assert!(live.layers(UPPER).is_none());
    assert_eq!(live.visual_cells(), 12);
    let far = open(&change(
        &embedded(),
        "/levels/0/worldX",
        json!(1_000_000_000),
    ));
    assert!(
        far.bind_levels(&[LOWER], &textures, &handles[..1], [1.; 2])
            .is_err()
    );
}

pub(super) fn rewrite_index(bytes: &[u8], edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    let length = u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize;
    let (index, blobs) = bytes[12..].split_at(length);
    let mut index = doc(index);
    edit(&mut index);
    let new = serde_json::to_vec(&index).unwrap();
    let mut output = bytes[..8].to_vec();
    output.extend((new.len() as u32).to_le_bytes());
    output.extend(new);
    output.extend(blobs);
    output
}

#[test]
fn rejects_truncated_oversized_aliased_or_unindexed_ranges() {
    let original = bytes();
    for end in [0, 3, 11, 12, original.len() / 2, original.len() - 1] {
        assert!(LdtkWorldPack::open(&original[..end]).is_err());
    }
    let mut bad = original.clone();
    bad.push(0);
    assert!(LdtkWorldPack::open(&bad).is_err());
    for index in [0, 4, 8, original.len() - 1] {
        let mut bad = original.clone();
        bad[index] ^= 1;
        assert!(LdtkWorldPack::open(&bad).is_err());
    }
    for (field, value) in [
        ("byte_length", 0),
        ("byte_length", u64::MAX),
        ("byte_offset", 0),
        ("byte_offset", u64::MAX),
    ] {
        let bytes = rewrite_index(&original, |index| index["entries"][1][field] = json!(value));
        assert!(LdtkWorldPack::open(&bytes).is_err());
    }
    let bad = rewrite_index(&original, |index| {
        index["entries"] = Value::Array(vec![index["entries"][0].clone(); 66])
    });
    assert!(
        LdtkWorldPack::open(&bad)
            .unwrap_err()
            .to_string()
            .contains("too many world pack entries")
    );
}

fn repack(edit: impl FnOnce(&mut Vec<YPackEntry>)) -> Vec<u8> {
    let mut entries = decode_ypack(&bytes()).unwrap();
    edit(&mut entries);
    encode_ypack(&entries).unwrap()
}

fn directory(edit: impl FnOnce(&mut Value)) -> Vec<u8> {
    repack(|entries| {
        let entry = &mut entries[2];
        let mut value = doc(&entry.artifact.bytes);
        edit(&mut value);
        entry.artifact.bytes = serde_json::to_vec(&value).unwrap();
        entry.artifact.manifest.key.options_hash = content_hash_blake3(&entry.artifact.bytes);
        entry.relative_path = entry.artifact.manifest.key.relative_path();
    })
}

#[test]
fn reencoded_pack_cannot_mix_manifests_layout_keys_or_versions() {
    for invalid in [
        repack(|v| {
            v.remove(0);
        }),
        repack(|v| {
            v.pop();
        }),
        repack(|v| v[1] = v[0].clone()),
        repack(|v| v.push(v[2].clone())),
        repack(|v| v[1].relative_path.push('x')),
        repack(|v| v[0].artifact.bytes = v[1].artifact.bytes.clone()),
        repack(|v| v[2].artifact.manifest.dependencies.swap(0, 1)),
        repack(|v| v[2].artifact.manifest.dependency_fingerprints.swap(0, 1)),
        repack(|v| v[0].artifact.manifest.dependencies[0].push('x')),
        repack(|v| v[2].artifact.bytes.push(b' ')),
        repack(|v| {
            v[2].artifact.manifest.key.schema_version += 1;
            v[2].relative_path = v[2].artifact.manifest.key.relative_path();
        }),
        directory(|v| v["unknown"] = json!(1)),
        directory(|v| v["depths"] = json!([0])),
        directory(|v| v["layout"]["levels"][1]["iid"] = json!(LOWER)),
        directory(|v| v["layout"]["levels"][0]["size_px"] = json!([4, 3])),
        directory(|v| v["layout"]["levels"][0]["neighbours"][0]["level_iid"] = json!("foreign")),
    ] {
        assert!(LdtkWorldPack::open(&invalid).is_err());
    }
}

// Repair the outer fingerprints to exercise the actual YMAP reader at the
// requested floor, not the container checksum.
fn patch_last(edit: impl FnOnce(&mut [u8])) -> Vec<u8> {
    repack(|entries| {
        let data = &mut entries[1].artifact.bytes;
        edit(data);
        let header = 12 + content_hash_blake3(&[]).len();
        let (prefix, payload) = data.split_at_mut(header);
        prefix[12..].copy_from_slice(content_hash_blake3(payload).as_bytes());
        entries[2].artifact.manifest.dependency_fingerprints[1] = content_hash_blake3(data);
    })
}

#[test]
fn version_and_origin_fail_at_open_but_cell_validation_only_touches_selected_levels() {
    let version = patch_last(|data| data[4..8].copy_from_slice(&99u32.to_le_bytes()));
    assert!(matches!(
        level_failure(LdtkWorldPack::open(&version), UPPER),
        MapCookError::Schema(99)
    ));
    let origin = patch_last(|data| data[12 + 2 * content_hash_blake3(&[]).len() + 1] = 1);
    assert!(LdtkWorldPack::open(&origin).is_err());
    let cells = patch_last(|data| {
        let name = data.windows(4).position(|w| w == b"Grid").unwrap();
        data[name + 4 + 16] = 0xff;
    });
    let bad = LdtkWorldPack::open(&cells).unwrap();
    let (textures, handles) = textures();
    let mut live = bad
        .bind_levels(&[LOWER], &textures, &handles, [1.; 2])
        .unwrap();
    live.levels.activate(LOWER).unwrap();
    let attempt = (|| -> Result<(), WorldError> {
        live = bad.bind_levels(&[LOWER, UPPER], &textures, &handles, [1.; 2])?;
        Ok(())
    })();
    assert!(matches!(
        level_failure(attempt, UPPER),
        MapCookError::Invalid(_)
    ));
    assert_eq!(live.levels.active().unwrap().id, LOWER);
    assert_eq!(live.visual_cells(), 12);
    assert!(live.levels.get(UPPER).is_none());
}

#[test]
fn rejects_stale_atlas_references_and_pixel_rounding_before_cook() {
    let mut stale = embedded();
    let layers = stale["levels"][0]["layerInstances"].as_array_mut().unwrap();
    let mut overlay = layers[1].clone();
    overlay["__identifier"] = json!("Extra");
    overlay["__tilesetRelPath"] = json!("upper.png");
    layers.insert(0, overlay);
    assert!(matches!(
        level_failure(build(&stale), LOWER),
        MapCookError::Import(TiledImportError::Unsupported(
            "inconsistent image URI for LDtk tileset uid"
        ))
    ));
    for offset in [json!(16_777_217), json!(1.000000001), json!(i64::MAX)] {
        let project = change(
            &embedded(),
            "/levels/1/layerInstances/2/__pxTotalOffsetX",
            offset,
        );
        assert!(matches!(
            level_failure(build(&project), UPPER),
            MapCookError::Import(_)
        ));
    }
    let mut invalid = embedded();
    let labels = &mut invalid["levels"][1]["layerInstances"][0];
    labels["__pxTotalOffsetX"] = json!(1);
    labels["entityInstances"][0]["px"] = json!([i32::MAX, 0]);
    assert!(matches!(
        level_failure(build(&invalid), UPPER),
        MapCookError::Import(_)
    ));
}
