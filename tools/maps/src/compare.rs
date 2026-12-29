use crate::{Cell, Layer, Map, Marker, PROFILE};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Serialize)]
pub struct TileChange {
    pub layer: &'static str,
    pub cell: Cell,
    pub before: Option<u8>,
    pub after: Option<u8>,
}
#[derive(Debug, Serialize)]
pub struct MarkerChange<'a> {
    pub id: u32,
    pub before: Option<&'a Marker>,
    pub after: Option<&'a Marker>,
}
#[derive(Debug, Serialize)]
pub struct Changes<'a> {
    pub format: &'static str,
    pub dimensions: [[u32; 2]; 2],
    pub atlas: [&'a str; 2],
    pub image_changed: bool,
    pub tiles: Vec<TileChange>,
    pub markers: Vec<MarkerChange<'a>>,
    pub order_changed: bool,
}
impl Changes<'_> {
    pub fn is_empty(&self) -> bool {
        self.dimensions[0] == self.dimensions[1]
            && self.atlas[0] == self.atlas[1]
            && !self.image_changed
            && self.tiles.is_empty()
            && self.markers.is_empty()
            && !self.order_changed
    }
}
impl Map {
    pub fn compare<'a>(&'a self, other: &'a Self) -> Changes<'a> {
        let mut tiles = Vec::new();
        for y in 0..self.height.max(other.height) {
            for x in 0..self.width.max(other.width) {
                let cell = Cell::new(x, y);
                for (layer, name) in [(Layer::Floor, "floor"), (Layer::Walls, "walls")] {
                    let (before, after) = (self.tile(layer, cell), other.tile(layer, cell));
                    if before != after {
                        tiles.push(TileChange {
                            layer: name,
                            cell,
                            before,
                            after,
                        });
                    }
                }
            }
        }
        let mut ids: BTreeMap<u32, (Option<&Marker>, Option<&Marker>)> = BTreeMap::new();
        for point in &self.markers {
            ids.entry(point.id).or_default().0 = Some(point)
        }
        for point in &other.markers {
            ids.entry(point.id).or_default().1 = Some(point)
        }
        let order_changed = self
            .markers
            .iter()
            .filter(|m| ids[&m.id].1.is_some())
            .map(|m| m.id)
            .ne(other
                .markers
                .iter()
                .filter(|m| ids[&m.id].0.is_some())
                .map(|m| m.id));
        let markers = ids
            .into_iter()
            .filter(|(_, pair)| pair.0 != pair.1)
            .map(|(id, (before, after))| MarkerChange { id, before, after })
            .collect();
        Changes {
            format: PROFILE,
            dimensions: [[self.width, self.height], [other.width, other.height]],
            atlas: [self.atlas.name(), other.atlas.name()],
            image_changed: self.atlas.pixels() != other.atlas.pixels(),
            order_changed,
            tiles,
            markers,
        }
    }
}
