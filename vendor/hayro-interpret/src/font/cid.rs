use crate::font::blob::{CffFontBlob, OpenTypeFontBlob, Type1FontBlob};
use crate::font::generated::glyph_names;
use crate::font::standard_font::{StandardFont, select_standard_font};
use crate::font::{
    FallbackFontQuery, FontData, FontFlags, FontQuery, glyph_order, private_sign,
    read_to_unicode, stretch_glyph, strip_subset_prefix,
};
use crate::{CMapResolverFn, CacheKey, FontResolverFn};
use hayro_cmap::{BfString, CMap, CharacterCollection, CidFamily, WritingMode};
use hayro_syntax::object;
use hayro_syntax::object::Dict;
use hayro_syntax::object::Name;
use hayro_syntax::object::Stream;
use hayro_syntax::object::dict::keys::*;
use hayro_syntax::object::{Array, Object};
use kurbo::{BezPath, Rect, Shape, Vec2};
use skrifa::attribute::Style;
use skrifa::charmap::MapVariant;
use skrifa::raw::collections::int_set::Domain;
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

/// Kition PDF patch: the characters of an Adobe character collection by their CIDs, for the codes a
/// font's own `ToUnicode` map does not name. Read when the first of them comes.
struct CollectionCharacters {
    family: CidFamily,
    resolver: CMapResolverFn,
    map: OnceLock<Option<CMap>>,
}

impl CollectionCharacters {
    fn lookup(&self, cid: u32) -> Option<BfString> {
        let map = self.map.get_or_init(|| {
            let resolver = self.resolver.clone();
            CMap::parse((self.resolver)(self.family.ucs2_cmap()?)?, move |name| {
                (resolver)(name)
            })
        });
        // CID 0 is the glyph for what the font does not have, and no character.
        map.as_ref()
            .filter(|_| cid != 0)?
            .lookup_bf_string(cid)
    }
}

impl std::fmt::Debug for CollectionCharacters {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.family.fmt(f)
    }
}

/// Kition PDF patch: where the ids of a glyph of [`Substitute::others`] begin: the face's place and one,
/// above the 16 bits of the glyph's number in it.
const OTHER_FACE: u32 = 1 << 16;
/// Kition PDF patch: the id of the box drawn for a glyph no face here has, with its width in the lower
/// 16 bits; one of no width draws nothing.
const MISSING: u32 = 1 << 31;

/// Kition PDF patch: how a font that is not in the file is drawn beyond the one face that stands in for
/// it.
struct Substitute {
    resolver: FontResolverFn,
    query: FallbackFontQuery,
    /// The faces that draw what the first one lacks.
    others: RefCell<Vec<FontType>>,
    /// The glyph of each code drawn so far.
    glyphs: RefCell<HashMap<u32, GlyphId>>,
}

impl Substitute {
    /// The glyph of `character` in another face.
    fn glyph(&self, character: char, selector: Option<char>) -> Option<GlyphId> {
        let query = FontQuery::Character(character, self.query.clone());
        let (data, index) = (self.resolver)(&query)?;
        let same = |face: &FontType| {
            face.data()
                .is_some_and(|known| std::ptr::eq((*known).as_ref(), (*data).as_ref()))
        };
        let mut others = self.others.borrow_mut();
        let place = match others.iter().position(same) {
            Some(place) => place,
            None => {
                others.push(FontType::from_font_file(data.clone(), index)?);
                others.len() - 1
            }
        };
        let glyph = others.get(place)?.glyph_of(character, selector)?;
        let first = OTHER_FACE.checked_mul(u32::try_from(place).ok()? + 1)?;
        (glyph.to_u32() < OTHER_FACE && first < MISSING)
            .then(|| GlyphId::new(first + glyph.to_u32()))
    }
}

impl std::fmt::Debug for Substitute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.query.fmt(f)
    }
}

#[derive(Debug)]
pub(crate) struct Type0Font {
    font_type: FontType,
    horizontal: bool,
    cache_key: u128,
    dw: f32,
    dw2: (f32, f32),
    widths: HashMap<u32, f32>,
    encoding: CMap,
    to_unicode: Option<CMap>,
    widths2: HashMap<u32, [f32; 3]>,
    cid_to_gid_map: CidToGIdMap,
    // ISO 32000-1 9.7.4.2: a FontFile3 OpenType CIDFontType0 uses its CFF charset.
    use_opentype_cid_charset: bool,
    /// PostScript name from the PDF.
    postscript_name: Option<String>,
    /// Kition PDF patch: Symbol or `ZapfDingbats`, when it is one of them by its name.
    signs: Option<StandardFont>,
    /// Font flags from the font descriptor.
    font_flags: Option<FontFlags>,
    /// Whether this font is using a fallback (non-embedded) font.
    /// Kition PDF patch: and how the rest of it is drawn.
    fallback: Option<Substitute>,
    /// Whether the `to_unicode` map is a UCS2 `CMap` (CID-indexed) rather than
    /// a `ToUnicode` `CMap` (code-indexed).
    to_unicode_is_cid_indexed: bool,
    /// Kition PDF patch: whether the CIDs belong to an Adobe character collection (Japan1, GB1,
    /// CNS1, Korea1), whose glyph numbering no substitute other than a CID-keyed CFF font shares.
    adobe_collection: bool,
    /// Kition PDF patch: what the codes the `ToUnicode` map leaves out are.
    unnamed: Option<CollectionCharacters>,
}

impl Type0Font {
    pub(crate) fn new(
        dict: &Dict<'_>,
        font_resolver: &FontResolverFn,
        cmap_resolver: &CMapResolverFn,
    ) -> Option<Self> {
        let cmap = read_encoding(&dict.get::<Object<'_>>(ENCODING)?, cmap_resolver)?;

        let horizontal = cmap.metadata().writing_mode != Some(WritingMode::Vertical);

        let descendant_font = dict
            .get::<Array<'_>>(DESCENDANT_FONTS)?
            .iter::<Dict<'_>>()
            .next()?;
        let font_descriptor = descendant_font
            .get::<Dict<'_>>(FONT_DESC)
            .unwrap_or_default();

        let character_collection = cmap
            .metadata()
            .character_collection
            .clone()
            .filter(|cc| cc.family != CidFamily::AdobeIdentity)
            .or_else(|| read_cid_system_info(&descendant_font));

        let embedded = FontType::new(&font_descriptor);
        let use_opentype_cid_charset = embedded.as_ref().is_some_and(|(_, selected_file3_opentype)| {
            *selected_file3_opentype
                && descendant_font.get::<Name<'_>>(SUBTYPE).as_deref() == Some(CID_FONT_TYPE0)
        });
        let (font_type, fallback) = match embedded {
            Some((ft, _)) => (ft, None),
            None => {
                let mut described = FallbackFontQuery::new(dict);
                described.character_collection = character_collection.clone();
                let standard = select_standard_font(dict, &font_descriptor).map(|(font, _)| font);
                let query = if let Some(standard) = standard {
                    FontQuery::Standard(standard)
                } else {
                    warn!(
                        "unable to load CID font {} ({:?}), attempting fallback",
                        described.post_script_name.as_deref().unwrap_or("(no name)"),
                        dict.obj_id()
                    );

                    FontQuery::Fallback(described.clone())
                };

                let (data, index) = font_resolver(&query)?;
                let blob = FontType::from_font_file(data, index)?;
                // The descriptor is the descendant's, where `FallbackFontQuery::new` does not look.
                described.is_serif = standard.as_ref().is_some_and(StandardFont::is_serif)
                    || font_descriptor
                        .get::<u32>(FLAGS)
                        .is_some_and(|flags| flags & FontFlags::SERIF.bits() != 0);
                let substitute = Substitute {
                    resolver: font_resolver.clone(),
                    query: described,
                    others: RefCell::default(),
                    glyphs: RefCell::default(),
                };
                (blob, Some(substitute))
            }
        };

        let default_width = descendant_font.get::<f32>(DW).unwrap_or(1000.0);
        let dw2 = descendant_font
            .get::<[f32; 2]>(DW2)
            .map(|v| (v[0], v[1]))
            .unwrap_or((880.0, -1000.0));

        let widths = descendant_font
            .get::<Array<'_>>(W)
            .and_then(|a| read_widths(&a))
            .unwrap_or_default();
        let widths2 = descendant_font
            .get::<Array<'_>>(W2)
            .and_then(|a| read_widths2(&a))
            .unwrap_or_default();
        let cid_to_gid_map = CidToGIdMap::new(&descendant_font).unwrap_or_default();
        let cache_key = dict.cache_key();

        let mut to_unicode = read_to_unicode(dict, cmap_resolver);
        let mut to_unicode_is_cid_indexed = false;

        // If there is no ToUnicode map, try to get the UCS2 CMap.
        // Kition PDF patch: for a font in the file too, whose text could not be read. Its glyphs
        // still go by their CIDs: only a substitute's go by the character (`map_code`).
        if to_unicode.is_none()
            && let Some(cc) = character_collection.as_ref()
            && let Some(ucs2_name) = cc.family.ucs2_cmap()
            && let Some(data) = (cmap_resolver)(ucs2_name)
        {
            let resolver = cmap_resolver.clone();
            if let Some(ucs2_cmap) = CMap::parse(data, move |n| (resolver)(n)) {
                to_unicode = Some(ucs2_cmap);
                to_unicode_is_cid_indexed = true;
            }
        }

        let adobe_collection = character_collection
            .as_ref()
            .is_some_and(|cc| cc.family.ucs2_cmap().is_some());

        let unnamed = character_collection
            .as_ref()
            .filter(|cc| {
                to_unicode.is_some()
                    && !to_unicode_is_cid_indexed
                    && cc.family.ucs2_cmap().is_some()
            })
            .map(|cc| CollectionCharacters {
                family: cc.family.clone(),
                resolver: cmap_resolver.clone(),
                map: OnceLock::new(),
            });

        let postscript_name = dict
            .get::<Name<'_>>(BASE_FONT)
            .map(|n| strip_subset_prefix(n.as_str()).to_string());

        // Extract font flags from descriptor
        let font_flags = font_descriptor
            .get::<u32>(FLAGS)
            .and_then(FontFlags::from_bits);

        Some(Self {
            cache_key,
            horizontal,
            encoding: cmap,
            to_unicode,
            font_type,
            dw: default_width,
            dw2,
            widths,
            widths2,
            cid_to_gid_map,
            use_opentype_cid_charset,
            postscript_name,
            signs: select_standard_font(dict, &font_descriptor)
                .map(|(font, _)| font)
                .filter(StandardFont::has_signs),
            font_flags,
            fallback,
            to_unicode_is_cid_indexed,
            adobe_collection,
            unnamed,
        })
    }

    pub(crate) fn map_code(&self, code: u32) -> GlyphId {
        let Some(cid) = self.code_to_cid(code) else {
            return GlyphId::NOTDEF;
        };

        if let Some(substitute) = &self.fallback {
            if let Some(glyph) = substitute.glyphs.borrow().get(&code) {
                return *glyph;
            }
            let glyph = self.substitute_glyph(substitute, code, cid);
            substitute.glyphs.borrow_mut().insert(code, glyph);
            return glyph;
        }

        self.glyph_by_cid(cid)
    }

    /// Kition PDF patch: the glyph of a font that is not in the file, by the character it is.
    ///
    /// A substitute numbers its glyphs its own way, so the number of a glyph of the font it stands in for
    /// draws an unrelated letter there.
    fn substitute_glyph(&self, substitute: &Substitute, code: u32, cid: u32) -> GlyphId {
        // UCS2 maps are indexed by CIDs, while embededd `ToUnicode` maps are
        // indexed by character code.
        let to_unicode_key = if self.to_unicode_is_cid_indexed {
            cid
        } else {
            code
        };
        let sign = || {
            let FontType::Cff(font) = &self.font_type else {
                return None;
            };
            font.glyph_index_by_name(self.sign(code)?.1)
        };
        let character = match self.postscript_name.as_deref() {
            Some(name) if !self.adobe_collection && glyph_order::knows(name) => {
                self.named_character(to_unicode_key).or_else(|| {
                    let glyph = self.cid_to_gid_map.map(cid as u16);
                    Some((glyph_order::character(name, glyph.to_u32())?, None))
                })
            }
            _ => self
                .named_character(to_unicode_key)
                .or_else(|| self.code_character(to_unicode_key)),
        };

        if let Some((character, selector)) = character
            && let Some(glyph) = self
                .font_type
                .glyph_of(character, selector)
                .or_else(sign)
                .or_else(|| substitute.glyph(character, selector))
        {
            return glyph;
        }
        if self.adobe_collection {
            // The CIDs of an Adobe character collection are those of a CID-keyed font of it.
            return match &self.font_type {
                FontType::Cff(font) if font.is_cid() => self.glyph_by_cid(cid),
                _ => GlyphId::NOTDEF,
            };
        }
        let draws_nothing = cid == 0
            || character.is_some_and(|(c, _)| c.is_whitespace() || c.is_control() || is_unseen(c));
        let width = if draws_nothing {
            0.0
        } else {
            self.horizontal_width(cid)
        };
        GlyphId::new(MISSING | width.clamp(0.0, 65_535.0) as u32)
    }

    fn glyph_by_cid(&self, cid: u32) -> GlyphId {
        match &self.font_type {
            FontType::OpenType(t) => {
                if self.use_opentype_cid_charset
                    && let Some(glyph) = t.glyph_index_by_cid(cid as u16)
                {
                    return glyph;
                }
                self.cid_to_gid_map.map(cid as u16)
            }
            FontType::Cff(c) => {
                if c.is_cid() {
                    // Very confusing stuff going on here, see https://github.com/mozilla/pdf.js/pull/15563.
                    // The PDF spec makes it sounds like cid-to-gid map should only be used for TrueType fonts,
                    // but Acrobat also seems to support it for CFF fonts with some weird behavior.
                    if matches!(self.cid_to_gid_map, CidToGIdMap::Identity) {
                        c.glyph_index_by_cid(cid as u16).unwrap_or(GlyphId::NOTDEF)
                    } else {
                        GlyphId::new(self.cid_to_gid_map.inverse_map(GlyphId::new(cid)) as u32)
                    }
                } else {
                    self.cid_to_gid_map.map(cid as u16)
                }
            }
            // Maybe we need similar processing to CFF fonts? But since
            // Type1 fonts are invalid anyway, let's just ignore for now.
            FontType::Type1(_) => GlyphId::new(cid),
        }
    }

    /// The character of a code whose font has a map of CIDs (`Identity-H`) for its `ToUnicode` map,
    /// which names none: the code itself.
    fn code_character(&self, key: u32) -> Option<(char, Option<char>)> {
        let to_unicode = self.to_unicode.as_ref()?;
        let cid = (0..4).find_map(|len| to_unicode.lookup_cid_code(key, len))?;
        Some((char::from_u32(cid.to_u32())?, None))
    }

    /// The Unicode character of a character code (or CID), with its variation selector.
    fn named_character(&self, key: u32) -> Option<(char, Option<char>)> {
        self.to_unicode
            .as_ref()?
            .lookup_bf_string(key)
            // Kition PDF patch: a character the map leaves out is still one of the collection.
            .or_else(|| self.unnamed_character(key))
            .and_then(|bf| match bf {
                BfString::Char(c) => Some((c, None)),
                // Kition PDF patch: a character and a variation selector is that character in a
                // given form, as Adobe-Japan1 maps the JIS X 0208 forms of the kanji that
                // JIS X 0213:2004 redrew (噂 is U+5642 U+E0100). Of the other strings only the
                // Latin ligatures have a glyph.
                BfString::String(s) => {
                    if let Some((_, ligature)) = LIGATURES.iter().find(|(text, _)| **text == *s) {
                        return Some((*ligature, None));
                    }
                    let mut chars = s.chars();
                    let character = chars.next()?;
                    let selector = chars.next().filter(|c| is_variation_selector(*c))?;
                    chars.next().is_none().then_some((character, Some(selector)))
                }
            })
    }

    fn code_to_cid(&self, code: u32) -> Option<u32> {
        for byte_len in 1..=4_u8 {
            if let Some(cid) = self.encoding.lookup_cid_code(code, byte_len) {
                return Some(cid);
            }
        }

        None
    }

    pub(crate) fn outline_glyph(&self, glyph: GlyphId, code: u32) -> BezPath {
        let Some(substitute) = &self.fallback else {
            return self.font_type.outline_glyph(glyph);
        };
        let id = glyph.to_u32();
        if id >= MISSING {
            return missing_glyph(id - MISSING);
        }
        let others = substitute.others.borrow();
        let (face, glyph) = match (id / OTHER_FACE).checked_sub(1) {
            Some(place) => (others.get(place as usize), GlyphId::new(id % OTHER_FACE)),
            None => (Some(&self.font_type), glyph),
        };
        let Some(face) = face else {
            return BezPath::new();
        };
        let path = face.outline_glyph(glyph);

        if let FontType::OpenType(t) = face
            && let Some(cid) = self.code_to_cid(code)
            && let Some(actual_width) = t.glyph_metrics().advance_width(glyph)
            // Only use an expected width if there is an explicit /W array,
            // not the default width, as it leads to weird results from my testing.
            && let Some(expected_width) = self.widths.get(&cid).copied()
        {
            return stretch_glyph(path, expected_width, actual_width);
        }

        path
    }

    pub(crate) fn font_data(&self) -> Option<FontData> {
        self.font_type.data()
    }

    /// Get the PostScript name.
    pub(crate) fn postscript_name(&self) -> Option<&str> {
        self.postscript_name.as_deref()
    }

    /// Get the font weight (100-900, 400=normal, 700=bold).
    ///
    /// Returns `None` if weight cannot be determined (CFF fonts or invalid weight).
    pub(crate) fn weight(&self) -> Option<u32> {
        match &self.font_type {
            FontType::OpenType(t) => {
                let weight = t.font_ref().attributes().weight.value().round() as u32;
                if weight > 0 { Some(weight) } else { None }
            }
            FontType::Cff(_) | FontType::Type1(_) => None,
        }
    }

    /// Check if font is italic based on font flags or font attributes.
    pub(crate) fn is_italic(&self) -> bool {
        if let Some(flags) = &self.font_flags
            && flags.contains(FontFlags::ITALIC)
        {
            return true;
        }
        match &self.font_type {
            FontType::OpenType(t) => t.font_ref().attributes().style != Style::Normal,
            FontType::Cff(_) | FontType::Type1(_) => false,
        }
    }

    /// Check if font is serif based on font flags.
    pub(crate) fn is_serif(&self) -> bool {
        self.font_flags
            .as_ref()
            .is_some_and(|f| f.contains(FontFlags::SERIF))
    }

    /// Check if font is monospace based on font flags or font metrics.
    pub(crate) fn is_monospace(&self) -> bool {
        if let Some(flags) = &self.font_flags
            && flags.contains(FontFlags::FIXED_PITCH)
        {
            return true;
        }
        match &self.font_type {
            FontType::OpenType(t) => {
                t.font_ref()
                    .metrics(
                        skrifa::instance::Size::unscaled(),
                        skrifa::instance::LocationRef::default(),
                    )
                    .is_monospace
            }
            FontType::Cff(_) | FontType::Type1(_) => false,
        }
    }

    pub(crate) fn code_advance(&self, code: u32) -> Vec2 {
        let cid = self.code_to_cid(code).unwrap_or(0);
        if self.horizontal {
            Vec2::new(self.horizontal_width(cid) as f64, 0.0)
        } else if let Some([w, _, _]) = self.widths2.get(&cid) {
            Vec2::new(0.0, *w as f64)
        } else {
            Vec2::new(0.0, self.dw2.1 as f64)
        }
    }

    fn horizontal_width(&self, cid: u32) -> f32 {
        self.widths.get(&cid).copied().unwrap_or(self.dw)
    }

    pub(crate) fn is_horizontal(&self) -> bool {
        self.horizontal
    }

    pub(crate) fn read_code(&self, bytes: &[u8], offset: usize) -> (u32, usize) {
        let mut code = 0_u32;
        let remaining = bytes.len() - offset;

        for n in 0..4.min(remaining) {
            code = (code << 8) | bytes[offset + n] as u32;

            if self.encoding.lookup_cid_code(code, (n + 1) as u8).is_some() {
                return (code, n + 1);
            }
        }

        (0, 1)
    }

    pub(crate) fn origin_displacement(&self, code: u32) -> Vec2 {
        let cid = self.code_to_cid(code).unwrap_or(0);

        if self.is_horizontal() {
            Vec2::default()
        } else if let Some([_, v1, v2]) = self.widths2.get(&cid) {
            Vec2::new(-*v1 as f64, -*v2 as f64)
        } else {
            Vec2::new(-self.horizontal_width(cid) as f64 / 2.0, -self.dw2.0 as f64)
        }
    }

    /// Kition PDF patch: see [`crate::font::Glyph::sign`]. What a glyph of a composite font is, only
    /// its `ToUnicode` map says.
    pub(crate) fn sign(&self, code: u32) -> Option<(StandardFont, &str)> {
        private_sign(self.signs?, &self.char_code_to_unicode(code)?)
    }

    /// Kition PDF patch: the character of a code that the font's own `ToUnicode` map does not name.
    /// A map of CIDs (the predefined `Identity-H`) leaves none out: it gives each code itself.
    fn unnamed_character(&self, code: u32) -> Option<BfString> {
        let map = self.to_unicode.as_ref()?;
        if (0..4).any(|len| map.lookup_cid_code(code, len).is_some()) {
            return None;
        }
        self.unnamed.as_ref()?.lookup(self.code_to_cid(code)?)
    }

    pub(crate) fn char_code_to_unicode(&self, code: u32) -> Option<BfString> {
        if let Some(to_unicode) = &self.to_unicode {
            let key = if self.to_unicode_is_cid_indexed {
                // Kition PDF patch: CID 0 is the glyph for what the font does not have, and no
                // character (the maps name U+FFFD).
                self.code_to_cid(code).filter(|cid| *cid != 0)?
            } else {
                code
            };
            return to_unicode
                .lookup_bf_string(key)
                .or_else(|| self.unnamed_character(code));
        }

        None
    }
}

impl CacheKey for Type0Font {
    fn cache_key(&self) -> u128 {
        self.cache_key
    }
}

#[derive(Debug)]
enum FontType {
    /// An OpenType font.
    OpenType(OpenTypeFontBlob),
    /// A CFF font.
    Cff(CffFontBlob),
    /// A Type1 font. (Yes, there actually exist PDFs that embed a Type1 font in a
    /// CID font :))
    Type1(Type1FontBlob),
}

impl FontType {
    /// A font file that stands in for one the PDF does not hold.
    fn from_font_file(data: FontData, index: u32) -> Option<Self> {
        OpenTypeFontBlob::new(data.clone(), index)
            .map(Self::OpenType)
            .or_else(|| CffFontBlob::new(data).map(Self::Cff))
    }

    fn data(&self) -> Option<FontData> {
        match self {
            Self::OpenType(t) => Some(t.font_data()),
            Self::Cff(c) => Some(c.font_data()),
            Self::Type1(_) => None,
        }
    }

    fn outline_glyph(&self, glyph: GlyphId) -> BezPath {
        match self {
            Self::OpenType(t) => t.outline_glyph(glyph),
            Self::Cff(c) => c.outline_glyph(glyph),
            Self::Type1(t) => t.outline_glyph(glyph),
        }
    }

    /// The glyph the font has for a character.
    fn glyph_of(&self, character: char, selector: Option<char>) -> Option<GlyphId> {
        match self {
            Self::OpenType(t) => {
                let charmap = t.font_ref().charmap();
                // Kition PDF patch: the face's glyph for that form when its `cmap` has one, else its
                // glyph for the character, as when a form isn't supported (Unicode FAQ on
                // variation sequences).
                if let Some(selector) = selector
                    && let Some(MapVariant::Variant(glyph)) = charmap.map_variant(character, selector)
                {
                    return Some(glyph);
                }
                charmap.map(character)
            }
            // Map codepoint to glyph name via AFL, and then look it up.
            Self::Cff(c) => c.glyph_index_by_name(glyph_names::get_reverse(character)?),
            // We could in theory map to a glyph via AFL and then look up
            // the glyph index in the encoding, but since skrifa doesn't have
            // an API for that and this is only really necessary for fallback
            // fonts (which currently only supports OpenType and CFF as fallback),
            // so we don't support this for now.
            Self::Type1(_) => None,
        }
    }

    fn new(descriptor: &Dict<'_>) -> Option<(Self, bool)> {
        // PDF has a distinction between CIDFontType0 and CIDFontType 2, with
        // specific requirements what font type can appear where. However, some
        // PDFs use wrong metadata, so we simply bruteforce without even looking
        // at the metadata.

        // Preserve loader precedence, and record the entry actually selected rather than
        // merely testing whether FontFile3 also occurs in the descriptor.
        let (stream, selected_file3) = descriptor
            .get::<Stream<'_>>(FONT_FILE2)
            .map(|stream| (stream, false))
            .or_else(|| descriptor.get::<Stream<'_>>(FONT_FILE3).map(|stream| (stream, true)))
            // See PDFBOX-2599. Apparently, Acrobat accepts this as well.
            .or_else(|| descriptor.get::<Stream<'_>>(FONT_FILE).map(|stream| (stream, false)))?;
        let selected_file3_opentype = selected_file3
            && stream.dict().get::<Name<'_>>(SUBTYPE).as_deref() == Some(OPEN_TYPE);
        let data = Arc::new(stream.decoded().ok()?.into_owned());

        let parsed = if let Ok(_font_ref) = FontRef::from_index(data.as_ref(), 0) {
            // It's an OpenType font, either TrueType or CFF.
            Self::OpenType(OpenTypeFontBlob::new(data, 0)?)
        } else if let Some(cff) = CffFontBlob::new(data.clone()) {
            // It's a CFF font.
            Self::Cff(cff)
        } else if let Some(t1) = Type1FontBlob::new(data) {
            // It's a Type1 (PFB) font.
            Self::Type1(t1)
        } else {
            return None;
        };

        Some((parsed, selected_file3_opentype))
    }
}

#[derive(Debug, Default)]
enum CidToGIdMap {
    #[default]
    Identity,
    Mapped {
        forward: HashMap<u16, GlyphId>,
        inverse: HashMap<GlyphId, u16>,
    },
}

impl CidToGIdMap {
    fn new(dict: &Dict<'_>) -> Option<Self> {
        if let Some(name) = dict.get::<Name<'_>>(CID_TO_GID_MAP) {
            if name.deref() == IDENTITY {
                Some(Self::Identity)
            } else {
                None
            }
        } else if let Some(stream) = dict.get::<Stream<'_>>(CID_TO_GID_MAP) {
            let decoded = stream.decoded().ok()?;
            let mut forward = HashMap::new();
            let mut inverse = HashMap::new();

            for (cid, gid) in decoded.chunks_exact(2).enumerate() {
                let gid = GlyphId::new(u16::from_be_bytes([gid[0], gid[1]]) as u32);

                forward.insert(cid as u16, gid);
                inverse.insert(gid, cid as u16);
            }

            Some(Self::Mapped { forward, inverse })
        } else {
            None
        }
    }

    fn map(&self, code: u16) -> GlyphId {
        match self {
            Self::Identity => GlyphId::new(code as u32),
            Self::Mapped { forward, .. } => forward.get(&code).copied().unwrap_or(GlyphId::NOTDEF),
        }
    }

    fn inverse_map(&self, gid: GlyphId) -> u16 {
        match self {
            Self::Identity => gid.to_u32() as u16,
            Self::Mapped { inverse, .. } => {
                inverse.get(&gid).copied().unwrap_or(gid.to_u32() as u16)
            }
        }
    }
}

/// Kition PDF patch: the Latin ligatures a `ToUnicode` map writes as their letters.
const LIGATURES: &[(&str, char)] = &[
    ("ff", '\u{FB00}'),
    ("fi", '\u{FB01}'),
    ("fl", '\u{FB02}'),
    ("ffi", '\u{FB03}'),
    ("ffl", '\u{FB04}'),
];

/// Kition PDF patch: whether a character shows nothing by itself: a mark of direction or of joining, a
/// soft hyphen, a byte order mark.
fn is_unseen(c: char) -> bool {
    matches!(c, '\u{AD}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{206F}' | '\u{FEFF}')
        || is_variation_selector(c)
}

/// Kition PDF patch: the box for a glyph no face here has, as wide as the glyph is.
fn missing_glyph(width: u32) -> BezPath {
    if width == 0 {
        return BezPath::new();
    }
    let width = f64::from(width);
    let line = (width / 8.0).min(50.0);
    let outer = Rect::new(line, 0.0, width - line, 700.0);
    let mut path = outer.to_path(0.1);
    if outer.width() > 2.0 * line {
        // The other way round, so that the inside is left out.
        path.extend(outer.inset(-line).to_path(0.1).reverse_subpaths());
    }
    path
}

/// Kition PDF patch: Variation Selectors (U+FE00–U+FE0F) and their supplement (U+E0100–U+E01EF).
fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{FE00}'..='\u{FE0F}' | '\u{E0100}'..='\u{E01EF}')
}

/// Kition PDF patch: the largest CID (ISO 32000-2 §9.7.2; CIDs are at most two bytes).
const MAX_CID: u32 = 65_535;

fn read_widths(arr: &Array<'_>) -> Option<HashMap<u32, f32>> {
    let mut map = HashMap::new();
    let mut iter = arr.flex_iter();

    loop {
        if let Some((mut first, range)) = iter.next::<(u32, Array<'_>)>() {
            for width in range.iter::<f32>() {
                if first > MAX_CID {
                    break;
                }
                map.insert(first, width);
                first = first.checked_add(1)?;
            }
        } else if let Some((first, second, width)) = iter.next::<(u32, u32, f32)>() {
            // Kition PDF patch: CIDs stop at 65535. A corrupt range such as
            // `0 4294967295 500` inserted billions of entries (found by fuzzing).
            for i in first..=second.min(MAX_CID) {
                map.insert(i, width);
            }
        } else {
            break;
        }
    }

    Some(map)
}

fn read_widths2(arr: &Array<'_>) -> Option<HashMap<u32, [f32; 3]>> {
    let mut map = HashMap::new();
    let mut iter = arr.flex_iter();

    loop {
        if let Some((mut first, range)) = iter.next::<(u32, Array<'_>)>() {
            let mut iter = range.iter::<f32>();

            while let Some(w) = iter.next() {
                let v1 = iter.next()?;
                let v2 = iter.next()?;
                map.insert(first, [w, v1, v2]);
                first = first.checked_add(1)?;
            }
        } else if let Some((first, second, w, v1, v2)) = iter.next::<(u32, u32, f32, f32, f32)>() {
            // Kition PDF patch: as in `read_widths`.
            for i in first..=second.min(MAX_CID) {
                map.insert(i, [w, v1, v2]);
            }
        } else {
            break;
        }
    }

    Some(map)
}

fn read_cid_system_info(descendant_font: &Dict<'_>) -> Option<CharacterCollection> {
    let info = descendant_font.get::<Dict<'_>>(CIDSYSTEMINFO)?;
    let registry = info.get::<object::String<'_>>(REGISTRY)?;
    let ordering = info.get::<object::String<'_>>(ORDERING)?;
    let supplement = info.get::<i32>(SUPPLEMENT).unwrap_or(0);
    let family = CidFamily::from_registry_ordering(registry.deref(), ordering.deref());

    Some(CharacterCollection { family, supplement })
}

fn read_encoding(object: &Object<'_>, cmap_resolver: &CMapResolverFn) -> Option<CMap> {
    // TODO: Support fetching CMaps referenced via `usecmap` in the PDF.
    match object {
        Object::Name(n) => {
            let cmap_type = hayro_cmap::CMapName::from_bytes(n.deref());
            match cmap_type {
                hayro_cmap::CMapName::IdentityH => Some(CMap::identity_h()),
                hayro_cmap::CMapName::IdentityV => Some(CMap::identity_v()),
                _ => {
                    let data = (cmap_resolver)(cmap_type)?;
                    let resolver = cmap_resolver.clone();
                    CMap::parse(data, move |n| (resolver)(n))
                }
            }
        }
        Object::Stream(s) => {
            let decoded = s.decoded().ok()?;
            let resolver = cmap_resolver.clone();
            CMap::parse(&decoded, move |n| (resolver)(n))
        }
        _ => None,
    }
}
