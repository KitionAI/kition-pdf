//! What a page's text is drawn with when the document names a simple font and does not hold it, for
//! what writes that font into the document (PDF/A asks for it).

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_interpret::font::{StandIn as Found, StandardFont};
use hayro::hayro_syntax::object::{Dict, FromBytes};
use kition_pdf_fonts::{ProgramGlyph, Segment, StandIn};
use kurbo::PathEl;

/// The face and the glyphs the renderer draws for `font`, a font dictionary (Type1, MMType1 or
/// TrueType) as a file has it, with every reference replaced by what it refers to.
pub fn stand_in(font: &[u8]) -> Option<StandIn> {
    let dict = Dict::from_bytes(font)?;
    let found = Found::new(&dict, &InterpreterSettings::default().font_resolver)?;
    let mut face = describe(found.font);
    face.glyphs = found
        .glyphs
        .into_iter()
        .map(|glyph| (glyph.code, ProgramGlyph { name: glyph.name, width: f64::from(glyph.width), outline: segments(glyph.outline.elements()) }))
        .collect();
    Some(face)
}

/// The renderer's faces for the 14 standard fonts, by the names their font files have.
fn describe(font: StandardFont) -> StandIn {
    use StandardFont as F;
    let (name, bold, italic) = match font {
        F::Helvetica => ("ChromSansOTF", false, false),
        F::HelveticaBold => ("ChromSansOTF-Bold", true, false),
        F::HelveticaOblique => ("ChromSansOTF-Italic", false, true),
        F::HelveticaBoldOblique => ("ChromSansPS-BoldItalic", true, true),
        F::Courier => ("ChromFixedOTF", false, false),
        F::CourierBold => ("ChromFixedOTF-Bold", true, false),
        F::CourierOblique => ("ChromFixedOTF-Italic", false, true),
        F::CourierBoldOblique => ("ChromFixedOTF-BoldItalic", true, true),
        F::TimesRoman => ("ChromSerifOTF", false, false),
        F::TimesBold => ("ChromSerifOTF-Bold", true, false),
        F::TimesItalic => ("ChromSerifOTF-Italic", false, true),
        F::TimesBoldItalic => ("ChromSerifOTF-BoldItalic", true, true),
        F::ZapfDingBats => ("ChromDingbatsOTF", false, false),
        F::Symbol => ("ChromSymbolOTF", false, false),
    };
    StandIn {
        name: name.into(),
        serif: matches!(font, F::TimesRoman | F::TimesBold | F::TimesItalic | F::TimesBoldItalic),
        fixed_pitch: matches!(font, F::Courier | F::CourierBold | F::CourierOblique | F::CourierBoldOblique),
        italic,
        bold,
        symbolic: matches!(font, F::ZapfDingBats | F::Symbol),
        glyphs: Vec::new(),
    }
}

fn segments(path: &[PathEl]) -> Vec<Segment> {
    let mut at = [0.0; 2];
    let mut out = Vec::with_capacity(path.len());
    for step in path {
        let segment = match *step {
            PathEl::MoveTo(p) => Segment::Move([p.x, p.y]),
            PathEl::LineTo(p) => Segment::Line([p.x, p.y]),
            // The same curve with one more control point.
            PathEl::QuadTo(c, p) => {
                let toward = |from: [f64; 2]| [from[0] + (c.x - from[0]) * 2.0 / 3.0, from[1] + (c.y - from[1]) * 2.0 / 3.0];
                Segment::Curve([toward(at), toward([p.x, p.y]), [p.x, p.y]])
            }
            PathEl::CurveTo(a, b, p) => Segment::Curve([[a.x, a.y], [b.x, b.y], [p.x, p.y]]),
            // The next contour begins with a point of its own.
            PathEl::ClosePath => continue,
        };
        at = match segment {
            Segment::Move(p) | Segment::Line(p) | Segment::Curve([_, _, p]) => p,
        };
        out.push(segment);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(face: &StandIn, code: u8) -> &ProgramGlyph {
        &face.glyphs.iter().find(|(c, _)| *c == code).unwrap().1
    }

    /// The outlines are those the page is drawn with, and the advances the standard font's: the
    /// renderer's euro sign reaches past the advance after it.
    #[test]
    fn a_standard_font_has_a_stand_in_with_its_own_advances() {
        let helvetica = stand_in(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>").unwrap();
        assert_eq!((helvetica.name.as_str(), helvetica.symbolic, helvetica.bold), ("ChromSansOTF", false, false));
        assert_eq!((glyph(&helvetica, b'A').name.as_str(), glyph(&helvetica, b'A').width), ("A", 667.0));
        assert_eq!((glyph(&helvetica, 0x80).name.as_str(), glyph(&helvetica, 0x80).width), ("Euro", 556.0));
        assert_eq!(kition_pdf_fonts::bounds([glyph(&helvetica, 0x80)])[2], 654, "as wide as the face draws it");
        assert!(glyph(&helvetica, b' ').outline.is_empty());

        let symbol = stand_in(b"<< /Type /Font /Subtype /Type1 /BaseFont /Symbol >>").unwrap();
        assert_eq!((symbol.symbolic, glyph(&symbol, b'a').name.as_str()), (true, "alpha"));
    }

    /// The advances of a font that is not a standard one are those its dictionary gives.
    #[test]
    fn another_font_keeps_the_widths_of_its_dictionary() {
        let face = stand_in(
            b"<< /Type /Font /Subtype /TrueType /BaseFont /Verdana-Bold /FirstChar 65 /LastChar 66 /Widths [776 762] /Encoding /WinAnsiEncoding >>",
        )
        .unwrap();
        assert!(face.bold && !face.serif);
        assert_eq!((glyph(&face, b'A').width, glyph(&face, b'B').width), (776.0, 762.0));
        assert_eq!(glyph(&face, b'C').width, 0.0, "a code without a width moves nothing");
    }
}
