//! Normalize group transforms before resolving tile IDs or object geometry.

use super::{RawLayer, TiledImportError, TiledImportLimits, validate_layer_name};
use TiledImportError::Unsupported;

pub(super) const MAX_DEPTH: usize = 16;
pub(super) const MAX_LAYERS: usize = 1024;
pub(super) const MAX_CELLS: usize = 16 * 1024 * 1024;

pub(super) fn flatten(
    layers: Vec<RawLayer>,
    limits: &TiledImportLimits,
) -> Result<Vec<RawLayer>, TiledImportError> {
    let mut out = Vec::new();
    let mut remaining = MAX_LAYERS;
    visit(layers, None, 0, limits, &mut remaining, &mut out)?;
    Ok(out)
}

fn visit(
    layers: Vec<RawLayer>,
    parent: Option<&RawLayer>,
    depth: usize,
    limits: &TiledImportLimits,
    remaining: &mut usize,
    out: &mut Vec<RawLayer>,
) -> Result<(), TiledImportError> {
    if depth > MAX_DEPTH {
        return Err(Unsupported("Tiled group depth exceeds 16"));
    }
    for mut layer in layers {
        *remaining = remaining
            .checked_sub(1)
            .ok_or(Unsupported("Tiled layer count exceeds 1024"))?;
        if !layer.name.is_empty() {
            validate_layer_name(&layer.name, limits)?;
        }
        if layer.opacity != 1.0
            || layer.tintcolor.is_some()
            || !matches!(layer.mode.as_deref(), None | Some("normal"))
        {
            return Err(Unsupported(
                "layer opacity, tint or blend mode cannot be represented",
            ));
        }
        if layer.x != 0 || layer.y != 0 {
            return Err(Unsupported("nonzero layer x/y require tile coordinates"));
        }
        if let Some(parent) = parent {
            layer.offsetx += parent.offsetx;
            layer.offsety += parent.offsety;
            layer.parallaxx *= parent.parallaxx;
            layer.parallaxy *= parent.parallaxy;
            if parent.visible == Some(false) {
                layer.visible = Some(false);
            }
        }
        if ![
            layer.offsetx as f32,
            layer.offsety as f32,
            layer.parallaxx,
            layer.parallaxy,
        ]
        .into_iter()
        .all(f32::is_finite)
        {
            return Err(Unsupported("layer offset and parallax must remain finite"));
        }
        if layer.chunks.is_some() && layer.layer_type != "tilelayer" {
            return Err(Unsupported("only tile layers may contain chunks"));
        }
        match layer.layer_type.as_str() {
            "group" => {
                if layer.class.as_ref().is_some_and(|c| !c.is_empty())
                    || layer.properties.as_ref().is_some_and(|p| !p.is_empty())
                {
                    return Err(Unsupported(
                        "group class and custom properties cannot be represented",
                    ));
                }
                if layer.data.is_some() || layer.objects.is_some() {
                    return Err(Unsupported(
                        "group cannot contain tile data or objects directly",
                    ));
                }
                let children = layer
                    .layers
                    .take()
                    .ok_or(Unsupported("group requires layers"))?;
                visit(children, Some(&layer), depth + 1, limits, remaining, out)?;
            }
            _ if layer.layers.is_some() => {
                return Err(Unsupported("only groups can contain layers"));
            }
            "tilelayer" if layer.objects.is_none() => out.push(layer),
            "objectgroup" if layer.data.is_none() => out.push(layer),
            _ => return Err(Unsupported("expected tilelayer, objectgroup or group")),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use crate::{ImportedTiledMap, TiledImportError, TiledMapImporter};
    use yuyib_assets::ImportSource;

    fn import(layers: &str) -> Result<ImportedTiledMap, TiledImportError> {
        let map = if layers.starts_with('<') {
            format!(
                r#"<map orientation="orthogonal" width="1" height="1" tilewidth="8" tileheight="8">
            <tileset firstgid="1" tilewidth="8" tileheight="8" tilecount="1" columns="1"><image source="a.png" width="8" height="8"/></tileset>
            {layers}</map>"#
            )
        } else {
            format!(
                r#"{{"type":"map","orientation":"orthogonal","width":1,"height":1,"tilewidth":8,"tileheight":8,
            "tilesets":[{{"firstgid":1,"tilewidth":8,"tileheight":8,"tilecount":1,"columns":1,"image":"a.png","imagewidth":8,"imageheight":8}}],
            "layers":[{layers}]}}"#
            )
        };
        Ok(TiledMapImporter::default()
            .import_map(ImportSource::new("room", map.as_bytes()))?
            .asset)
    }

    const TILE: &str = r#"{"type":"tilelayer","name":"base","data":[1]}"#;
    const XML: &str = r#"<layer name="base"><data><tile gid="1"/></data></layer>"#;

    #[test]
    fn nested_map_parity() {
        let json = import(r#"{"type":"tilelayer","name":"base","data":[1]},
          {"type":"group","offsetx":5.5,"parallaxx":0.5,"layers":[
            {"type":"group","offsety":-2,"parallaxx":0.5,"layers":[
              {"type":"tilelayer","name":"middle","offsetx":-1,"data":[2147483649]},
              {"type":"objectgroup","name":"zones","offsetx":2,"objects":[
                {"x":1,"y":4,"polygon":[{"x":0,"y":0},{"x":1,"y":0},{"x":0,"y":1}]},
                {"point":true,"visible":false}]}]},
            {"type":"group","visible":false,"layers":[
              {"type":"tilelayer","name":"skip","visible":true,"data":[1]},
              {"type":"objectgroup","name":"hidden","objects":[{"point":true}]}]}]},
          {"type":"tilelayer","name":"top","data":[0]},
          {"type":"group","layers":[{"type":"tilelayer","name":"collision","visible":false,"data":[1]}]}"#).unwrap();
        let xml = import(r#"<layer name="base"><data><tile gid="1"/></data></layer>
          <group offsetx="5.5" parallaxx="0.5">
            <group offsety="-2" parallaxx="0.5">
              <layer name="middle" offsetx="-1"><data encoding="csv">2147483649</data></layer>
              <objectgroup name="zones" offsetx="2">
                <object x="1" y="4"><polygon points="0,0 1,0 0,1"/></object>
                <object visible="0"><point/></object></objectgroup></group>
            <group visible="0"><layer name="skip" visible="1"><data encoding="csv">1</data></layer>
              <objectgroup name="hidden"><object><point/></object></objectgroup></group></group>
          <layer name="top"><data encoding="csv">0</data></layer>
          <group><layer name="collision" visible="0"><data encoding="csv">1</data></layer></group>"#).unwrap();
        assert_eq!(json, xml);
        let v = json.visual_layers();
        assert_eq!(
            v.iter().map(|l| l.name()).collect::<Vec<_>>(),
            ["base", "middle", "top"]
        );
        assert_eq!(v[1].offset_px(), [4.5, -2.0]);
        assert_eq!(v[1].parallax(), [0.25, 1.0]);
        assert_eq!(v[2].offset_px(), [0.0; 2]);
        assert_eq!(json.solid(), [true]);
        let o = json.object_layers();
        assert_eq!(o[0].visual_layers_before(), 2);
        assert_eq!(o[0].parallax(), [0.25, 1.0]);
        assert_eq!(o[0].objects()[0].position_px(), [8.5, 2.0]);
        assert!(o[0].objects()[0].visible());
        assert!(!o[0].objects()[1].visible());
        assert!(!o[1].visible());
        assert!(!o[1].objects()[0].visible());
        let mut textures = yuyib_assets::Assets::new();
        let texture = textures.insert(yuyib_2d::Texture::new(
            yuyib_2d::TextureSize::new(8, 8).unwrap(),
        ));
        let bound = json
            .bind_texture_with_world_tile_size(texture, [16.0, 32.0])
            .unwrap();
        assert_eq!(bound.tile_maps()[1].position, [9.0, -8.0]);
        assert_eq!(bound.tile_maps()[1].parallax_factor, [0.25, 1.0]);
        assert_eq!(bound.object_layers(), xml.object_layers());
    }

    #[test]
    fn bounds_groups_in_both_formats() {
        for depth in [16, 17, 100] {
            let json = format!(
                "{}{}{}",
                r#"{"type":"group","layers":["#.repeat(depth),
                TILE,
                "]}".repeat(depth)
            );
            let xml = format!(
                "{}{}{}",
                "<group>".repeat(depth),
                XML,
                "</group>".repeat(depth)
            );
            for map in [json, xml] {
                assert_eq!(import(&map).is_ok(), depth == 16);
            }
        }
        for map in [
            format!("{TILE}{}", r#",{"type":"group","layers":[]}"#.repeat(1024)),
            format!("{XML}{}", "<group/>".repeat(1024)),
        ] {
            assert!(
                import(&map)
                    .unwrap_err()
                    .to_string()
                    .contains("layer count")
            );
        }
    }

    #[test]
    fn hidden_layers_still_have_data_limits() {
        let json = format!(
            r#"{TILE},{{"type":"group","visible":false,"layers":[{{"type":"tilelayer","name":"extra","data":[1,1]}}]}}"#
        );
        assert!(matches!(
            import(&json),
            Err(TiledImportError::LayerDataCount { .. })
        ));

        use base64::Engine;
        let compressed = zstd::encode_all(&[0_u8; 65536][..], 1).unwrap();
        let data = base64::engine::general_purpose::STANDARD.encode(compressed);
        let xml = format!(
            r#"{XML}<group visible="0"><layer name="extra"><data encoding="base64" compression="zstd">{data}</data></layer></group>"#
        );
        assert!(
            import(&xml)
                .unwrap_err()
                .to_string()
                .contains("exceeds map area")
        );
    }

    #[test]
    fn rejects_unrepresentable_transforms() {
        for (json, xml, reason) in [
            (
                r#"{"type":"group","properties":[{"name":"tag","value":"a"}],"layers":[]}"#,
                r#"<group><properties><property name="tag" value="a"/></properties></group>"#,
                "custom properties",
            ),
            (
                r#"{"type":"group","opacity":0.5,"layers":[]}"#,
                r#"<group opacity="0.5"/>"#,
                "opacity",
            ),
            (
                r#"{"type":"group","offsetx":3e38,"layers":[{"type":"group","offsetx":3e38,"layers":[]}]}"#,
                r#"<group offsetx="3e38"><group offsetx="3e38"/></group>"#,
                "finite",
            ),
            (
                r#"{"type":"objectgroup","name":"a","offsety":3e38,"objects":[{"point":true,"y":3e38}]}"#,
                r#"<objectgroup name="a" offsety="3e38"><object y="3e38"><point/></object></objectgroup>"#,
                "overflow",
            ),
            (
                r#"{"type":"group","offsety":1,"layers":[{"type":"tilelayer","name":"collision","data":[1]}]}"#,
                r#"<group offsety="1"><layer name="collision"><data encoding="csv">1</data></layer></group>"#,
                "collision",
            ),
        ] {
            for map in [format!("{TILE},{json}"), format!("{XML}{xml}")] {
                assert!(import(&map).unwrap_err().to_string().contains(reason));
            }
        }
    }
}
