//! What an appearance shows: whether anything, the text of its content in the order it is drawn, and
//! which characters of the text it stands for it shows as `?`.

use std::collections::{BTreeSet, HashMap};

use kition_pdf_content::parse;
use kition_pdf_cos::{Dict, Document, ObjRef, Object, SaveOptions, Stream, write_full};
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

/// Draw the form alone on a transparent page. A painting operator may have no path left,
/// the text may be invisible, or everything may lie outside the clip.
pub(crate) fn has_ink(doc: &Document, form: ObjRef) -> bool {
    let object = doc.get(form);
    let Object::Stream(stream) = &*object else { return false };
    if stream.decoded_strict().is_err() {
        return false;
    }
    let Some(place) = crate::appearance_placement(doc, &stream.dict, [0.0, 0.0, 128.0, 128.0], 0) else { return false };
    // Only the form and its resources are reachable from this in-memory page. The original
    // document and its protection are untouched.
    let mut sample = doc.clone();
    sample.remove_encryption();
    *sample.trailer_mut() = Dict::new();
    let mut xobjects = Dict::new();
    xobjects.set(b"Picture".to_vec(), form);
    let mut resources = Dict::new();
    resources.set(b"XObject".to_vec(), xobjects);
    let contents = sample.add(Stream::from_raw(Dict::new(), format!("{place} /Picture Do Q").into_bytes()));
    let pages = sample.add(Object::Null);
    let mut page = Dict::new();
    page.set(b"Type".to_vec(), Object::name("Page"));
    page.set(b"Parent".to_vec(), pages);
    page.set(b"MediaBox".to_vec(), Object::Array(vec![0.into(), 0.into(), 128.into(), 128.into()]));
    page.set(b"Resources".to_vec(), resources);
    page.set(b"Contents".to_vec(), contents);
    let page = sample.add(page);
    let mut tree = Dict::new();
    tree.set(b"Type".to_vec(), Object::name("Pages"));
    tree.set(b"Kids".to_vec(), Object::Array(vec![page.into()]));
    tree.set(b"Count".to_vec(), 1);
    sample.set(pages, tree);
    let mut catalog = Dict::new();
    catalog.set(b"Type".to_vec(), Object::name("Catalog"));
    catalog.set(b"Pages".to_vec(), pages);
    let root = sample.add(catalog);
    sample.trailer_mut().set(b"Root".to_vec(), root);
    write_full(&sample, &SaveOptions { object_streams: false, ..Default::default() })
        .is_ok_and(|bytes| kition_pdf_render::first_page_has_ink(bytes.into()))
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
