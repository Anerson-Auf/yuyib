//! Run from tools/maps. The host owns file I/O and the texture asset store.
use std::{path::Path, time::Duration};

use mapkit::{read_limited, validate_png_name};
use yuyib_2d::{ImportedSpriteAtlas, Texture, register_sprite_atlas_importer};
use yuyib_assets::{Assets, ImportSource, ImporterRegistry};
use yuyib_image::{DecodePolicy, decode_bytes};
use yuyib_ui::{KeyboardInput, Size, UiInputState, handle_keyboard_input, layout};
use yuyib_ui_layout::{BYTE_LIMIT, Layout};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples");
    let args = std::env::args_os()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect::<Vec<_>>();
    let (panel, manifest) = match args.as_slice() {
        [] => (source.join("panel.yui"), source.join("rotor.ysprite")),
        [a, b] => (a.clone(), b.clone()),
        _ => return Err("Укажите пути к файлам .yui и .ysprite".into()),
    };

    let doc = Layout::decode(&read_limited(&panel, BYTE_LIMIT as u64)?)?;
    for width in [doc.width, doc.width + 220] {
        let size = Size::new(width, doc.height);
        let tree = doc.tree(size)?;
        let positions = layout(&tree, size)?;
        let mut state = UiInputState::default();
        let response = handle_keyboard_input(&tree, &positions, &mut state, KeyboardInput::Tab)?;
        if let Some(item) = response.target().and_then(|id| doc.item(id)) {
            let rect = positions.bounds(item.id()).ok_or("У элемента нет границ")?;
            println!(
                "{width} px, фокус на {}, ширина {} px",
                item.key, rect.size.width
            );
        } else {
            println!("{width} px, нет доступных для фокуса элементов");
        }
    }

    let bytes = read_limited(&manifest, 1024 * 1024)?;
    let mut importers = ImporterRegistry::default();
    register_sprite_atlas_importer(&mut importers)?;
    let atlas: ImportedSpriteAtlas = importers
        .import(ImportSource::new("sheet.ysprite", &bytes))?
        .asset;
    let name = atlas.texture_dependency();
    validate_png_name(name)?;
    let png = read_limited(&manifest.with_file_name(name), 16 * 1024 * 1024)?;
    let policy = DecodePolicy::default()
        .with_max_width(4096)
        .with_max_height(4096);
    let image = decode_bytes(&png, policy)?;
    if image.texture().size() != atlas.texture().size() {
        return Err("Размер PNG отличается от размера атласа".into());
    }
    let mut textures = Assets::<Texture>::new();
    let handle = textures.insert(atlas.texture().clone());
    let runtime = atlas.bind_texture(handle)?;
    for (name, anim) in runtime.animations() {
        let mut state = anim.state();
        state.advance(anim, Duration::from_millis(120));
        let p = state.frame(anim).region().origin();
        println!(
            "{} через 120 мс, кадр {} из {}, область ({}, {})",
            name,
            state.frame_index(anim) + 1,
            anim.frames().len(),
            p.x,
            p.y
        );
    }
    Ok(())
}
