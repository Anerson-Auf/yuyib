use crate::{
    Atlas, Output, PROFILE, Result, TILE,
    atlas::{MAX_PNG, valid_name},
    format,
    storage::{MAX_TMX, read_limited},
};
use serde::{
    Serialize,
    de::{self, DeserializeSeed, Error, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    io::{Cursor, Read},
    path::Path,
};
use zip::{CompressionMethod, ZipArchive, unstable::read::ZipIterable};

const MIB: u64 = 1024 * 1024;
const MAX_CONTENT: u64 = 104 * MIB;
const MAX_ARCHIVE: u64 = MAX_CONTENT + MIB;
const VIEW: &str = "views/preview.png";

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub format: &'static str,
    pub ready: bool,
    pub code: &'static str,
    pub message: String,
}

impl Inspection {
    fn reject(code: &'static str, why: impl Into<String>) -> Self {
        Self {
            format: PROFILE,
            ready: false,
            code,
            message: why.into(),
        }
    }
}

fn damaged(e: impl fmt::Display) -> String {
    format!("Не удалось прочитать ZIP. {e}")
}

/// Check a local pack without extracting files or resolving TMX sources on disk.
/// An unreadable archive is an error. Readable packages can fail the handoff checks.
pub fn inspect(path: &Path) -> Result<Inspection> {
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() > MAX_ARCHIVE) {
        return Ok(Inspection::reject("SIZE", "Размер ZIP превышает 105 МиБ"));
    }
    let bytes = read_limited(path, MAX_ARCHIVE)?;
    let source = Cursor::new(bytes.as_slice());
    // Bound the central-directory count before building a filename index.
    let count = ZipIterable::try_new(source.clone(), Default::default())
        .map_err(damaged)?
        .len();
    if count > 4 {
        return Ok(Inspection::reject(
            "COUNT",
            "В пакете больше четырёх записей",
        ));
    }
    let mut zip = ZipArchive::new(source).map_err(damaged)?;
    if zip.has_duplicate_names() {
        return Ok(Inspection::reject(
            "DUPLICATE",
            "В пакете повторяется имя файла",
        ));
    }
    if zip.offset() != 0 || zip.has_overlapping_entries().map_err(damaged)? {
        return Ok(Inspection::reject(
            "LAYOUT",
            "У записей ZIP обнаружено смещение или пересечение",
        ));
    }
    zip.validate_header_consistency().map_err(damaged)?;
    let mut total = 0u64;
    let mut atlas = None;
    for i in 0..zip.len() {
        let entry = zip.by_index_data(i).map_err(damaged)?;
        let name = std::str::from_utf8(entry.name_raw()).unwrap_or_default();
        if !entry.is_file()
            || entry.is_symlink()
            || entry.encrypted()
            || entry.compression() != CompressionMethod::Stored
            || entry.compressed_size() != entry.size()
        {
            return Ok(Inspection::reject(
                "ENTRY",
                "Нужны обычные файлы без ссылок, шифрования и сжатия, как в pack",
            ));
        }
        let limit = match name {
            "map.tmx" => MAX_TMX,
            "map.json" => 16 * MIB,
            VIEW => 72 * MIB,
            _ if valid_name(name).is_ok() && atlas.is_none() => {
                atlas = Some(name.to_string());
                MAX_PNG
            }
            _ => {
                return Ok(Inspection::reject(
                    "NAME",
                    "Лишний файл или недопустимое имя в ZIP",
                ));
            }
        };
        total = total.saturating_add(entry.size());
        if entry.size() > limit || total > MAX_CONTENT {
            return Ok(Inspection::reject(
                "SIZE",
                format!("Превышен предел размера при проверке {name}"),
            ));
        }
    }
    for name in ["map.tmx", "map.json", VIEW] {
        if zip.index_for_name_raw(name.as_bytes()).is_none() {
            return Ok(Inspection::reject(
                "MISSING",
                format!("В пакете нет {name}"),
            ));
        }
    }
    let Some(atlas_name) = atlas else {
        return Ok(Inspection::reject("MISSING", "В пакете нет PNG с плитками"));
    };
    let mut files = BTreeMap::new();
    for i in 0..zip.len() {
        let entry = zip.by_index(i).map_err(damaged)?;
        let name = String::from_utf8(entry.name_raw().into()).map_err(damaged)?;
        let size = entry.size();
        let mut data = Vec::with_capacity(size as usize);
        entry
            .take(size + 1)
            .read_to_end(&mut data)
            .map_err(damaged)?;
        if data.len() as u64 != size {
            return Err(damaged("Размер записи не совпал с заголовком"));
        }
        files.insert(name, data);
    }
    drop(bytes);
    let map = match format::decode_with(&files["map.tmx"], |source| {
        if source != atlas_name {
            return Err(format!("Имя PNG в TMX отличается от {atlas_name}"));
        }
        Atlas::from_png(source, &files[source])
    }) {
        Ok(map) => map,
        Err(e) => return Ok(Inspection::reject("MAP", e)),
    };
    let expected = match map.to_bytes(Output::Json) {
        Ok(json) => serde_json::from_slice::<Value>(&json).map_err(|e| e.to_string())?,
        Err(e) => return Ok(Inspection::reject("MAP", e)),
    };
    let mut json = serde_json::Deserializer::from_slice(&files["map.json"]);
    if let Err(e) = Expected(&expected)
        .deserialize(&mut json)
        .and_then(|_| json.end())
    {
        return Ok(Inspection::reject(
            "JSON",
            format!("map.json расходится с картой. {e}"),
        ));
    }
    let pixels = match Atlas::decode(&files[VIEW], map.width() * TILE, map.height() * TILE) {
        Ok(pixels) => pixels,
        Err(e) => return Ok(Inspection::reject("PREVIEW", format!("{VIEW}. {e}"))),
    };
    if let Some(i) = pixels
        .iter()
        .zip(map.preview_pixels())
        .position(|(a, b)| *a != b)
    {
        let x = i / 4 % (map.width() * TILE) as usize;
        let y = i / 4 / (map.width() * TILE) as usize;
        return Ok(Inspection::reject(
            "PREVIEW",
            format!("В {VIEW} отличается пиксель ({x}, {y})"),
        ));
    }
    Ok(Inspection {
        format: PROFILE,
        ready: true,
        code: "OK",
        message: format!(
            "Пакет можно передать. Карта {} × {}, {}, JSON и предпросмотр согласованы",
            map.width(),
            map.height(),
            atlas_name
        ),
    })
}

// Traverse only the expected map shape. A second key or a longer array cannot
// shadow a value or cause allocation proportional to an unexpected JSON tree.
struct Expected<'a>(&'a Value);
impl<'de> DeserializeSeed<'de> for Expected<'_> {
    type Value = ();
    fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> std::result::Result<(), D::Error> {
        d.deserialize_any(self)
    }
}
impl<'de> Visitor<'de> for Expected<'_> {
    type Value = ();
    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("ожидалось значение из карты")
    }
    fn visit_str<E: de::Error>(self, s: &str) -> std::result::Result<(), E> {
        (self.0.as_str() == Some(s))
            .then_some(())
            .ok_or_else(|| E::custom("другая строка"))
    }
    fn visit_u64<E: de::Error>(self, n: u64) -> std::result::Result<(), E> {
        (self.0.as_u64() == Some(n))
            .then_some(())
            .ok_or_else(|| E::custom("другое число"))
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<(), A::Error> {
        let values = self
            .0
            .as_array()
            .ok_or_else(|| A::Error::custom("лишний список"))?;
        for v in values {
            seq.next_element_seed(Expected(v))?
                .ok_or_else(|| A::Error::custom("короткий список"))?;
        }
        if seq.next_element::<de::IgnoredAny>()?.is_some() {
            return Err(A::Error::custom("лишняя запись"));
        }
        Ok(())
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<(), A::Error> {
        let object = self
            .0
            .as_object()
            .ok_or_else(|| A::Error::custom("лишний объект"))?;
        let mut seen = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            let value = object
                .get(&key)
                .ok_or_else(|| A::Error::custom("лишний ключ"))?;
            if !seen.insert(key) {
                return Err(A::Error::custom("повтор ключа"));
            }
            map.next_value_seed(Expected(value))?;
        }
        if seen.len() != object.len() {
            return Err(A::Error::custom("пропущен ключ"));
        }
        Ok(())
    }
}
