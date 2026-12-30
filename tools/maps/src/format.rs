use crate::{Atlas, Cell, MAX_FIELDS, MAX_MARKERS, Map, Marker, Result, TILE};
use quick_xml::{
    Reader, XmlVersion,
    escape::escape as escape_xml,
    events::{BytesStart, Event},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
    path::Path,
};

type Fields = BTreeMap<String, String>;
fn attrs(tag: &BytesStart<'_>, allowed: &str) -> Result<Fields> {
    let mut fields = Fields::new();
    for a in tag.attributes() {
        let a = a.map_err(|e| e.to_string())?;
        let key = a.key.as_ref();
        if !allowed.split_ascii_whitespace().any(|k| k == key) {
            return Err(format!(
                "Неподдерживаемое поле {key} в элементе {}",
                tag.name().as_ref()
            ));
        }
        let value = a
            .normalized_value(XmlVersion::Explicit1_0)
            .map_err(|e| e.to_string())?;
        if value.len() > 2048 {
            return Err(format!("Слишком длинное значение {key}"));
        }
        fields.insert(key.into(), value.into_owned());
    }
    Ok(fields)
}

fn num(attr: &Fields, key: &str) -> Result<u32> {
    attr.get(key)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("Проверьте поле {key}"))
}
fn val<'a>(attr: &'a Fields, key: &str) -> &'a str {
    attr.get(key).map_or("", String::as_str)
}
fn coord(attr: &Fields, key: &str, id: u32) -> Result<u32> {
    let value = val(attr, key)
        .parse::<f64>()
        .map_err(|_| format!("Точка {id}. Проверьте {key}"))?;
    if !(0.0..4096.0).contains(&value) || value % 32.0 != 16.0 {
        return Err(format!(
            "Точка {id}. Координата {key} должна попадать в центр клетки, например 16, 48 или 80"
        ));
    }
    Ok((value as u32) / TILE)
}
fn require(ok: bool, message: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(message.to_string()) }
}

// Consume a closed, bounded TMX profile. No external XML resources or embedded code.
pub(crate) fn decode(bytes: &[u8], folder: &Path) -> Result<Map> {
    decode_with(bytes, |name| Atlas::local(folder, name))
}

pub(crate) fn decode_with(bytes: &[u8], fetch: impl Fn(&str) -> Result<Atlas>) -> Result<Map> {
    let mut xml = Reader::from_reader(bytes);
    xml.config_mut().expand_empty_elements = true;
    let mut map = None;
    let mut stack: Vec<String> = Vec::new();
    let mut csv = String::new();
    let mut roles = Vec::new();
    let mut datas = 0;
    let mut tiles = false;
    let mut image = None;
    let mut ids = BTreeSet::new();
    let mut point = false;
    let mut property_group = false;
    loop {
        let event = xml
            .read_event()
            .map_err(|e| format!("Ошибка XML у байта {}. {e}", xml.error_position()))?;
        match event {
            Event::Start(tag) => {
                let key = tag.name().as_ref().to_owned();
                let parent = stack.last().map(String::as_str).unwrap_or("");
                if parent.is_empty() && key == "map" && map.is_none() {
                    let a = attrs(
                        &tag,
                        "version tiledversion orientation renderorder width height tilewidth tileheight infinite nextlayerid nextobjectid",
                    )?;
                    require(
                        val(&a, "orientation") == "orthogonal"
                            && matches!(val(&a, "infinite"), "" | "0")
                            && matches!(val(&a, "renderorder"), "" | "right-down")
                            && num(&a, "tilewidth")? == 32
                            && num(&a, "tileheight")? == 32,
                        "Нужна конечная ортогональная карта с плиткой 32 × 32",
                    )?;
                    let mut created = Map::new(num(&a, "width")?, num(&a, "height")?)?;
                    if a.contains_key("nextobjectid") {
                        created.next_marker = num(&a, "nextobjectid")?.max(1);
                    }
                    map = Some(created);
                    stack.push(key);
                    continue;
                }
                let m = map.as_mut().ok_or("Документ должен начинаться с map")?;
                match (parent, key.as_str()) {
                    ("map", "tileset") => {
                        let a = attrs(
                            &tag,
                            "name firstgid tilewidth tileheight tilecount columns spacing margin",
                        )?;
                        require(
                            !tiles
                                && num(&a, "firstgid")? == 1
                                && num(&a, "tilewidth")? == 32
                                && num(&a, "tileheight")? == 32
                                && num(&a, "tilecount")? == 2
                                && num(&a, "columns")? == 2
                                && matches!(val(&a, "spacing"), "" | "0")
                                && matches!(val(&a, "margin"), "" | "0"),
                            "Нужен один встроенный набор из двух плиток 32 × 32 без полей и промежутков",
                        )?;
                        tiles = true;
                    }
                    ("tileset", "image") => {
                        let a = attrs(&tag, "source width height")?;
                        require(
                            image.is_none()
                                && matches!(val(&a, "width"), "" | "64")
                                && matches!(val(&a, "height"), "" | "32"),
                            "Требуется одно изображение 64 × 32",
                        )?;
                        image = Some(fetch(val(&a, "source"))?);
                    }
                    ("map", "layer") => {
                        let a = attrs(&tag, "id name width height")?;
                        let role = val(&a, "name");
                        require(
                            matches!((roles.len(), role), (0, "floor") | (1, "walls"))
                                && num(&a, "width")? == m.width
                                && num(&a, "height")? == m.height,
                            "Нужны слои floor и walls по порядку, размер каждого равен размеру карты",
                        )?;
                        roles.push(role.to_owned());
                    }
                    ("layer", "data") => {
                        let a = attrs(&tag, "encoding")?;
                        require(
                            val(&a, "encoding") == "csv" && datas + 1 == roles.len(),
                            "Нужен один блок CSV на слой, без сжатия",
                        )?;
                        csv.clear();
                        datas += 1;
                    }
                    ("map", "objectgroup") => {
                        let a = attrs(&tag, "id name")?;
                        require(
                            roles.len() == 2 && val(&a, "name") == "logic",
                            "После walls нужен один объектный слой logic",
                        )?;
                        roles.push("logic".into())
                    }
                    ("objectgroup", "object") => {
                        let a = attrs(&tag, "id name class type x y")?;
                        let id = num(&a, "id")?;
                        require(
                            m.markers.len() < MAX_MARKERS
                                && id > 0
                                && id < u32::MAX
                                && ids.insert(id),
                            "Проверьте количество точек и уникальность положительных ID",
                        )?;
                        let cell = Cell::new(coord(&a, "x", id)?, coord(&a, "y", id)?);
                        require(m.contains(cell), &format!("Точка {id} вне карты"))?;
                        require(
                            !a.contains_key("class") || !a.contains_key("type"),
                            "Укажите либо class, либо type",
                        )?;
                        let class = a
                            .get("class")
                            .or_else(|| a.get("type"))
                            .cloned()
                            .unwrap_or_default();
                        m.next_marker = m.next_marker.max(id + 1);
                        m.markers.push(Marker {
                            id,
                            cell,
                            class,
                            name: val(&a, "name").into(),
                            fields: BTreeMap::new(),
                        });
                        point = false;
                        property_group = false;
                    }
                    ("object", "point") => {
                        attrs(&tag, "")?;
                        require(!point, "У объекта допускается одна точка")?;
                        point = true;
                    }
                    ("object", "properties") => {
                        attrs(&tag, "")?;
                        require(!property_group, "У точки допускается одна группа свойств")?;
                        property_group = true;
                    }
                    ("properties", "property") => {
                        let a = attrs(&tag, "name value type")?;
                        let fields = &mut m.markers.last_mut().ok_or("Свойство без точки")?.fields;
                        require(
                            matches!(val(&a, "type"), "" | "string") && fields.len() < MAX_FIELDS,
                            "Требуется до 32 строковых полей на точку",
                        )?;
                        require(
                            fields
                                .insert(val(&a, "name").into(), val(&a, "value").into())
                                .is_none(),
                            "Повторяется имя свойства точки",
                        )?;
                    }
                    _ => return Err(format!("Элемент {key} не поддерживается внутри {parent}")),
                }
                stack.push(key);
            }
            Event::Text(text) => {
                let text = text.as_ref();
                if stack.last().is_some_and(|s| s == "data") {
                    csv.push_str(text)
                } else if stack.last().is_some_and(|s| s == "property") || !text.trim().is_empty() {
                    return Err("Положите текстовые свойства в атрибут value".into());
                }
            }
            Event::End(_) => {
                let closing = stack.pop().ok_or("Лишний закрывающий тег")?;
                match closing.as_str() {
                    "object" => require(point, "В слое logic разрешены только точки")?,
                    "layer" => require(datas == roles.len(), "Отсутствуют данные слоя")?,
                    "data" => {
                        let m = map.as_mut().ok_or("Нет карты")?;
                        let dst = if datas == 1 {
                            &mut m.floor
                        } else {
                            &mut m.walls
                        };
                        let mut iter = csv.split(',');
                        for (i, tile) in dst.iter_mut().enumerate() {
                            *tile = match iter.next().map(str::trim) {
                                Some("0") => 0,
                                Some("1") => 1,
                                Some("2") => 2,
                                _ => {
                                    return Err(format!(
                                        "Слой {}, клетка {}. Нужен номер плитки 0, 1 или 2",
                                        roles[datas - 1],
                                        i + 1
                                    ));
                                }
                            };
                        }
                        require(iter.next().is_none(), "В CSV больше клеток, чем на карте")?;
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            Event::Decl(decl) if map.is_none() => {
                if let Some(enc) = decl.encoding() {
                    require(
                        enc.map_err(|e| e.to_string())?
                            .eq_ignore_ascii_case("utf-8"),
                        "Сохраните TMX в UTF-8",
                    )?
                }
            }
            Event::Comment(_) => {}
            _ => return Err("Уберите специальные XML-конструкции из карты".into()),
        }
    }
    require(
        stack.is_empty() && roles.len() == 3 && tiles && datas == 2,
        "Проверьте структуру TMX, набор и слои floor, walls, logic",
    )?;
    let mut m = map.ok_or("Нет карты")?;
    m.atlas = image.ok_or("Нет локального атласа")?;
    Ok(m)
}

fn escape(s: &str) -> std::borrow::Cow<'_, str> {
    let escaped = escape_xml(s);
    if escaped.contains(['\n', '\r', '\t']) {
        escaped
            .replace('\n', "&#10;")
            .replace('\r', "&#13;")
            .replace('\t', "&#9;")
            .into()
    } else {
        escaped
    }
}

pub(crate) fn encode(map: &Map) -> String {
    let (w, h) = (map.width, map.height);
    let next = map.next_marker;
    let name = map.atlas.name();
    let mut xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<map version="1.10" orientation="orthogonal" renderorder="right-down" width="{w}" height="{h}" tilewidth="32" tileheight="32" infinite="0" nextlayerid="4" nextobjectid="{next}">
 <tileset firstgid="1" name="post07" tilewidth="32" tileheight="32" tilecount="2" columns="2">
  <image source="{name}" width="64" height="32"/>
 </tileset>
"#
    );
    for (id, role, tiles) in [(1, "floor", &map.floor), (2, "walls", &map.walls)] {
        writeln!(
            xml,
            r#" <layer id="{id}" name="{role}" width="{w}" height="{h}">"#
        )
        .unwrap();
        xml.push_str("  <data encoding=\"csv\">\n");
        for (i, tile) in tiles.iter().enumerate() {
            if i > 0 {
                xml.push(',');
                if i % w as usize == 0 {
                    xml.push('\n')
                }
            }
            xml.push((b'0' + tile) as char);
        }
        xml.push_str("\n</data>\n </layer>\n");
    }
    xml.push_str(" <objectgroup id=\"3\" name=\"logic\">\n");
    for m in &map.markers {
        let (x, y) = m.cell.center();
        writeln!(
            xml,
            r#"  <object id="{}" name="{}" type="{}" x="{x}" y="{y}">"#,
            m.id,
            escape(&m.name),
            escape(&m.class)
        )
        .unwrap();
        if !m.fields.is_empty() {
            xml.push_str("   <properties>\n");
            for (key, value) in &m.fields {
                writeln!(
                    xml,
                    r#"    <property name="{}" value="{}"/>"#,
                    escape(key),
                    escape(value)
                )
                .unwrap();
            }
            xml.push_str("   </properties>\n");
        }
        xml.push_str("   <point/>\n  </object>\n");
    }
    xml.push_str(" </objectgroup>\n</map>\n");
    xml
}
