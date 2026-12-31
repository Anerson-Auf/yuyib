use super::projects::{MAX_DOCUMENT, MAX_PNG};
use mapkit::{Result, read_limited, validate_png_name};
use serde::Serialize;
use serde_json::json;
use std::{path::Path, sync::Arc, time::Duration};
use yuyib_2d::{
    ImportedSpriteAtlas, PlaybackMode, SpriteAnimation, Texture, TextureAlphaMode,
    TextureColorSpace, register_sprite_atlas_importer,
};
use yuyib_assets::{Assets, ImportSource, ImporterRegistry};
use yuyib_image::{DecodePolicy, decode_bytes};

pub const CLIP_LIMIT: usize = 256;
pub const FRAME_LIMIT: usize = 1024;
const TOTAL_LIMIT: usize = 32768;
const REGION_LIMIT: usize = 4096;

pub struct Sheet {
    pub name: String,
    pub png: Vec<u8>,
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}
impl Sheet {
    pub fn from_png(name: String, png: Vec<u8>) -> Result<Arc<Self>> {
        validate_png_name(&name)?;
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("Выберите изображение PNG".into());
        }
        let policy = DecodePolicy::default()
            .with_max_encoded_bytes(MAX_PNG as usize)
            .with_max_width(4096)
            .with_max_height(4096)
            .with_max_pixels(4096 * 4096)
            .with_max_rgba_bytes(4096 * 4096 * 4);
        let image = decode_bytes(&png, policy).map_err(|e| format!("Ошибка чтения PNG. {e}"))?;
        let size = image.texture().size();
        Ok(Arc::new(Self {
            name,
            png,
            rgba: image.into_pixels(),
            width: size.width(),
            height: size.height(),
        }))
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Region {
    pub name: String,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub region: usize,
    pub ms: u32,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub name: String,
    pub playback: PlaybackMode,
    pub frames: Vec<Frame>,
}

#[derive(Clone)]
pub struct Sprites {
    pub sheet: Arc<Sheet>,
    pub regions: Arc<[Region]>,
    pub clips: Vec<Clip>,
}
impl PartialEq for Sprites {
    fn eq(&self, rhs: &Self) -> bool {
        Arc::ptr_eq(&self.sheet, &rhs.sheet)
            && self.regions == rhs.regions
            && self.clips == rhs.clips
    }
}
fn import(bytes: &[u8]) -> Result<ImportedSpriteAtlas> {
    let mut registry = ImporterRegistry::default();
    register_sprite_atlas_importer(&mut registry).map_err(|e| e.to_string())?;
    registry
        .import(ImportSource::new("sheet.ysprite", bytes))
        .map(|result| result.asset)
        .map_err(|e| format!("Импорт Yuyib не удался. {e}"))
}

impl Sprites {
    pub fn grid(sheet: Arc<Sheet>, width: u32, height: u32) -> Result<Self> {
        if width == 0
            || height == 0
            || !sheet.width.is_multiple_of(width)
            || !sheet.height.is_multiple_of(height)
        {
            return Err("Размеры кадра должны делить лист без остатка".into());
        }
        let columns = sheet.width / width;
        let count = (columns * (sheet.height / height)) as usize;
        if count > REGION_LIMIT {
            return Err("Укрупните кадр. Поддерживается до 4096 областей".into());
        }
        let regions = (0..count)
            .map(|i| Region {
                name: format!("cell_{i:04}"),
                x: (i as u32 % columns) * width,
                y: (i as u32 / columns) * height,
                width,
                height,
            })
            .collect::<Vec<_>>()
            .into();
        let clips = (0..count)
            .step_by(FRAME_LIMIT)
            .map(|start| Clip {
                name: format!("clip_{}", start / FRAME_LIMIT + 1),
                playback: PlaybackMode::Loop,
                frames: (start..(start + FRAME_LIMIT).min(count))
                    .map(|region| Frame { region, ms: 100 })
                    .collect(),
            })
            .collect();
        Ok(Self {
            sheet,
            regions,
            clips,
        })
    }
    pub fn load_png(path: &Path) -> Result<Self> {
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .filter(|v| validate_png_name(v).is_ok())
            .map(str::to_owned)
            .unwrap_or_else(|| "sheet.png".into());
        let sheet = Sheet::from_png(name, read_limited(path, MAX_PNG)?)?;
        let (w, h) = (sheet.width, sheet.height);
        Self::grid(sheet, w, h)
    }
    pub fn decode(path: &Path, bytes: &[u8]) -> Result<Self> {
        Self::from_bytes(bytes, |name| {
            read_limited(&path.with_file_name(name), MAX_PNG)
        })
    }

    fn from_bytes(bytes: &[u8], read_png: impl FnOnce(&str) -> Result<Vec<u8>>) -> Result<Self> {
        let atlas = import(bytes)?;
        let name = atlas.texture_dependency();
        validate_png_name(name)?;
        if atlas.texture().alpha_mode() != TextureAlphaMode::Straight
            || atlas.texture().color_space() != TextureColorSpace::Srgb
        {
            return Err("Поддерживаются только атласы sRGB с прямым альфа-каналом".into());
        }
        let png = read_png(name)?;
        let sheet = Sheet::from_png(name.to_owned(), png)?;
        let size = atlas.texture().size();
        if (sheet.width, sheet.height) != (size.width(), size.height()) {
            return Err("Размер изображения не совпадает с манифестом".into());
        }
        let regions = atlas
            .regions()
            .iter()
            .map(|r| Region {
                name: r.name().into(),
                x: r.origin().x,
                y: r.origin().y,
                width: r.size().width(),
                height: r.size().height(),
            })
            .collect::<Vec<_>>()
            .into();
        let clips = atlas
            .animations()
            .iter()
            .map(|a| Clip {
                name: a.name().into(),
                playback: a.playback(),
                frames: a
                    .frames()
                    .iter()
                    .map(|f| Frame {
                        region: f.region_index(),
                        ms: f.duration().as_millis() as u32,
                    })
                    .collect(),
            })
            .collect::<Vec<_>>();
        if clips.is_empty() {
            return Err("В этом атласе нет анимаций. Откройте PNG для создания первой".into());
        }
        Ok(Self {
            sheet,
            regions,
            clips,
        })
    }
    pub fn insert(&mut self, clip: usize, at: usize, frame: Frame) -> Result<()> {
        if self.clips.iter().map(|a| a.frames.len()).sum::<usize>() >= TOTAL_LIMIT {
            return Err("В атласе уже 32 768 кадров".into());
        }
        let seq = &mut self.clips[clip].frames;
        if seq.len() >= FRAME_LIMIT {
            return Err("В клипе уже 1024 кадра".into());
        }
        seq.insert(at, frame);
        Ok(())
    }
    pub fn add_clip(&mut self, frame: Frame) -> Result<usize> {
        if self.clips.len() >= CLIP_LIMIT {
            return Err("В атласе уже 256 клипов".into());
        }
        let name = (1..=CLIP_LIMIT + 1)
            .map(|n| format!("clip_{n}"))
            .find(|name| self.clips.iter().all(|c| c.name != *name))
            .unwrap();
        let index = self.clips.len();
        self.clips.push(Clip {
            name,
            playback: PlaybackMode::Loop,
            frames: vec![],
        });
        if let Err(e) = self.insert(index, 0, frame) {
            self.clips.pop();
            return Err(e);
        }
        Ok(index)
    }
    fn manifest(&self) -> Result<Vec<u8>> {
        let mut animations = Vec::new();
        for clip in &self.clips {
            let playback = match clip.playback {
                PlaybackMode::Once => "once",
                PlaybackMode::Loop => "loop",
                PlaybackMode::PingPong => "ping_pong",
            };
            let mut frames = vec![];
            for frame in &clip.frames {
                let Some(region) = self.regions.get(frame.region) else {
                    return Err("Кадр вне атласа".into());
                };
                frames.push(json!({"region":region.name,"duration_ms":frame.ms}));
            }
            animations.push(json!({"name":clip.name,"playback":playback,"frames":frames}));
        }
        let manifest = json!({
            "format":"yuyib.sprite_atlas","version":1,
            "texture":{"uri": self.sheet.name,"width":self.sheet.width,"height":self.sheet.height},
            "regions": &*self.regions,"animations":animations
        });
        let bytes = serde_json::to_vec(&manifest).map_err(|e| e.to_string())?;
        if bytes.len() as u64 > MAX_DOCUMENT {
            return Err("Правка превысит предел в 1 МиБ. Сократите имена или разделите клипы между атласами".into());
        }
        Ok(bytes)
    }

    pub fn check_budget(&self) -> Result<()> {
        // JSON can escape a byte as six ASCII characters. Skip serialization for small sheets.
        let regions = self
            .regions
            .iter()
            .map(|r| 128 + r.name.len() * 6)
            .sum::<usize>();
        let clips = self
            .clips
            .iter()
            .map(|c| {
                96 + c.name.len() * 6
                    + c.frames
                        .iter()
                        .map(|f| 64 + self.regions[f.region].name.len() * 6)
                        .sum::<usize>()
            })
            .sum::<usize>();
        if 4096 + self.sheet.name.len() * 6 + regions + clips > MAX_DOCUMENT as usize {
            self.manifest()?;
        }
        Ok(())
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        let bytes = self.manifest()?;
        let atlas = import(&bytes)?;
        let mut textures = Assets::<Texture>::new();
        let handle = textures.insert(atlas.texture().clone());
        atlas.bind_texture(handle).map_err(|e| e.to_string())?;
        Ok(bytes)
    }
    /// Build the same immutable frames and state machine used at runtime.
    pub fn animation(&self, clip: usize, assets: &mut Assets<Texture>) -> Result<SpriteAnimation> {
        use yuyib_2d::{AnimationFrame, PixelPoint, TextureRegion, TextureSize};
        let size =
            TextureSize::new(self.sheet.width, self.sheet.height).map_err(|e| e.to_string())?;
        let handle = assets.insert(Texture::new(size));
        let clip = &self.clips[clip];
        let mut frames = Vec::with_capacity(clip.frames.len());
        for frame in &clip.frames {
            let r = &self.regions[frame.region];
            let extent = TextureSize::new(r.width, r.height).map_err(|e| e.to_string())?;
            let region = TextureRegion::new(handle, size, PixelPoint { x: r.x, y: r.y }, extent)
                .map_err(|e| e.to_string())?;
            frames.push(
                AnimationFrame::new(region, Duration::from_millis(frame.ms.into()))
                    .map_err(|e| e.to_string())?,
            );
        }
        SpriteAnimation::new(frames, clip.playback).map_err(|e| e.to_string())
    }
}

pub fn sample() -> Sprites {
    Sprites::from_bytes(include_bytes!("../../../examples/rotor.ysprite"), |_| {
        Ok(include_bytes!("../../../examples/rotor.png").to_vec())
    })
    .expect("bundled rotor atlas")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::projects::Project;
    use std::fs;

    #[test]
    fn manifest_and_engine_advance_in_lockstep() {
        let mut asset = sample();
        asset.clips[0].frames.truncate(3);
        asset.clips[0].frames[1].ms = 120;
        let mirror = asset.add_clip(Frame { region: 2, ms: 95 }).unwrap();
        asset
            .insert(mirror, 1, Frame { region: 0, ms: 125 })
            .unwrap();
        for playback in [
            PlaybackMode::Once,
            PlaybackMode::Loop,
            PlaybackMode::PingPong,
        ] {
            asset.clips[0].playback = playback;
            let mut textures = Assets::new();
            let anim = asset.animation(0, &mut textures).unwrap();
            let atlas = import(&asset.encode().unwrap()).unwrap();
            let handle = textures.insert(atlas.texture().clone());
            let runtime = atlas.bind_texture(handle).unwrap();
            let exported = runtime.animation("vent").unwrap();
            assert_eq!(runtime.animations().len(), 2);
            assert_eq!(
                runtime.animation("clip_1").unwrap().frames()[0]
                    .region()
                    .origin()
                    .x,
                128
            );
            let mut a = anim.state();
            let mut b = exported.state();
            for ms in [0, 59, 1, 110, 10, 60, 78, 60000] {
                a.advance(&anim, Duration::from_millis(ms));
                b.advance(exported, Duration::from_millis(ms));
                assert_eq!(a, b);
                assert_eq!(
                    a.frame(&anim).region().origin(),
                    b.frame(exported).region().origin()
                );
            }
        }
    }

    #[test]
    fn staged_save_refuses_external_writes_and_changed_texture() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("ротор.ysprite");
        let mut project = Project::new(sample());
        let save = |p: &mut Project<Sprites>| {
            let sheet = p.value.sheet.clone();
            p.save(&file, p.value.encode()?, Some((&sheet.name, &sheet.png)))
        };
        save(&mut project).unwrap();
        let mut loaded = Project::load(&file, |bytes| Sprites::decode(&file, bytes)).unwrap();
        assert_eq!(
            loaded.value.encode().unwrap(),
            project.value.encode().unwrap()
        );
        loaded.value.clips[0].frames[0].ms = 350;
        save(&mut loaded).unwrap();
        let bytes = fs::read(&file).unwrap();
        assert!(save(&mut project).is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
        fs::write(folder.path().join("rotor.png"), b"updated").unwrap();
        assert!(save(&mut loaded).is_err());
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }

    #[test]
    fn a_long_region_name_counts_against_the_json_budget_on_every_frame() {
        let mut asset = sample();
        Arc::make_mut(&mut asset.regions)[0].name = "x".repeat(256);
        let frame = asset.clips[0].frames[0];
        asset.clips[0].frames = vec![frame; FRAME_LIMIT];
        asset.check_budget().unwrap();
        for n in 2..=4 {
            let mut next = asset.clips[0].clone();
            next.name = format!("clip_{n}");
            asset.clips.push(next);
        }
        assert!(asset.check_budget().is_err());
        assert!(asset.encode().is_err());
    }

    #[test]
    fn rejects_empty_frames_bad_dependencies_and_oversized_sheets() {
        let mut doc = sample();
        for cell in [(0, 1), (29, 64), (1, 1)] {
            assert!(Sprites::grid(doc.sheet.clone(), cell.0, cell.1).is_err());
        }
        doc.clips[0].frames[0].ms = 0;
        assert!(doc.encode().is_err());
        doc.clips[0].frames[0].ms = 100;
        let bytes = String::from_utf8(doc.encode().unwrap())
            .unwrap()
            .replace("rotor.png", "../rotor.png");
        assert!(Sprites::decode(Path::new("x.ysprite"), bytes.as_bytes()).is_err());
        doc.clips[0].frames.clear();
        assert!(doc.encode().is_err());
    }
}
