//! What content editing and redaction need from a PDF font: how to split a string into character
//! codes, each code's advance width, the glyph height (ascent, descent), and what each code means
//! (Unicode) — and back, which text the font can show. Widths come from the font dictionary
//! (`/Widths`, `/W`, `/DW`, `/MissingWidth`); the standard 14 fonts without widths use
//! approximations. Meanings come from `/ToUnicode`, else the encoding (`/Encoding` base and
//! `/Differences` glyph names, ISO 32000-2 Annex D; Symbol and ZapfDingbats have one of their own),
//! and for a composite font the character collection its CMap or its CIDs are of (9.10.2).

use std::borrow::Cow;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use hayro_cmap::{BfString, CMap, CMapName, CidFamily, load_embedded};
use kition_pdf_cos::{Dict, Document, Object};

use crate::program::{BOLD_WORDS, Weight, built_in_names};
use crate::{Signs, UnicodeCMap};

/// How the bytes of a string map to codes.
#[derive(Clone, Debug, PartialEq)]
enum Codes {
    One,
    /// Two bytes a code, unless a CMap that is named says otherwise ([`NamedMap::len`]).
    Two,
    /// Codespace ranges `(length, low, high)` from an embedded CMap.
    Ranges(Vec<(usize, Vec<u8>, Vec<u8>)>),
}

#[derive(Clone, Debug, PartialEq)]
enum Std14 {
    /// A face of [`crate::core_widths::LATIN`], by its place there.
    Latin(usize),
    Courier,
    Symbol,
    ZapfDingbats,
}

impl Std14 {
    /// The standard font a font without widths of its own is, or is measured as.
    fn named(base_font: &[u8]) -> Self {
        let name = String::from_utf8_lossy(base_font).to_ascii_lowercase();
        let has = |part: &str| name.contains(part);
        if has("courier") {
            return Std14::Courier;
        }
        if has("symbol") {
            return Std14::Symbol;
        }
        if has("dingbats") {
            return Std14::ZapfDingbats;
        }
        let bold = usize::from(has("bold"));
        Std14::Latin(match (has("times"), has("italic") || has("oblique")) {
            (false, _) => bold,
            (true, slanted) => 2 + bold + 2 * usize::from(slanted),
        })
    }

    /// The advance of `c` per unit of font size; nothing for the two fonts of signs, which have no letters.
    fn advance(&self, c: char) -> Option<f64> {
        let Std14::Latin(face) = self else { return matches!(self, Std14::Courier).then_some(0.6) };
        let known = u16::try_from(u32::from(c)).ok().and_then(|c| {
            let table = &crate::core_widths::LATIN;
            table.binary_search_by_key(&c, |row| row.0).ok().and_then(|i| table[i].1.get(*face))
        });
        Some(known.map_or_else(|| crate::helvetica_width(c.encode_utf8(&mut [0; 4]), 1.0), |w| f64::from(*w) / 1000.0))
    }
}

/// The advance of `s` at `size` points in the standard font `base_font` (`Times-Bold`), as a reader
/// measures it in a file that gives no widths.
pub fn standard_width(base_font: &str, s: &str, size: f64) -> f64 {
    let font = Std14::named(base_font.as_bytes());
    s.chars().filter_map(|c| font.advance(c)).sum::<f64>() * size
}

/// How a glyph is placed in vertical writing, per unit of font size (ISO 32000-1 9.7.4.3).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertical {
    /// The displacement down the line (negative).
    pub advance: f64,
    /// From the glyph's origin for horizontal writing to the one for vertical writing.
    pub origin: (f64, f64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Metrics {
    codes: Codes,
    /// Simple fonts: `/FirstChar` and `/Widths`.
    first: u32,
    widths: Vec<f64>,
    /// Composite fonts: CID → width, and CID ranges with one width.
    cid_widths: HashMap<u32, f64>,
    cid_ranges: Vec<(u32, u32, f64)>,
    /// Code → CID for embedded non-identity CMaps (`cidrange` / `cidchar`).
    cid_map: CidRanges,
    /// The CMap the font names instead of holding one, or the one its own CMap goes on from.
    named: Option<NamedMap>,
    default: f64,
    std14: Option<Std14>,
    /// The font gives no widths and is none of the standard fonts, whose widths are known: it is
    /// measured as one of them for want of better.
    guessed: bool,
    /// Text runs down the page (a CMap of writing mode 1).
    pub vertical: bool,
    /// `/DW2`: the y of the vertical origin and the displacement; and `/W2` by CID ranges: the
    /// displacement and the origin.
    vertical_default: (f64, f64),
    vertical_ranges: Vec<(u32, u32, [f64; 3])>,
    /// Glyph units → text space (0.001, or `/FontMatrix[0]` for Type 3).
    pub scale: f64,
    /// Glyph box in text space per unit of font size.
    pub ascent: f64,
    pub descent: f64,
    pub composite: bool,
    /// Code → Unicode text.
    unicode: Unicode,
    /// What the codes mean that `unicode` does not have.
    meaning: Meaning,
    /// `/BaseFont` (or Type 3 descriptor's `/FontName`), and whether it is a subset (`ABCDEF+Name`: other glyphs are missing).
    pub base_font: String,
    pub subset: bool,
    /// Whether the PDF identifies this face as bold or italic. These come from the
    /// font name and, when present, `/FontDescriptor` flags/weight/angle. A face that is not
    /// said to be bold here may be: [`bold_face`] tells.
    pub bold: bool,
    pub italic: bool,
    /// Bytes per code for writing new text (1 for simple fonts, else the codespace length).
    code_len: usize,
}

fn nums(doc: &Document, o: Option<&Object>) -> Vec<f64> {
    o.map(|o| doc.resolve(o))
        .and_then(|a| a.as_array().map(|a| a.iter().map(|x| doc.resolve(x).as_f64().unwrap_or(0.0)).collect()))
        .unwrap_or_default()
}

fn dict(doc: &Document, o: Option<&Object>) -> Option<Dict> {
    o.and_then(|o| doc.resolve(o).as_dict().cloned())
}

fn descriptor_flags(doc: &Document, descriptor: &Dict) -> u32 {
    let value = descriptor.get(b"Flags").and_then(|v| doc.resolve(v).as_f64()).unwrap_or(0.0) as i64;
    u32::try_from(value).unwrap_or(0)
}

/// The flag of a font descriptor that says the font has letters of the standard Latin set only.
const NONSYMBOLIC: u32 = 1 << 5;

/// Most mappings a CMap may add, where each `bfchar` or array-form entry counts one and each sequential
/// range counts two (it covers at least two codes). So a CMap with at most this many codes is kept whole;
/// mappings past the budget are ignored, so a stream of them can't take minutes or gigabytes.
const MAX_CMAP_ENTRIES: usize = 1 << 20;
/// Most codespace or CID ranges kept from a CMap; Adobe's largest published CMaps have a few
/// thousand.
const MAX_CMAP_RANGES: usize = 1 << 16;

/// Code → Unicode of a font. Explicit mappings and sequential ranges are kept as declared, so a range
/// costs one record however many codes it covers; where two overlap, the one declared later wins.
#[derive(Clone, Debug, Default, PartialEq)]
struct Unicode {
    /// Simple fonts: the encoding table and `/Differences`, which ToUnicode overrides.
    encoding: HashMap<u32, String>,
    /// `bfchar` and array-form entries: the text of each code, with the declaration order of its last one.
    explicit: HashMap<u32, (u32, String)>,
    /// Sequential `bfrange` records, in declaration order.
    ranges: Vec<BfRange>,
    /// Which record covers each stretch of codes; see [`cover_index`].
    cover: Vec<(u64, Option<usize>)>,
    /// The latest-declared range covering each code below 65 536, as an index into `ranges` (`u32::MAX` for
    /// none); empty without ranges. See [`owners_below_64k`].
    low: Vec<u32>,
    /// One bit per code below 65 536 that has an explicit entry; empty without any. A miss then skips the
    /// hash lookup. See [`bit_set_below_64k`].
    explicit_low: Vec<u64>,
}

/// A sequential `bfrange`: code `lo + k` (up to `hi`) maps to `units` with its last unit moved on by `k`.
#[derive(Clone, Debug, PartialEq)]
struct BfRange {
    lo: u32,
    hi: u32,
    /// Declaration order, shared with the explicit entries.
    seq: u32,
    units: Box<[u16]>,
}

impl Unicode {
    /// Whether `code` may have an explicit entry; false is certain for codes below 65 536 without one.
    #[inline]
    fn may_be_explicit(&self, code: u32) -> bool {
        code >= 0x1_0000 || self.explicit_low.get(code as usize / 64).is_some_and(|w| (*w >> (code % 64)) & 1 == 1)
    }

    /// The latest-declared range that covers `code`.
    #[inline]
    fn covering(&self, code: u32) -> Option<&BfRange> {
        if code < 0x1_0000 {
            return self.ranges.get(*self.low.get(code as usize)? as usize);
        }
        let step = self.cover.partition_point(|&(start, _)| start <= u64::from(code));
        let &(_, record) = self.cover.get(step.checked_sub(1)?)?;
        self.ranges.get(record?)
    }

    /// The text of `code`: its explicit entry, unless a range declared after it covers the code;
    /// otherwise the covering range, otherwise the encoding.
    #[inline]
    fn text(&self, code: u32) -> Option<Cow<'_, str>> {
        self.mapped(code).or_else(|| self.encoding.get(&code).map(|t| Cow::Borrowed(t.as_str())))
    }

    /// What `ToUnicode` says of `code`, as [`Unicode::text`] finds it.
    #[inline]
    fn mapped(&self, code: u32) -> Option<Cow<'_, str>> {
        let range = self.covering(code);
        let explicit = if self.may_be_explicit(code) { self.explicit.get(&code) } else { None };
        if let Some((seq, text)) = explicit
            && range.is_none_or(|r| r.seq <= *seq)
        {
            return Some(Cow::Borrowed(text.as_str()));
        }
        range.map(|r| Cow::Owned(r.text_at(code)))
    }
}

impl Unicode {
    /// Gives the codes that `ToUnicode` maps to a font's own codes in private characters (U+F0B7 for a
    /// bullet of Symbol) what those mean in `signs`.
    fn name_signs(&mut self, signs: Signs) {
        for (_, text) in self.explicit.values_mut() {
            if let Some(sign) = only_char(text).and_then(|c| signs.private(c)) {
                *text = sign.to_string();
            }
        }
        // More private codes than a font of signs can have are a broken map's: they stay as they are.
        let mut left = 1_u32 << 16;
        for range in &self.ranges {
            let [first] = *range.units else { continue };
            let before = 0xF000_u16.saturating_sub(first);
            for (code, unit) in (range.lo..=range.hi).skip(usize::from(before)).zip(first.saturating_add(before)..=0xF0FF) {
                left = left.saturating_sub(1);
                if left == 0 {
                    break;
                }
                let Some(sign) = char::from_u32(u32::from(unit)).and_then(|c| signs.private(c)) else { continue };
                // An entry declared after the range is what the code means.
                if self.explicit.get(&code).is_none_or(|(seq, _)| *seq < range.seq) {
                    self.explicit.insert(code, (range.seq, sign.to_string()));
                }
            }
        }
        self.explicit_low = bit_set_below_64k(self.explicit.keys().copied());
    }
}

impl BfRange {
    /// The text of `code`, which lies in this range.
    fn text_at(&self, code: u32) -> String {
        // The offset is below 65 536 (the width limit in `parse_to_unicode`), so truncating it is exact.
        let offset = code.saturating_sub(self.lo) as u16;
        let last = self.units.len().saturating_sub(1);
        let units = self.units.iter().enumerate().map(|(i, &u)| if i == last { u.wrapping_add(offset) } else { u });
        char::decode_utf16(units).map(|r| r.unwrap_or(char::REPLACEMENT_CHARACTER)).collect()
    }

    /// The lowest code of this range whose own text is `c` and that `valid` accepts. Only a single
    /// unit (a BMP character, or U+FFFD through a surrogate unit) or a surrogate pair can decode to
    /// one character `c`; longer destinations always decode to several.
    fn first_code(&self, c: char, valid: impl Fn(u32) -> bool) -> Option<u32> {
        let width = self.hi.checked_sub(self.lo)?;
        match &*self.units {
            [base] if c == '\u{FFFD}' => {
                // The offsets whose unit is a surrogate or U+FFFD, in order; each decodes to U+FFFD.
                let mut cursor = 0u32;
                loop {
                    let unit = (u32::from(*base) + cursor) & 0xFFFF;
                    let offset = cursor.checked_add(match unit {
                        0..=0xD7FF => 0xD800 - unit,
                        0xD800..=0xDFFF | 0xFFFD => 0,
                        0xE000..=0xFFFC => 0xFFFD - unit,
                        _ => 0x1_0000 - unit + 0xD800,
                    })?;
                    if offset > width {
                        return None;
                    }
                    if let Some(code) = self.lo.checked_add(offset)
                        && valid(code)
                    {
                        return Some(code);
                    }
                    cursor = offset.checked_add(1)?;
                }
            }
            [base] => {
                let offset = u32::from(u16::try_from(u32::from(c)).ok()?.wrapping_sub(*base));
                let code = self.lo.checked_add(offset).filter(|_| offset <= width)?;
                valid(code).then_some(code)
            }
            [lead, last] => {
                let v = u32::from(c).checked_sub(0x1_0000)?;
                if u32::from(*lead) != 0xD800 + (v >> 10) {
                    return None;
                }
                let low = u16::try_from(0xDC00 + (v & 0x3FF)).ok()?;
                let offset = u32::from(low.wrapping_sub(*last));
                let code = self.lo.checked_add(offset).filter(|_| offset <= width)?;
                valid(code).then_some(code)
            }
            _ => None,
        }
    }
}

/// A token of a CMap stream (PostScript syntax, ISO 32000-2 §9.10.3).
#[derive(Debug, PartialEq)]
enum Tok<'a> {
    /// A `<…>` string; `None` when it isn't an even number of hex digits.
    Hex(Option<Vec<u8>>),
    Open,
    Close,
    /// An operator, number or name (with its `/`), a `(…)` string or a `<<`/`>>`.
    Word(&'a [u8]),
}

/// Splits a CMap into tokens without assuming whitespace between them (`<01><0041>` is two
/// strings), skipping `%` comments.
struct Lexer<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }

    fn at(&self, i: usize) -> Option<u8> {
        self.data.get(i).copied()
    }
}

fn is_cmap_space(b: u8) -> bool {
    matches!(b, 0 | b'\t' | b'\n' | 0x0c | b'\r' | b' ')
}

fn is_cmap_delimiter(b: u8) -> bool {
    matches!(b, b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%')
}

impl<'a> Iterator for Lexer<'a> {
    type Item = Tok<'a>;

    fn next(&mut self) -> Option<Tok<'a>> {
        loop {
            let b = self.at(self.pos)?;
            if is_cmap_space(b) {
                self.pos += 1;
            } else if b == b'%' {
                while self.at(self.pos).is_some_and(|c| c != b'\n' && c != b'\r') {
                    self.pos += 1;
                }
            } else {
                break;
            }
        }
        let start = self.pos;
        let b = self.at(start)?;
        self.pos += 1;
        match b {
            b'[' => Some(Tok::Open),
            b']' => Some(Tok::Close),
            b'<' | b'>' if self.at(self.pos) == Some(b) => {
                self.pos += 1;
                Some(Tok::Word(self.data.get(start..self.pos)?))
            }
            b'<' => {
                let mut digits = Vec::new();
                let mut valid = true;
                loop {
                    match self.at(self.pos) {
                        // Unterminated: what's left is one bad string.
                        None => return Some(Tok::Hex(None)),
                        Some(b'>') => break,
                        Some(c) if is_cmap_space(c) => {}
                        Some(c) => match (c as char).to_digit(16) {
                            // A hex digit is below 16, so it fits a u8.
                            Some(d) => digits.push(d as u8),
                            None => valid = false,
                        },
                    }
                    self.pos += 1;
                }
                self.pos += 1;
                if !valid || digits.is_empty() || !digits.len().is_multiple_of(2) {
                    return Some(Tok::Hex(None));
                }
                // `chunks` never yields an empty slice, so `p[0]` exists.
                Some(Tok::Hex(Some(digits.chunks(2).map(|p| p[0] << 4 | p.get(1).copied().unwrap_or(0)).collect())))
            }
            b'(' => {
                // Literal strings nest and escape their parentheses; only skipping them matters.
                let mut depth = 1usize;
                while depth > 0 {
                    match self.at(self.pos) {
                        None => break,
                        Some(b'\\') => self.pos += 1,
                        Some(b'(') => depth += 1,
                        Some(b')') => depth -= 1,
                        _ => {}
                    }
                    self.pos += 1;
                }
                Some(Tok::Word(self.data.get(start..self.pos.min(self.data.len()))?))
            }
            _ => {
                // A name keeps its `/`; other delimiters (`)`, `>`, `{`, `}`) stand alone.
                if b == b'/' || !is_cmap_delimiter(b) {
                    while self.at(self.pos).is_some_and(|c| !is_cmap_space(c) && !is_cmap_delimiter(c)) {
                        self.pos += 1;
                    }
                }
                Some(Tok::Word(self.data.get(start..self.pos)?))
            }
        }
    }
}

fn be(b: &[u8]) -> u32 {
    b.iter().fold(0u32, |a, x| (a << 8) | u32::from(*x))
}

fn style_from_name(name: &str) -> (bool, bool) {
    let name = name.to_ascii_lowercase();
    let name = name.split_once('+').map_or(name.as_str(), |(_, n)| n);
    (BOLD_WORDS.iter().any(|s| name.contains(s)), ["italic", "oblique", "slanted"].iter().any(|s| name.contains(s)))
}

/// The next entry of a `begin… end…` section: `N` tokens, or `None` at its `end` operator or
/// the end of the stream.
fn entry<'a, const N: usize>(toks: &mut Lexer<'a>, end: &[u8]) -> Option<[Tok<'a>; N]> {
    let mut out = Vec::with_capacity(N);
    for _ in 0..N {
        match toks.next()? {
            Tok::Word(w) if w == end => return None,
            t => out.push(t),
        }
    }
    out.try_into().ok()
}

fn number(t: &Tok) -> Option<u32> {
    match t {
        Tok::Word(w) => std::str::from_utf8(w).ok()?.parse().ok(),
        _ => None,
    }
}

/// The CMap an embedded one goes on from (`/Name usecmap`), and its writing mode (`/WMode`).
fn cmap_base_and_mode(data: &[u8]) -> (Option<&[u8]>, Option<i64>) {
    let (mut base, mut mode, mut name) = (None, None, None);
    let mut toks = Lexer::new(data);
    while let Some(t) = toks.next() {
        match t {
            Tok::Word(b"/WMode") => mode = toks.next().as_ref().and_then(number).map(i64::from).or(mode),
            Tok::Word([b'/', n @ ..]) => name = Some(n),
            Tok::Word(b"usecmap") => base = name.or(base),
            _ => {}
        }
    }
    (base, mode)
}

/// Codespace ranges and CID mappings from an embedded CMap stream, at most
/// [`MAX_CMAP_RANGES`] of each (every glyph searches them).
#[allow(clippy::type_complexity)]
fn parse_cmap(data: &[u8]) -> (CodeSpaces, CidRanges) {
    let (mut spaces, mut cids) = (Vec::new(), Vec::new());
    let mut toks = Lexer::new(data);
    while let Some(t) = toks.next() {
        match t {
            Tok::Word(b"begincodespacerange") => {
                while let Some([lo, hi]) = entry(&mut toks, b"endcodespacerange") {
                    if let (Tok::Hex(Some(lo)), Tok::Hex(Some(hi))) = (lo, hi)
                        && lo.len() == hi.len()
                        && spaces.len() < MAX_CMAP_RANGES
                    {
                        spaces.push((lo.len(), lo, hi));
                    }
                }
            }
            Tok::Word(b"begincidrange") => {
                while let Some([lo, hi, c]) = entry(&mut toks, b"endcidrange") {
                    if let (Tok::Hex(Some(lo)), Tok::Hex(Some(hi)), Some(c)) = (&lo, &hi, number(&c))
                        && cids.len() < MAX_CMAP_RANGES
                    {
                        cids.push((be(lo), be(hi), c));
                    }
                }
            }
            Tok::Word(b"begincidchar") => {
                while let Some([code, c]) = entry(&mut toks, b"endcidchar") {
                    if let (Tok::Hex(Some(code)), Some(c)) = (&code, number(&c))
                        && cids.len() < MAX_CMAP_RANGES
                    {
                        cids.push((be(code), be(code), c));
                    }
                }
            }
            _ => {}
        }
    }
    spaces.sort_by_key(|s| s.0);
    (spaces, cids)
}

/// A width by the code of a font's own encoding; a code without a glyph is as wide as a space.
fn by_code(table: &[u16; 256], code: u32) -> f64 {
    let own = usize::try_from(code).ok().and_then(|c| table.get(c)).copied().unwrap_or(0);
    f64::from(if own == 0 { 250 } else { own }) / 1000.0
}

/// `/W2`: `c [w1 x y …]` and `first last w1 x y`.
fn vertical_ranges(doc: &Document, w2: Option<&Object>) -> Vec<(u32, u32, [f64; 3])> {
    let items = w2.map(|w| doc.resolve(w)).and_then(|w| w.as_array().cloned()).unwrap_or_default();
    let number = |i: usize| items.get(i).and_then(|o| doc.resolve(o).as_f64());
    let mut out = Vec::new();
    let mut i = 0;
    while let (Some(first), Some(next)) = (number(i), items.get(i + 1)) {
        let first = first.max(0.0) as u32;
        if let Object::Array(_) = &*doc.resolve(next) {
            for (cid, w) in (first..).zip(nums(doc, Some(next)).as_chunks::<3>().0) {
                out.push((cid, cid, *w));
            }
            i += 2;
        } else if let (Some(last), Some(w), Some(x), Some(y)) = (number(i + 1), number(i + 2), number(i + 3), number(i + 4)) {
            out.push((first, last.max(0.0) as u32, [w, x, y]));
            i += 5;
        } else {
            break;
        }
    }
    out
}

/// A CMap's codespaces: how many bytes a code takes, and its first and last bytes.
type CodeSpaces = Vec<(usize, Vec<u8>, Vec<u8>)>;

/// Codes and the CIDs they stand for: the first and last code, and the first one's CID.
type CidRanges = Vec<(u32, u32, u32)>;

/// A CMap known by its name: one of the predefined ones (ISO 32000-1 table 118).
#[derive(Clone, Debug)]
struct NamedMap {
    name: Vec<u8>,
    /// Nothing for a name that is none of theirs.
    map: Option<Arc<CMap>>,
}

impl PartialEq for NamedMap {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

/// What the codes of a composite font mean where its `ToUnicode` map does not say
/// (ISO 32000-2 9.10.2).
#[derive(Clone, Debug, Default, PartialEq)]
enum Meaning {
    /// Nobody can say: CIDs that are only the font's own glyph numbers, for one.
    #[default]
    Unknown,
    /// The codes are the text itself.
    Unicode(UnicodeCMap),
    /// Each CID is a character of one of Adobe's collections.
    Collection(CidFamily),
}

impl Meaning {
    fn of(doc: &Document, font: &Dict, descendant: &Dict, named: Option<&NamedMap>) -> Self {
        if let Some(Object::Name(name)) = font.get(b"Encoding").map(|e| doc.resolve(e)).as_deref()
            && let Some(cmap) = UnicodeCMap::of_codes(name)
        {
            return Meaning::Unicode(cmap);
        }
        let has_characters = |family: &CidFamily| family.ucs2_cmap().is_some();
        let info = dict(doc, descendant.get(b"CIDSystemInfo"));
        let part = |key: &[u8]| doc.resolve(info.as_ref()?.get(key)?).as_string().map(|s| s.bytes.to_vec());
        let own = part(b"Registry").zip(part(b"Ordering")).map(|(registry, ordering)| CidFamily::from_registry_ordering(&registry, &ordering));
        let of_map = || Some(named?.map.as_ref()?.metadata().character_collection.as_ref()?.family.clone());
        own.filter(has_characters).or_else(|| of_map().filter(has_characters)).map_or(Meaning::Unknown, Meaning::Collection)
    }

    /// How the codes are text, when they are the text itself.
    fn unicode(&self) -> Option<UnicodeCMap> {
        if let Self::Unicode(cmap) = self { Some(*cmap) } else { None }
    }
}

/// The characters of the collection `family`, by CID: read once, when a font first asks.
fn characters(family: &CidFamily) -> Option<&'static CMap> {
    static MAPS: [OnceLock<Option<CMap>>; 4] = [const { OnceLock::new() }; 4];
    let at = match family {
        CidFamily::AdobeGB1 => 0,
        CidFamily::AdobeCNS1 => 1,
        CidFamily::AdobeJapan1 => 2,
        CidFamily::AdobeKorea1 => 3,
        CidFamily::AdobeIdentity | CidFamily::Custom { .. } => return None,
    };
    MAPS.get(at)?.get_or_init(|| CMap::parse(load_embedded(family.ucs2_cmap()?)?, load_embedded)).as_ref()
}

impl NamedMap {
    fn new(name: &[u8]) -> Self {
        let map = load_embedded(CMapName::from_bytes(name)).and_then(|data| CMap::parse(data, load_embedded));
        NamedMap { name: name.to_vec(), map: map.map(Arc::new) }
    }

    /// The CID of `code`, and how many bytes the code takes. Nothing for a code the map does not
    /// have: that is no code for CID 0.
    fn find(&self, code: u32) -> Option<(u32, usize)> {
        let map = self.map.as_ref()?;
        (1..=4u8).find_map(|len| Some((map.lookup_cid_code(code, len)?, usize::from(len))))
    }

    /// How many bytes the code takes that `bytes` begin with, when the map has it.
    fn len(&self, bytes: &[u8]) -> Option<usize> {
        let map = self.map.as_ref()?;
        (1..=4u8).zip(1..=bytes.len()).find(|(len, n)| map.lookup_cid_code(be(&bytes[..*n]), *len).is_some()).map(|(_, n)| n)
    }
}

/// The name of a font's family, in lower case and without its style.
fn family_of(base_font: &str) -> String {
    let mut family: String = base_font.to_ascii_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
    for style in ["bold", "italic", "oblique", "roman", "regular", "psmt", "ps", "mt", "new"] {
        family = family.replace(style, "");
    }
    family
}

/// Whether a font of this name is one of the 14 standard ones or one of the same measures (Arial
/// is as wide as Helvetica, but Arial Narrow is not).
fn has_standard_widths(base_font: &[u8]) -> bool {
    matches!(family_of(&String::from_utf8_lossy(base_font)).as_str(), "helvetica" | "arial" | "times" | "courier" | "symbol" | "zapfdingbats")
}

/// Whether the font `base_font` (with the tag of a subset or without) is of a family of letters the 14 standard fonts
/// have, or of its measures: each of them is there upright and slanted.
pub fn is_standard_family(base_font: &str) -> bool {
    let name = base_font.split_once('+').map_or(base_font, |(_, name)| name);
    matches!(family_of(name).as_str(), "helvetica" | "arial" | "times" | "courier")
}

/// The widths of the stems that a program gives (`StdVW`), in thousandths of an em, up to which a face is plain and from
/// which it is bold. Between them are heavy plain faces and light bold ones.
const PLAIN_STEMS: f64 = 95.0;
const BOLD_STEMS: f64 = 105.0;

/// The width of the stems in a descriptor (`/StemV`) from which a face is bold, and the one from which the number is none of
/// stems: some programs write the width of a narrow letter.
const DESCRIBED_BOLD_STEMS: std::ops::RangeInclusive<f64> = 100.0..=200.0;

/// Where a descriptor has the program of its font.
const PROGRAMS: [&[u8]; 3] = [b"FontFile", b"FontFile2", b"FontFile3"];

/// Whether the name of a font, which says nothing of bold, gives it a style that is none: `Lora-Italic`, `Helvetica`.
fn is_named_plain(base_font: &str) -> bool {
    let style = base_font.rsplit_once(['-', ',']).map(|(_, style)| style.to_ascii_lowercase()).unwrap_or_default();
    let plain = ["regular", "roman", "book", "light", "italic", "oblique"].iter().any(|word| style.contains(word));
    is_standard_family(base_font) || (plain && !style.contains("medi"))
}

/// Whether the face of `font` is a bold one: as its name and its descriptor say ([`Metrics::bold`]), else as its program in
/// the file does, by its weight or by its stems. Only a font without one is read by the stems of its descriptor: of others
/// they may be the width of the letters, as wide for a plain face. `None` where nothing in the file tells: then it is not
/// known, which is not plain.
pub fn bold_face(doc: &Document, font: &Dict) -> Option<bool> {
    let metrics = Metrics::from_dict(doc, font);
    if metrics.bold {
        return Some(true);
    }
    // What describes a composite font, and has its program, is the one it is made of.
    let part = font.get(b"DescendantFonts").map(|fonts| doc.resolve(fonts));
    let part = part.as_deref().and_then(Object::as_array).and_then(|fonts| dict(doc, fonts.first()));
    let described = part.as_ref().unwrap_or(font);
    let descriptor = dict(doc, described.get(b"FontDescriptor")).unwrap_or_default();
    let number = |key: &[u8]| descriptor.get(key).and_then(|v| doc.resolve(v).as_f64()).filter(|v| *v > 0.0);
    if number(b"FontWeight").is_some() {
        return Some(false);
    }
    let name = metrics.base_font.to_ascii_lowercase();
    // A middle weight: it is bold beside some faces and plain beside others.
    let medium = name.contains("medium");
    if PROGRAMS.iter().any(|key| descriptor.contains(key)) {
        let program = font_program(doc, described).unwrap_or_default();
        return match (crate::program::weight(&program), crate::program::stems(&program)) {
            (Some(Weight::Bold), _) => Some(true),
            (Some(Weight::Plain), _) => Some(false),
            _ if is_named_plain(&metrics.base_font) => Some(false),
            (_, Some(stems)) if stems <= PLAIN_STEMS => Some(false),
            (_, Some(stems)) => (stems >= BOLD_STEMS && !medium).then_some(true),
            // The word for the plain face of most families, but for the bold one of those that have it in their names as `Medi`.
            (Some(Weight::Medium), None) => (!medium).then(|| name.contains("medi")),
            (None, None) => None,
        };
    }
    if is_named_plain(&metrics.base_font) {
        return Some(false);
    }
    // Narrow stems are written for any font by some programs: they do not say that it is plain.
    let stem = number(b"StemV").filter(|_| font.name(b"Subtype") != Some(b"Type3"));
    let plain = medium || ["book", "regular", "roman"].iter().any(|word| name.contains(word));
    stem.filter(|stem| DESCRIBED_BOLD_STEMS.contains(stem) && !plain).map(|_| true)
}

impl Metrics {
    /// Metrics for text without a usable font (Helvetica-like).
    pub fn fallback() -> Self {
        Metrics {
            codes: Codes::One,
            first: 0,
            widths: Vec::new(),
            cid_widths: HashMap::new(),
            cid_ranges: Vec::new(),
            cid_map: Vec::new(),
            named: None,
            default: 500.0,
            std14: Some(Std14::Latin(0)),
            guessed: false,
            vertical: false,
            vertical_default: (880.0, -1000.0),
            vertical_ranges: Vec::new(),
            scale: 0.001,
            ascent: 0.9,
            descent: -0.25,
            composite: false,
            meaning: Meaning::Unknown,
            unicode: Unicode { encoding: (32..127u8).map(|c| (u32::from(c), char::from(c).to_string())).collect(), ..Unicode::default() },
            base_font: "Helvetica".into(),
            subset: false,
            bold: false,
            italic: false,
            code_len: 1,
        }
    }

    pub fn from_dict(doc: &Document, font: &Dict) -> Self {
        let mut m = Self::read_metrics(doc, font);
        let base = font
            .name(b"BaseFont")
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .or_else(|| {
                (font.name(b"Subtype") == Some(b"Type3"))
                    .then(|| dict(doc, font.get(b"FontDescriptor")))
                    .flatten()
                    .and_then(|d| d.name(b"FontName").map(|name| String::from_utf8_lossy(name).into_owned()))
            })
            .unwrap_or_default();
        m.subset = base.len() > 7 && base.as_bytes()[6] == b'+' && base[..6].bytes().all(|b| b.is_ascii_uppercase());
        let (bold, italic) = style_from_name(&base);
        m.bold |= bold;
        m.italic |= italic;
        m.base_font = base;
        m.code_len = match &m.codes {
            Codes::One => 1,
            Codes::Two => 2,
            Codes::Ranges(r) => r.last().map_or(2, |x| x.0),
        };
        m.unicode = unicode_map(doc, font, m.composite);
        m
    }

    fn read_metrics(doc: &Document, font: &Dict) -> Self {
        let mut m = Metrics::fallback();
        m.std14 = None;
        let subtype = font.name(b"Subtype").unwrap_or(b"Type1").to_vec();
        let descriptor;
        if subtype == b"Type0" {
            m.composite = true;
            m.default = 1000.0;
            m.codes = Codes::Two;
            match font.get(b"Encoding").map(|e| doc.resolve(e)).as_deref() {
                Some(Object::Stream(s)) => {
                    let data = s.decoded();
                    let (spaces, cids) = data.as_deref().map(parse_cmap).unwrap_or_default();
                    let (base, mode) = data.as_deref().map(cmap_base_and_mode).unwrap_or_default();
                    m.vertical = s.dict.int(b"WMode").or(mode) == Some(1);
                    if !spaces.is_empty() {
                        m.codes = Codes::Ranges(spaces);
                    }
                    m.cid_map = cids;
                    // A map that can't be read, that names no glyph or that goes on from another one
                    // in the file leaves the codes it does not name unknown.
                    let unread = m.cid_map.is_empty() || s.dict.contains(b"UseCMap");
                    m.named = base.or(s.dict.name(b"UseCMap")).or(unread.then_some(&b""[..])).map(NamedMap::new);
                }
                Some(Object::Name(n)) => {
                    m.vertical = n.as_slice() == b"V" || n.ends_with(b"-V");
                    m.named = Some(n).filter(|n| !matches!(n.as_slice(), b"Identity-H" | b"Identity-V")).map(|n| NamedMap::new(n));
                }
                _ => {}
            }
            let desc = font
                .get(b"DescendantFonts")
                .map(|d| doc.resolve(d))
                .and_then(|a| a.as_array().and_then(|a| a.first().cloned()))
                .and_then(|d| doc.resolve(&d).as_dict().cloned())
                .unwrap_or_default();
            m.meaning = Meaning::of(doc, font, &desc, m.named.as_ref());
            if let Some(dw) = desc.get(b"DW").and_then(|d| doc.resolve(d).as_f64()) {
                m.default = dw;
            }
            if let [y, w] = nums(doc, desc.get(b"DW2")).as_slice() {
                m.vertical_default = (*y, *w);
            }
            m.vertical_ranges = vertical_ranges(doc, desc.get(b"W2"));
            if let Some(w) = desc.get(b"W").map(|w| doc.resolve(w)).and_then(|w| w.as_array().cloned()) {
                let mut i = 0;
                while i < w.len() {
                    let Some(c0) = doc.resolve(&w[i]).as_f64().map(|v| v as u32) else { break };
                    match w.get(i + 1).map(|o| doc.resolve(o)) {
                        Some(a) if a.as_array().is_some() => {
                            for (k, x) in a.as_array().into_iter().flatten().enumerate() {
                                if let Some(v) = doc.resolve(x).as_f64() {
                                    m.cid_widths.insert(c0 + k as u32, v);
                                }
                            }
                            i += 2;
                        }
                        Some(c1) => {
                            if let (Some(c1), Some(v)) = (c1.as_f64(), w.get(i + 2).and_then(|x| doc.resolve(x).as_f64())) {
                                m.cid_ranges.push((c0, c1 as u32, v));
                            }
                            i += 3;
                        }
                        None => break,
                    }
                }
            }
            descriptor = dict(doc, desc.get(b"FontDescriptor"));
        } else {
            m.first = font.get(b"FirstChar").and_then(|f| doc.resolve(f).as_f64()).unwrap_or(0.0).max(0.0) as u32;
            m.widths = nums(doc, font.get(b"Widths"));
            descriptor = dict(doc, font.get(b"FontDescriptor"));
            m.default = descriptor.as_ref().and_then(|d| d.get(b"MissingWidth")).and_then(|w| doc.resolve(w).as_f64()).unwrap_or(0.0);
            if subtype == b"Type3" {
                let fm = nums(doc, font.get(b"FontMatrix"));
                if fm.len() == 6 {
                    m.scale = fm[0];
                    let bbox = nums(doc, font.get(b"FontBBox"));
                    if bbox.len() == 4 && fm[3] != 0.0 {
                        m.ascent = (bbox[3] * fm[3]).max(0.5);
                        m.descent = (bbox[1] * fm[3]).min(-0.1);
                    }
                }
            } else if m.widths.is_empty() {
                let name = font.name(b"BaseFont").unwrap_or(b"");
                m.std14 = Some(Std14::named(name));
                let embedded = descriptor.as_ref().is_some_and(|d| [&b"FontFile"[..], b"FontFile2", b"FontFile3"].iter().any(|k| d.contains(k)));
                m.guessed = embedded || !has_standard_widths(name);
            }
        }
        if let Some(d) = descriptor {
            let flags = descriptor_flags(doc, &d);
            let angle = d.get(b"ItalicAngle").and_then(|v| doc.resolve(v).as_f64()).unwrap_or(0.0);
            let weight = d.get(b"FontWeight").and_then(|v| doc.resolve(v).as_f64()).unwrap_or(0.0);
            m.italic |= flags & 64 != 0 || angle.abs() > 0.1;
            m.bold |= flags & 262_144 != 0 || weight >= 600.0;
            // Type 3 descriptors may omit these metrics; the glyph-space FontBBox still applies.
            let ascent = d.get(b"Ascent").and_then(|v| doc.resolve(v).as_f64());
            let descent = d.get(b"Descent").and_then(|v| doc.resolve(v).as_f64());
            // Fonts often claim 0; never shrink the glyph box below a sensible minimum.
            if ascent.is_some() || subtype != b"Type3" {
                let a = ascent.unwrap_or(0.0) / 1000.0;
                m.ascent = if a > 0.3 { a.min(1.5) } else { 0.9 };
            }
            if descent.is_some() || subtype != b"Type3" {
                let de = descent.unwrap_or(0.0) / 1000.0;
                m.descent = if de < -0.05 { de.max(-0.6) } else { -0.25 };
            }
        }
        m
    }

    /// Split a string into `(code, byte length)`.
    pub fn codes(&self, s: &[u8]) -> Vec<(u32, usize)> {
        let mut out = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            let named = || {
                let of_text = || Some(self.meaning.unicode()?.len_at(&s[i..]));
                self.named.as_ref().and_then(|map| map.len(&s[i..])).or_else(of_text)
            };
            let len = match &self.codes {
                Codes::One => 1,
                Codes::Two => named().unwrap_or(2),
                Codes::Ranges(r) => r
                    .iter()
                    .find(|(len, lo, hi)| s.get(i..i + len).is_some_and(|b| b.iter().zip(lo.iter().zip(hi)).all(|(x, (l, h))| x >= l && x <= h)))
                    .map(|x| x.0)
                    .or_else(named)
                    .unwrap_or_else(|| r.first().map_or(1, |x| x.0)),
            };
            let len = len.min(s.len() - i).max(1);
            out.push((be(&s[i..i + len]), len));
            i += len;
        }
        out
    }

    /// The CID of `code`, or nothing when the font's CMap is not known or does not have the code.
    fn known_cid(&self, code: u32) -> Option<u32> {
        let own = self.cid_map.iter().find(|(lo, hi, _)| code >= *lo && code <= *hi).map(|(lo, _, c)| c.saturating_add(code - lo));
        match &self.named {
            Some(map) => own.or_else(|| map.find(code).map(|(cid, _)| cid)),
            None if self.cid_map.is_empty() => Some(code),
            // The whole map is in the file: what it leaves out is CID 0 (ISO 32000-1 9.7.6.3).
            None => Some(own.unwrap_or(0)),
        }
    }

    fn cid(&self, code: u32) -> u32 {
        self.known_cid(code).unwrap_or(code)
    }

    /// Whether [`Self::width`] (and [`Self::vertical`]) of `code` is what the file says. It is a
    /// guess where the font's CMap is unknown or does not have the code, and where a font that is
    /// not a standard one gives no widths.
    pub fn knows_width(&self, code: u32) -> bool {
        if self.composite { self.known_cid(code).is_some() } else { !self.guessed }
    }

    /// The advance of `code` in text space per unit of font size.
    pub fn width(&self, code: u32) -> f64 {
        if self.composite {
            let cid = self.cid(code);
            let w = self.cid_widths.get(&cid).copied().or_else(|| self.cid_ranges.iter().find(|(a, b, _)| cid >= *a && cid <= *b).map(|r| r.2));
            return w.unwrap_or(self.default) * self.scale;
        }
        if let Some(w) = code.checked_sub(self.first).and_then(|i| self.widths.get(i as usize)) {
            return w * self.scale;
        }
        match &self.std14 {
            Some(Std14::Symbol) => by_code(&crate::core_widths::SYMBOL, code),
            Some(Std14::ZapfDingbats) => by_code(&crate::core_widths::ZAPF_DINGBATS, code),
            Some(font) => font.advance(self.unicode.encoding.get(&code).and_then(|t| t.chars().next()).unwrap_or(' ')).unwrap_or_default(),
            None => self.default * self.scale,
        }
    }

    /// Where `code` goes in vertical writing, or `None` when the font writes along the line.
    pub fn vertical(&self, code: u32) -> Option<Vertical> {
        if !self.vertical {
            return None;
        }
        let cid = self.cid(code);
        let own = self.vertical_ranges.iter().find(|(a, b, _)| cid >= *a && cid <= *b).map(|r| r.2);
        let [advance, x, y] = own.unwrap_or([self.vertical_default.1, self.width(code) / self.scale / 2.0, self.vertical_default.0]);
        Some(Vertical { advance: advance * self.scale, origin: (x * self.scale, y * self.scale) })
    }

    /// Word spacing applies to the single-byte code 32 (§9.3.3).
    pub fn is_space(&self, code: u32, len: usize) -> bool {
        code == 32 && len == 1
    }
}

impl Metrics {
    /// The text a string shows (codes without a known meaning are left out).
    pub fn decode(&self, s: &[u8]) -> String {
        self.codes(s).into_iter().filter_map(|(c, _)| self.text_of(c)).collect()
    }

    /// The Unicode text of one code, if known.
    #[inline]
    pub fn text_of(&self, code: u32) -> Option<Cow<'_, str>> {
        self.unicode.text(code).or_else(|| self.meant_by(code))
    }

    /// The text of a code the font's `ToUnicode` map does not name, from its CMap or its CID.
    fn meant_by(&self, code: u32) -> Option<Cow<'_, str>> {
        match &self.meaning {
            Meaning::Unknown => None,
            Meaning::Unicode(cmap) => cmap.character(code).map(|c| c.to_string().into()),
            Meaning::Collection(family) => {
                // CID 0 is the glyph for what the font does not have.
                let cid = self.known_cid(code).filter(|cid| *cid != 0)?;
                Some(match characters(family)?.lookup_bf_string(cid)? {
                    BfString::Char(c) => c.to_string().into(),
                    BfString::String(s) => s.into(),
                })
            }
        }
    }

    /// The text of `code` where the font's `ToUnicode` map names it, and not only its encoding.
    pub fn mapped_text_of(&self, code: u32) -> Option<Cow<'_, str>> {
        self.unicode.mapped(code)
    }

    /// Every character the font's `ToUnicode` map names, in at most as many codes as two bytes have.
    pub fn mapped_characters(&self) -> std::collections::BTreeSet<char> {
        let ranges = self.unicode.ranges.iter().flat_map(|range| (range.lo..=range.hi).map(|code| range.text_at(code)));
        let mut characters: std::collections::BTreeSet<char> = self.unicode.explicit.values().flat_map(|(_, text)| text.chars()).collect();
        characters.extend(ranges.take(1 << 16).flat_map(|text| text.chars().collect::<Vec<_>>()));
        characters
    }

    /// The glyphs of a composite font that have a width of their own: those its text shows, as programs
    /// that write a PDF have it.
    pub fn cids_with_widths(&self) -> impl Iterator<Item = u32> {
        let ranges = self.cid_ranges.iter().flat_map(|(first, last, _)| *first..=*last);
        self.cid_widths.keys().copied().chain(ranges).take(1 << 16)
    }

    /// Whether the font has a glyph for `code` (subset fonts lack the glyphs they don't use).
    fn has_glyph(&self, code: u32) -> bool {
        if self.composite {
            let cid = self.cid(code);
            return self.cid_widths.contains_key(&cid) || self.cid_ranges.iter().any(|(a, b, _)| cid >= *a && cid <= *b) || !self.subset;
        }
        match code.checked_sub(self.first).and_then(|i| self.widths.get(i as usize)) {
            Some(w) => *w > 0.0 || code == 32,
            None => self.widths.is_empty() && !self.subset,
        }
    }

    /// Whether `code` shows exactly `c` and has a glyph for it.
    fn shows(&self, code: u32, c: char) -> bool {
        self.unicode.text(code).is_some_and(|t| t.chars().eq(std::iter::once(c))) && self.has_glyph(code)
    }

    /// The bytes that show `text` in this font, or `None` if some character has no code or
    /// no glyph in it (the caller then substitutes another font).
    pub fn encode(&self, text: &str) -> Option<Vec<u8>> {
        // The lowest code showing each wanted character. Explicit entries and the encoding are
        // checked one by one; each range is asked for the wanted characters it can show.
        let wanted: HashSet<char> = text.chars().collect();
        let mut reverse: HashMap<char, u32> = HashMap::new();
        for (&code, (_, t)) in &self.unicode.explicit {
            if let Some(c) = only_char(t)
                && wanted.contains(&c)
                && self.shows(code, c)
            {
                keep(&mut reverse, c, code);
            }
        }
        for (&code, t) in &self.unicode.encoding {
            if let Some(c) = only_char(t)
                && wanted.contains(&c)
                && self.shows(code, c)
            {
                keep(&mut reverse, c, code);
            }
        }
        for range in &self.unicode.ranges {
            for &c in &wanted {
                if let Some(code) = range.first_code(c, |m| self.shows(m, c)) {
                    keep(&mut reverse, c, code);
                }
            }
        }
        let mut out = Vec::with_capacity(text.len() * self.code_len);
        for ch in text.chars() {
            let code = *reverse.get(&ch)?;
            let bytes = code.to_be_bytes();
            let named = self.named.as_ref().and_then(|map| map.find(code)).map(|(_, len)| len);
            let len = named.or_else(|| Some(self.meaning.unicode()?.len_of(code))).unwrap_or(self.code_len);
            out.extend_from_slice(&bytes[4 - len.clamp(1, 4)..]);
        }
        Some(out)
    }
}

/// The UTF-16 code units of CMap hex bytes.
fn code_units(b: &[u8]) -> Vec<u16> {
    b.chunks(2).map(|c| u16::from_be_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect()
}

/// UTF-16BE (with surrogates) from CMap hex bytes.
fn utf16(b: &[u8]) -> String {
    String::from_utf16_lossy(&code_units(b))
}

/// The character `s` is made of, if it is exactly one.
fn only_char(s: &str) -> Option<char> {
    let mut chars = s.chars();
    let c = chars.next()?;
    chars.next().is_none().then_some(c)
}

/// Keeps the lowest code found for `c`.
fn keep(reverse: &mut HashMap<char, u32>, c: char, code: u32) {
    reverse.entry(c).and_modify(|r| *r = (*r).min(code)).or_insert(code);
}

/// Spends `cost` of the budget; `false` when less is left.
fn spend(budget: &mut usize, cost: usize) -> bool {
    let Some(left) = budget.checked_sub(cost) else { return false };
    *budget = left;
    true
}

/// Adds an explicit mapping; `false` once the budget is spent.
fn add_explicit(out: &mut Unicode, budget: &mut usize, seq: &mut u32, code: u32, text: String) -> bool {
    if !spend(budget, 1) {
        return false;
    }
    *seq = seq.saturating_add(1);
    out.explicit.insert(code, (*seq, text));
    true
}

/// Adds a sequential range, which covers at least two codes and so costs two; `false` once the budget is spent.
fn add_range(out: &mut Unicode, budget: &mut usize, seq: &mut u32, lo: u32, hi: u32, units: Box<[u16]>) -> bool {
    if !spend(budget, 2) {
        return false;
    }
    *seq = seq.saturating_add(1);
    out.ranges.push(BfRange { lo, hi, seq: *seq, units });
    true
}

/// For each stretch of codes, from its first code on, the latest-declared range covering it (`None`
/// where no range does), sorted by code; a lookup is one binary search over it.
fn cover_index(ranges: &[BfRange]) -> Vec<(u64, Option<usize>)> {
    // Openings (first code, record) and closings (one past the last code), each in code order. The cover
    // can only change at one of their codes, so the sweep visits those codes in order.
    let mut opens: Vec<(u32, u32)> = ranges.iter().enumerate().map(|(i, r)| (r.lo, i as u32)).collect();
    opens.sort_unstable();
    let mut closes: Vec<u64> = ranges.iter().map(|r| u64::from(r.hi) + 1).collect();
    closes.sort_unstable();
    // Records that have opened and not yet closed; the top is the latest declared one.
    let mut open: BinaryHeap<u32> = BinaryHeap::new();
    let mut cover: Vec<(u64, Option<usize>)> = Vec::new();
    let (mut next_open, mut next_close) = (0, 0);
    loop {
        let p = match (opens.get(next_open), closes.get(next_close)) {
            (Some(&(lo, _)), Some(&end)) => u64::from(lo).min(end),
            (Some(&(lo, _)), None) => u64::from(lo),
            (None, Some(&end)) => end,
            (None, None) => break,
        };
        while let Some(&(lo, record)) = opens.get(next_open)
            && u64::from(lo) <= p
        {
            open.push(record);
            next_open += 1;
        }
        while closes.get(next_close).is_some_and(|&end| end <= p) {
            next_close += 1;
        }
        while open.peek().is_some_and(|&top| ranges.get(top as usize).is_none_or(|r| u64::from(r.hi) < p)) {
            open.pop();
        }
        let winner = open.peek().map(|&top| top as usize);
        if cover.last().map(|&(_, w)| w) != Some(winner) {
            cover.push((p, winner));
        }
    }
    cover
}

/// One bit for each code below 65 536 in `codes`; empty when there is none.
/// Sized to the highest such code, so a font with a few low codes costs a few words, not 8 KB.
fn bit_set_below_64k(codes: impl Iterator<Item = u32>) -> Vec<u64> {
    let low: Vec<u32> = codes.filter(|&code| code < 0x1_0000).collect();
    let Some(&max) = low.iter().max() else { return Vec::new() };
    let mut bits = vec![0u64; max as usize / 64 + 1];
    for code in low {
        if let Some(word) = bits.get_mut(code as usize / 64) {
            *word |= 1u64 << (code % 64);
        }
    }
    bits
}

/// The latest-declared range covering each code below 65 536, read off the stretches of `cover`; empty
/// when no range covers such a code. The stretches are disjoint, so this takes at most 65 536 steps
/// however many ranges there are.
///
/// The table ends with the last covered code: a code past it has no covering range, and a font whose
/// ranges cover a few low codes costs that many entries, not a fixed 256 KB.
fn owners_below_64k(cover: &[(u64, Option<usize>)]) -> Vec<u32> {
    let stretch_end = |i: usize| cover.get(i + 1).map_or(0x1_0000, |&(next, _)| next.min(0x1_0000));
    let len = cover
        .iter()
        .enumerate()
        .filter(|&(_, &(start, winner))| winner.is_some() && start < 0x1_0000)
        .map(|(i, _)| stretch_end(i))
        .max()
        .unwrap_or(0);
    let mut owner = vec![u32::MAX; usize::try_from(len).unwrap_or(0)];
    for (i, &(start, winner)) in cover.iter().enumerate() {
        let Some(record) = winner else { continue };
        // Record indices are below MAX_CMAP_ENTRIES, which fits in a u32.
        let record = record as u32;
        for code in start..stretch_end(i) {
            if let Some(slot) = owner.get_mut(code as usize) {
                *slot = record;
            }
        }
    }
    owner
}

/// `bfchar`/`bfrange` entries of a ToUnicode CMap, at most [`MAX_CMAP_ENTRIES`] mappings of them.
fn parse_to_unicode(data: &[u8], out: &mut Unicode) {
    parse_to_unicode_within(data, out, MAX_CMAP_ENTRIES);
}

/// [`parse_to_unicode`] with `budget` explicit entries, so tests can use a small one.
fn parse_to_unicode_within(data: &[u8], out: &mut Unicode, mut budget: usize) {
    let mut seq = 0u32;
    let mut toks = Lexer::new(data);
    'scan: while let Some(t) = toks.next() {
        match t {
            Tok::Word(b"beginbfchar") => {
                while let Some([c, u]) = entry(&mut toks, b"endbfchar") {
                    if let (Tok::Hex(Some(c)), Tok::Hex(Some(u))) = (c, u) {
                        let added = add_explicit(out, &mut budget, &mut seq, be(&c), utf16(&u));
                        if !added {
                            break 'scan;
                        }
                    }
                }
            }
            Tok::Word(b"beginbfrange") => {
                while let Some([lo, hi, dst]) = entry(&mut toks, b"endbfrange") {
                    let (Tok::Hex(Some(lo)), Tok::Hex(Some(hi))) = (lo, hi) else { break };
                    let (lo, hi) = (be(&lo), be(&hi));
                    match dst {
                        // One destination per code, from `lo` up to `hi`.
                        Tok::Open => {
                            let mut code = (hi >= lo).then_some(lo);
                            for t in toks.by_ref() {
                                let Some(c) = code else {
                                    if t == Tok::Close {
                                        break;
                                    }
                                    continue;
                                };
                                match t {
                                    Tok::Close => break,
                                    Tok::Hex(Some(u)) => {
                                        let added = add_explicit(out, &mut budget, &mut seq, c, utf16(&u));
                                        if !added {
                                            break 'scan;
                                        }
                                    }
                                    // A bad entry still stands for its code.
                                    _ => {}
                                }
                                code = c.checked_add(1).filter(|c| *c <= hi);
                            }
                        }
                        Tok::Hex(Some(u)) if hi >= lo && hi - lo < 65536 => {
                            let added = if lo == hi {
                                add_explicit(out, &mut budget, &mut seq, lo, utf16(&u))
                            } else {
                                add_range(out, &mut budget, &mut seq, lo, hi, code_units(&u).into_boxed_slice())
                            };
                            if !added {
                                break 'scan;
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    out.cover = cover_index(&out.ranges);
    out.low = owners_below_64k(&out.cover);
    out.explicit_low = bit_set_below_64k(out.explicit.keys().copied());
}

/// A glyph name's Unicode (Annex D names, `uniXXXX`, `uXXXX[XX]`, single letters). The glyphs of
/// ZapfDingbats have names that mean something in that font only: [`Signs::glyph_unicode`].
pub fn glyph_unicode(name: &str) -> Option<char> {
    if let Ok(i) = crate::encodings::NAMES.binary_search_by(|(n, _)| (*n).cmp(name)) {
        return char::from_u32(crate::encodings::NAMES[i].1);
    }
    let hex = name.strip_prefix("uni").filter(|h| h.len() == 4).or_else(|| name.strip_prefix('u').filter(|h| (4..=6).contains(&h.len())))?;
    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
}

/// The program of a simple font the file holds, decoded; `None` for one it only names.
fn font_program(doc: &Document, font: &Dict) -> Option<Vec<u8>> {
    let descriptor = dict(doc, font.get(b"FontDescriptor"))?;
    let program = PROGRAMS.iter().find_map(|key| descriptor.get(key))?;
    match &*doc.resolve(program) {
        Object::Stream(program) => program.decoded().ok().filter(|data| !data.is_empty()),
        _ => None,
    }
}

/// Code → Unicode for a font: its ToUnicode CMap, else (simple fonts) its encoding.
fn unicode_map(doc: &Document, font: &Dict, composite: bool) -> Unicode {
    let mut out = Unicode::default();
    if !composite {
        let enc = font.get(b"Encoding").map(|e| doc.resolve(e));
        let base_name = match enc.as_deref() {
            Some(Object::Name(n)) => Some(n.clone()),
            Some(Object::Dict(d)) => d.name(b"BaseEncoding").map(<[u8]>::to_vec),
            _ => None,
        };
        let signs = font.name(b"BaseFont").and_then(Signs::named);
        let named = |name: &str| signs.map_or_else(|| glyph_unicode(name), |signs| signs.glyph_unicode(name));
        let table: &[u32; 256] = match base_name.as_deref() {
            Some(b"WinAnsiEncoding") => &crate::encodings::WIN_ANSI,
            Some(b"MacRomanEncoding") => &crate::encodings::MAC_ROMAN,
            _ => &crate::encodings::STANDARD,
        };
        let latin = || (0..=u8::MAX).zip(table).map(|(code, u)| (code, char::from_u32(*u).filter(|_| *u != 0))).collect();
        // A symbolic TrueType font is drawn by its program's own codes, whatever encoding the file says.
        let symbolic = || dict(doc, font.get(b"FontDescriptor")).is_none_or(|descriptor| descriptor_flags(doc, &descriptor) & NONSYMBOLIC == 0);
        let meanings: Vec<(u8, Option<char>)> = match (signs, signs.and_then(|_| font_program(doc, font))) {
            // What such a font is drawn with has no letters, whatever encoding the file says.
            (Some(signs), None) => (0..=u8::MAX).map(|code| (code, signs.unicode(code))).collect(),
            (Some(signs), Some(program)) if crate::program::has_codes_of_its_own(&program) && symbolic() => {
                (0..=u8::MAX).map(|code| (code, signs.unicode(code))).collect()
            }
            // The program in the file decides what is drawn, and a name is no evidence against it.
            (Some(_), Some(program)) if base_name.is_none() => {
                let names = built_in_names(&program);
                if names.is_empty() { latin() } else { names.iter().map(|(code, name)| (*code, named(name))).collect() }
            }
            _ => latin(),
        };
        for (code, c) in meanings {
            if let Some(c) = c {
                out.encoding.insert(u32::from(code), c.to_string());
            }
        }
        if let Some(Object::Dict(d)) = enc.as_deref()
            && let Some(diffs) = d.get(b"Differences").map(|x| doc.resolve(x)).and_then(|x| x.as_array().cloned())
        {
            let mut code = 0u32;
            for item in diffs {
                match &item {
                    // Out-of-range codes map nothing a simple font can show.
                    Object::Int(n) => code = u32::try_from((*n).max(0)).unwrap_or(u32::MAX),
                    Object::Name(n) => {
                        let name = String::from_utf8_lossy(n);
                        match named(&name) {
                            Some(c) => out.encoding.insert(code, c.to_string()),
                            None => out.encoding.remove(&code),
                        };
                        code = code.saturating_add(1);
                    }
                    _ => {}
                }
            }
        }
    }
    if let Some(Object::Stream(s)) = font.get(b"ToUnicode").map(|t| doc.resolve(t)).as_deref()
        && let Ok(data) = s.decoded()
    {
        parse_to_unicode(&data, &mut out);
        if let Some(signs) = font.name(b"BaseFont").and_then(Signs::named) {
            out.name_signs(signs);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use kition_pdf_cos::{Dict, Document, Object, PdfString, Stream};

    use super::*;
    use crate::{ProgramGlyph, Segment, type1c};

    /// A font whose ranges cover a few low codes keeps tables that size, not a fixed 64k-entry one.
    #[test]
    fn low_code_tables_end_with_the_last_covered_code() {
        // One range over codes 0x20..=0x21, then nothing.
        let cover = [(0x20u64, Some(0usize)), (0x22, None)];
        let owner = super::owners_below_64k(&cover);
        assert_eq!(owner.len(), 0x22);
        assert_eq!((owner[0x1F], owner[0x20], owner[0x21]), (u32::MAX, 0, 0));
        assert!(super::owners_below_64k(&[(0x2_0000, Some(0))]).is_empty(), "no code below 65 536");
        let bits = super::bit_set_below_64k([3u32, 130, 0x2_0000].into_iter());
        assert_eq!(bits.len(), 3);
        assert_eq!((bits[0], bits[2]), (1 << 3, 1 << 2));
        assert!(super::bit_set_below_64k([0x1_0000u32].into_iter()).is_empty());
    }

    fn font(doc: &mut Document, entries: Vec<(&str, Object)>) -> Dict {
        let mut d = Dict::new();
        d.set(b"Type".to_vec(), Object::name("Font"));
        for (k, v) in entries {
            d.set(k.as_bytes().to_vec(), v);
        }
        let _ = doc;
        d
    }

    fn metrics_with_flags(flags: Option<Object>) -> Metrics {
        let mut doc = Document::new_empty();
        let mut descriptor = Dict::new();
        if let Some(flags) = flags {
            descriptor.set(b"Flags".to_vec(), flags);
        }
        let font = font(&mut doc, vec![("Subtype", Object::name("TrueType")), ("FontDescriptor", Object::Dict(descriptor))]);
        Metrics::from_dict(&doc, &font)
    }

    #[test]
    fn font_descriptor_flags_stay_within_the_u32_domain() {
        let valid = metrics_with_flags(Some(Object::Int(64 | 262_144)));
        assert!(valid.italic && valid.bold);

        for flags in [Some(Object::Int(-1)), Some(Object::Int(4_294_967_296)), Some(Object::Bool(true)), None] {
            let metrics = metrics_with_flags(flags);
            assert!(!metrics.italic && !metrics.bold);
        }
    }

    /// A program of TrueType tables that says how heavy its face is: `OS/2` with the number `class`, and `head` with `style`.
    fn truetype(class: Option<u16>, style: u16) -> Vec<u8> {
        let mut head = vec![0u8; 54];
        head[44..46].copy_from_slice(&style.to_be_bytes());
        let os2 = class.map(|class| {
            let mut os2 = vec![0u8; 78];
            os2[4..6].copy_from_slice(&class.to_be_bytes());
            os2
        });
        let tables: Vec<(&[u8], Vec<u8>)> = os2.into_iter().map(|os2| (&b"OS/2"[..], os2)).chain([(&b"head"[..], head)]).collect();
        let mut out = vec![0, 1, 0, 0, 0, tables.len() as u8, 0, 0, 0, 0, 0, 0];
        let mut at = out.len() + tables.len() * 16;
        for (tag, table) in &tables {
            out.extend(tag.iter().chain(&[0; 4]).chain(&(at as u32).to_be_bytes()).chain(&(table.len() as u32).to_be_bytes()));
            at += table.len();
        }
        out.extend(tables.into_iter().flat_map(|(_, table)| table));
        out
    }

    /// A compact program of one glyph with the weight `word`, a string of its own.
    fn compact(word: &str) -> Vec<u8> {
        let index = |item: &[u8]| [&[0, 1, 1, 1, item.len() as u8 + 1], item].concat();
        let head = [&[1, 0, 4, 1][..], &index(b"F")].concat();
        let strings = index(word.as_bytes());
        // Weight (the first string that is no standard one) and where the charstrings are, in three bytes each.
        let charstrings = head.len() + 5 + 8 + strings.len() + 2;
        let top = [&[28, 1, 135, 4, 28, 0, charstrings as u8, 17][..]].concat();
        [head, index(&top), strings, vec![0, 0], index(&[14])].concat()
    }

    /// A compact program of one glyph that says of its weight nothing but the width of its stems; `part`: as those of composite
    /// fonts do, in the first of its parts.
    fn compact_stems(width: u8, part: bool) -> Vec<u8> {
        let index = |item: &[u8]| [&[0, 1, 1, 1, item.len() as u8 + 1], item].concat();
        // Numbers of the same length whatever they are; `StdVW` is the eleventh operator.
        let number = |n: usize| [28, (n >> 8) as u8, n as u8];
        let private = [&number(usize::from(width))[..], &[11]].concat();
        let private_at = |at: usize| [&number(private.len())[..], &number(at), &[18]].concat();
        // The registry, the ordering and the supplement of the characters begin the dictionary of a composite font.
        let top = |charstrings: usize, more: usize| {
            let more = if part { [&number(more)[..], &[12, 36]].concat() } else { private_at(more) };
            let ros: &[u8] = if part { &[28, 1, 135, 28, 1, 135, 139, 12, 30] } else { &[] };
            [ros, &number(charstrings)[..], &[17], &more].concat()
        };
        let head = |top: &[u8]| [&[1, 0, 4, 1][..], &index(b"F"), &index(top), &index(b"x"), &[0, 0]].concat();
        let at = head(&top(0, 0)).len();
        let glyph = index(&[14]);
        let parts = if part { index(&private_at(0)) } else { Vec::new() };
        let more = at + glyph.len();
        let parts = if part { index(&private_at(more + parts.len())) } else { parts };
        [head(&top(at, more)), glyph, parts, private].concat()
    }

    /// A Type 1 program that says of its weight nothing but the width of its stems, in a grid of `em` units; `hex`: with its
    /// private part in digits.
    fn type1_stems(width: f64, em: f64, hex: bool) -> Vec<u8> {
        let mut key = 55665u16;
        let private = format!("????dup /Private 8 dict dup begin /BlueValues [-20 0] def /StdVW [{width} ] def /Subrs 0 array");
        let sealed = private.bytes().map(|byte| {
            let sealed = byte ^ (key >> 8) as u8;
            key = u16::from(sealed).wrapping_add(key).wrapping_mul(52845).wrapping_add(22719);
            sealed
        });
        let sealed: Vec<u8> = if hex { sealed.flat_map(|byte| format!("{byte:02X}").into_bytes()).collect() } else { sealed.collect() };
        [format!("%!PS-AdobeFont-1.0: F\n/FontMatrix [{} 0 0 {0} 0 0] readonly def\ncurrentfile eexec\n", 1.0 / em).into_bytes(), sealed].concat()
    }

    /// Whether the face of a font `name` is bold that its descriptor describes as `said`, with its program in the file: as a
    /// simple font, and as what a composite one is made of.
    fn face(name: &str, said: &[(&str, i64)], program: Option<(&str, Vec<u8>)>) -> [Option<bool>; 2] {
        let mut doc = Document::new_empty();
        let mut descriptor = Dict::new();
        for (key, value) in said {
            descriptor.set(key.as_bytes().to_vec(), Object::Int(*value));
        }
        if let Some((key, program)) = program {
            let program = doc.add(Object::Stream(Stream::from_raw(Dict::new(), program)));
            descriptor.set(key.as_bytes().to_vec(), Object::Ref(program));
        }
        let of = |doc: &mut Document, subtype: &str, more: (&str, Object)| {
            font(doc, vec![("Subtype", Object::name(subtype)), ("BaseFont", Object::name(name)), more])
        };
        let simple = of(&mut doc, "Type1", ("FontDescriptor", Object::Dict(descriptor)));
        let composite = of(&mut doc, "Type0", ("DescendantFonts", Object::Array(vec![Object::Dict(simple.clone())])));
        [simple, composite].map(|font| bold_face(&doc, &font))
    }

    /// The program in the file says it, and its stems where it has no word for it: what the descriptor says of the stems of
    /// such a font is the width of its letters in the files of some programs, and is as wide for a plain face.
    #[test]
    fn a_face_with_its_program_is_bold_by_the_stems_of_the_program_alone() {
        let plain = type1_stems(69.0, 1000.0, false);
        for (name, stem, key, program, expected) in [
            ("ABCDEF+CMR10", 118, "FontFile3", compact_stems(69, false), Some(false)),
            ("ABCDEF+CMR10", 118, "FontFile3", compact_stems(69, true), Some(false)),
            ("ABCDEF+CMR10", 118, "FontFile", plain.clone(), Some(false)),
            ("ABCDEF+CMR10", 118, "FontFile", type1_stems(69.0, 1000.0, true), Some(false)),
            ("ABCDEF+CMBX10", 108, "FontFile3", compact_stems(114, false), Some(true)),
            ("ABCDEF+CMBX10", 108, "FontFile3", compact_stems(114, true), Some(true)),
            ("ABCDEF+CMBX10", 80, "FontFile", type1_stems(114.0, 1000.0, false), Some(true)),
            ("ABCDEF+NimbusRomNo9L-Medi", 80, "FontFile", type1_stems(140.0, 1000.0, false), Some(true)),
            // In thousandths of an em, whatever the grid is.
            ("Inter", 118, "FontFile", type1_stems(141.0, 2000.0, false), Some(false)),
            ("Inter", 118, "FontFile", type1_stems(290.0, 2000.0, false), Some(true)),
            // Between the widths of plain faces and those of bold ones it is not known, and a middle weight is neither.
            ("Inter", 118, "FontFile3", compact_stems(100, false), None),
            ("Inter-Medium", 118, "FontFile3", compact_stems(114, false), None),
            ("LMRoman12-Regular", 118, "FontFile3", compact_stems(100, false), Some(false)),
            // The program says nothing, says no width, or is not to be read: it is not known, whatever the descriptor says.
            ("ABCDEF+CMR10", 118, "FontFile3", compact(" "), None),
            ("ABCDEF+CMR10", 118, "FontFile3", compact_stems(0, false), None),
            ("ABCDEF+CMR10", 118, "FontFile", plain[..120].to_vec(), None),
            ("ABCDEF+CMR10", 118, "FontFile", Vec::new(), None),
        ] {
            assert_eq!(face(name, &[("StemV", stem)], Some((key, program))), [expected; 2], "{name} {stem} {key}");
        }
        // Without a program the stems are all there is, but they make no font bold whose name says another weight.
        for (name, expected) in [
            ("CMBX10", Some(true)),
            ("LMRoman12-Regular", Some(false)),
            ("Inter-Book", Some(false)),
            ("Inter-Medium", None),
            ("InterMedium", None),
            ("InterRoman", None),
        ] {
            assert_eq!(face(name, &[("StemV", 118)], None), [expected; 2], "{name}");
        }
    }

    /// A font is bold, or plain, as its file says it, in whichever place: one that says neither is not taken for plain.
    #[test]
    fn a_face_is_bold_by_its_descriptor_its_program_or_its_stems() {
        let type1 = |word: &str| {
            format!("%!PS-AdobeFont-1.0: F\n/FontInfo 9 dict dup begin\n/Weight ({word}) readonly def\nend readonly def\ncurrentfile eexec\n")
                .into_bytes()
        };
        let [bold, medium, light] = ["Bold", "Medium", "Light"].map(type1);
        let (stem, weight) = (|width: i64| ("StemV", width), |weight: i64| ("FontWeight", weight));
        for (name, said, program, expected) in [
            // What typesetting programs write: no weight, and the stems as they are.
            ("ABCDEF+CMBX10", vec![stem(114)], Some(("FontFile", bold.clone())), Some(true)),
            ("ABCDEF+CMR10", vec![stem(69)], Some(("FontFile", medium.clone())), Some(false)),
            ("ABCDEF+NimbusRomNo9L-Medi", vec![stem(140)], Some(("FontFile", medium.clone())), Some(true)),
            ("ABCDEF+SFBX1000", vec![stem(50)], Some(("FontFile", bold)), Some(true)),
            ("CMBX12", vec![stem(109)], None, Some(true)),
            ("Inter", vec![stem(140)], Some(("FontFile", light)), Some(false)),
            ("CMBX10", vec![], Some(("FontFile3", compact("Bold"))), Some(true)),
            ("CMR10", vec![], Some(("FontFile3", compact("Regular"))), Some(false)),
            ("Inter", vec![stem(80)], Some(("FontFile2", truetype(Some(700), 0))), Some(true)),
            ("Inter", vec![stem(150)], Some(("FontFile2", truetype(Some(400), 0))), Some(false)),
            ("Inter", vec![stem(80)], Some(("FontFile2", truetype(None, 1))), Some(true)),
            ("Inter", vec![], Some(("FontFile2", truetype(None, 2))), Some(false)),
            // The descriptor and the name say it by themselves.
            ("CMBX10", vec![stem(114), weight(400)], None, Some(false)),
            ("Inter", vec![weight(600)], None, Some(true)),
            ("Lora-SemiBoldItalic", vec![], None, Some(true)),
            ("Lora-Italic", vec![], None, Some(false)),
            ("TimesNewRomanPSMT", vec![stem(80)], None, Some(false)),
            // Nothing says it: a number many programs write for any font, the width of a letter, a damaged program.
            ("CMBX10", vec![], None, None),
            ("CMR10", vec![stem(80)], None, None),
            ("Inter", vec![stem(278)], None, None),
            ("Inter-Medium", vec![stem(80)], Some(("FontFile", medium[..40].to_vec())), None),
            ("Inter-Medium", vec![], Some(("FontFile", medium)), None),
        ] {
            let mut doc = Document::new_empty();
            let mut descriptor = Dict::new();
            for (key, value) in &said {
                descriptor.set(key.as_bytes().to_vec(), Object::Int(*value));
            }
            if let Some((key, program)) = &program {
                let program = doc.add(Object::Stream(Stream::from_raw(Dict::new(), program.clone())));
                descriptor.set(key.as_bytes().to_vec(), Object::Ref(program));
            }
            let of = |doc: &mut Document, subtype: &str, more: (&str, Object)| {
                font(doc, vec![("Subtype", Object::name(subtype)), ("BaseFont", Object::name(name)), more])
            };
            let simple = of(&mut doc, "Type1", ("FontDescriptor", Object::Dict(descriptor)));
            assert_eq!(bold_face(&doc, &simple), expected, "{name} {said:?}");
            // And as what a composite font is made of.
            let composite = of(&mut doc, "Type0", ("DescendantFonts", Object::Array(vec![Object::Dict(simple)])));
            assert_eq!(bold_face(&doc, &composite), expected, "{name} {said:?}, composite");
        }
    }

    #[test]
    fn type3_descriptor_names_the_font_without_changing_its_metrics() {
        let mut doc = Document::new_empty();
        let mut f = font(
            &mut doc,
            vec![
                ("Subtype", Object::name("Type3")),
                (
                    "FontMatrix",
                    Object::Array(vec![Object::Real(0.001), Object::Int(0), Object::Int(0), Object::Real(0.001), Object::Int(0), Object::Int(0)]),
                ),
                ("FontBBox", Object::Array(vec![Object::Int(0), Object::Int(-300), Object::Int(1000), Object::Int(1000)])),
            ],
        );
        let before = Metrics::from_dict(&doc, &f);
        let mut descriptor = Dict::new();
        descriptor.set(b"Type".to_vec(), Object::name("FontDescriptor"));
        descriptor.set(b"FontName".to_vec(), Object::name("ExampleMincho-Regular"));
        descriptor.set(b"Flags".to_vec(), Object::Int(6));
        descriptor.set(b"ItalicAngle".to_vec(), Object::Int(0));
        let reference = doc.add(Object::Dict(descriptor));
        f.set(b"FontDescriptor".to_vec(), Object::Ref(reference));
        let after = Metrics::from_dict(&doc, &f);
        assert_eq!(after.base_font, "ExampleMincho-Regular");
        assert_eq!((after.ascent, after.descent, after.scale), (before.ascent, before.descent, before.scale));
        assert!(!after.bold && !after.italic && !after.subset);
        f.set(b"BaseFont".to_vec(), Object::name("ExplicitName"));
        assert_eq!(Metrics::from_dict(&doc, &f).base_font, "ExplicitName", "an explicit BaseFont takes precedence");
    }

    #[test]
    fn simple_fonts_decode_and_encode_through_their_encoding() {
        let mut doc = Document::new_empty();
        let f = font(
            &mut doc,
            vec![("Subtype", Object::name("Type1")), ("BaseFont", Object::name("Helvetica")), ("Encoding", Object::name("WinAnsiEncoding"))],
        );
        let m = Metrics::from_dict(&doc, &f);
        assert_eq!(m.decode(b"Caf\xe9 \x80 \x93x\x94"), "Café € “x”");
        assert_eq!(m.encode("Café €").as_deref(), Some(&b"Caf\xe9 \x80"[..]));
        assert_eq!(m.encode("Ω"), None, "not in WinAnsi");
        // Differences rename codes by glyph name.
        let mut enc = Dict::new();
        enc.set(b"Differences".to_vec(), Object::Array(vec![Object::Int(65), Object::name("eacute"), Object::name("uni03A9")]));
        let f = font(&mut doc, vec![("Subtype", Object::name("Type1")), ("BaseFont", Object::name("Custom")), ("Encoding", Object::Dict(enc))]);
        let m = Metrics::from_dict(&doc, &f);
        assert_eq!(m.decode(b"AB"), "éΩ");
        assert_eq!(m.encode("Ω").as_deref(), Some(&b"B"[..]));
    }

    #[test]
    fn subset_fonts_only_encode_the_glyphs_they_have() {
        let mut doc = Document::new_empty();
        // Widths for a, b only (97, 98); c (99) is 0.
        let widths = Object::Array(vec![Object::Int(500), Object::Int(520), Object::Int(0)]);
        let f = font(
            &mut doc,
            vec![
                ("Subtype", Object::name("TrueType")),
                ("BaseFont", Object::name("ABCDEF+Arial")),
                ("FirstChar", Object::Int(97)),
                ("Widths", widths),
                ("Encoding", Object::name("WinAnsiEncoding")),
            ],
        );
        let m = Metrics::from_dict(&doc, &f);
        assert!(m.subset);
        assert_eq!(m.encode("ab").as_deref(), Some(&b"ab"[..]));
        assert_eq!(m.encode("abc"), None);
    }

    #[test]
    fn composite_fonts_use_to_unicode() {
        let mut doc = Document::new_empty();
        let cmap = b"/CIDInit /ProcSet findresource begin 1 begincodespacerange <0000> <FFFF> endcodespacerange \
            2 beginbfchar <0003> <0020> <0010> <00E9> endbfchar 1 beginbfrange <0024> <0026> <0041> endbfrange \
            1 beginbfrange <0030> <0031> [<0048> <0069>] endbfrange end";
        let tu = doc.add(Object::Stream(Stream::from_raw(Dict::new(), cmap.to_vec())));
        let mut desc = Dict::new();
        desc.set(b"Subtype".to_vec(), Object::name("CIDFontType2"));
        desc.set(
            b"W".to_vec(),
            Object::Array(vec![
                Object::Int(3),
                Object::Array(vec![Object::Int(250)]),
                Object::Int(16),
                Object::Int(16),
                Object::Int(500),
                Object::Int(36),
                Object::Int(49),
                Object::Int(600),
            ]),
        );
        let f = font(
            &mut doc,
            vec![
                ("Subtype", Object::name("Type0")),
                ("BaseFont", Object::name("QWERTY+Noto")),
                ("Encoding", Object::name("Identity-H")),
                ("DescendantFonts", Object::Array(vec![Object::Dict(desc)])),
                ("ToUnicode", Object::Ref(tu)),
            ],
        );
        let m = Metrics::from_dict(&doc, &f);
        assert_eq!(m.decode(&[0, 0x24, 0, 0x25, 0, 3, 0, 0x30, 0, 0x31, 0, 0x10]), "AB Hié");
        assert_eq!(m.encode("Hi A").as_deref(), Some(&[0, 0x30, 0, 0x31, 0, 3, 0, 0x24][..]));
        assert_eq!(m.encode("Z"), None);
    }

    /// A standard font without `/Widths` is as wide as its published metrics say, whatever its kind.
    #[test]
    fn standard_fonts_without_widths_have_their_own() {
        let mut doc = Document::new_empty();
        let mut width = |name: &str, code: u8| {
            let f = font(
                &mut doc,
                vec![("Subtype", Object::name("Type1")), ("BaseFont", Object::name(name)), ("Encoding", Object::name("WinAnsiEncoding"))],
            );
            (Metrics::from_dict(&doc, &f).width(code.into()) * 1000.0).round() as i64
        };
        assert_eq!([width("Helvetica", b'W'), width("Helvetica-Bold", b'W')], [944, 944]);
        assert_eq!([width("Helvetica", b'i'), width("Helvetica-Bold", b'i')], [222, 278]);
        assert_eq!(
            [width("Times-Roman", b'W'), width("Times-Bold", b'W'), width("Times-Italic", b'W'), width("Times-BoldItalic", b'W')],
            [944, 1000, 833, 889]
        );
        assert_eq!([width("Courier", b'i'), width("Courier-BoldOblique", b'W')], [600, 600]);
        assert!((standard_width("Times-Bold", "Wi", 10.0) - 12.78).abs() < 1e-9);
        let own = |name: &str, code: u32| {
            let mut doc = Document::new_empty();
            let f = font(&mut doc, vec![("Subtype", Object::name("Type1")), ("BaseFont", Object::name(name))]);
            (Metrics::from_dict(&doc, &f).width(code) * 1000.0).round() as i64
        };
        assert_eq!([own("Symbol", 0x61), own("ZapfDingbats", 0x34)], [631, 846], "alpha and the heavy check mark");
    }

    /// Symbol and ZapfDingbats read by their own encodings, whether the file names an encoding for them
    /// or not, and by the names of their glyphs.
    #[test]
    fn fonts_of_signs_read_by_their_own_encodings() {
        let mut doc = Document::new_empty();
        let mut signs = |name: &str, encoding: Option<Object>| {
            let encoding = encoding.map(|encoding| ("Encoding", encoding));
            let entries = vec![("Subtype", Object::name("Type1")), ("BaseFont", Object::name(name))];
            let f = font(&mut doc, entries.into_iter().chain(encoding).collect());
            Metrics::from_dict(&doc, &f)
        };
        let differences = |names: &[&str]| {
            let items = std::iter::once(Object::Int(97)).chain(names.iter().map(|name| Object::name(name))).collect();
            let mut encoding = Dict::new();
            encoding.set(b"Differences".to_vec(), Object::Array(items));
            Some(Object::Dict(encoding))
        };
        for (name, encoding) in
            [("Symbol", None), ("ABCDEF+SymbolMT", None), ("SymbolMT", Some("WinAnsiEncoding")), ("Symbol", Some("StandardEncoding"))]
        {
            let m = signs(name, encoding.map(Object::name));
            assert_eq!(m.decode(b"abc \xB3 D"), "αβχ ≥ Δ", "{name} {encoding:?}");
        }
        // Text goes back into the codes that show it; a letter the font does not have has none.
        let m = signs("Symbol", None);
        assert_eq!((m.encode("βα").as_deref(), m.encode("a")), (Some(&b"ba"[..]), None));
        assert_eq!(signs("ZapfDingbats", None).decode(b"4 l"), "✔ ●");
        assert_eq!(signs("Symbol", differences(&["omega", "Omega", "degree"])).decode(b"abcd"), "ωΩ°δ");
        assert_eq!(signs("ZapfDingbats", differences(&["a20", "a71"])).decode(b"abc"), "✔●❃");
        // The names of Symbol's glyphs say the same in every font; those of ZapfDingbats do not.
        assert_eq!(signs("SegoeUISymbol", differences(&["alpha", "summation", "a20"])).decode(b"abcd"), "α∑d");
        assert_eq!(signs("FooDingbats", None).decode(b"4 l"), "4 l", "not every name with the word in it");
    }

    /// A program with the glyphs `names` under the codes from `a` on, by an encoding of its own.
    fn program(names: &[&str]) -> Vec<u8> {
        let outline = vec![Segment::Move([0.0, 0.0]), Segment::Line([500.0, 0.0])];
        let glyphs: Vec<ProgramGlyph> =
            names.iter().map(|name| ProgramGlyph { name: (*name).into(), width: 500.0, outline: outline.clone() }).collect();
        let mut out = type1c("ABCDEF+Held", &glyphs);
        // The box around the glyphs ([0 0 500 0]), which a font may leave out, makes room for where the
        // encoding is.
        let place = out.windows(6).position(|w| w == [139, 139, 248, 136, 139, 5]).unwrap();
        let at = u32::try_from(out.len()).unwrap().to_be_bytes();
        out[place..place + 6].copy_from_slice(&[29, at[0], at[1], at[2], at[3], 16]);
        out.extend([0, u8::try_from(names.len()).unwrap()]);
        out.extend((b'a'..).take(names.len()));
        out
    }

    /// A font whose program is in the file is what the program is: its name makes no signs of letters,
    /// and no letters of its signs.
    #[test]
    fn a_program_in_the_file_says_what_its_signs_are() {
        let mut doc = Document::new_empty();
        let mut read = |name: &str, key: &[u8], data: &[u8], encoding: Option<Object>| {
            let mut descriptor = Dict::new();
            descriptor.set(key.to_vec(), Object::Ref(doc.add(Object::Stream(Stream::from_raw(Dict::new(), data.to_vec())))));
            let entries = vec![("Subtype", Object::name("Type1")), ("BaseFont", Object::name(name)), ("FontDescriptor", Object::Dict(descriptor))];
            let f = font(&mut doc, entries.into_iter().chain(encoding.map(|encoding| ("Encoding", encoding))).collect());
            Metrics::from_dict(&doc, &f)
        };
        let latin = || Some(Object::name("WinAnsiEncoding"));
        let beta = || {
            let mut encoding = Dict::new();
            encoding.set(b"Differences".to_vec(), Object::Array(vec![Object::Int(97), Object::name("beta")]));
            Some(Object::Dict(encoding))
        };
        let signs = program(&["alpha", "Delta", "a"]);
        assert_eq!(read("ABCDEF+Symbol", b"FontFile3", &signs, None).decode(b"abc"), "αΔa");
        assert_eq!(read("ABCDEF+Symbol", b"FontFile3", &signs, beta()).decode(b"abc"), "βΔa");
        assert_eq!(read("ABCDEF+ZapfDingbats", b"FontFile3", &program(&["a20", "a71"]), None).decode(b"ab"), "✔●");
        // A Latin encoding picks the glyphs by the names of letters.
        let letters = read("ABCDEF+Symbol", b"FontFile3", &program(&["c", "b", "a"]), latin());
        assert_eq!((letters.decode(b"abc").as_str(), letters.encode("α")), ("abc", None));
        // Nor does a TrueType program, but one of a symbol font has the font's own codes, whatever the file says.
        for encoding in [None, latin()] {
            assert_eq!(read("ABCDEF+SymbolMT", b"FontFile2", &with_codes(&[0]), encoding).decode(b"abc\xB7"), "αβχ•");
        }
        for encodings in [&[1][..], &[0, 1], &[10]] {
            assert_eq!(read("ABCDEF+SymbolMT", b"FontFile2", &with_codes(encodings), None).decode(b"abc"), "abc", "{encodings:?}");
        }
        assert_eq!(read("ABCDEF+Wingdings", b"FontFile2", &with_codes(&[0]), None).decode(b"abc"), "abc", "its signs are in no standard");
        for encoding in [None, latin()] {
            assert_eq!(read("ABCDEF+SymbolMT", b"FontFile2", b"\0\x01\0\0", encoding).decode(b"abc"), "abc");
        }
        assert_eq!(read("ABCDEF+SymbolMT", b"FontFile2", b"\0\x01\0\0", beta()).decode(b"abc"), "βbc");
        // No program is there: the page is drawn with the standard font.
        assert_eq!(read("ABCDEF+SymbolMT", b"FontFile2", b"", latin()).decode(b"abc"), "αβχ");
    }

    /// The font file of a TrueType font with a character map of each of the Windows `encodings` and nothing in them.
    fn with_codes(encodings: &[u16]) -> Vec<u8> {
        let mut map = [0, u16::try_from(encodings.len()).unwrap()].map(u16::to_be_bytes).concat();
        let tables = u32::try_from(map.len() + encodings.len() * 8).unwrap();
        for encoding in encodings {
            map.extend([3, *encoding].map(u16::to_be_bytes).concat());
            map.extend(tables.to_be_bytes());
        }
        // Format 6: codes from 0 on, none of them.
        map.extend([6, 10, 0, 0, 0].map(u16::to_be_bytes).concat());
        let mut font = [0, 1, 0, 0, 0, 1, 0, 16, 0, 0, 0, 0].to_vec();
        font.extend(b"cmap");
        font.extend([0, 28, u32::try_from(map.len()).unwrap()].map(u32::to_be_bytes).concat());
        font.extend(map);
        font
    }

    /// Some programs write a sign's character as a private one that holds the font's code. It reads as the sign, is
    /// found by it when text is written, and stays as it is in a font whose signs are in no standard.
    #[test]
    fn private_characters_of_a_font_of_signs_are_its_signs() {
        let mut doc = Document::new_empty();
        let mut read = |name: &str, cmap: &[u8]| {
            let map = doc.add(Object::Stream(Stream::from_raw(Dict::new(), cmap.to_vec())));
            let f = font(&mut doc, vec![("Subtype", Object::name("TrueType")), ("BaseFont", Object::name(name)), ("ToUnicode", Object::Ref(map))]);
            Metrics::from_dict(&doc, &f)
        };
        let chars = b"2 beginbfchar <01> <F0B7> <02> <0041> endbfchar";
        let symbol = read("ABCDEF+SymbolMT", chars);
        assert_eq!(symbol.decode(b"\x01\x02"), "•A");
        assert_eq!(symbol.mapped_text_of(1).as_deref(), Some("•"));
        assert_eq!(read("ABCDEF+Wingdings", chars).decode(b"\x01\x02"), "\u{F0B7}A");
        // A range too, and what is declared after it goes before it.
        let ranges = b"1 beginbfchar <12> <0042> endbfchar 1 beginbfrange <10> <14> <F061> endbfrange 1 beginbfchar <11> <0043> endbfchar";
        assert_eq!(read("Symbol", ranges).decode(b"\x10\x11\x12\x13\x14"), "αCχδε");
        assert_eq!(read("Symbol", b"1 beginbfrange <10> <12> <EFFF> endbfrange").decode(b"\x10\x11"), "\u{EFFF}\u{F000}", "no codes of signs");
    }

    fn composite(encoding: &str, w: Vec<Object>, w2: Option<Vec<Object>>) -> Metrics {
        let mut doc = Document::new_empty();
        let mut desc = Dict::new();
        desc.set(b"Subtype".to_vec(), Object::name("CIDFontType0"));
        desc.set(b"W".to_vec(), Object::Array(w));
        if let Some(w2) = w2 {
            desc.set(b"W2".to_vec(), Object::Array(w2));
        }
        let entries = vec![
            ("Subtype", Object::name("Type0")),
            ("BaseFont", Object::name("STSong-Light")),
            ("Encoding", Object::name(encoding)),
            ("DescendantFonts", Object::Array(vec![Object::Dict(desc)])),
        ];
        let f = font(&mut doc, entries);
        Metrics::from_dict(&doc, &f)
    }

    /// Letters are one byte and half an em, Chinese two bytes and a whole one, in the same text.
    #[test]
    fn codes_of_one_and_two_bytes_are_told_apart() {
        let half = |cid: i64| vec![Object::Int(cid), Object::Int(cid + 94), Object::Int(500)];
        // "A", U+5F20 in GBK, "b".
        let text = [b'A', 0xD5, 0xC5, b'b'];
        let m = composite("GBK-EUC-H", half(814), None);
        assert_eq!(m.codes(&text), [(0x41, 1), (0xD5C5, 2), (0x62, 1)]);
        assert_eq!([m.width(0x41), m.width(0xD5C5), m.width(0x62)], [0.5, 1.0, 0.5]);
        assert_eq!(m.vertical(0x41), None);
        let m = composite("90ms-RKSJ-H", half(231), None);
        assert_eq!(m.codes(&[b'A', 0xB1, 0x93, 0xFA]), [(0x41, 1), (0xB1, 1), (0x93FA, 2)], "half-width kana take one byte");
        // Every other predefined CMap, and Identity, takes two.
        assert_eq!(composite("UniGB-UCS2-H", half(1), None).codes(&text).len(), 2);
        assert_eq!(composite("Identity-H", half(1), None).codes(&text).len(), 2);
    }

    /// The widths a font gives are those of CIDs. The predefined CMaps say which CID a code is; a
    /// code they do not have is no CID 0, and its width is not known.
    #[test]
    fn predefined_maps_name_the_glyph_of_every_code() {
        let wide = |cid: i64| vec![Object::Int(cid), Object::Array(vec![Object::Int(2000)])];
        // U+5F20 is CID 4454 of the collection, D5C5 in GBK.
        let m = composite("GBK-EUC-H", wide(0), None);
        assert_eq!([m.width(0xD5C5), m.width(0x41)], [1.0, 1.0], "neither is CID 0");
        assert!(m.knows_width(0xD5C5) && m.knows_width(0x41));
        assert_eq!(composite("GBK-EUC-H", wide(4454), None).width(0xD5C5), 2.0);
        assert_eq!(composite("GBK-EUC-V", wide(4454), None).width(0xD5C5), 2.0, "the map for vertical writing goes on from the other");
        let m = composite("UniGB-UCS2-H", wide(4454), None);
        assert_eq!([m.width(0x5F20), m.width(0x4E00)], [2.0, 1.0]);
        // Hangul is not in the collection, FEFE is no GBK, and nobody knows the third map.
        assert!(m.knows_width(0x5F20) && !m.knows_width(0xC562));
        let m = composite("GBK-EUC-H", wide(0), None);
        assert!(!m.knows_width(0xFEFE));
        assert_eq!(m.codes(&[0xFE, 0xFE, b'A']), [(0xFEFE, 2), (0x41, 1)]);
        assert!(!composite("Unheard-H", wide(0), None).knows_width(0x41));
        assert!(composite("Identity-H", wide(0), None).knows_width(0xFEFE));
    }

    /// A CMap in the file may go on from a predefined one, and names the codes it adds itself.
    #[test]
    fn a_map_in_the_file_goes_on_from_the_one_it_names() {
        let mut doc = Document::new_empty();
        let map = b"/90ms-RKSJ-H usecmap /WMode 0 def 1 begincidrange <F040> <F041> 9000 endcidrange";
        let encoding = doc.add(Object::Stream(Stream::from_raw(Dict::new(), map.to_vec())));
        let mut desc = Dict::new();
        desc.set(b"W".to_vec(), Object::Array(vec![Object::Int(231), Object::Int(632), Object::Int(500)]));
        let descendants = Object::Array(vec![Object::Dict(desc)]);
        let entries = vec![("Subtype", Object::name("Type0")), ("Encoding", Object::Ref(encoding)), ("DescendantFonts", descendants)];
        let f = font(&mut doc, entries);
        let m = Metrics::from_dict(&doc, &f);
        assert_eq!(m.codes(&[b'A', 0xF0, 0x41, 0x93, 0xFA]), [(0x41, 1), (0xF041, 2), (0x93FA, 2)]);
        assert_eq!([m.width(0x41), m.width(0xF041), m.width(0x93FA)], [0.5, 1.0, 1.0]);
        assert_eq!([0x41, 0xF041, 0x93FA, 0xF042].map(|code| m.knows_width(code)), [true, true, true, false]);
    }

    /// A simple font without widths is a standard one, or nobody can say how wide its letters are.
    #[test]
    fn a_font_without_widths_is_a_standard_one_or_unknown() {
        let mut doc = Document::new_empty();
        let mut known = |name: &str, more: Vec<(&str, Object)>| {
            let f = font(&mut doc, [vec![("Subtype", Object::name("TrueType")), ("BaseFont", Object::name(name))], more].concat());
            Metrics::from_dict(&doc, &f).knows_width(0x41)
        };
        assert!(known("Helvetica-Bold", vec![]) && known("ArialMT", vec![]) && known("TimesNewRomanPSMT", vec![]));
        assert!(!known("CorporateSans", vec![]) && !known("ArialNarrow", vec![]));
        assert!(known("CorporateSans", vec![("Widths", Object::Array(vec![Object::Int(500)]))]));
        let mut descriptor = Dict::new();
        descriptor.set(b"FontFile2".to_vec(), Object::Null);
        assert!(!known("ABCDEF+Arial", vec![("FontDescriptor", Object::Dict(descriptor))]), "the font in the file has widths of its own");
    }

    /// A composite font without a `ToUnicode` map, or with only `to_unicode` in it: `encoding` is its
    /// CMap's name and `collection` the registry and ordering its CIDs are said to be of.
    fn unmapped(encoding: &str, collection: Option<(&str, &str)>, to_unicode: Option<&[u8]>) -> Metrics {
        let mut doc = Document::new_empty();
        let mut desc = Dict::new();
        if let Some((registry, ordering)) = collection {
            let mut info = Dict::new();
            info.set(b"Registry".to_vec(), Object::String(PdfString::literal(registry)));
            info.set(b"Ordering".to_vec(), Object::String(PdfString::literal(ordering)));
            desc.set(b"CIDSystemInfo".to_vec(), Object::Dict(info));
        }
        let mut entries = vec![
            ("Subtype", Object::name("Type0")),
            ("BaseFont", Object::name("Any-Light")),
            ("Encoding", Object::name(encoding)),
            ("DescendantFonts", Object::Array(vec![Object::Dict(desc)])),
        ];
        if let Some(map) = to_unicode {
            let map = doc.add(Object::Stream(Stream::from_raw(Dict::new(), map.to_vec())));
            entries.push(("ToUnicode", Object::Ref(map)));
        }
        let f = font(&mut doc, entries);
        Metrics::from_dict(&doc, &f)
    }

    /// A font that names a predefined CMap needs no `ToUnicode` map: its codes are Unicode, or CIDs
    /// of a collection whose characters are known. Their text was unknown, and left out.
    #[test]
    fn codes_of_a_predefined_map_are_read_without_a_to_unicode_map() {
        for direction in ["H", "V"] {
            let read = |map: &str, codes: &[u8]| unmapped(&format!("{map}-{direction}"), None, None).decode(codes);
            assert_eq!(read("UniGB-UCS2", b"\x00A\x5F\x20"), "A\u{5F20}");
            assert_eq!(read("UniJIS-UTF16", b"\x5F\x20\xD8\x42\xDF\x9F\x00b"), "\u{5F20}\u{20B9F}b", "a character in four bytes");
            assert_eq!(read("UniKS-UTF8", "A\u{AC00}\u{20B9F}b".as_bytes()), "A\u{AC00}\u{20B9F}b", "one byte, three and four");
            assert_eq!(read("UniCNS-UTF32", b"\0\0\0A\0\x02\x0B\x9F"), "A\u{20B9F}");
            assert_eq!(read("GBK-EUC", b"A\xD5\xC5b"), "A\u{5F20}b", "one byte and two");
            assert_eq!(read("90ms-RKSJ", b"A\x92\xA3"), "A\u{5F35}");
            assert_eq!(read("ETen-B5", b"A\xB1i"), "A\u{5F35}");
            assert_eq!(read("KSCms-UHC", b"A\xB0\xA1"), "A\u{AC00}");
        }
        let codes = |cmap: UnicodeCMap| cmap.encode("A\u{5F20}\u{20B9F}");
        assert_eq!([UnicodeCMap::Utf8.character(0x00E5_BCA0), UnicodeCMap::Utf8.character(0x41)], [Some('\u{5F20}'), Some('A')]);
        assert_eq!(UnicodeCMap::Utf32.character(0x2_0B9F), Some('\u{20B9F}'));
        assert_eq!([UnicodeCMap::Ucs2.character(0), UnicodeCMap::Utf16.character(0xD842), UnicodeCMap::Utf8.character(0xFF)], [None; 3]);
        assert_eq!(unmapped("UniJIS-UTF16-H", None, None).decode(&codes(UnicodeCMap::Utf16)), "A\u{5F20}\u{20B9F}");
        assert_eq!(unmapped("UniJIS-UTF16-H", None, None).decode(b"\xD8\x42\0A"), "A", "half a pair takes no more than its own bytes");
    }

    /// The CIDs of `Identity-H` are characters only when the font says of which collection.
    #[test]
    fn cids_are_read_only_as_characters_of_a_known_collection() {
        // CID 4454 of Adobe-GB1 is U+5F20; CID 0 is no character.
        let codes = b"\x11\x66\x00\x00";
        assert_eq!(unmapped("Identity-H", Some(("Adobe", "GB1")), None).decode(codes), "\u{5F20}");
        assert_eq!(unmapped("Identity-V", Some(("Adobe", "GB1")), None).decode(codes), "\u{5F20}");
        for collection in [None, Some(("Adobe", "Identity")), Some(("Other", "GB1")), Some(("Adobe", "Other"))] {
            assert_eq!(unmapped("Identity-H", collection, None).decode(codes), "", "{collection:?}");
        }
        // The map names the collection when the font's own entry is of no use.
        assert_eq!(unmapped("GBK-EUC-H", Some(("Adobe", "Identity")), None).decode(b"\xD5\xC5"), "\u{5F20}");
        assert_eq!(unmapped("Unheard-H", None, None).decode(b"\xD5\xC5"), "");
        assert_eq!(unmapped("GBK-EUC-H", None, None).decode(b"\xFE\xFE"), "", "a code the map does not have");
    }

    /// What `ToUnicode` says goes first, and stays the only thing a check of that map sees; a font is
    /// written in only where that map gives the characters' codes.
    #[test]
    fn a_to_unicode_map_goes_before_the_collection() {
        let m = unmapped("GBK-EUC-H", None, Some(b"1 beginbfchar <D5C5> <0058> endbfchar"));
        assert_eq!(m.decode(b"A\xD5\xC5\xD5\xC5"), "AXX");
        assert_eq!([m.mapped_text_of(0xD5C5).as_deref(), m.mapped_text_of(0x41).as_deref()], [Some("X"), None]);
        assert_eq!([m.encode("X"), m.encode("A")], [Some(vec![0xD5, 0xC5]), None]);
        // In codes as long as the named map has them.
        let m = unmapped("UniKS-UTF8-H", None, Some(b"2 beginbfchar <41> <0041> <EAB080> <AC00> endbfchar"));
        assert_eq!(m.encode("A\u{AC00}"), Some(b"A\xEA\xB0\x80".to_vec()));
        let m = unmapped("UniCNS-UTF32-H", None, Some(b"1 beginbfchar <00000041> <0041> endbfchar"));
        assert_eq!(m.encode("A"), Some(b"\0\0\0A".to_vec()));
    }

    /// Text written into such a font takes the bytes its map gives each code.
    #[test]
    fn text_is_written_in_codes_of_one_and_two_bytes() {
        let mut doc = Document::new_empty();
        let to_unicode = b"2 beginbfchar <41> <0041> <D5C5> <5F20> endbfchar";
        let to_unicode = doc.add(Object::Stream(Stream::from_raw(Dict::new(), to_unicode.to_vec())));
        let entries = vec![
            ("Subtype", Object::name("Type0")),
            ("BaseFont", Object::name("STSong-Light")),
            ("Encoding", Object::name("GBK-EUC-H")),
            ("DescendantFonts", Object::Array(vec![Object::Dict(Dict::new())])),
            ("ToUnicode", Object::Ref(to_unicode)),
        ];
        let f = font(&mut doc, entries);
        let m = Metrics::from_dict(&doc, &f);
        let text = [b'A', 0xD5, 0xC5, b'A'];
        assert_eq!(m.decode(&text), "A\u{5F20}A");
        assert_eq!(m.encode("A\u{5F20}A").as_deref(), Some(&text[..]));
    }

    /// Vertical writing goes down by an em unless the font says otherwise, from over the glyph's middle.
    #[test]
    fn vertical_writing_goes_down_the_page() {
        let w2 = vec![Object::Int(7), Object::Int(9), Object::Int(-500), Object::Int(250), Object::Int(700)];
        let m = composite("Identity-V", vec![Object::Int(5), Object::Array(vec![Object::Int(600)])], Some(w2));
        let placed = |cid| {
            let v = m.vertical(cid).unwrap();
            [v.advance, v.origin.0, v.origin.1].map(|n| (n * 1000.0).round() as i64)
        };
        assert_eq!(placed(5), [-1000, 300, 880]);
        assert_eq!(placed(8), [-500, 250, 700]);
    }

    #[test]
    fn glyph_names() {
        assert_eq!(glyph_unicode("quotedblleft"), Some('“'));
        assert_eq!(glyph_unicode("uni20AC"), Some('€'));
        assert_eq!(glyph_unicode("u1F600"), Some('😀'));
        assert_eq!(glyph_unicode("nonsense"), None);
    }

    fn to_unicode(cmap: &[u8]) -> HashMap<u32, String> {
        let mut u = Unicode::default();
        parse_to_unicode(cmap, &mut u);
        let codes: Vec<u32> = u.explicit.keys().copied().chain(u.ranges.iter().flat_map(|r| r.lo..=r.hi)).collect();
        codes.into_iter().filter_map(|c| u.text(c).map(|t| (c, t.into_owned()))).collect()
    }

    #[test]
    fn cmap_tokens_need_no_space_between_them() {
        // Hex strings, brackets and operators may touch; comments and literal strings are skipped.
        let cmap = b"/CIDSystemInfo << /Registry (Adobe (x) \\) beginbfchar) >> def % beginbfchar <0001> <0058>\n\
            2 beginbfchar<0003><0020><0010><00 E9>endbfchar \
            1 beginbfrange<0024><0026><0041>endbfrange 1 beginbfrange<0030><0031>[<0048><0069>]endbfrange";
        let map = to_unicode(cmap);
        let mut got: Vec<_> = map.iter().map(|(c, u)| (*c, u.as_str())).collect();
        got.sort_unstable();
        assert_eq!(got, [(3, " "), (0x10, "é"), (0x24, "A"), (0x25, "B"), (0x26, "C"), (0x30, "H"), (0x31, "i")]);
        let (spaces, cids) = parse_cmap(b"1 begincodespacerange<00><FF>endcodespacerange 1 begincidrange<20><7E>1 endcidrange");
        assert_eq!(spaces, [(1, vec![0], vec![0xff])]);
        assert_eq!(cids, [(0x20, 0x7e, 1)]);
    }

    #[test]
    fn malformed_cmaps_never_panic() {
        // Non-ASCII bytes inside hex strings once split a UTF-8 character and panicked.
        for cmap in [
            "1 beginbfchar <0é0> <0041> <AéB> <0042> endbfchar".as_bytes(),
            "1 beginbfrange <0é0> <00é> <0041> endbfrange".as_bytes(),
            b"1 beginbfchar <0001> <004",
            b"1 beginbfchar <123> <0041> <0002> <zz> <0003> endbfchar",
            b"1 beginbfrange <FFFF> <0001> [<0041>] endbfrange",
            b"1 beginbfrange <0001> <0002> [<0041> (",
            b"1 beginbfrange <0001>",
            b"\xff\xfe beginbfchar \x80<\xc3\xa9> <0041> endbfchar %",
        ] {
            to_unicode(cmap);
            parse_cmap(cmap);
        }
        // Code counters at the top of the range stop instead of overflowing.
        let map = to_unicode(b"1 beginbfrange <FFFFFFFE> <FFFFFFFF> [<0041> <0042> <0043>] endbfrange");
        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&u32::MAX).map(String::as_str), Some("B"));
        // A malformed array entry keeps its place, so the next one maps the next code.
        let map = to_unicode(b"1 beginbfrange <0001> <0003> [<0041> <zz> <0043>] endbfrange");
        assert_eq!((map.get(&2), map.get(&3).map(String::as_str)), (None, Some("C")));
        let mut m = Metrics::fallback();
        (_, m.cid_map) = parse_cmap(b"1 begincidrange <0000> <FFFF> 4294967295 endcidrange");
        assert_eq!(m.cid(5), u32::MAX);
        let mut doc = Document::new_empty();
        let mut enc = Dict::new();
        enc.set(b"Differences".to_vec(), Object::Array(vec![Object::Int(i64::MAX), Object::name("A"), Object::name("B")]));
        let f = font(&mut doc, vec![("Subtype", Object::name("Type1")), ("Encoding", Object::Dict(enc))]);
        assert_eq!(unicode_map(&doc, &f, false).text(u32::MAX).as_deref(), Some("B"));
    }

    #[test]
    fn sequential_ranges_past_the_entry_cap_still_map() {
        // 17 ranges of 65 536 codes: 1 114 112 codes from 0.4 KB of CMap, more than MAX_CMAP_ENTRIES
        // (the first 16 ranges use up the whole cap). Each range maps its codes upward from 'A', so
        // the last code of the last range, 0x100019, is 'A' + 0x19 = 'Z'.
        let mut cmap = b"17 beginbfrange ".to_vec();
        for k in 0..17u32 {
            cmap.extend(format!("<{:08X}> <{:08X}> <0041> ", k << 16, (k << 16) | 0xffff).bytes());
        }
        cmap.extend(b"endbfrange");
        let mut doc = Document::new_empty();
        let tu = doc.add(Object::Stream(Stream::from_raw(Dict::new(), cmap)));
        let f = font(
            &mut doc,
            vec![
                ("Subtype", Object::name("Type0")),
                ("BaseFont", Object::name("Wide")),
                ("Encoding", Object::name("Identity-H")),
                ("ToUnicode", Object::Ref(tu)),
            ],
        );
        let m = Metrics::from_dict(&doc, &f);
        assert_eq!(m.text_of(0x0010_0019).as_deref(), Some("Z"));
    }

    #[test]
    fn a_cmap_adds_at_most_max_entries() {
        // 200 ranges of 65 536 codes would be 13 million codes from 4 KB of stream: 200 records.
        let mut cmap = b"200 beginbfrange ".to_vec();
        for k in 0..200u32 {
            cmap.extend(format!("<{:08X}> <{:08X}> <0041> ", k << 16, (k << 16) | 0xffff).bytes());
        }
        cmap.extend(b"endbfrange");
        let mut u = Unicode::default();
        parse_to_unicode(&cmap, &mut u);
        assert_eq!((u.ranges.len(), u.explicit.len()), (200, 0));
        // Explicit entries are what the budget counts: 250 of the 300 here are kept.
        let mut many = b"300 beginbfchar ".to_vec();
        for k in 0..300u32 {
            many.extend(format!("<{k:04X}> <{:04X}> ", 0x4E00 + k).bytes());
        }
        many.extend(b"endbfchar");
        let mut u = Unicode::default();
        parse_to_unicode_within(&many, &mut u, 250);
        assert_eq!((u.explicit.len(), u.text(249).is_some(), u.text(250).is_some()), (250, true, false));
        let mut many = b"begincidrange ".to_vec();
        for k in 0..MAX_CMAP_RANGES + 10 {
            many.extend(format!("<{k:08X}> <{k:08X}> 1 ").bytes());
        }
        assert_eq!(parse_cmap(&many).1.len(), MAX_CMAP_RANGES);
    }

    #[test]
    fn a_range_is_one_record_however_many_codes() {
        let mut u = Unicode::default();
        parse_to_unicode(b"1 beginbfrange <0000> <FFFF> <0041> endbfrange", &mut u);
        assert_eq!((u.ranges.len(), u.explicit.len()), (1, 0));
        assert_eq!(u.text(0xFFFF).as_deref(), Some("@"), "0x41 + 0xFFFF wraps to U+0040");
    }

    #[test]
    fn sequential_ranges_count_against_the_budget() {
        // Range k maps codes k and k + 1 and costs two, so a budget of 250 keeps ranges 0 to 124.
        let mut cmap = Vec::new();
        for k in 0..300u32 {
            cmap.extend(format!("1 beginbfrange <{k:08X}> <{:08X}> <0041> endbfrange ", k + 1).bytes());
        }
        let mut u = Unicode::default();
        parse_to_unicode_within(&cmap, &mut u, 250);
        assert_eq!((u.ranges.len(), u.text(125).is_some(), u.text(126).is_none()), (125, true, true));
    }

    #[test]
    fn explicit_and_range_mappings_override_the_encoding() {
        let mut doc = Document::new_empty();
        let cmap = b"1 beginbfchar <41> <0058> endbfchar 1 beginbfrange <42> <43> <0059> endbfrange";
        let tu = doc.add(Object::Stream(Stream::from_raw(Dict::new(), cmap.to_vec())));
        let f = font(
            &mut doc,
            vec![
                ("Subtype", Object::name("Type1")),
                ("BaseFont", Object::name("Custom")),
                ("Encoding", Object::name("WinAnsiEncoding")),
                ("ToUnicode", Object::Ref(tu)),
            ],
        );
        let m = Metrics::from_dict(&doc, &f);
        let shown: Vec<Option<String>> = (0x41..=0x44).map(|c| m.text_of(c).map(|t| t.into_owned())).collect();
        assert_eq!(shown, [Some("X".to_string()), Some("Y".to_string()), Some("Z".to_string()), Some("D".to_string())]);
    }

    /// Deterministic input for the differential test below.
    struct Gen(u64);

    impl Gen {
        fn below(&mut self, n: u32) -> u32 {
            self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % u64::from(n)) as u32
        }

        /// A destination: a unit from a pool of edge cases, a surrogate pair, or a lone high surrogate.
        fn units(&mut self) -> Vec<u16> {
            const POOL: [u16; 12] = [0x41, 0x42, 0xE9, 0x0, 0xFFFD, 0xFFFE, 0xFFFF, 0x100, 0x3042, 0xD800, 0xDC00, 0xDFFF];
            match self.below(6) {
                0 => vec![0xD835, 0xDC00 + self.below(0x400) as u16],
                1 => vec![0xD800, 0x41],
                _ => vec![POOL[self.below(POOL.len() as u32) as usize]],
            }
        }
    }

    fn hex(units: &[u16]) -> String {
        units.iter().map(|u| format!("{u:04X}")).collect()
    }

    #[test]
    fn lookups_match_the_expanded_mappings() {
        // Random ToUnicode CMaps; `expected` is what expanding their entries in order gives.
        let mut g = Gen(0x2545_f491_4f6c_dd1d);
        for _ in 0..300 {
            let mut cmap = String::from("1 begincodespacerange <0000> <FFFF> endcodespacerange ");
            let mut expected: HashMap<u32, String> = HashMap::new();
            for _ in 0..1 + g.below(12) {
                match g.below(3) {
                    0 => {
                        let (code, u) = (g.below(300), g.units());
                        cmap += &format!("1 beginbfchar <{code:04X}> <{}> endbfchar ", hex(&u));
                        expected.insert(code, String::from_utf16_lossy(&u));
                    }
                    1 => {
                        let (lo, width, u) = (g.below(300), g.below(13), g.units());
                        cmap += &format!("1 beginbfrange <{lo:04X}> <{:04X}> <{}> endbfrange ", lo + width, hex(&u));
                        for k in 0..=width {
                            let mut v = u.clone();
                            if let Some(last) = v.last_mut() {
                                *last = last.wrapping_add(k as u16);
                            }
                            expected.insert(lo + k, String::from_utf16_lossy(&v));
                        }
                    }
                    _ => {
                        let (lo, width) = (g.below(300), g.below(5));
                        let dests: Vec<Vec<u16>> = (0..=width).map(|_| g.units()).collect();
                        let list: Vec<String> = dests.iter().map(|d| format!("<{}>", hex(d))).collect();
                        cmap += &format!("1 beginbfrange <{lo:04X}> <{:04X}> [{}] endbfrange ", lo + width, list.join(" "));
                        for (k, d) in dests.iter().enumerate() {
                            expected.insert(lo + k as u32, String::from_utf16_lossy(d));
                        }
                    }
                }
            }
            let mut doc = Document::new_empty();
            let tu = doc.add(Object::Stream(Stream::from_raw(Dict::new(), cmap.clone().into_bytes())));
            let f = font(
                &mut doc,
                vec![
                    ("Subtype", Object::name("Type0")),
                    ("BaseFont", Object::name("Gen")),
                    ("Encoding", Object::name("Identity-H")),
                    ("ToUnicode", Object::Ref(tu)),
                ],
            );
            let m = Metrics::from_dict(&doc, &f);
            for code in 0..=320u32 {
                let got = m.text_of(code).map(|t| t.into_owned());
                assert_eq!(got, expected.get(&code).cloned(), "code {code:#06x} in {cmap}");
            }
            let mut reverse: HashMap<char, u32> = HashMap::new();
            for (&code, text) in &expected {
                if let Some(c) = only_char(text) {
                    keep(&mut reverse, c, code);
                }
            }
            let mut chars: Vec<char> = expected.values().flat_map(|t| t.chars()).chain(['A', '\u{FFFD}', '\u{0}', '\u{1D400}']).collect();
            chars.sort_unstable();
            chars.dedup();
            for c in chars {
                let want = reverse.get(&c).map(|code| code.to_be_bytes()[2..].to_vec());
                assert_eq!(m.encode(&c.to_string()), want, "char {c:?} in {cmap}");
            }
        }
    }

    #[test]
    fn fffd_lookups_skip_overridden_surrogates() {
        // Each record maps every code to itself, so its surrogate offsets decode to U+FFFD. The last
        // record overrides the surrogates with letters, so each lookup walks past them to U+FFFD itself.
        let mut cmap = "1 beginbfrange <0000> <FFFF> <0000> endbfrange ".repeat(300);
        cmap.push_str("1 beginbfrange <D800> <DFFF> <0041> endbfrange");
        let mut doc = Document::new_empty();
        let tu = doc.add(Object::Stream(Stream::from_raw(Dict::new(), cmap.into_bytes())));
        let f = font(
            &mut doc,
            vec![
                ("Subtype", Object::name("Type0")),
                ("BaseFont", Object::name("Gen")),
                ("Encoding", Object::name("Identity-H")),
                ("ToUnicode", Object::Ref(tu)),
            ],
        );
        let m = Metrics::from_dict(&doc, &f);
        assert_eq!(m.encode("\u{FFFD}"), Some(vec![0xFF, 0xFD]));
    }

    #[test]
    fn hostile_ranges_stay_bounded() {
        // A range wider than 65 536 codes is ignored, a reversed one maps nothing, and a maximal
        // one-code range maps just its own code.
        let mut u = Unicode::default();
        let cmap = b"1 beginbfrange <00000000> <FFFFFFFF> <0041> endbfrange \
            1 beginbfrange <0005> <0001> <0041> endbfrange \
            1 beginbfrange <FFFFFFFF> <FFFFFFFF> <FFFF> endbfrange";
        parse_to_unicode(cmap, &mut u);
        assert_eq!((u.ranges.len(), u.text(u32::MAX).as_deref()), (0, Some("\u{FFFF}")));
    }

    #[test]
    fn low_codes_resolve_to_the_covering_range() {
        let mut u = Unicode::default();
        let cmap = b"1 beginbfrange <0005> <0007> <0041> endbfrange 1 beginbfrange <0064> <0065> <0042> endbfrange \
            1 beginbfrange <0000FFFE> <00010001> <0043> endbfrange";
        parse_to_unicode(cmap, &mut u);
        let covered: Vec<u32> = (0..0x70).filter(|&c| u.covering(c).is_some()).collect();
        assert_eq!(covered, [5, 6, 7, 100, 101]);
        assert_eq!((u.covering(0xFFFF).is_some(), u.covering(0x1_0001).is_some(), u.covering(0x1_0002).is_none()), (true, true, true));
    }
}
