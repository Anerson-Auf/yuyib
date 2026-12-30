//! Explicit face order and grapheme selection for application-supplied fonts.

use std::{collections::HashMap, fmt, sync::Arc};

use cosmic_text::{
    Attrs, AttrsList, AttrsOwned, BufferLine, Family, FontSystem,
    fontdb::{Database, ID, Source, Weight},
    harfrust::UnicodeBuffer,
    skrifa::{
        FontRef,
        charmap::{Charmap, MappingIndex},
    },
};
use unicode_segmentation::UnicodeSegmentation;

use crate::{FontSource, TextError};

#[cfg(test)]
mod tests;
pub(super) mod wrapping;

/// Total face budget for one ordered set, including collection faces and duplicates.
pub const MAX_FONT_FACES: usize = 32;

// Borrow only from the current paragraph, never retain field text across edits.
const MAX_CLUSTER_CACHE: usize = 256;

/// One slot in the exact order used by [`crate::PositionedGlyph::font_index`].
#[derive(Clone, Debug)]
pub struct FontFace {
    /// Position of the file or byte payload supplied to [`FontSet::new`].
    pub source_index: usize,
    /// Face in that source. This is zero for a standalone font.
    pub face_index: u32,
    /// Original family name. It need not be unique.
    pub family: String,
    id: ID,
    attrs: AttrsOwned,
    mapping: MappingIndex,
}

impl FontFace {
    /// Face key for the matching [font system](FontSource::into_font_system).
    /// Only `source_index` and `face_index` describe a source outside that system.
    #[must_use]
    pub const fn font_key(&self) -> (ID, Weight) {
        (self.id, self.attrs.weight)
    }
}

struct SetData {
    database: Database,
    faces: Vec<FontFace>,
    byte_len: usize,
}

/// An immutable ordered font snapshot. Clone it for shaping and rasterization.
/// Two independently loaded sets are distinct, even if the family names match.
///
/// ```no_run
/// use yuyib_ui_text::{FontSet, FontSource, TextEngine, TextError, TextLimits};
///
/// fn load(primary: Vec<u8>, fallback: Vec<u8>) -> Result<TextEngine, TextError> {
///     let limits = TextLimits::default();
///     let files = [FontSource::bytes(primary), FontSource::bytes(fallback)];
///     let fonts = FontSet::new(files, limits.max_font_bytes)?;
///     TextEngine::from_source(FontSource::Set(fonts), limits)
/// }
/// ```
#[derive(Clone)]
pub struct FontSet(Arc<SetData>);

impl PartialEq for FontSet {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for FontSet {}

impl fmt::Debug for FontSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FontSet")
            .field("byte_len", &self.byte_len())
            .field("faces", &self.faces().len())
            .finish()
    }
}

impl FontSet {
    /// Read files once, in application order. Collections contribute every face
    /// in collection order. The first face covering a whole grapheme wins.
    ///
    /// # Errors
    /// Rejects empty or nested sets, unreadable sources, unusable faces, a zero
    /// byte budget, or more than `max_font_bytes` bytes or [`MAX_FONT_FACES`]
    /// faces in total. Both budgets are enforced before loading any font tables.
    pub fn new(
        sources: impl IntoIterator<Item = FontSource>,
        max_font_bytes: usize,
    ) -> Result<Self, TextError> {
        if max_font_bytes == 0 {
            return Err(TextError::InvalidLimit("max_font_bytes"));
        }
        let mut pending = Vec::new();
        let mut byte_len = 0;
        let mut face_count = 0_usize;
        for (source_index, source) in sources.into_iter().enumerate() {
            if face_count == MAX_FONT_FACES {
                return Err(TextError::FontFaceLimit {
                    actual: face_count + 1,
                    limit: MAX_FONT_FACES,
                });
            }
            let bytes = source
                .read_bounded(max_font_bytes - byte_len, source_index)
                .map_err(|error| match error {
                    TextError::FontTooLarge { actual, .. } => TextError::FontTooLarge {
                        actual: byte_len.saturating_add(actual),
                        limit: max_font_bytes,
                    },
                    other => other,
                })?;
            byte_len += bytes.len();
            // fontdb reserves space based on the TTC header. Check the count
            // before handing any collection to it, even a truncated one.
            let count = if bytes.starts_with(b"ttcf") {
                bytes
                    .get(8..12)
                    .and_then(|b| b.try_into().ok())
                    .map(u32::from_be_bytes)
                    .filter(|&n| n != 0)
                    .ok_or(TextError::InvalidFontFace {
                        source_index,
                        face_index: 0,
                    })?
            } else {
                1
            };
            face_count = face_count.saturating_add(count as usize);
            if face_count > MAX_FONT_FACES {
                return Err(TextError::FontFaceLimit {
                    actual: face_count,
                    limit: MAX_FONT_FACES,
                });
            }
            pending.push((bytes, count));
        }
        if pending.is_empty() {
            return Err(TextError::EmptyFontSet);
        }
        let mut set = SetData {
            database: Database::new(),
            faces: Vec::with_capacity(face_count),
            byte_len,
        };
        for (source_index, (bytes, count)) in pending.into_iter().enumerate() {
            set.load_source(source_index, bytes, count)?;
        }
        Ok(Self(Arc::new(set)))
    }

    /// Total byte length, counting each supplied source once.
    #[must_use]
    pub fn byte_len(&self) -> usize {
        self.0.byte_len
    }

    /// Resolve a global font index to the original source and collection face.
    #[must_use]
    pub fn faces(&self) -> &[FontFace] {
        &self.0.faces
    }

    pub(super) fn primary_attrs(&self) -> Attrs<'_> {
        self.faces()[0].attrs.as_attrs()
    }

    pub(super) fn select_faces(
        &self,
        lines: &mut [BufferLine],
        offsets: &[usize],
        system: &mut FontSystem,
    ) -> Result<(), TextError> {
        let maps: Vec<_> = self
            .faces()
            .iter()
            .map(|face| {
                let font = font_ref(
                    &self.0.database,
                    face.id,
                    face.source_index,
                    face.face_index,
                )?;
                Ok(face.mapping.charmap(&font))
            })
            .collect::<Result<_, TextError>>()?;
        for (index, line) in lines.iter_mut().enumerate() {
            let offset = *offsets
                .get(index)
                .ok_or(TextError::InvalidShapingLine(index))?;
            let mut attrs = None;
            let mut add_span = |index: usize, range| {
                if index != 0 {
                    attrs
                        .get_or_insert_with(|| AttrsList::new(&self.primary_attrs()))
                        .add_span(range, &self.faces()[index].attrs.as_attrs());
                }
            };
            let mut cache = HashMap::new();
            let mut active = 0;
            let mut start = 0;
            for (byte, cluster) in line.text().grapheme_indices(true) {
                let chosen = self
                    .choose(cluster, &maps, system, &mut cache)
                    .ok_or_else(|| TextError::MissingGlyph {
                        text_range: offset + byte..offset + byte + cluster.len(),
                        face_count: self.faces().len(),
                    })?;
                if chosen != active {
                    add_span(active, start..byte);
                    active = chosen;
                    start = byte;
                }
            }
            add_span(active, start..line.text().len());
            if let Some(attrs) = attrs {
                line.set_attrs_list(attrs);
            }
        }
        Ok(())
    }

    fn choose<'a>(
        &self,
        cluster: &'a str,
        maps: &[Charmap<'_>],
        system: &mut FontSystem,
        cache: &mut HashMap<&'a str, usize>,
    ) -> Option<usize> {
        let cluster = if cluster == "\t" { " " } else { cluster };
        let covers = |map: &Charmap<'_>| {
            cluster
                .chars()
                .all(|c| map.map(c).is_some_and(|id| id.to_u32() != 0))
        };
        if covers(&maps[0]) {
            return Some(0);
        }
        if let Some(&index) = cache.get(cluster) {
            return Some(index);
        }
        let found = maps.iter().enumerate().position(|(index, map)| {
            if index != 0 && covers(map) {
                return true;
            }
            // HarfRust may compose a base and accent into a glyph even when
            // the accent has no standalone mapping. It also handles joiners
            // and direction controls which need no visible glyph of their own.
            let face = &self.faces()[index];
            let Some(font) = system.get_font(face.id, face.attrs.weight) else {
                return false;
            };
            let mut buffer = UnicodeBuffer::new();
            buffer.push_str(cluster);
            buffer.guess_segment_properties();
            let shaped = font.shaper().shape(buffer, &[]);
            shaped.glyph_infos().iter().all(|glyph| glyph.glyph_id != 0)
        })?;
        if cache.len() < MAX_CLUSTER_CACHE {
            cache.insert(cluster, found);
        }
        Some(found)
    }
}

impl SetData {
    fn load_source(
        &mut self,
        source_index: usize,
        bytes: Vec<u8>,
        count: u32,
    ) -> Result<(), TextError> {
        let mut parsed = Database::new();
        let ids = parsed.load_font_source(Source::Binary(Arc::new(bytes)));
        for face_index in 0..count {
            let invalid = || TextError::InvalidFontFace {
                source_index,
                face_index,
            };
            // fontdb skips invalid faces. Do not silently renumber the rest.
            let face = ids
                .get(face_index as usize)
                .and_then(|&id| parsed.face(id))
                .filter(|face| face.index == face_index)
                .ok_or_else(invalid)?;
            let mapping = MappingIndex::new(&font_ref(&parsed, face.id, source_index, face_index)?);
            let (family, language) = face.families.first().ok_or_else(invalid)?;
            let index = self.faces.len();
            // A private family per face prevents a family/weight query from
            // picking a different source with the same advertised names.
            let alias = format!("yuyib-face-{index}");
            let attrs = Attrs::new()
                .family(Family::Name(&alias))
                .weight(face.weight)
                .style(face.style)
                .stretch(face.stretch)
                .metadata(index);
            let mut entry = face.clone();
            entry.id = ID::dummy();
            entry.families = vec![(alias.clone(), *language)];
            let id = self.database.push_face_info(entry);
            self.faces.push(FontFace {
                source_index,
                face_index,
                family: family.clone(),
                id,
                attrs: AttrsOwned::new(&attrs),
                mapping,
            });
        }
        Ok(())
    }
}

fn font_ref(
    database: &Database,
    id: ID,
    source_index: usize,
    face_index: u32,
) -> Result<FontRef<'_>, TextError> {
    let invalid = TextError::InvalidFontFace {
        source_index,
        face_index,
    };
    let Some(Source::Binary(data)) = database.face(id).map(|face| &face.source) else {
        return Err(invalid);
    };
    FontRef::from_index(data.as_ref().as_ref(), face_index).map_err(|_| invalid)
}

impl FontSource {
    /// Low-level bridge shared by [`crate::TextEngine`] and the glyph renderer.
    /// Each consumer has separate shaping caches. Cloning the database for a
    /// set shares the immutable bytes and preserves the exact face IDs.
    ///
    /// # Errors
    /// Returns the same file, byte budget and font errors as [`crate::TextEngine::from_source`].
    pub fn into_font_system(
        self,
        max_font_bytes: usize,
    ) -> Result<(FontSystem, Option<FontSet>), TextError> {
        if max_font_bytes == 0 {
            return Err(TextError::InvalidLimit("max_font_bytes"));
        }
        let (database, set) = match self {
            Self::Set(set) => {
                if set.byte_len() > max_font_bytes {
                    return Err(TextError::FontTooLarge {
                        actual: set.byte_len(),
                        limit: max_font_bytes,
                    });
                }
                (set.0.database.clone(), Some(set))
            }
            source => {
                let bytes = source.read_bounded(max_font_bytes, 0)?;
                let mut database = Database::new();
                database.load_font_data(bytes);
                if database.is_empty() {
                    return Err(TextError::InvalidFontData);
                }
                (database, None)
            }
        };
        let system = FontSystem::new_with_locale_and_db(String::from("ru-RU"), database);
        Ok((system, set))
    }
}
