//! TMX / TSX XML → shared [`RawMap`] / [`RawTileset`] front-end.

use roxmltree::{Document, Node};

use super::{
    RawLayer, RawMap, RawProperty, RawTile, TiledImportError, objects, objects::RawObject,
    strip_utf8_bom,
};
use crate::tileset::RawTileset;

/// True when `bytes` look like a Tiled XML document (after BOM strip).
#[must_use]
pub(crate) fn looks_like_xml(bytes: &[u8]) -> bool {
    let bytes = trim_ascii_start(strip_utf8_bom(bytes));
    bytes.starts_with(b"<?xml") || bytes.starts_with(b"<map") || bytes.starts_with(b"<tileset")
}

/// Parses a TMX map document into the shared raw map model.
pub(crate) fn parse_tmx_map(
    bytes: &[u8],
    limits: &super::TiledImportLimits,
) -> Result<RawMap, TiledImportError> {
    let document = parse_document(bytes)?;
    let root = document.root_element();
    if root.tag_name().name() != "map" {
        return Err(TiledImportError::Unsupported(
            "tmx root element must be map",
        ));
    }
    if attr_bool(root, "infinite").unwrap_or(false) {
        return Err(TiledImportError::Unsupported("infinite tmx maps"));
    }

    let mut tilesets = Vec::new();
    let width = require_u32(root, "width")?;
    let height = require_u32(root, "height")?;
    if width == 0 || height == 0 || width > limits.max_width || height > limits.max_height {
        return Err(TiledImportError::GridOutOfLimits {
            grid: [width, height],
            limit: [limits.max_width, limits.max_height],
        });
    }
    let area = usize::try_from(u64::from(width) * u64::from(height))
        .map_err(|_| TiledImportError::Unsupported("map area too large"))?;
    let mut budget = LayerBudget {
        area,
        cells: super::layers::MAX_CELLS,
        layers: super::layers::MAX_LAYERS,
    };
    for child in root.children().filter(Node::is_element) {
        if child.tag_name().name() == "tileset" {
            tilesets.push(parse_tileset_element(child, true)?);
        }
    }
    let layers = budget.parse_layers(root, 0)?;

    Ok(RawMap {
        map_type: Some("map".into()),
        orientation: attr_string(root, "orientation"),
        renderorder: attr_string(root, "renderorder"),
        infinite: Some(false),
        width,
        height,
        tilewidth: require_u32(root, "tilewidth")?,
        tileheight: require_u32(root, "tileheight")?,
        tilesets,
        layers,
    })
}

/// Parses a TSX (or embedded tileset body) XML document.
pub(crate) fn parse_tsx_tileset(bytes: &[u8]) -> Result<RawTileset, TiledImportError> {
    let document = parse_document(bytes)?;
    let root = document.root_element();
    if root.tag_name().name() != "tileset" {
        return Err(TiledImportError::Unsupported(
            "tsx root element must be tileset",
        ));
    }
    let mut tileset = parse_tileset_element(root, false)?;
    tileset.tileset_type = Some("tileset".into());
    Ok(tileset)
}

fn parse_document(bytes: &[u8]) -> Result<Document<'_>, TiledImportError> {
    let text = std::str::from_utf8(strip_utf8_bom(bytes))?;
    Document::parse(text).map_err(TiledImportError::Xml)
}

fn parse_tileset_element(
    node: Node<'_, '_>,
    allow_source: bool,
) -> Result<RawTileset, TiledImportError> {
    let source = attr_string(node, "source");
    if let Some(source) = source {
        if !allow_source {
            return Err(TiledImportError::Unsupported(
                "nested external tileset source is not supported",
            ));
        }
        return Ok(RawTileset {
            firstgid: Some(require_u32(node, "firstgid")?),
            name: attr_string(node, "name"),
            image: None,
            imagewidth: None,
            imageheight: None,
            tilewidth: None,
            tileheight: None,
            tilecount: None,
            columns: None,
            margin: None,
            spacing: None,
            source: Some(source),
            tiles: None,
            tileset_type: None,
        });
    }

    let mut image = None;
    let mut imagewidth = None;
    let mut imageheight = None;
    let mut tiles = Vec::new();
    for child in node.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "image" => {
                image = attr_string(child, "source");
                imagewidth = attr_u32(child, "width")?;
                imageheight = attr_u32(child, "height")?;
            }
            "tile" => tiles.push(parse_tile(child)?),
            "wangsets" | "terraintypes" | "grid" | "transformations" | "tileoffset" => {}
            _ => {}
        }
    }

    Ok(RawTileset {
        firstgid: attr_u32(node, "firstgid")?,
        name: attr_string(node, "name"),
        image,
        imagewidth,
        imageheight,
        tilewidth: attr_u32(node, "tilewidth")?,
        tileheight: attr_u32(node, "tileheight")?,
        tilecount: attr_u32(node, "tilecount")?,
        columns: attr_u32(node, "columns")?,
        margin: attr_u32(node, "margin")?,
        spacing: attr_u32(node, "spacing")?,
        source: None,
        tiles: (!tiles.is_empty()).then_some(tiles),
        tileset_type: None,
    })
}

fn parse_tile(node: Node<'_, '_>) -> Result<RawTile, TiledImportError> {
    let mut animation = None;
    for child in node.children().filter(Node::is_element) {
        if child.tag_name().name() == "animation" {
            let mut frames = Vec::new();
            for frame_node in child.children().filter(Node::is_element) {
                if frame_node.tag_name().name() != "frame" {
                    continue;
                }
                frames.push(super::RawTileAnimFrame {
                    tileid: require_u32(frame_node, "tileid")?,
                    duration: require_u32(frame_node, "duration")?,
                });
            }
            animation = Some(frames);
        }
    }
    Ok(RawTile {
        id: require_u32(node, "id")?,
        properties: parse_properties_child(node)?,
        animation,
    })
}

struct LayerBudget {
    area: usize,
    cells: usize,
    layers: usize,
}

fn visibility(node: Node<'_, '_>) -> Result<Option<bool>, TiledImportError> {
    node.attribute("visible")
        .map(|v| {
            parse_bool_text(v).ok_or(TiledImportError::Unsupported("invalid Tiled visibility"))
        })
        .transpose()
}

impl LayerBudget {
    fn parse_layers(
        &mut self,
        parent: Node<'_, '_>,
        depth: usize,
    ) -> Result<Vec<RawLayer>, TiledImportError> {
        if depth > super::layers::MAX_DEPTH {
            return Err(TiledImportError::Unsupported(
                "Tiled group depth exceeds 16",
            ));
        }
        let mut result = Vec::new();
        for node in parent.children().filter(Node::is_element) {
            let kind = match node.tag_name().name() {
                "layer" => "tilelayer",
                "group" => "group",
                "objectgroup" => "objectgroup",
                "imagelayer" => return Err(TiledImportError::Unsupported("tmx image layers")),
                "data" | "object" => {
                    return Err(TiledImportError::Unsupported(
                        "expected a layer around data or objects",
                    ));
                }
                _ => continue,
            };
            self.layers = self
                .layers
                .checked_sub(1)
                .ok_or(TiledImportError::Unsupported(
                    "Tiled layer count exceeds 1024",
                ))?;
            let mut layer = RawLayer {
                layer_type: kind.into(),
                class: attr_string(node, "class"),
                properties: if kind == "group" {
                    parse_properties_child(node)?
                } else {
                    None
                },
                name: attr_string(node, "name").unwrap_or_default(),
                width: attr_u32(node, "width")?,
                height: attr_u32(node, "height")?,
                visible: visibility(node)?,
                offsetx: attr_f32(node, "offsetx")?.unwrap_or_default(),
                offsety: attr_f32(node, "offsety")?.unwrap_or_default(),
                x: attr_i32(node, "x")?,
                y: attr_i32(node, "y")?,
                opacity: attr_f32(node, "opacity")?.unwrap_or(1.0),
                tintcolor: attr_string(node, "tintcolor"),
                mode: attr_string(node, "mode"),
                parallaxx: attr_f32(node, "parallaxx")?.unwrap_or(1.0),
                parallaxy: attr_f32(node, "parallaxy")?.unwrap_or(1.0),
                data: None,
                objects: None,
                layers: None,
            };
            match kind {
                "group" => layer.layers = Some(self.parse_layers(node, depth + 1)?),
                "objectgroup" => {
                    layer.objects = Some(
                        node.children()
                            .filter(|n| n.has_tag_name("object"))
                            .map(parse_object)
                            .collect::<Result<_, _>>()?,
                    )
                }
                _ => {
                    let data_node = node
                        .children()
                        .find(|child| child.is_element() && child.tag_name().name() == "data")
                        .ok_or(TiledImportError::Unsupported(
                            "tmx layer requires a data element",
                        ))?;
                    let limit = self.area.min(self.cells);
                    let data = parse_layer_data(data_node, limit)?;
                    self.cells =
                        self.cells
                            .checked_sub(data.len())
                            .ok_or(TiledImportError::Unsupported(
                                "Tiled map exceeds cell budget",
                            ))?;
                    layer.data = Some(data);
                }
            }
            result.push(layer);
        }
        Ok(result)
    }
}

fn attr_i32(node: Node<'_, '_>, key: &str) -> Result<i32, TiledImportError> {
    node.attribute(key)
        .unwrap_or("0")
        .parse()
        .map_err(|_| TiledImportError::Unsupported("invalid layer coordinate"))
}

fn parse_layer_data(node: Node<'_, '_>, limit: usize) -> Result<Vec<u32>, TiledImportError> {
    let encoding = attr_string(node, "encoding").unwrap_or_default();
    let compression = attr_string(node, "compression").unwrap_or_default();
    if encoding.is_empty() {
        if !compression.is_empty() {
            return Err(TiledImportError::Unsupported(
                "compressed tmx XML tile lists are not supported",
            ));
        }
        let mut data = Vec::new();
        for child in node.children().filter(Node::is_element) {
            if child.tag_name().name() != "tile" {
                continue;
            }
            data.push(attr_u32(child, "gid")?.unwrap_or(0));
        }
        return Ok(data);
    }
    if encoding == "csv" {
        if !compression.is_empty() {
            return Err(TiledImportError::Unsupported(
                "compressed tmx csv layer data is not supported",
            ));
        }
        return parse_csv_gids(node.text().unwrap_or(""));
    }
    if encoding == "base64" {
        return parse_base64_gids(node.text().unwrap_or(""), compression.as_str(), limit);
    }
    Err(TiledImportError::Unsupported(
        "only csv, base64, or XML tile tmx layer data is supported in this slice",
    ))
}

fn parse_csv_gids(text: &str) -> Result<Vec<u32>, TiledImportError> {
    let mut data = Vec::new();
    for part in text.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let gid = part
            .parse::<u32>()
            .map_err(|_| TiledImportError::Unsupported("invalid csv gid in tmx layer data"))?;
        data.push(gid);
    }
    Ok(data)
}

fn parse_base64_gids(
    text: &str,
    compression: &str,
    limit: usize,
) -> Result<Vec<u32>, TiledImportError> {
    use std::io::Read;

    let max_bytes = limit * 4;
    let trimmed: String = text.split_whitespace().collect();
    let decoded = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, trimmed)
        .map_err(|_| TiledImportError::Unsupported("invalid base64 tmx layer data"))?;
    let bytes = match compression {
        "" => decoded,
        "zlib" => {
            let decoder = flate2::read::ZlibDecoder::new(decoded.as_slice());
            let mut out = Vec::new();
            decoder
                .take(max_bytes as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| TiledImportError::Unsupported("invalid zlib tmx layer data"))?;
            out
        }
        "gzip" => {
            let decoder = flate2::read::GzDecoder::new(decoded.as_slice());
            let mut out = Vec::new();
            decoder
                .take(max_bytes as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| TiledImportError::Unsupported("invalid gzip tmx layer data"))?;
            out
        }
        "zstd" => {
            let decoder = ruzstd::decoding::StreamingDecoder::new(decoded.as_slice())
                .map_err(|_| TiledImportError::Unsupported("invalid zstd tmx layer header"))?;
            let mut out = Vec::new();
            decoder
                .take(max_bytes as u64 + 1)
                .read_to_end(&mut out)
                .map_err(|_| TiledImportError::Unsupported("invalid zstd tmx layer data"))?;
            out
        }
        _ => {
            return Err(TiledImportError::Unsupported(
                "only zlib/gzip/zstd tmx compression is supported in this slice",
            ));
        }
    };
    if bytes.len() > max_bytes {
        return Err(TiledImportError::Unsupported(
            "decoded tile data exceeds map area or cell budget",
        ));
    }
    if !bytes.len().is_multiple_of(4) {
        return Err(TiledImportError::Unsupported(
            "base64 tmx layer byte length must be a multiple of 4",
        ));
    }
    let mut data = Vec::with_capacity(bytes.len() / 4);
    for chunk in bytes.as_chunks::<4>().0 {
        data.push(u32::from_le_bytes(*chunk));
    }
    Ok(data)
}

fn parse_object(node: Node<'_, '_>) -> Result<RawObject, TiledImportError> {
    let mut point = false;
    let mut ellipse = false;
    let mut polygon = None;
    let mut polyline = None;
    let mut text = None;
    for child in node.children().filter(Node::is_element) {
        match child.tag_name().name() {
            "point" => point = true,
            "ellipse" => ellipse = true,
            "polygon" => {
                let points_text = attr_string(child, "points").unwrap_or_default();
                polygon = Some(objects::parse_tmx_points(&points_text)?);
            }
            "polyline" => polyline = Some(serde_json::Value::Bool(true)),
            "text" => text = Some(serde_json::Value::Bool(true)),
            "properties" => {}
            _ => {}
        }
    }
    Ok(RawObject {
        visible: visibility(node)?,
        rotation: attr_f32(node, "rotation")?.unwrap_or_default(),
        name: attr_string(node, "name").unwrap_or_default(),
        type_name: attr_string(node, "type").unwrap_or_default(),
        class: attr_string(node, "class").unwrap_or_default(),
        x: attr_f32(node, "x")?.unwrap_or(0.0),
        y: attr_f32(node, "y")?.unwrap_or(0.0),
        width: attr_f32(node, "width")?.unwrap_or(0.0),
        height: attr_f32(node, "height")?.unwrap_or(0.0),
        point,
        ellipse,
        polygon,
        polyline,
        gid: attr_u32(node, "gid")?,
        template: attr_string(node, "template"),
        text,
        properties: parse_properties_child(node)?,
    })
}

fn parse_properties_child(
    node: Node<'_, '_>,
) -> Result<Option<Vec<RawProperty>>, TiledImportError> {
    let Some(properties_node) = node
        .children()
        .find(|child| child.is_element() && child.tag_name().name() == "properties")
    else {
        return Ok(None);
    };
    let mut properties = Vec::new();
    for child in properties_node.children().filter(Node::is_element) {
        if child.tag_name().name() != "property" {
            continue;
        }
        properties.push(parse_property(child)?);
    }
    Ok(Some(properties))
}

fn parse_property(node: Node<'_, '_>) -> Result<RawProperty, TiledImportError> {
    let name = attr_string(node, "name").ok_or(TiledImportError::Unsupported(
        "tmx property name is required",
    ))?;
    let type_name = attr_string(node, "type").unwrap_or_else(|| "string".into());
    let raw_value = attr_string(node, "value").or_else(|| {
        node.text()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    });
    let value = match type_name.as_str() {
        "bool" => {
            let text = raw_value.as_deref().unwrap_or("false");
            serde_json::Value::Bool(parse_bool_text(text).unwrap_or(false))
        }
        "int" | "float" => {
            let text = raw_value.as_deref().ok_or(TiledImportError::Unsupported(
                "tmx numeric property requires value",
            ))?;
            let number: f64 = text
                .parse()
                .map_err(|_| TiledImportError::Unsupported("invalid tmx numeric property"))?;
            serde_json::Number::from_f64(number)
                .map(serde_json::Value::Number)
                .ok_or(TiledImportError::Unsupported(
                    "tmx numeric property must be finite",
                ))?
        }
        "string" | "" => serde_json::Value::String(raw_value.unwrap_or_default()),
        _ => {
            return Err(TiledImportError::Unsupported(
                "tmx property types support bool/string/int/float only",
            ));
        }
    };
    Ok(RawProperty { name, value })
}

fn attr_string(node: Node<'_, '_>, name: &str) -> Option<String> {
    node.attribute(name).map(str::to_owned)
}

fn attr_u32(node: Node<'_, '_>, name: &str) -> Result<Option<u32>, TiledImportError> {
    let Some(text) = node.attribute(name) else {
        return Ok(None);
    };
    text.parse::<u32>()
        .map(Some)
        .map_err(|_| TiledImportError::Unsupported("invalid tmx u32 attribute"))
}

fn require_u32(node: Node<'_, '_>, name: &str) -> Result<u32, TiledImportError> {
    attr_u32(node, name)?.ok_or(TiledImportError::Unsupported(
        "required tmx u32 attribute missing",
    ))
}

fn attr_f32(node: Node<'_, '_>, name: &str) -> Result<Option<f32>, TiledImportError> {
    let Some(text) = node.attribute(name) else {
        return Ok(None);
    };
    text.parse::<f32>()
        .map(Some)
        .map_err(|_| TiledImportError::Unsupported("invalid tmx f32 attribute"))
}

fn attr_bool(node: Node<'_, '_>, name: &str) -> Option<bool> {
    node.attribute(name).and_then(parse_bool_text)
}

fn parse_bool_text(text: &str) -> Option<bool> {
    match text {
        "1" | "true" | "True" => Some(true),
        "0" | "false" | "False" => Some(false),
        _ => None,
    }
}

fn trim_ascii_start(bytes: &[u8]) -> &[u8] {
    let mut index = 0;
    while index < bytes.len() && bytes[index].is_ascii_whitespace() {
        index += 1;
    }
    &bytes[index..]
}
