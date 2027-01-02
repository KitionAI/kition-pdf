//! A font program written from glyph outlines: what a simple font that the document names and does
//! not hold is drawn with, so that the document can hold it (PDF/A asks for that). And what a program
//! that is in the document names its glyphs ([`built_in_names`]).
//!
//! The program written is a bare CFF font (Adobe Technical Note #5176, `/FontFile3` with `/Subtype
//! /Type1C`): one outline and one advance per glyph, named as the font's encoding names them, without
//! subroutines or hints.

use std::collections::HashMap;

use skrifa::raw::ps::cff::CffFontRef;
use skrifa::raw::ps::cff::dict::{self, Entry};
use skrifa::raw::ps::cff::index::Index;
use skrifa::raw::ps::string::STANDARD_STRINGS;
use skrifa::raw::ps::type1::Type1Font;
use skrifa::raw::tables::cff::Cff;
use skrifa::raw::tables::cmap::PlatformId;
use skrifa::raw::tables::head::MacStyle;
use skrifa::raw::{FontRead, FontRef, TableProvider};

/// The names of the glyphs a program draws for the codes of a simple font, when the font names no
/// encoding: those of a Type 1 program, or of its compact form. A TrueType program has none, and one
/// that cannot be read says none.
pub(crate) fn built_in_names(program: &[u8]) -> Vec<(u8, String)> {
    let codes = 0..=u8::MAX;
    if let Ok(font) = CffFontRef::new(program, 0, None) {
        let (Some(charset), Some(encoding)) = (font.charset(), font.encoding()) else { return Vec::new() };
        let name = |code: u8| font.string(charset.string_id(encoding.map(code)?).ok()?).map(|name| String::from_utf8_lossy(name).into_owned());
        return codes.filter_map(|code| Some((code, name(code)?))).collect();
    }
    let Ok(font) = Type1Font::new(program) else { return Vec::new() };
    let Some(encoding) = font.encoding() else { return Vec::new() };
    codes.filter_map(|code| Some((code, encoding.glyph_name(code)?.to_owned()))).collect()
}

/// Whether a TrueType program gives its glyphs by codes of its own (a character map of a symbol font,
/// platform 3 and encoding 0, whose codes are often written U+F000 and up) and by no characters: what
/// the codes mean is then known by the font's name alone, for the fonts of signs in the standard.
pub(crate) fn has_codes_of_its_own(program: &[u8]) -> bool {
    let Ok(cmap) = FontRef::new(program).and_then(|font| font.cmap()) else { return false };
    let windows = |encoding: u16| cmap.encoding_records().iter().any(|r| r.platform_id() == PlatformId::Windows && r.encoding_id() == encoding);
    windows(0) && !windows(1) && !windows(10)
}

/// How heavy the face of a font program is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weight {
    Plain,
    /// The word for the plain face of one family and for the bold one of another.
    Medium,
    Bold,
}

impl Weight {
    fn named(word: &str) -> Option<Self> {
        let word = word.to_ascii_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| word.contains(w));
        match () {
            () if has(&BOLD_WORDS) => Some(Weight::Bold),
            () if has(&["medium"]) => Some(Weight::Medium),
            () if has(&["regular", "roman", "normal", "book", "light", "thin"]) => Some(Weight::Plain),
            () => None,
        }
    }
}

/// The words for a bold face, in the name of a font and in its program.
pub(crate) const BOLD_WORDS: [&str; 5] = ["bold", "black", "heavy", "semibold", "demi"];

/// What a program says of its weight: a TrueType or OpenType one by its number, or its style when it has none; a Type 1
/// one and its compact form by a word. Nothing is said by one that cannot be read.
pub(crate) fn weight(program: &[u8]) -> Option<Weight> {
    if let Ok(font) = FontRef::new(program) {
        let bold = font.head().ok().map(|head| head.mac_style().contains(MacStyle::BOLD));
        let class = font.os2().ok().map(|os2| os2.us_weight_class() >= 600);
        return (bold.is_some() || class.is_some()).then_some(if bold.max(class) == Some(true) { Weight::Bold } else { Weight::Plain });
    }
    if let Ok(font) = CffFontRef::new(program, 0, None) {
        return font.metadata()?.weight().and_then(Weight::named);
    }
    // The word is in the part of a Type 1 program that can be read as it is: `/Weight (Bold) readonly def`.
    let open = program.get(..after(program, b"eexec")?)?;
    let word = open.get(after(open, b"/Weight")?..)?.trim_ascii_start().strip_prefix(b"(")?;
    Weight::named(std::str::from_utf8(word.split(|b| *b == b')').next()?).ok()?)
}

/// Where `from` goes on after the first `word` in it.
fn after(from: &[u8], word: &[u8]) -> Option<usize> {
    from.windows(word.len()).position(|part| part == word).map(|at| at + word.len())
}

/// How wide a Type 1 program, or its compact form, says that the upright stems of its face are (`StdVW`), in thousandths of
/// an em. Nothing is said by one of TrueType tables, and by one that cannot be read.
pub(crate) fn stems(program: &[u8]) -> Option<f64> {
    compact_stems(program).or_else(|| type1_stems(program)).filter(|stems| stems.is_finite() && *stems > 0.0)
}

fn compact_stems(program: &[u8]) -> Option<f64> {
    let font = CffFontRef::new(program, 0, None).ok()?;
    let private = |dict: &[u8]| {
        dict::entries(dict, None).flatten().find_map(|entry| if let Entry::PrivateDictRange(at) = entry { program.get(at) } else { None })
    };
    let tops = Cff::read(program.into()).ok()?.top_dicts();
    let top = tops.get(0).ok()?;
    // The program of a composite font has its private dictionaries by parts: they are of one face, and the first says it.
    let parts = dict::entries(top, None).flatten().find_map(|entry| if let Entry::FdArrayOffset(at) = entry { program.get(at..) } else { None });
    let parts = parts.and_then(|parts| Index::new(parts, false).ok());
    let private = private(top).or_else(|| private(parts.as_ref()?.get(0).ok()?))?;
    let stems = dict::entries(private, None).flatten().find_map(|entry| if let Entry::StdVw(stems) = entry { Some(stems) } else { None })?;
    Some(font.transform(&font.subfont(0, &[]).ok()?, Some(1000.0)).transform_h_metric(stems).to_f64())
}

fn type1_stems(program: &[u8]) -> Option<f64> {
    // The first number of the list after `word`.
    let number = |from: &[u8], word: &[u8]| -> Option<f64> {
        let list = from.get(after(from, word)?..)?.trim_ascii_start().strip_prefix(b"[")?.trim_ascii_start();
        std::str::from_utf8(list.split(|b| b.is_ascii_whitespace() || *b == b']').next()?).ok()?.parse().ok()
    };
    // The private part is enciphered (Adobe Type 1 Font Format, 7), as bytes or in hexadecimal digits, and may have the
    // mark of a segment before it. Four bytes begin it that say nothing.
    let sealed = program.get(after(program, b"eexec")?..)?.trim_ascii_start();
    let sealed = if let [0x80, 2, _, _, _, _, sealed @ ..] = sealed { sealed } else { sealed };
    let digit = |b: &u8| char::from(*b).to_digit(16).map(|digit| digit as u8);
    let sealed = if sealed.get(..4)?.iter().all(|b| digit(b).is_some()) {
        let digits: Vec<u8> = sealed.iter().filter_map(digit).collect();
        digits.as_chunks::<2>().0.iter().map(|[high, low]| high << 4 | low).collect()
    } else {
        sealed.to_vec()
    };
    let mut key = 55665u16;
    let open = sealed.into_iter().map(|sealed| {
        let open = sealed ^ (key >> 8) as u8;
        key = u16::from(sealed).wrapping_add(key).wrapping_mul(52845).wrapping_add(22719);
        open
    });
    let private: Vec<u8> = open.skip(4).collect();
    Some(number(&private, b"/StdVW")? * number(program, b"/FontMatrix").unwrap_or(0.001) * 1000.0)
}

/// A step of an outline, in thousandths of an em (y up). A contour is closed by the next `Move` or
/// the end.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Segment {
    Move([f64; 2]),
    Line([f64; 2]),
    /// Two control points and the end.
    Curve([[f64; 2]; 3]),
}

/// A glyph of a font program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProgramGlyph {
    /// Its PostScript name (`A`, `Euro`).
    pub name: String,
    /// Its advance in thousandths of an em.
    pub width: f64,
    pub outline: Vec<Segment>,
}

/// What the text of a simple font that the document does not hold is drawn with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StandIn {
    /// The PostScript name of the face that stands in.
    pub name: String,
    pub serif: bool,
    pub fixed_pitch: bool,
    pub italic: bool,
    pub bold: bool,
    /// Symbols, which no Latin encoding names (Symbol, ZapfDingbats).
    pub symbolic: bool,
    /// The glyph of each character code the face has one for, in code order.
    pub glyphs: Vec<(u8, ProgramGlyph)>,
}

/// Coordinates stay well inside the 16-bit numbers of a charstring, differences too.
const LIMIT: f64 = 16_000.0;

fn whole(v: f64) -> i32 {
    if v.is_finite() { v.round().clamp(-LIMIT, LIMIT) as i32 } else { 0 }
}

/// An integer as charstrings and dictionaries write it.
fn integer(v: i32, out: &mut Vec<u8>) {
    match v {
        -107..=107 => out.push((v + 139) as u8),
        108..=1131 => out.extend([((v - 108) / 256 + 247) as u8, ((v - 108) % 256) as u8]),
        -1131..=-108 => out.extend([((-v - 108) / 256 + 251) as u8, ((-v - 108) % 256) as u8]),
        _ => {
            out.push(28);
            out.extend((v.clamp(-32_768, 32_767) as i16).to_be_bytes());
        }
    }
}

/// An offset in the top dictionary: always five bytes, so its size does not depend on its value.
fn offset(v: usize, out: &mut Vec<u8>) {
    out.push(29);
    out.extend((v as i32).to_be_bytes());
}

/// An INDEX (§5): its count, the size of its offsets, the offsets from 1, the data.
fn index(items: &[Vec<u8>], out: &mut Vec<u8>) {
    out.extend((items.len() as u16).to_be_bytes());
    if items.is_empty() {
        return;
    }
    out.push(4);
    let mut at = 1u32;
    out.extend(at.to_be_bytes());
    for item in items {
        at += item.len() as u32;
        out.extend(at.to_be_bytes());
    }
    for item in items {
        out.extend(item);
    }
}

fn charstring(glyph: &ProgramGlyph) -> Vec<u8> {
    let mut out = Vec::new();
    // The advance comes first; the private dictionary's nominal width is 0.
    let width = if glyph.width.is_finite() { glyph.width.clamp(0.0, LIMIT) } else { 0.0 };
    if width.fract() == 0.0 {
        integer(width as i32, &mut out);
    } else {
        out.push(255);
        out.extend(((width * 65_536.0).round() as i32).to_be_bytes());
    }
    let mut pen = [0i32; 2];
    let mut to = |p: [f64; 2], out: &mut Vec<u8>| {
        let next = [whole(p[0]), whole(p[1])];
        integer(next[0] - pen[0], out);
        integer(next[1] - pen[1], out);
        pen = next;
    };
    let mut open = false;
    for segment in &glyph.outline {
        match *segment {
            Segment::Move(p) => {
                to(p, &mut out);
                out.push(21); // rmoveto
                open = true;
            }
            Segment::Line(p) if open => {
                to(p, &mut out);
                out.push(5); // rlineto
            }
            Segment::Curve(points) if open => {
                for p in points {
                    to(p, &mut out);
                }
                out.push(8); // rrcurveto
            }
            // Nothing is drawn before the first point.
            Segment::Line(_) | Segment::Curve(_) => {}
        }
    }
    out.push(14); // endchar
    out
}

/// The box around every point of `glyphs`: left, bottom, right, top.
pub fn bounds<'a>(glyphs: impl IntoIterator<Item = &'a ProgramGlyph>) -> [i32; 4] {
    let mut found: Option<[i32; 4]> = None;
    let mut take = |p: [f64; 2]| {
        let (x, y) = (whole(p[0]), whole(p[1]));
        let b = found.get_or_insert([x, y, x, y]);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    };
    for segment in glyphs.into_iter().flat_map(|glyph| &glyph.outline) {
        match *segment {
            Segment::Move(p) | Segment::Line(p) => take(p),
            Segment::Curve(points) => points.into_iter().for_each(&mut take),
        }
    }
    found.unwrap_or_default()
}

/// The CFF font `name` with an empty `.notdef` and then `glyphs`, whose names differ from each other.
pub fn type1c(name: &str, glyphs: &[ProgramGlyph]) -> Vec<u8> {
    let standard: HashMap<&str, usize> = STANDARD_STRINGS.iter().enumerate().map(|(id, s)| (*s, id)).collect();
    // Glyph names that are no standard string are the font's own, numbered after those.
    let mut strings: Vec<Vec<u8>> = Vec::new();
    let mut charset = vec![0u8]; // Format 0: a string per glyph after `.notdef`.
    for glyph in glyphs {
        let id = standard.get(glyph.name.as_str()).copied().unwrap_or_else(|| {
            strings.push(glyph.name.clone().into_bytes());
            STANDARD_STRINGS.len() + strings.len() - 1
        });
        charset.extend((id as u16).to_be_bytes());
    }
    let notdef = ProgramGlyph::default();
    let mut charstrings = Vec::new();
    index(&std::iter::once(&notdef).chain(glyphs).map(charstring).collect::<Vec<_>>(), &mut charstrings);
    let private: &[u8] = &[139, 20, 139, 21]; // defaultWidthX 0, nominalWidthX 0

    let mut head = vec![1, 0, 4, 4];
    index(&[name.as_bytes().to_vec()], &mut head);
    let mut tail = Vec::new();
    index(&strings, &mut tail);
    index(&[], &mut tail); // No global subroutines.
    let bbox = bounds(glyphs);
    let top = |charset_at: usize, charstrings_at: usize, private_at: usize| {
        let mut dict = Vec::new();
        for v in bbox {
            integer(v, &mut dict);
        }
        dict.push(5);
        offset(charset_at, &mut dict);
        dict.push(15);
        offset(charstrings_at, &mut dict);
        dict.push(17);
        offset(private.len(), &mut dict);
        offset(private_at, &mut dict);
        dict.push(18);
        let mut out = Vec::new();
        index(&[dict], &mut out);
        out
    };
    let charset_at = head.len() + top(0, 0, 0).len() + tail.len();
    let charstrings_at = charset_at + charset.len();
    let private_at = charstrings_at + charstrings.len();
    [head.as_slice(), &top(charset_at, charstrings_at, private_at), &tail, &charset, &charstrings, private].concat()
}

#[cfg(test)]
mod tests {
    use skrifa::GlyphId;
    use skrifa::outline::OutlinePen;
    use skrifa::raw::ps::cff::CffFontRef;

    use super::*;

    #[derive(Default)]
    struct Steps(Vec<Segment>);

    impl OutlinePen for Steps {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.push(Segment::Move([x.into(), y.into()]));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.push(Segment::Line([x.into(), y.into()]));
        }
        fn quad_to(&mut self, _: f32, _: f32, _: f32, _: f32) {}
        fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
            self.0.push(Segment::Curve([[a.into(), b.into()], [c.into(), d.into()], [x.into(), y.into()]]));
        }
        fn close(&mut self) {}
    }

    fn glyph(name: &str, width: f64, outline: Vec<Segment>) -> ProgramGlyph {
        ProgramGlyph { name: name.into(), width, outline }
    }

    /// The font reader that draws pages reads back every name and every outline, whatever the size
    /// of a number and whether the name is one of the standard strings.
    #[test]
    fn a_written_program_reads_back() {
        let square = vec![Segment::Move([0.0, 0.0]), Segment::Line([500.0, 0.0]), Segment::Line([500.0, 1200.0]), Segment::Line([0.0, 1200.0])];
        let round =
            vec![Segment::Move([-1300.0, 20.0]), Segment::Curve([[-1200.0, -90.0], [107.0, 108.0], [1131.0, 5000.0]]), Segment::Line([-9.0, -9.0])];
        let glyphs = [
            glyph("space", 278.0, Vec::new()),
            glyph("A", 667.0, square.clone()),
            glyph("Euro", 556.25, round.clone()),
            glyph("a1.c80", 0.0, square.clone()),
        ];
        let bytes = type1c("ABCDEF+Test", &glyphs);

        let font = CffFontRef::new(&bytes, 0, None).unwrap();
        assert_eq!(font.num_glyphs(), 5, ".notdef and the four");
        let names: Vec<String> =
            font.charset().unwrap().iter().map(|(_, id)| String::from_utf8(font.string(id).unwrap().to_vec()).unwrap()).collect();
        assert_eq!(names, [".notdef", "space", "A", "Euro", "a1.c80"]);
        let subfont = font.subfont(0, &[]).unwrap();
        let drawn = |id: u32| {
            let mut steps = Steps::default();
            font.draw(&subfont, GlyphId::new(id), &[], Some(1000.0), &mut steps).unwrap();
            steps.0
        };
        assert!(drawn(1).is_empty());
        // A reader may close a contour with one more line.
        assert_eq!(drawn(2)[..4], square);
        assert_eq!(drawn(3)[..3], round);
        assert_eq!(drawn(4)[..4], square);
        assert_eq!(bounds(&glyphs), [-1300, -90, 1131, 5000]);
    }

    #[test]
    fn numbers_are_written_in_their_shortest_form() {
        let written = |v: i32| {
            let mut out = Vec::new();
            integer(v, &mut out);
            out
        };
        assert_eq!(written(0), [139]);
        assert_eq!(written(107), [246]);
        assert_eq!(written(-107), [32]);
        assert_eq!(written(108), [247, 0]);
        assert_eq!(written(1131), [250, 255]);
        assert_eq!(written(-108), [251, 0]);
        assert_eq!(written(-1131), [254, 255]);
        assert_eq!(written(1132), [28, 4, 108]);
        assert_eq!(written(-32_768), [28, 128, 0]);
    }
}
