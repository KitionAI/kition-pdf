//! The faces text written into PDFs can be drawn from: the kit's own, files its host brings
//! ([`crate::package`], Kition platform E9c), the faces added at run time ([`add_document_font`]),
//! and the faces the host lends out of the fonts installed where it runs ([`lent_fonts`], E9b),
//! which draw only text that names their family.
//! Text drawn from a face is written as Type 3 glyphs from its outlines, so the page carries every
//! shape it shows and no font file, whatever the font's licence says of embedding.

use std::sync::RwLock;

use kition_fontbook::Fontbook;
use skrifa::instance::{Location, LocationRef, Size};
use skrifa::string::StringId;
use skrifa::{FontRef, MetadataProvider};

use crate::script::bounded_outline_at;
use crate::{GlyphError, GlyphOutline, KitionFont, kition_faces, package, win_ansi_encodable};

/// The faces added at run time, in the order added. Each lives as long as the process.
static ADDED: RwLock<Vec<&'static KitionFont>> = RwLock::new(Vec::new());

/// The kit's Chinese face, which may be still to come, then those added at run time.
pub(crate) fn at_run_time() -> Vec<&'static KitionFont> {
    package::chinese().into_iter().chain(ADDED.read().unwrap_or_else(std::sync::PoisonError::into_inner).iter().copied()).collect()
}

static LENT: Fontbook = Fontbook::new();

/// The fonts the host lends (engine contract E9b): the faces it lent, and the families it can lend.
pub fn lent_fonts() -> &'static Fontbook {
    &LENT
}

/// How far a face without a bold one of its family is drawn twice, for bold: in em.
const EMBOLDEN: f64 = 0.03;
/// How far a face without an italic one of its family leans, for italic: right per unit up.
const SLANT: f64 = 0.2;

/// A face to draw with, and how: the weight to set a variable face at (`None`: its default), and
/// the bold and the italic a lent family has no face of.
#[derive(Clone, Copy)]
pub struct DocumentFace {
    pub family: &'static str,
    style: &'static str,
    bytes: &'static [u8],
    /// The face's index in `bytes`: 0 unless it is a collection.
    index: u32,
    pub weight: Option<f32>,
    embolden: bool,
    slant: bool,
}

impl std::fmt::Debug for DocumentFace {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DocumentFace").field("family", &self.family).field("style", &self.style).field("weight", &self.weight).finish()
    }
}

impl PartialEq for DocumentFace {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.bytes, other.bytes)
            && (self.index, self.embolden, self.slant) == (other.index, other.embolden, other.slant)
            && self.weight.map(f32::to_bits) == other.weight.map(f32::to_bits)
    }
}

impl DocumentFace {
    /// A face of the kit or one added, as it is but for its weight.
    fn shipped(face: &'static KitionFont, weight: Option<f32>) -> Self {
        Self { family: face.family, style: face.style, bytes: face.bytes, index: 0, weight, embolden: false, slant: false }
    }

    /// Whether `face`, whose file is here, has a glyph for `c`.
    fn shipped_covers(face: &'static KitionFont, c: char) -> bool {
        Self::shipped(face, None).covers(c)
    }

    /// The lent face for the family `name` (in any of its names) in that style.
    fn lent(name: &str, bold: bool, italic: bool) -> Option<Self> {
        let found = LENT.find(name, if bold { 700 } else { 400 }, italic)?;
        Some(Self {
            family: found.face.family(),
            style: found.face.style(),
            bytes: found.face.data(),
            index: found.face.index(),
            weight: found.weight.map(f32::from),
            embolden: found.embolden,
            slant: found.slant,
        })
    }

    fn font(&self) -> Option<FontRef<'static>> {
        FontRef::from_index(self.bytes, self.index).ok()
    }

    /// Whether the face has a glyph for `c`.
    pub fn covers(&self, c: char) -> bool {
        self.font().is_some_and(|font| font.charmap().map(c).is_some())
    }

    fn location(&self, font: &FontRef<'_>) -> Location {
        match self.weight {
            Some(weight) => font.axes().location([("wght", weight)]),
            None => Location::default(),
        }
    }

    /// The advance of `c` in em, if the face has it.
    pub fn advance(&self, c: char) -> Option<f64> {
        let font = self.font()?;
        let gid = font.charmap().map(c)?;
        let location = self.location(&font);
        let upem = f64::from(font.metrics(Size::unscaled(), LocationRef::from(&location)).units_per_em.max(1));
        let advance = font.glyph_metrics(Size::unscaled(), LocationRef::from(&location)).advance_width(gid)?;
        Some(f64::from(advance) / upem).filter(|w| w.is_finite() && *w >= 0.0)
    }

    /// The outline of `c` in em (y up), with its advance: leaning for an italic and drawn twice
    /// for a bold its family has no face of.
    pub fn glyph(&self, c: char) -> Result<GlyphOutline, GlyphError> {
        let font = self.font().ok_or(GlyphError::Missing)?;
        let gid = font.charmap().map(c).ok_or(GlyphError::Missing)?;
        let width = self.advance(c).ok_or(GlyphError::Missing)?;
        let location = self.location(&font);
        let mut outline = bounded_outline_at(&font, gid, width, LocationRef::from(&location))?;
        if outline.contours.is_empty() {
            return Ok(outline);
        }
        if self.slant {
            for point in outline.contours.iter_mut().flatten() {
                point[0] += point[1] * SLANT;
            }
        }
        if self.embolden {
            // The glyph and itself a little to the right, filled as one shape.
            let shifted: Vec<Vec<[f64; 2]>> =
                outline.contours.iter().map(|contour| contour.iter().map(|p| [p[0] + EMBOLDEN, p[1]]).collect()).collect();
            outline.contours.extend(shifted);
        }
        if self.slant || self.embolden {
            let x = || outline.contours.iter().flatten().map(|p| p[0]);
            (outline.bbox[0], outline.bbox[2]) = (x().fold(f64::INFINITY, f64::min), x().fold(f64::NEG_INFINITY, f64::max));
        }
        Ok(outline)
    }

    /// A PostScript-style name for the face: its family and style without spaces.
    pub fn font_name(&self) -> String {
        let style = match self.weight {
            Some(weight) if weight >= 600.0 => "Bold",
            _ => self.style,
        };
        format!("{}-{}", self.family, style).replace(' ', "")
    }
}

/// Every document face: the kit's, each perhaps still to come, then the added ones.
pub fn document_fonts() -> Vec<&'static KitionFont> {
    kition_faces().into_iter().chain(at_run_time()).collect()
}

fn names(font: &FontRef<'_>) -> (String, String) {
    let name = |ids: &[StringId]| ids.iter().find_map(|id| font.localized_strings(*id).english_or_first().map(|s| s.to_string()));
    let family = name(&[StringId::TYPOGRAPHIC_FAMILY_NAME, StringId::FAMILY_NAME]).unwrap_or_default();
    let style = name(&[StringId::TYPOGRAPHIC_SUBFAMILY_NAME, StringId::SUBFAMILY_NAME]).unwrap_or_else(|| "Regular".into());
    (family, style)
}

/// The scripts (ISO 15924) a face covers, from one telling character of each.
fn scripts(font: &FontRef<'_>) -> Vec<&'static str> {
    let has = |c: char| font.charmap().map(c).is_some();
    let mut out = Vec::new();
    for (script, probe) in
        [("Latn", 'A'), ("Cyrl", 'Ж'), ("Grek", 'Ω'), ("Arab", 'ب'), ("Hans", '们'), ("Hant", '們'), ("Jpan", 'あ'), ("Kore", '한')]
    {
        if has(probe) {
            out.push(script);
        }
    }
    out
}

/// Adds a font file (TrueType or OpenType) as a document face; answers how many faces it added:
/// 0 for bytes that are no font, one without a family name, or a face already there (by family and
/// style).
pub fn add_document_font(bytes: Vec<u8>) -> usize {
    let (family, style, scripts) = {
        let Ok(font) = FontRef::new(&bytes) else { return 0 };
        let (family, style) = names(&font);
        (family, style, scripts(&font))
    };
    if family.is_empty() {
        return 0;
    }
    let mut added = ADDED.write().unwrap_or_else(std::sync::PoisonError::into_inner);
    let known = |f: &KitionFont| f.family.eq_ignore_ascii_case(&family) && f.style.eq_ignore_ascii_case(&style);
    if kition_faces().into_iter().any(known) || added.iter().any(|f| known(f)) {
        return 0;
    }
    let face = KitionFont {
        family: Box::leak(family.into_boxed_str()),
        style: Box::leak(style.into_boxed_str()),
        scripts: Box::leak(scripts.into_boxed_slice()),
        bytes: Box::leak(bytes.into_boxed_slice()),
    };
    added.push(Box::leak(Box::new(face)));
    1
}

fn is_variable(face: &KitionFont) -> bool {
    FontRef::new(face.bytes).is_ok_and(|font| font.axes().iter().any(|axis| axis.tag() == skrifa::Tag::new(b"wght")))
}

/// The document face of `family` (case ignored) for the style: one the host lent under any of the
/// family's names, else the face of that style, else a variable face set at weight 700 for bold,
/// else the family's regular face. `None` when no document face has the family.
pub fn document_font(family: &str, bold: bool, italic: bool) -> Option<DocumentFace> {
    DocumentFace::lent(family, bold, italic).or_else(|| shipped_font(family, bold, italic))
}

/// [`document_font`] among the kit's faces and the added ones. A face of the kit is asked for while
/// its file is still to come, and is `None` until then.
fn shipped_font(family: &str, bold: bool, italic: bool) -> Option<DocumentFace> {
    let faces: Vec<&'static KitionFont> = document_fonts().into_iter().filter(|f| f.family.eq_ignore_ascii_case(family)).collect();
    let styled = |name: &str| faces.iter().copied().find(|f| f.style.eq_ignore_ascii_case(name));
    let wanted = match (bold, italic) {
        (true, true) => "Bold Italic",
        (true, false) => "Bold",
        (false, true) => "Italic",
        (false, false) => "Regular",
    };
    let exact = styled(wanted);
    let regular = || if italic { styled("Italic").or_else(|| styled("Regular")) } else { styled("Regular") };
    let base = exact.or_else(regular).or_else(|| faces.first().copied())?;
    let base = package::ready(base)?;
    if exact.is_some() {
        return Some(DocumentFace::shipped(base, None));
    }
    let weight = (bold && is_variable(base)).then_some(700.0);
    Some(DocumentFace::shipped(base, weight))
}

/// The face that stands in for a standard-14 family (`Helvetica`, `Times` or `Courier`) when the
/// host added it: Arimo, Tinos and Cousine have their metrics.
pub fn metric_face(standard: &str, bold: bool, italic: bool) -> Option<DocumentFace> {
    let family = match standard {
        "Helvetica" => "Arimo",
        "Times" => "Tinos",
        "Courier" => "Cousine",
        _ => return None,
    };
    shipped_font(family, bold, italic)
}

/// East Asian wide characters (the CJK faces' own).
fn wide(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x115F | 0x2E80..=0x303E | 0x3041..=0x33FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xA960..=0xA97F | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x20000..=0x3FFFD)
}

/// Kana: hiragana, katakana (full and half width) and their extensions, without the marks Chinese
/// text uses too (the middle dot ・ and the prolonged sound mark ー).
fn is_kana(c: char) -> bool {
    matches!(u32::from(c), 0x3041..=0x3096 | 0x309D..=0x309F | 0x30A1..=0x30FA | 0x30FD..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF6F | 0xFF71..=0xFF9D | 0x1B000..=0x1B16F)
}

/// Whether `text` is Japanese: it has kana. Han characters alone don't tell Japanese from Chinese.
pub fn is_japanese(text: &str) -> bool {
    text.chars().any(is_kana)
}

/// A document face with a glyph for `c` in text that [`is_japanese`] or not: for a wide character
/// a Chinese, Japanese or Korean face first, then any face, in [`document_fonts`] order. The kit's
/// Japanese faces draw only Japanese text: other text takes its Han characters from the Chinese face
/// and those the host adds, so Chinese is never drawn in Japanese glyph forms.
/// Never a lent face: what a page shows must not depend on what another document asked for.
/// The kit's faces draw only what the standard fonts cannot. When the first that has `c` is still to
/// come, it is asked for and there is no face until then.
pub fn face_for(c: char, japanese: bool) -> Option<DocumentFace> {
    for face in candidates(kition_faces(), &at_run_time(), wide(c), japanese) {
        if win_ansi_encodable(c) && package::has(face) {
            continue;
        }
        if package::is_to_come(face) {
            if package::will_cover(face, c) {
                package::ready(face);
                return None;
            }
        } else {
            let face = DocumentFace::shipped(face, None);
            if face.covers(c) {
                return Some(face);
            }
        }
    }
    None
}

/// The faces [`face_for`] tries, in order: the kit's `own` (without the Japanese ones unless the
/// text is `japanese`), then the `added` ones; for a `wide` character the CJK faces first.
fn candidates<'a>(own: impl IntoIterator<Item = &'a KitionFont>, added: &[&'a KitionFont], wide: bool, japanese: bool) -> Vec<&'a KitionFont> {
    let own: Vec<&KitionFont> = own.into_iter().collect();
    let faces = own.iter().copied().filter(|f| japanese || !f.covers("Jpan")).chain(added.iter().copied());
    let cjk = |f: &&KitionFont| CJK.iter().any(|s| f.covers(s));
    if wide { faces.clone().filter(cjk).chain(faces.filter(|f| !cjk(f))).collect() } else { faces.collect() }
}

const CJK: [&str; 4] = ["Hans", "Hant", "Jpan", "Kore"];
/// The scripts whose faces have the letters of other scripts only beside their own.
const OWN_FACES: [&str; 6] = ["Hans", "Hant", "Jpan", "Kore", "Arab", "Telu"];

/// The face a page draws `c` with when its own font is not in the file and the standard fonts lack the
/// character, perhaps still to come: one for its script, `serif` or not like the page's font, and in the
/// Japanese forms for a `japanese` font. For drawing pages alone: no text is written with it.
pub fn stand_in_for(c: char, serif: bool, japanese: bool) -> Option<&'static KitionFont> {
    let own = if package::in_use() { package::every() } else { kition_faces() };
    let added = ADDED.read().unwrap_or_else(std::sync::PoisonError::into_inner).clone();
    let has = |face: &'static KitionFont| {
        if package::is_to_come(face) { package::will_cover(face, c) } else { DocumentFace::shipped_covers(face, c) }
    };
    stand_ins(own.into_iter().chain(added), c, serif, japanese).into_iter().find(|face| has(face))
}

/// `faces` in the order they are tried for `c`: those for its script, then those like the page's font.
fn stand_ins<'a>(faces: impl IntoIterator<Item = &'a KitionFont>, c: char, serif: bool, japanese: bool) -> Vec<&'a KitionFont> {
    let scripts: &[&str] = match u32::from(c) {
        0x1100..=0x11FF | 0x3130..=0x318F | 0xA960..=0xA97F | 0xAC00..=0xD7FF => &["Kore"],
        _ if is_kana(c) || (japanese && wide(c)) => &["Jpan"],
        _ if wide(c) => &["Hans", "Hant"],
        0x0600..=0x06FF | 0x0750..=0x077F | 0x0870..=0x08FF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFF => &["Arab"],
        0x0C00..=0x0C7F => &["Telu"],
        _ => &[],
    };
    let mut faces: Vec<&KitionFont> = faces.into_iter().collect();
    faces.sort_by_key(|face| {
        let for_script = if scripts.is_empty() { !OWN_FACES.iter().any(|s| face.covers(s)) } else { scripts.iter().any(|s| face.covers(s)) };
        let has_serifs = ["Tinos", "Mincho", "Serif"].iter().any(|word| face.family.contains(word));
        (!for_script, has_serifs != serif)
    });
    faces
}

/// Whether text may break before or after `c` without a space (each wide character is a word).
pub fn breaks_around(c: char) -> bool {
    wide(c)
}

#[cfg(test)]
mod tests {
    use kition_fontbook::testing::{TestFont, collection};

    use super::*;

    #[test]
    fn bytes_that_are_not_a_font_add_nothing() {
        assert_eq!(add_document_font(b"not a font".to_vec()), 0);
    }

    /// The first face tried for a character of a font that is not in the file
    /// (`regressions/issue-letters-of-fonts-not-in-the-file`).
    #[test]
    fn a_character_is_drawn_with_a_face_for_its_script() {
        static BYTES: &[u8] = b"fake";
        let face = |family, scripts| KitionFont { family, style: "Regular", scripts, bytes: BYTES };
        let faces = [
            face("BIZ UDPGothic", &["Jpan"][..]),
            face("BIZ UDMincho", &["Jpan"][..]),
            face("Noto Sans Arabic", &["Arab"][..]),
            face("Droid Sans Fallback", &["Latn", "Hans", "Hant", "Jpan"][..]),
            face("Arimo", &["Latn", "Cyrl", "Grek"][..]),
            face("Tinos", &["Latn", "Cyrl", "Grek"][..]),
            face("Nanum Gothic", &["Kore"][..]),
        ];
        let first = |c, serif, japanese| stand_ins(&faces, c, serif, japanese)[0].family;
        assert_eq!([first('Ж', false, false), first('ź', true, false), first('Ω', false, true)], ["Arimo", "Tinos", "Arimo"]);
        assert_eq!([first('合', false, false), first('合', true, false)], ["Droid Sans Fallback"; 2]);
        assert_eq!(
            [first('合', false, true), first('合', true, true), first('あ', false, false)],
            ["BIZ UDPGothic", "BIZ UDMincho", "BIZ UDPGothic"]
        );
        assert_eq!([first('한', false, false), first('ㄱ', true, true)], ["Nanum Gothic"; 2]);
        // The Arabic face has Polish letters too.
        assert_eq!([first('ż', false, false), first('\u{0628}', false, false)], ["Arimo", "Noto Sans Arabic"]);
    }

    /// A built-in Japanese face draws only Japanese text (text with kana): Han characters of other
    /// text are left to the faces a host adds, so Chinese is never drawn in Japanese glyph forms
    /// (`regressions/issue-japanese-faces-for-japanese-text`).
    #[test]
    fn built_in_japanese_faces_are_candidates_only_for_japanese_text() {
        static BYTES: &[u8] = b"fake";
        let built_in = [
            KitionFont { family: "BIZ UDPGothic", style: "Regular", scripts: &["Jpan"], bytes: BYTES },
            KitionFont { family: "FakeNaskh", style: "Regular", scripts: &["Arab"], bytes: BYTES },
        ];
        let droid = KitionFont { family: "Droid Sans Fallback", style: "Regular", scripts: &["Latn", "Hans", "Hant", "Jpan"], bytes: BYTES };
        let host_japanese = KitionFont { family: "FakeMincho", style: "Regular", scripts: &["Jpan"], bytes: BYTES };
        let added = [&droid, &host_japanese];
        let families = |wide: bool, japanese: bool| -> Vec<&str> { candidates(&built_in, &added, wide, japanese).iter().map(|f| f.family).collect() };
        // Japanese text: the built-in Japanese face leads the CJK faces.
        assert_eq!(families(true, true), ["BIZ UDPGothic", "Droid Sans Fallback", "FakeMincho", "FakeNaskh"]);
        assert_eq!(families(false, true), ["BIZ UDPGothic", "FakeNaskh", "Droid Sans Fallback", "FakeMincho"]);
        // Other text: only the faces the host added, and the built-in faces of other scripts.
        assert_eq!(families(true, false), ["Droid Sans Fallback", "FakeMincho", "FakeNaskh"]);
        assert_eq!(families(false, false), ["FakeNaskh", "Droid Sans Fallback", "FakeMincho"]);

        for text in ["日本語のテキスト", "カタカナ", "ｶﾀｶﾅ", "見本の中"] {
            assert!(is_japanese(text), "{text:?}");
        }
        // Han characters alone don't tell Japanese from Chinese, nor do the marks both use.
        for text in ["Café 中", "見本商会　御中", "中文・ー", "Привет", ""] {
            assert!(!is_japanese(text), "{text:?}");
        }
    }

    fn lend(fonts: &[TestFont]) -> usize {
        LENT.lend(vec![(collection(fonts), Vec::new())])
    }

    /// Text in a font the host lent is drawn from it, by either of its names and out of a
    /// collection (`regressions/issue-host-fonts`).
    #[test]
    fn a_lent_font_is_a_document_face_by_any_of_its_names() {
        let fonts = [TestFont::new("Other Hei").advance(500), TestFont::new("Lent Song").named("测试宋体").chars("中").advance(900)];
        assert_eq!(lend(&fonts), 2);
        for name in ["Lent Song", "lent song", "测试宋体"] {
            let face = document_font(name, false, false).unwrap();
            assert_eq!((face.family, face.index, face.font_name().as_str()), ("Lent Song", 1, "LentSong-Regular"), "{name}");
            assert!(face.covers('中') && !face.covers('文'));
            assert_eq!(face.advance('中'), Some(0.9), "measured in the face at that index of the collection");
            let bbox = face.glyph('中').unwrap().bbox;
            assert!(bbox.iter().zip([0.05, 0.0, 0.85, 0.7]).all(|(at, expected)| (at - expected).abs() < 1e-9), "{bbox:?}");
        }
        assert!(document_font("Not Lent", false, false).is_none());
    }

    #[test]
    fn a_style_a_lent_family_has_no_face_of_is_made_from_the_one_it_has() {
        assert_eq!(lend(&[TestFont::new("Plain Song").chars("中")]), 1);
        let outline = |bold, italic| document_font("Plain Song", bold, italic).unwrap().glyph('中').unwrap();
        let plain = outline(false, false);
        let bold = outline(true, false);
        assert_eq!((bold.width, bold.contours.len()), (plain.width, plain.contours.len() * 2));
        assert!((bold.bbox[2] - plain.bbox[2] - EMBOLDEN).abs() < 1e-9, "{:?}", bold.bbox);
        let italic = outline(false, true);
        assert!((italic.bbox[2] - plain.bbox[2] - 0.7 * SLANT).abs() < 1e-9 && italic.bbox[0] == plain.bbox[0], "{:?}", italic.bbox);
        assert_ne!(document_font("Plain Song", true, false), document_font("Plain Song", false, false), "each style is a font of its own");

        assert_eq!(lend(&[TestFont::new("Full Song"), TestFont::new("Full Song").style("Bold", 700, false).advance(700)]), 2);
        let bold = document_font("Full Song", true, false).unwrap();
        assert_eq!((bold.advance('A'), bold.glyph('A').unwrap().contours.len()), (Some(0.7), 1), "the family's own bold face");
    }

    /// What a page shows must not depend on what another document asked its host for.
    #[test]
    fn a_lent_font_never_draws_text_that_does_not_name_it() {
        assert_eq!(lend(&[TestFont::new("Rare Song").chars("\u{2A6B2}")]), 1);
        assert!(document_font("Rare Song", false, false).unwrap().covers('\u{2A6B2}'));
        assert!(face_for('\u{2A6B2}', false).is_none());
        assert!(!document_fonts().iter().any(|face| face.family == "Rare Song"));
    }

    #[test]
    fn wide_characters_break_anywhere() {
        assert!(breaks_around('中') && breaks_around('あ') && !breaks_around('a') && !breaks_around('é'));
    }
}
