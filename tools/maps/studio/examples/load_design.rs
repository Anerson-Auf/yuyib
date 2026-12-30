//! Use embedded samples or pass a layout and sprite manifest from disk.
use std::{path::PathBuf, time::Duration};

use mapkit::{read_limited, validate_png_name};
use yuyib_2d::{ImportedSpriteAtlas, Texture, register_sprite_atlas_importer};
use yuyib_assets::{Assets, ImportSource, ImporterRegistry};
use yuyib_image::{DecodePolicy, decode_bytes};
use yuyib_ui::{KeyboardInput, Size, UiInputState, handle_keyboard_input, layout};
use yuyib_ui_layout::{BYTE_LIMIT, Layout};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = std::env::args_os()
        .skip(1)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let (doc, manifest, bytes) = match args.as_slice() {
        [] => (
            Layout::decode(include_bytes!("../../examples/panel.yui"))?,
            None,
            include_bytes!("../../examples/rotor.ysprite").to_vec(),
        ),
        [panel, sheet] => (
            Layout::decode(&read_limited(panel, BYTE_LIMIT as u64)?)?,
            Some(sheet),
            read_limited(sheet, 1024 * 1024)?,
        ),
        _ => return Err("Укажите пути к файлам .yui и .ysprite".into()),
    };

    let mut state = UiInputState::default();
    for width in [doc.width, doc.width + 220] {
        let size = Size::new(width, doc.height);
        let tree = doc.tree(size)?;
        let positions = layout(&tree, size)?;
        if width == doc.width {
            handle_keyboard_input(&tree, &positions, &mut state, KeyboardInput::Tab)?;
        }
        if let Some(id) = state.focused() {
            let item = doc
                .item(id)
                .ok_or("Элемент в фокусе отсутствует в макете")?;
            let rect = positions.bounds(item.id()).ok_or("У элемента нет границ")?;
            println!(
                "{width} px, фокус на {}, ширина {} px",
                item.key, rect.size.width
            );
        } else {
            println!("{width} px, нет доступных для фокуса элементов");
        }
    }

    let mut importers = ImporterRegistry::default();
    register_sprite_atlas_importer(&mut importers)?;
    let atlas: ImportedSpriteAtlas = importers
        .import(ImportSource::new("sheet.ysprite", &bytes))?
        .asset;
    let name = atlas.texture_dependency();
    validate_png_name(name)?;
    let png = match manifest {
        Some(sheet) => read_limited(&sheet.with_file_name(name), 16 * 1024 * 1024)?,
        None if name == "rotor.png" => include_bytes!("../../examples/rotor.png").to_vec(),
        None => return Err("Неизвестный встроенный атлас".into()),
    };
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
