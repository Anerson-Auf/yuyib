use super::*;
use mapkit::{Result, encode_rgba, write_new};

struct Tile {
    pixels: Vec<u8>,
    texture: TextureHandle,
}
struct Selection {
    path: PathBuf,
    tile: Result<Tile>,
}
#[derive(Default)]
pub(super) struct Pair {
    sources: [Option<Selection>; 2],
    error: Option<String>,
}

impl Studio {
    pub(super) fn compose_tiles(&mut self) {
        self.ed.finish();
        self.popup = Some(Popup::Tiles(Box::default()));
    }
}

fn read_tile(ctx: &Context, path: &Path) -> Result<Tile> {
    // The library owns PNG validation and normalization. Keep the chosen pixels
    // immutable between the preview and the final Save dialog.
    let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
    let atlas = Atlas::compose(path, path, &dir.path().join("preview.png")).map_err(|why| {
        why.strip_prefix(&format!("{}. ", path.display()))
            .unwrap_or(&why)
            .to_string()
    })?;
    let pixels: Vec<_> = atlas
        .pixels()
        .as_chunks::<256>()
        .0
        .iter()
        .flat_map(|row| row[..128].iter().copied())
        .collect();
    let texture = ctx.load_texture(
        "tile",
        ColorImage::from_rgba_unmultiplied([32, 32], &pixels),
        TextureOptions::NEAREST,
    );
    Ok(Tile { pixels, texture })
}

impl Pair {
    pub(super) fn select(&mut self, ctx: &Context, slot: usize, path: Option<PathBuf>) {
        if let Some(path) = path {
            let tile = read_tile(ctx, &path);
            self.sources[slot] = Some(Selection { path, tile });
            self.error = None;
        }
    }

    fn tile(&self, slot: usize) -> Option<&Tile> {
        self.sources[slot].as_ref()?.tile.as_ref().ok()
    }

    fn build(&self, destination: &Path) -> Result<Atlas> {
        let dir = tempfile::tempdir().map_err(|e| e.to_string())?;
        let source = |index, name: &str| -> Result<PathBuf> {
            let tile = self.tile(index).ok_or("Выберите обе плитки")?;
            let path = dir.path().join(name);
            write_new(&path, &encode_rgba(32, 32, &tile.pixels)?)?;
            Ok(path)
        };
        Atlas::compose(
            &source(0, "floor.png")?,
            &source(1, "wall.png")?,
            destination,
        )
    }

    fn apply(&mut self, studio: &mut Studio, ctx: &Context, destination: Option<PathBuf>) -> bool {
        let Some(path) = destination else {
            return false;
        };
        match self.build(&path) {
            Ok(atlas) => {
                let name = atlas.name().to_owned();
                studio.ed.atlas(atlas);
                studio.notify(ctx, format!("Набор {name} сохранён и применён"));
                true
            }
            Err(why) => {
                self.error = Some(why);
                false
            }
        }
    }

    fn row(&mut self, ui: &mut Ui, index: usize, label: &str) {
        let selection = self.sources[index].as_ref();
        let texture = self.tile(index).map(|t| t.texture.id());
        let file_name = selection
            .and_then(|s| s.path.file_name())
            .map(|s| s.to_string_lossy())
            .unwrap_or("PNG 32 × 32".into());
        let pick = ui
            .horizontal(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::splat(64.), Sense::hover());
                ui.painter().rect_filled(r, 4, INPUT);
                if let Some(id) = texture {
                    ui.painter().image(
                        id,
                        r,
                        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                        Color32::WHITE,
                    );
                } else {
                    glyph(ui.painter(), r.center(), Icon::Folder, DIM);
                }
                ui.add_space(4.);
                ui.allocate_ui_with_layout(vec2(209., 60.), Layout::top_down(Align::Min), |ui| {
                    ui.add_space(4.);
                    ui.spacing_mut().item_spacing.y = 4.;
                    ui.label(RichText::new(label).font(title(16.)).color(TEXT));
                    let text = ui.add(
                        Label::new(RichText::new(file_name).font(body(13.)).color(MUTED))
                            .truncate(),
                    );
                    if let Some(s) = selection {
                        text.on_hover_text(s.path.display().to_string());
                    }
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_sized(
                        vec2(96., 30.),
                        Button::new(if selection.is_some() {
                            "Заменить"
                        } else {
                            "Выбрать"
                        }),
                    )
                    .clicked()
                })
                .inner
            })
            .inner;
        if let Some(Selection { tile: Err(why), .. }) = selection {
            ui.colored_label(BAD, why);
        }
        if pick {
            let path = FileDialog::new()
                .set_title(format!("{label}. Плитка 32 × 32"))
                .add_filter("Плитка", &["png"])
                .pick_file();
            self.select(ui.ctx(), index, path);
        }
    }

    pub(super) fn show(&mut self, ui: &mut Ui, studio: &mut Studio) -> bool {
        ui.heading("Собрать из двух плиток");
        small(
            ui,
            "Выберите два PNG по 32 × 32. В наборе пол будет слева, стена справа.",
        );
        self.row(ui, 0, "Пол");
        divider(ui);
        self.row(ui, 1, "Стена");
        divider(ui);
        small(
            ui,
            "Набор 64 × 32 сохранится в новый PNG. Ctrl+Z вернёт прежние плитки на карту, файл останется на диске.",
        );
        if let Some(error) = &self.error {
            ui.colored_label(BAD, error);
        }
        let ready = self.tile(0).is_some() && self.tile(1).is_some();
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(ready, |ui| {
                    dialogs::primary(ui, "Сохранить PNG и применить")
                })
                .inner
            {
                let path = FileDialog::new()
                    .set_title("Сохранить новый набор плиток")
                    .add_filter("Атлас 64 × 32", &["png"])
                    .set_file_name("tiles.png")
                    .save_file();
                return self.apply(studio, ui.ctx(), path);
            }
            ui.button("Отмена").clicked()
        })
        .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn pairs_are_snapshots_and_apply_once_or_not_at_all() {
        let ctx = Context::default();
        let mut studio = Studio::new(&ctx, None);
        let before = studio.ed.map().clone();
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("камень.png");
        let b = dir.path().join("стена.png");
        let mut pair = Pair::default();
        pair.select(&ctx, 0, None);
        pair.select(&ctx, 1, None);
        assert!(pair.sources.iter().all(Option::is_none));
        fs::write(&a, Atlas::builtin().bytes()).unwrap();
        pair.select(&ctx, 0, Some(a.clone()));
        assert!(pair.tile(0).is_none());
        assert!(
            pair.sources[0]
                .as_ref()
                .unwrap()
                .tile
                .as_ref()
                .err()
                .unwrap()
                .contains("32 × 32")
        );
        fs::write(&a, encode_rgba(32, 32, &[40; 4096]).unwrap()).unwrap();
        fs::write(&b, encode_rgba(32, 32, &[90; 4096]).unwrap()).unwrap();
        pair.select(&ctx, 0, Some(a.clone()));
        pair.select(&ctx, 1, Some(b));
        pair.select(&ctx, 0, None);
        pair.select(&ctx, 1, None);
        assert!(!pair.apply(&mut studio, &ctx, None));
        let out = dir.path().join("taken.png");
        fs::write(&out, b"original").unwrap();
        assert!(!pair.apply(&mut studio, &ctx, Some(out.clone())));
        assert!(pair.error.is_some());
        assert_eq!(fs::read(out).unwrap(), b"original");
        assert_eq!(studio.ed.map(), &before);
        fs::write(&a, b"external edit").unwrap();
        let new_name = dir.path().join("tiles.png");
        assert!(pair.apply(&mut studio, &ctx, Some(new_name.clone())));
        let result = studio.ed.map().clone();
        for row in result.atlas().pixels().as_chunks::<256>().0 {
            assert_eq!(row[..128], [40; 128]);
            assert_eq!(row[128..], [90; 128]);
        }
        studio.ed.undo();
        assert_eq!(studio.ed.map(), &before);
        assert!(new_name.is_file());
        studio.ed.redo();
        assert_eq!(studio.ed.map(), &result);
        let copy = tempfile::tempdir().unwrap();
        let path = copy.path().join("map.tmx");
        studio.ed.doc.save_as(&path).unwrap();
        assert_eq!(mapkit::read_map(&path).unwrap(), result);
    }
}
