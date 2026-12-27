//! Symbol and ZapfDingbats, the two standard fonts of signs (ISO 32000-2, 9.6.2.2 and Annex D). A PDF
//! need not say what their codes mean: each has an encoding of its own, in which `a` is an alpha in one
//! and a flower in the other, and the names of ZapfDingbats' glyphs (`a20`) mean something in it only.

use crate::encodings::{SYMBOL, ZAPF_DINGBATS_GLYPHS};
use crate::pdf::glyph_unicode;

/// One of the two standard fonts of signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signs {
    Symbol,
    ZapfDingbats,
}

impl Signs {
    /// The font of signs that `base_font` names (a `/BaseFont`, also a subset's: `ABCDEF+Symbol`), by
    /// one of the names the two go by. Any other font with "symbol" or "dingbats" in its name has signs
    /// of its own, or letters. The page is drawn by the same names (`select_standard_font` in
    /// `vendor/hayro-interpret`).
    ///
    /// The name says what the codes mean only when the file has no program for the font.
    pub fn named(base_font: &[u8]) -> Option<Self> {
        let name = String::from_utf8_lossy(base_font).to_ascii_lowercase();
        match name.split_once('+').filter(|(tag, _)| tag.len() == 6).map_or(name.as_str(), |(_, name)| name) {
            "symbol" | "symbolmt" => Some(Signs::Symbol),
            "zapfdingbats" | "itczapfdingbats" | "zapfdingbatsitc" | "dingbats" => Some(Signs::ZapfDingbats),
            _ => None,
        }
    }

    /// What `code` means in the font's own encoding.
    pub fn unicode(self, code: u8) -> Option<char> {
        let c = match self {
            Signs::Symbol => SYMBOL.get(usize::from(code)).copied().filter(|c| *c != 0)?,
            Signs::ZapfDingbats => dingbat(code)?,
        };
        char::from_u32(c)
    }

    /// What a private character that stands for a code of the font means: the character maps of symbol
    /// fonts have their codes from U+F000 on, and some programs write a text's characters so.
    pub fn private(self, c: char) -> Option<char> {
        let code = u32::from(c).checked_sub(0xF000)?;
        self.unicode(u8::try_from(code).ok()?)
    }

    /// What the font's glyph `name` means.
    pub fn glyph_unicode(self, name: &str) -> Option<char> {
        match self {
            // The font is Greek: elsewhere the first two are the increment and the ohm sign.
            Signs::Symbol => match name {
                "Delta" => Some('\u{394}'),
                "Omega" => Some('\u{3A9}'),
                "mu" => Some('\u{3BC}'),
                _ => glyph_unicode(name),
            },
            Signs::ZapfDingbats => {
                let number = name.strip_prefix('a').and_then(|number| number.parse::<usize>().ok());
                match number.and_then(|number| ZAPF_DINGBATS_GLYPHS.get(number)) {
                    Some(code) => self.unicode(*code),
                    None => glyph_unicode(name),
                }
            }
        }
    }
}

/// ZapfDingbats' encoding: Unicode took the font over as its Dingbats block, in the order of the codes,
/// except for the signs it had already.
fn dingbat(code: u8) -> Option<u32> {
    let after = |first: u8, sign: u32| Some(sign + u32::from(code - first));
    match code {
        0x20 => Some(0x20),
        0x25 => Some(0x260E),
        0x2A => Some(0x261B),
        0x2B => Some(0x261E),
        0x48 => Some(0x2605),
        0x6C => Some(0x25CF),
        0x6E => Some(0x25A0),
        0x73 => Some(0x25B2),
        0x74 => Some(0x25BC),
        0x75 => Some(0x25C6),
        0x77 => Some(0x25D7),
        0x21..=0x7E => after(0x21, 0x2701),
        0x80..=0x8D => after(0x80, 0x2768),
        0xA8 => Some(0x2663),
        0xA9 => Some(0x2666),
        0xAA => Some(0x2665),
        0xAB => Some(0x2660),
        0xAC..=0xB5 => after(0xAC, 0x2460),
        0xD5 => Some(0x2192),
        0xD6 => Some(0x2194),
        0xD7 => Some(0x2195),
        0xF0 => None,
        0xA1..=0xFE => after(0xA1, 0x2761),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fonts_of_signs_are_known_by_their_names() {
        for name in ["Symbol", "SymbolMT", "ABCDEF+Symbol", "ABCDEF+SymbolMT"] {
            assert_eq!(Signs::named(name.as_bytes()), Some(Signs::Symbol), "{name}");
        }
        for name in ["ZapfDingbats", "ABCDEF+ZapfDingbats", "ITCZapfDingbats", "ZapfDingbatsITC", "Dingbats"] {
            assert_eq!(Signs::named(name.as_bytes()), Some(Signs::ZapfDingbats), "{name}");
        }
        for name in ["SegoeUISymbol", "AppleSymbols", "Symbol-Xyz", "FooDingbats", "ZapfDingbatsPlus", "Helvetica", "Symbolist", ""] {
            assert_eq!(Signs::named(name.as_bytes()), None, "{name}");
        }
    }

    #[test]
    fn codes_and_glyph_names_of_signs_mean_the_same() {
        let read = |font: Signs, codes: &[u8]| codes.iter().filter_map(|code| font.unicode(*code)).collect::<String>();
        assert_eq!(read(Signs::Symbol, b"abgDWm \xB3\xA5\xE5"), "αβγΔΩμ ≥∞∑");
        assert_eq!(read(Signs::ZapfDingbats, b"4lH \xAC\xD5\x80"), "✔●★ ①→❨");
        assert_eq!(['\u{F061}', '\u{F0B7}', 'a', '\u{F161}'].map(|c| Signs::Symbol.private(c)), [Some('α'), Some('•'), None, None]);
        let named = |font: Signs, names: &[&str]| names.iter().map(|name| font.glyph_unicode(name).unwrap_or('?')).collect::<String>();
        assert_eq!(named(Signs::Symbol, &["alpha", "Delta", "Omega", "mu", "copyrightsans", "a20"]), "αΔΩμ©?");
        assert_eq!(named(Signs::ZapfDingbats, &["a20", "a71", "a35", "a120", "a161", "a89", "space", "a113", "a999"]), "✔●★①→❨ ??");
        // Every glyph ZapfDingbats has a name for has a code, and no two share one.
        let mut codes: Vec<u8> = ZAPF_DINGBATS_GLYPHS.iter().copied().filter(|code| *code != 0).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes, (0x21..=0xFE).filter(|code| dingbat(*code).is_some()).collect::<Vec<u8>>());
    }
}
