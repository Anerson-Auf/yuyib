use super::super::stream;
use super::*;
use std::time::Instant;
use yuyib_tiled::cook::world::{MAX_WORLD_ATLAS_ENTRIES, MAX_WORLD_LEVELS};

fn layer(uid: usize, side: usize) -> Value {
    json!({
        "__type":"Tiles","__identifier":"Ground","__cWid":side,"__cHei":side,
        "__gridSize":8,"__tilesetDefUid":uid,
        "gridTiles":[{"px":[0,0],"src":[0,0],"f":0}]
    })
}

fn floor(index: usize, side: usize) -> Value {
    json!({
        "identifier":format!("Floor{index}"),"iid":format!("floor-{index}"),
        "worldX":-16,"worldY":-8,"worldDepth":index,"pxWid":side*8,"pxHei":side*8,
        "layerInstances":[layer(index+1,side)]
    })
}

fn tagged_png(i: usize) -> Vec<u8> {
    let tag = format!("tEXtFloor\0{i}");
    let mut crc = flate2::Crc::new();
    crc.update(tag.as_bytes());
    let end = WIDE.len() - 12;
    let mut image = WIDE[..end].to_vec();
    image.extend(u32::try_from(tag.len() - 4).unwrap().to_be_bytes());
    image.extend(tag.as_bytes());
    image.extend(crc.sum().to_be_bytes());
    image.extend(&WIDE[end..]);
    image
}

#[test]
fn maximum_external_levels_and_atlases_fit_in_the_standard_index() {
    let mut data = Vec::new();
    let mut doc =
        json!({"worldLayout":"Free","externalLevels":true,"levels":[],"defs":{"tilesets":[]}});
    for i in 0..MAX_WORLD_LEVELS {
        let image = format!("sheet-{i:02}.png");
        let external = format!("floor-{i}.ldtkl");
        let mut level = floor(i, 1);
        data.push((external.clone(), serde_json::to_vec(&level).unwrap()));
        level["layerInstances"] = Value::Null;
        level["externalRelPath"] = json!(external);
        doc["levels"].as_array_mut().unwrap().push(level);
        doc["defs"]["tilesets"].as_array_mut().unwrap().push(json!({
            "uid":i+1,"relPath":image,"pxWid":16,"pxHei":8,"tileGridSize":8
        }));
        data.push((image, tagged_png(i)));
    }
    let inputs: Vec<_> = data
        .iter()
        .map(|(name, data)| ImportSource::new(name, data))
        .collect();
    let bytes = cook(&serde_json::to_vec(&doc).unwrap(), &inputs).unwrap();
    assert_eq!(decode_ypack(&bytes).unwrap().len(), MAX_WORLD_ATLAS_ENTRIES);
    let pack = LdtkAtlasWorldPack::open(&bytes).unwrap();
    assert_eq!(pack.world.layout().levels.len(), MAX_WORLD_LEVELS);
    assert_eq!(pack.atlases.images().len(), 64);
    let (textures, handles) = textures(&pack);
    for i in 0..MAX_WORLD_LEVELS {
        let iid = format!("floor-{i}");
        let loaded = pack
            .bind_levels(&[&iid], &textures, &handles, [1.; 2])
            .unwrap();
        assert_eq!(
            loaded.levels.get(&iid).unwrap().map.regions()[0].texture(),
            handles[i]
        );
        assert_eq!(pack.atlases.images()[i].png, data[i * 2 + 1].1);
    }
    let mut loaded = pack
        .bind_levels(&["floor-0", "floor-63"], &textures, &handles, [1.; 2])
        .unwrap();
    loaded.activate_at_px("floor-63", [1., 1.]).unwrap();
    assert_eq!(loaded.levels.active().unwrap().id, "floor-63");
    stream::verify_lru(bytes);
}

#[test]
fn image_uri_limit_applies_to_the_whole_world_even_for_identical_files() {
    let mut doc = json!({"worldLayout":"Free","levels":[],"defs":{"tilesets":[]}});
    let names: Vec<_> = (0..65).map(|i| format!("tiles-{i}.png")).collect();
    for (i, name) in names.iter().enumerate() {
        doc["defs"]["tilesets"].as_array_mut().unwrap().push(json!({
            "uid":i+1,"relPath":name,"pxWid":16,"pxHei":8,"tileGridSize":8
        }));
        if i < 64 {
            doc["levels"].as_array_mut().unwrap().push(floor(i, 1));
        }
    }
    let inputs: Vec<_> = names
        .iter()
        .map(|name| ImportSource::new(name, WIDE))
        .collect();
    let exact = cook(&serde_json::to_vec(&doc).unwrap(), &inputs[..64]).unwrap();
    assert_eq!(
        LdtkAtlasWorldPack::open(&exact)
            .unwrap()
            .atlases
            .images()
            .len(),
        1
    );
    stream::verify_aliases(exact);
    let mut extra = layer(65, 1);
    extra["__identifier"] = json!("Overlay");
    doc["levels"][63]["layerInstances"]
        .as_array_mut()
        .unwrap()
        .push(extra);
    expect_limit(
        cook(&serde_json::to_vec(&doc).unwrap(), &inputs),
        "world image URIs",
        64,
    );
}

#[test]
fn two_and_sixty_four_floors_keep_only_one_selected_grid_and_two_images() {
    for count in [2, 64] {
        let mut doc: Value = serde_json::from_slice(PROJECT).unwrap();
        doc["externalLevels"] = json!(false);
        let levels: Vec<_> = (0..count)
            .map(|i| {
                let mut item = floor(i, 128);
                let tile = &mut item["layerInstances"][0];
                tile["__tilesetDefUid"] = json!(1 + i % 2);
                if i % 2 == 1 {
                    tile["gridTiles"][0]["src"] = json!([1, 1]);
                }
                item
            })
            .collect();
        doc["levels"] = json!(levels);
        let project = serde_json::to_vec(&doc).unwrap();
        let start = Instant::now();
        let bytes = cook(&project, &files()[2..]).unwrap();
        let build = start.elapsed();
        let size = bytes.len();
        let start = Instant::now();
        let pack = LdtkAtlasWorldPack::open(&bytes).unwrap();
        let open = start.elapsed();
        stream::measure_residency(bytes, count);
        let (textures, handles) = textures(&pack);
        let png: usize = pack
            .atlases
            .images()
            .iter()
            .map(|image| image.png.len())
            .sum();
        assert_eq!(png, 251);
        let iterations = 64;
        let start = Instant::now();
        for i in 0..iterations {
            let level = &pack.world.layout().levels[i % count];
            let mut loaded = pack
                .bind_levels(&[&level.iid], &textures, &handles, [1.; 2])
                .unwrap();
            assert_eq!(loaded.visual_cells(), 128 * 128);
            assert!(
                loaded
                    .levels
                    .get(&pack.world.layout().levels[(i + 1) % count].iid)
                    .is_none()
            );
            let position = loaded.activate_at_px(&level.iid, [1., 1.]).unwrap();
            let active = loaded.levels.active().unwrap();
            assert_eq!(active.sample(position).unwrap().stamp.tile, Some(0));
            assert_eq!(active.map.regions()[0].texture(), handles[1 - i % 2]);
            std::hint::black_box(loaded);
        }
        let selections = start.elapsed();
        println!(
            "world_levels={count} bytes={size} png={png} build={build:?} open={open:?} bind64={selections:?}"
        );
    }
}
