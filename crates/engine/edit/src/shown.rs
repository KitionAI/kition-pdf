//! What an appearance shows: whether anything, the text of its content in the order it is drawn, and
//! which characters of the text it stands for it shows as `?`.

use std::collections::{BTreeSet, HashMap};

use kition_pdf_content::parse;
use kition_pdf_cos::{Dict, Document, ObjRef, Object};
use kition_pdf_fonts::UnicodeCMap;
use kition_pdf_fonts::pdf::Metrics;

/// How deep forms drawn in forms are read.
const MAX_DEPTH: usize = 8;

/// The text the form `form` shows, forms it draws included.
pub(crate) fn text(doc: &Document, form: ObjRef) -> String {
    let mut out = String::new();
    read(doc, form, 0, &mut out);
    out
}

/// Whether the form `form` puts anything on the page: it paints a path, a shading, a picture or text, or
/// a form that does. One that cannot be read, or whose content is empty, does not.
pub(crate) fn has_ink(doc: &Document, form: ObjRef) -> bool {
    inked(doc, form, 0)
}

fn inked(doc: &Document, form: ObjRef, depth: usize) -> bool {
    let object = doc.get(form);
    let Object::Stream(stream) = &*object else { return false };
    let Ok(data) = stream.decoded() else { return false };
    let resources = stream.dict.get(b"Resources").and_then(|r| doc.resolve(r).as_dict().cloned()).unwrap_or_default();
    let xobjects = resources.get(b"XObject").and_then(|x| doc.resolve(x).as_dict().cloned()).unwrap_or_default();
    let shows = |operand: &Object| match operand {
        Object::String(s) => !s.bytes.is_empty(),
        Object::Array(parts) => parts.iter().filter_map(Object::as_string).any(|s| !s.bytes.is_empty()),
        _ => false,
    };
    parse(&data).ops.iter().any(|op| match op.op.as_slice() {
        b"S" | b"s" | b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"sh" | b"BI" => true,
        b"Tj" | b"TJ" | b"'" | b"\"" => op.operands.iter().any(shows),
        b"Do" => op.name(0).and_then(|name| xobjects.get(name)).and_then(Object::as_ref).is_some_and(|inner| match &*doc.get(inner) {
            Object::Stream(drawn) if drawn.dict.name(b"Subtype") == Some(b"Form") => depth < MAX_DEPTH && inked(doc, inner, depth + 1),
            Object::Stream(_) => true,
            _ => false,
        }),
        _ => false,
    })
}

/// How the codes of a font are read as text.
enum Reading {
    /// By a predefined Unicode character map, whose codes are the text (a composite font named so says
    /// nothing else of it).
    Unicode(UnicodeCMap),
    Font(Box<Metrics>),
}

impl Reading {
    fn of(doc: &Document, font: &Dict) -> Self {
        let map = font.get(b"Encoding").and_then(|e| UnicodeCMap::from_name(doc.resolve(e).as_name()?));
        match map.filter(|_| font.name(b"Subtype") == Some(b"Type0")) {
            Some(map) => Self::Unicode(map),
            None => Self::Font(Box::new(Metrics::from_dict(doc, font))),
        }
    }

    fn text(&self, codes: &[u8]) -> String {
        match self {
            Self::Unicode(map) => map.decode(codes),
            Self::Font(metrics) => metrics.decode(codes),
        }
    }
}

fn read(doc: &Document, form: ObjRef, depth: usize, out: &mut String) {
    let object = doc.get(form);
    let Object::Stream(stream) = &*object else { return };
    let Ok(data) = stream.decoded() else { return };
    let resources = stream.dict.get(b"Resources").and_then(|r| doc.resolve(r).as_dict().cloned()).unwrap_or_default();
    let of = |kind: &[u8]| resources.get(kind).and_then(|r| doc.resolve(r).as_dict().cloned()).unwrap_or_default();
    let (fonts, xobjects): (Dict, Dict) = (of(b"Font"), of(b"XObject"));
    let mut known: HashMap<Vec<u8>, Reading> = HashMap::new();
    let mut font: Option<Vec<u8>> = None;
    for op in parse(&data).ops {
        match op.op.as_slice() {
            b"Tf" => {
                font = op.name(0).map(<[u8]>::to_vec);
                if let Some(name) = font.as_ref().filter(|name| !known.contains_key(*name))
                    && let Some(dict) = fonts.get(name).and_then(|f| doc.resolve(f).as_dict().cloned())
                {
                    known.insert(name.clone(), Reading::of(doc, &dict));
                }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                let Some(reading) = font.as_ref().and_then(|name| known.get(name)) else { continue };
                for operand in &op.operands {
                    match operand {
                        Object::String(s) => out.push_str(&reading.text(&s.bytes)),
                        Object::Array(parts) => parts.iter().filter_map(Object::as_string).for_each(|s| out.push_str(&reading.text(&s.bytes))),
                        _ => {}
                    }
                }
            }
            b"Do" if depth < MAX_DEPTH => {
                if let Some(inner) = op.name(0).and_then(|name| xobjects.get(name)).and_then(Object::as_ref) {
                    read(doc, inner, depth + 1, out);
                }
            }
            _ => {}
        }
    }
}

/// The characters of `text` that an appearance shows as `?`, `shown` being what it shows. It may show
/// less than the whole text (its box ends before it), and breaks lines where it likes.
pub(crate) fn question_marks(text: &str, shown: &str) -> BTreeSet<char> {
    let visible = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<Vec<char>>();
    let (text, shown) = (visible(text), visible(shown));
    if shown.len() <= text.len() && shown.iter().zip(&text).all(|(s, t)| s == t || *s == '?') {
        return shown.iter().zip(&text).filter(|(s, t)| s != t).map(|(_, t)| *t).collect();
    }
    // Drawn in another order or from another text: more `?` than the text has are in someone's place.
    let count = |s: &[char]| s.iter().filter(|c| **c == '?').count();
    if count(&shown) > count(&text) { text.into_iter().filter(|c| !shown.contains(c)).collect() } else { BTreeSet::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lost(text: &str, shown: &str) -> String {
        question_marks(text, shown).into_iter().collect()
    }

    #[test]
    fn a_question_mark_in_the_place_of_a_character_is_that_character() {
        assert_eq!(lost("\u{5F20}\u{4E09} Zhang", "?? Zhang"), "\u{4E09}\u{5F20}");
        assert_eq!(lost("\u{5F20}? really?", "\u{5F20}?really?"), "", "a question mark of the text's own");
        assert_eq!(lost("Who? \u{5F20}", "Who??"), "\u{5F20}");
        assert_eq!(lost("Yes\nNo\n\u{5F20}", "YesNo"), "", "what the box has no room for is not shown wrong");
    }

    #[test]
    fn text_in_another_order_is_told_by_its_question_marks() {
        assert_eq!(lost("\u{5F20} Zhang", "Zhang ?"), "\u{5F20}");
        assert_eq!(lost("\u{5F20} Zhang", "Zhang \u{5F20}"), "");
        assert_eq!(lost("Why \u{5F20}?", "?\u{5F20} yhW"), "");
    }
}
