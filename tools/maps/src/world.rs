//! Source-preserving editing of a .yworld project. The TMX and YPACK inputs stay read-only.
mod level;
mod output;
mod reach;
pub use reach::{FloorReach, WorldReach};

use crate::{Result, read_limited, storage::directory};
pub use level::{Sheet, Tile};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Arc,
};
pub use yuyib_profile_2d::world_file::{
    Address, Level, MAX_BLOCKS, MAX_LEVELS, MAX_PORTALS, Manifest, Plan, Portal, Trip, WorldError,
};
use yuyib_profile_2d::{
    world_bundle::{MAX_BUNDLE_BYTES, WorldBundle},
    world_file::{MAX_FILE, sibling_name},
    world_maps::Budget,
};

type Sheets = BTreeMap<String, Arc<Sheet>>;

fn filename(path: &Path) -> Result<&str> {
    path.file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| "Укажите имя файла в UTF-8".into())
}

fn target(path: &Path) -> Result<PathBuf> {
    let name = sibling_name(filename(path)?, &["yworld"])
        .map_err(|_| "Укажите имя проекта с расширением .yworld")?;
    Ok(directory(path)?.join(name))
}

enum Source {
    Local(Vec<u8>),
    Archive(WorldBundle),
}

impl Source {
    fn archive(&self) -> Option<&WorldBundle> {
        match self {
            Self::Archive(bundle) => Some(bundle),
            Self::Local(_) => None,
        }
    }
}

struct State {
    manifest: Manifest,
    sheets: Sheets,
    plan: std::result::Result<Plan, WorldError>,
}

impl State {
    fn build(
        dir: &Path,
        manifest: Manifest,
        cached: &Sheets,
        archive: Option<&WorldBundle>,
    ) -> Result<Self> {
        manifest.encode().map_err(|e| e.to_string())?;
        let mut budget = Budget::default();
        let mut sheets = Sheets::new();
        for level in &manifest.levels {
            if let Some(sheet) = sheets.get(&level.map).or_else(|| cached.get(&level.map)) {
                sheet.count(&mut budget)?;
                if !sheets.contains_key(&level.map) {
                    sheets.insert(level.map.clone(), Arc::clone(sheet));
                }
            } else {
                let sheet = if let Some(bundle) = archive {
                    let bytes = bundle
                        .map_bytes(&level.map)
                        .ok_or("Карты нет в комплекте этажей")?;
                    Sheet::embedded(bytes, &mut budget)
                } else {
                    Sheet::load(&dir.join(&level.map), &mut budget)
                }
                .map_err(|e| format!("Этаж {} ({}). {e}", level.id, level.map))?;
                sheets.insert(level.map.clone(), Arc::new(sheet));
            }
        }
        let grids = manifest
            .levels
            .iter()
            .map(|l| (l.id.as_str(), &sheets[&l.map].nav))
            .collect::<Vec<_>>();
        let plan = manifest.plan(&grids);
        Ok(Self {
            manifest,
            sheets,
            plan,
        })
    }
}

/// A project may be opened with a broken route so the user can repair it.
/// Saving and packaging require a valid plan.
pub struct WorldDocument {
    dir: PathBuf,
    state: State,
    source: Option<(PathBuf, Source)>,
    saved: Option<Manifest>,
}

impl WorldDocument {
    pub fn open(path: &Path) -> Result<Self> {
        let (path, manifest, source) = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            let bytes = read_limited(path, MAX_BUNDLE_BYTES as u64)?;
            let bundle = WorldBundle::open(&bytes).map_err(|e| e.to_string())?;
            (
                path.to_path_buf(),
                bundle.manifest().clone(),
                Source::Archive(bundle),
            )
        } else {
            let path = target(path)?;
            let bytes = read_limited(&path, MAX_FILE as u64)?;
            let manifest = Manifest::parse(&bytes).map_err(|e| e.to_string())?;
            (path, manifest, Source::Local(bytes))
        };
        let dir = directory(&path)?;
        let state = State::build(&dir, manifest.clone(), &Sheets::new(), source.archive())?;
        Ok(Self {
            dir,
            state,
            source: Some((path, source)),
            saved: Some(manifest),
        })
    }

    pub fn from_map(path: &Path) -> Result<Self> {
        let dir = directory(path)?;
        let first = Level {
            id: "Этаж1".into(),
            map: filename(path)?.into(),
        };
        let manifest = Manifest {
            version: 1,
            levels: vec![first],
            portals: vec![],
            route: None,
        };
        let state = State::build(&dir, manifest, &Sheets::new(), None)?;
        Ok(Self {
            dir,
            state,
            source: None,
            saved: None,
        })
    }

    pub fn manifest(&self) -> &Manifest {
        &self.state.manifest
    }

    pub fn sheet(&self, index: usize) -> Option<&Sheet> {
        let name = &self.manifest().levels.get(index)?.map;
        self.state.sheets.get(name).map(Arc::as_ref)
    }

    pub fn folder(&self) -> &Path {
        &self.dir
    }

    fn archive(&self) -> Option<&WorldBundle> {
        self.source.as_ref()?.1.archive()
    }

    /// This document uses embedded maps and saves to a new ZIP.
    pub fn is_bundle(&self) -> bool {
        self.archive().is_some()
    }

    pub fn path(&self) -> Option<&Path> {
        self.source.as_ref().map(|(p, _)| p.as_path())
    }

    pub fn changed(&self) -> bool {
        self.saved.as_ref() != Some(self.manifest())
    }

    pub fn plan(&self) -> std::result::Result<&Plan, &WorldError> {
        self.state.plan.as_ref()
    }

    pub fn summary(&self) -> String {
        match self.plan() {
            Ok(plan) => match plan.steps() {
                Some(steps) => format!("Шагов до цели  {steps}"),
                None => "Маршрут не задан".into(),
            },
            Err(WorldError::NoPath) => "Между точками нет прохода".into(),
            Err(WorldError::BlockedPortal(i)) => {
                format!("Переход {} выходит за карту или заблокирован", i + 1)
            }
            Err(error) => format!("Проверьте точки маршрута. {error}"),
        }
    }

    /// Check all references and build replacement grids before changing the current project.
    pub fn replace(&mut self, manifest: Manifest) -> Result<()> {
        self.state = State::build(&self.dir, manifest, &self.state.sheets, self.archive())?;
        Ok(())
    }

    pub fn add_map(&mut self, path: &Path, id: &str) -> Result<()> {
        if self.is_bundle() {
            return Err("Для добавления карт распакуйте ZIP и откройте world.yworld".into());
        }
        if directory(path)? != self.dir {
            return Err("Карты и проект должны лежать в одной папке".into());
        }
        let mut manifest = self.manifest().clone();
        manifest.levels.push(Level {
            id: id.into(),
            map: filename(path)?.into(),
        });
        self.replace(manifest)
    }

    /// Reload the inputs without discarding unsaved edits to the project.
    pub fn reload_maps(&mut self) -> Result<()> {
        if self.is_bundle() {
            return Err("Чтобы перечитать карты из ZIP, заново откройте комплект".into());
        }
        self.state = State::build(&self.dir, self.manifest().clone(), &Sheets::new(), None)?;
        Ok(())
    }

    pub fn rename_level(&mut self, index: usize, id: &str) -> Result<()> {
        let mut next = self.manifest().clone();
        let level = next.levels.get_mut(index).ok_or("Этаж не найден")?;
        let old = std::mem::replace(&mut level.id, id.into());
        let rename = |address: &mut Address| {
            if address.level == old {
                id.clone_into(&mut address.level);
            }
        };
        for link in &mut next.portals {
            rename(&mut link.from);
            rename(&mut link.to);
        }
        if let Some(route) = &mut next.route {
            rename(&mut route.start);
            rename(&mut route.goal);
        }
        self.replace(next)
    }

    /// Remove a reference together with its links, retaining every file on disk.
    pub fn remove_level(&mut self, index: usize) -> Result<()> {
        let mut next = self.manifest().clone();
        if next.levels.len() == 1 || index >= next.levels.len() {
            return Err("В проекте нужен хотя бы один этаж".into());
        }
        let id = next.levels.remove(index).id;
        next.portals
            .retain(|p| p.from.level != id && p.to.level != id);
        if next
            .route
            .as_ref()
            .is_some_and(|r| r.start.level == id || r.goal.level == id)
        {
            next.route = None;
        }
        self.replace(next)
    }
}
