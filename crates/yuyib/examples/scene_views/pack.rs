//! Read and publish the same single-atlas packs as the map editor.
use super::{Result, map};
use std::{fs::File, io::Write, path::Path};
use yuyib::{
    assets::ImportSource,
    tiled::{
        ImportedTiledMap,
        cook::atlas::{AtlasMap, cook_atlas_pack, decode_atlas_pack},
    },
};

pub(super) fn is_pack(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("ypack"))
}

fn build(source: map::Source) -> Result<Vec<u8>> {
    let map::Source { tmx, map, png } = source;
    let bytes = cook_atlas_pack(
        ImportSource::new("preview.tmx", &tmx),
        ImportSource::new(map.image_uri(), &png),
        map::limits(),
    )?;
    // Exercise the runtime path before publishing, including PNG dimensions and scene budgets.
    let (baked, atlas) = read(&bytes)?;
    map::Map::from_parts(baked, &atlas, None)?;
    Ok(bytes)
}

pub(super) fn publish(path: &Path, output: &Path) -> Result<usize> {
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("tmx"))
        || !is_pack(output)
    {
        return Err("expected a TMX input and a new .ypack output".into());
    }
    let bytes = build(map::source(path)?)?;
    let mut file = File::create_new(output)?;
    if let Err(error) = file.write_all(&bytes).and_then(|()| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(output);
        return Err(error.into());
    }
    Ok(bytes.len())
}

pub(super) fn read(bytes: &[u8]) -> Result<(ImportedTiledMap, Vec<u8>)> {
    let AtlasMap { map, png } = decode_atlas_pack(bytes)?;
    let limits = map::limits();
    let [width, height] = map.grid();
    if width > limits.max_width
        || height > limits.max_height
        || map.tile_origin() != [0, 0]
        || map.visual_layers().len() > limits.max_visual_tile_layers
        || map.object_layers().len() > limits.max_object_layers
        || map
            .object_layers()
            .iter()
            .any(|layer| layer.objects().len() > limits.max_objects_per_layer)
    {
        return Err("cooked map exceeds the scene preview limits".into());
    }
    Ok((map, png))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HEIGHT, Mode, OffscreenRenderer, Preview, WIDTH, route::Query};
    use yuyib::assets::{decode_ypack, encode_ypack};

    const INPUT: &str = "../../tools/maps/examples/survey.tmx";

    fn sample() -> Result<Vec<u8>> {
        build(map::source(Path::new(INPUT))?)
    }

    #[test]
    fn one_pack_contains_the_map_and_exact_atlas_in_either_order() -> Result<()> {
        let bytes = sample()?;
        assert_eq!(bytes, sample()?);
        let source = map::source(Path::new(INPUT))?;
        let mut entries = decode_ypack(&bytes)?;
        entries.reverse();
        assert!(!bytes.windows(5).any(|s| s == b"<map "));
        for encoded in [bytes, encode_ypack(&entries)?] {
            let (loaded, atlas) = read(&encoded)?;
            assert_eq!(loaded.grid(), [26, 18]);
            assert_eq!(loaded.solid(), source.map.solid());
            assert_eq!(loaded.visual_layers(), source.map.visual_layers());
            assert_eq!(loaded.object_layers(), source.map.object_layers());
            assert_eq!(atlas, source.png);
        }
        Ok(())
    }

    #[test]
    fn image_payload_is_decoded_before_publishing_a_pack() -> Result<()> {
        let mut source = map::source(Path::new(INPUT))?;
        source.png.truncate(24);
        assert!(build(source).is_err());
        Ok(())
    }

    #[test]
    fn new_pack_runs_without_sidecars_and_refuses_overwrite() -> Result<()> {
        let dir = std::env::temp_dir().join(format!(
            "yuyib-view-pack-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        ));
        std::fs::create_dir(&dir)?;
        let out = dir.join("Карта комнаты.YPACK");
        let input = Path::new(INPUT);
        assert!(publish(input, &dir.join("bad.tmx")).is_err());
        let len = publish(input, &out)?;
        let before = std::fs::read(&out)?;
        assert_eq!(len, before.len());
        assert!(publish(input, &out).is_err());
        assert_eq!(std::fs::read_dir(&dir)?.count(), 1);
        assert_eq!(std::fs::read(&out)?, before);
        map::Map::load(
            &out,
            Some(Query {
                start: [3, 14],
                goal: [22, 14],
            }),
        )?;
        assert!(
            map::Map::load(
                &out,
                Some(Query {
                    start: [3, 14],
                    goal: [0, 0]
                })
            )
            .is_err()
        );
        std::fs::remove_file(out)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }

    #[test]
    #[ignore = "requires a Vulkan or DX12 adapter"]
    fn packaged_and_source_views_match_including_navigation() -> Result<()> {
        let mut gpu = OffscreenRenderer::new(WIDTH, HEIGHT)?;
        for route in [
            None,
            Some(Query {
                start: [3, 14],
                goal: [22, 14],
            }),
        ] {
            let (asset, atlas) = read(&sample()?)?;
            let mut raw = Preview::new(map::Map::load(Path::new(INPUT), route)?, Mode::Split)?;
            let mut packed =
                Preview::new(map::Map::from_parts(asset, &atlas, route)?, Mode::Split)?;
            for mode in [Mode::Split, Mode::Volume, Mode::Plan] {
                raw.controls.show(mode);
                packed.controls.show(mode);
                let a = raw.capture(&mut gpu)?;
                let b = packed.capture(&mut gpu)?;
                assert_eq!(a.len(), (WIDTH * HEIGHT * 4) as usize);
                assert_eq!(a.len(), b.len());
                assert_eq!(a.iter().zip(&b).position(|(a, b)| a != b), None);
            }
        }
        Ok(())
    }
}
