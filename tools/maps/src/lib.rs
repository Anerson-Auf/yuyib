//! Offline editing, interchange and validation for a bounded TMX profile.
mod assets;
mod atlas;
mod blockout;
mod checks;
mod compare;
mod exchange;
mod format;
mod inspect;
mod route;
mod schema;
mod storage;
pub mod world;

pub use assets::{AssetIssue, AssetReport, check_assets};
pub use atlas::{Atlas, encode_rgba, valid_name as validate_png_name};
pub use checks::{Issue, Severity};
pub use compare::{Changes, MarkerChange, TileChange};
pub use exchange::Output;
pub use inspect::{Inspection, inspect};
pub use route::{Route, RouteStatus};
pub use schema::PropertySchema;
pub use storage::{Document, is_link, read_limited, read_map, write_new};

use serde::Serialize;
use std::collections::BTreeMap;

pub const TILE: u32 = 32;
pub const MAX_MARKERS: usize = 256;
pub const MAX_FIELDS: usize = 32;
pub const LIMIT: u32 = 128;
pub const PROFILE: &str = "post07/1";
pub type Result<T> = std::result::Result<T, String>;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize)]
pub struct Cell {
    pub x: u32,
    pub y: u32,
}
impl Cell {
    pub fn new(x: u32, y: u32) -> Self {
        Self { x, y }
    }
    pub fn center(self) -> (u32, u32) {
        (self.x * TILE + TILE / 2, self.y * TILE + TILE / 2)
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Marker {
    pub id: u32,
    pub name: String,
    pub class: String,
    pub cell: Cell,
    pub fields: BTreeMap<String, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Map {
    width: u32,
    height: u32,
    floor: Vec<u8>,
    walls: Vec<u8>,
    markers: Vec<Marker>,
    next_marker: u32,
    atlas: Atlas,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Layer {
    Floor,
    Walls,
}

impl Map {
    pub fn new(width: u32, height: u32) -> Result<Self> {
        if !(3..=LIMIT).contains(&width) || !(3..=LIMIT).contains(&height) {
            return Err("Ширина и высота должны быть от 3 до 128 клеток".into());
        }
        let count = (width * height) as usize;
        Ok(Self {
            width,
            height,
            floor: vec![1; count],
            walls: vec![0; count],
            markers: Vec::new(),
            next_marker: 1,
            atlas: Atlas::builtin(),
        })
    }
    pub fn width(&self) -> u32 {
        self.width
    }
    pub fn height(&self) -> u32 {
        self.height
    }
    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }
    pub fn marker(&self, id: u32) -> Option<&Marker> {
        self.markers.iter().find(|m| m.id == id)
    }
    pub fn marker_at(&self, c: Cell) -> Option<&Marker> {
        self.markers.iter().find(|m| m.cell == c)
    }
    pub fn atlas(&self) -> &Atlas {
        &self.atlas
    }
    pub fn set_atlas(&mut self, atlas: Atlas) {
        self.atlas = atlas
    }
    pub fn contains(&self, c: Cell) -> bool {
        c.x < self.width && c.y < self.height
    }
    fn index(&self, c: Cell) -> usize {
        (c.y * self.width + c.x) as usize
    }
    pub fn cells(&self) -> impl Iterator<Item = Cell> + '_ {
        (0..self.height).flat_map(|y| (0..self.width).map(move |x| Cell { x, y }))
    }
    pub fn tile(&self, layer: Layer, cell: Cell) -> Option<u8> {
        self.contains(cell).then(|| match layer {
            Layer::Floor => self.floor[self.index(cell)],
            Layer::Walls => self.walls[self.index(cell)],
        })
    }
    pub fn paint(&mut self, layer: Layer, cell: Cell, filled: bool) -> bool {
        if !self.contains(cell) {
            return false;
        }
        let i = self.index(cell);
        let (target, gid) = match layer {
            Layer::Floor => (&mut self.floor[i], 1),
            Layer::Walls => (&mut self.walls[i], 2),
        };
        let before = *target;
        *target = if filled { gid } else { 0 };
        before != *target
    }
    pub fn add_marker(&mut self, cell: Cell) -> Result<u32> {
        if self.markers.len() >= MAX_MARKERS {
            return Err("Достигнут предел в 256 точек".into());
        }
        if !self.contains(cell) {
            return Err("Поставьте точку внутри карты".into());
        }
        let id = self.next_marker;
        if id == u32::MAX {
            return Err("Исчерпаны номера точек этой карты".into());
        }
        self.next_marker += 1;
        let mut index = id;
        let name = loop {
            let candidate = format!("mark_{index:02}");
            if !self.markers.iter().any(|m| m.name == candidate) {
                break candidate;
            }
            index = index.wrapping_add(1);
        };
        self.markers.push(Marker {
            id,
            name,
            class: "Marker".into(),
            cell,
            fields: BTreeMap::new(),
        });
        Ok(id)
    }
    pub fn remove_marker(&mut self, id: u32) -> bool {
        let old = self.markers.len();
        self.markers.retain(|m| m.id != id);
        old != self.markers.len()
    }
    /// Keep incoming references in sync only when the old name is unambiguous.
    pub fn update_marker(&mut self, marker: Marker) -> Result<()> {
        if !self.contains(marker.cell) {
            return Err("Точка вне карты".into());
        }
        if marker.fields.len() > MAX_FIELDS {
            return Err("Для точки доступно до 32 полей".into());
        }
        let old = self
            .marker(marker.id)
            .ok_or("Точка не найдена")?
            .name
            .clone();
        let rename = old != marker.name
            && !old.is_empty()
            && self.markers.iter().filter(|m| m.name == old).count() == 1;
        let id = marker.id;
        let new_name = marker.name.clone();
        *self.markers.iter_mut().find(|m| m.id == id).unwrap() = marker;
        if rename {
            for m in &mut self.markers {
                for (key, value) in &mut m.fields {
                    if key.starts_with("ref_") && *value == old {
                        value.clone_from(&new_name)
                    }
                }
            }
        }
        Ok(())
    }
    pub fn demo() -> Self {
        let mut map = Self::new(26, 18).unwrap();
        for y in 0..18 {
            for x in 0..26 {
                let outline = matches!(x, 0 | 25) || matches!(y, 0 | 17);
                let top = (y == 6 && !matches!(x, 4 | 5 | 12 | 13 | 20 | 21))
                    || (y < 6 && matches!(x, 8 | 17));
                let base = (y == 11 && !matches!(x, 3 | 4 | 13 | 14 | 21 | 22))
                    || (y > 11 && matches!(x, 7 | 18));
                let mid = matches!(x, 8 | 17) && matches!(y, 7 | 10);
                if outline || top || base || mid {
                    map.paint(Layer::Walls, Cell { x, y }, true);
                }
            }
        }
        for (x, y, name, class, label) in [
            (3, 3, "survey_a", "Survey", "Замер А"),
            (12, 3, "axis_n", "Axis", "Ось север"),
            (21, 3, "survey_b", "Survey", "Замер Б"),
            (8, 8, "axis_w", "Axis", "Ось запад"),
            (17, 8, "axis_e", "Axis", "Ось восток"),
            (3, 14, "origin", "Anchor", "Начало координат"),
            (12, 14, "axis_s", "Axis", "Ось юг"),
            (22, 14, "target", "Anchor", "Ориентир"),
        ] {
            let id = map.add_marker(Cell { x, y }).unwrap();
            let mut m = map.marker(id).unwrap().clone();
            m.name = name.into();
            m.class = class.into();
            m.fields.insert("label".into(), label.into());
            if name == "origin" {
                m.fields.insert("ref_target".into(), "target".into());
            }
            map.update_marker(m).unwrap();
        }
        map
    }
}
