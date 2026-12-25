//! Regression (`regressions/issue-chinese-in-marks`): the text of a header, a footer or a watermark
//! that Helvetica can't draw is drawn from a document face, in one font that all the pages of the mark
//! share and that no font of theirs has the name of. Western European text is written as before. A test
//! binary of its own: added faces are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use kition_pdf_cos::{Dict, Document, Object};
use kition_pdf_edit::{Context, HeaderFooter, MarkKind, Watermark, add_header_footer, add_watermark, remove_marks};

/// Droid Sans Fallback from the public kition-resources: `KITION_RESOURCES_DIR`, or the checkout next to
/// the repository. A missing checkout fails the test (the fonts are public, so it never skips).
fn add_chinese_face() {
    let dir = std::env::var_os("KITION_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../kition-resources")));
    let path = dir.join("fonts/droid-sans-fallback/DroidSansFallbackFull.ttf");
    let bytes = std::fs::read(&path)
        .unwrap_or_else(|e| panic!("{}: {e}. Clone https://github.com/KitionAI/kition-resources next to this repository", path.display()));
    assert_eq!(kition_pdf_fonts::add_document_font(bytes), 1, "the face is added");
}

/// Two pages that share their resources.
fn two_pages() -> Document {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 600 800] /Resources 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Type /Page /Parent 2 0 R >>",
        "<< /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Courier >> >> >>",
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

fn fonts(doc: &Document, page: usize) -> Dict {
    let page = kition_pdf_model::pages(doc).swap_remove(page);
    let resources = doc.resolve(page.dict.get(b"Resources").unwrap()).as_dict().cloned().unwrap();
    doc.resolve(resources.get(b"Font").unwrap()).as_dict().cloned().unwrap()
}

/// The names of the fonts of `page` drawn from a document face.
fn drawn(doc: &Document, page: usize) -> Vec<String> {
    let fonts = fonts(doc, page);
    let type3 = fonts.iter().filter(|(_, font)| doc.resolve(font).as_dict().is_some_and(|font| font.name(b"Subtype") == Some(b"Type3")));
    type3.map(|(name, _)| String::from_utf8_lossy(name).into_owned()).collect()
}

fn content(doc: &Document, page: usize) -> String {
    let page = kition_pdf_model::pages(doc).swap_remove(page);
    let list = doc.resolve(page.dict.get(b"Contents").unwrap()).as_array().cloned().unwrap();
    let streams = list.iter().map(|stream| match &*doc.resolve(stream) {
        Object::Stream(stream) => String::from_utf8_lossy(&stream.decoded().unwrap()).into_owned(),
        _ => String::new(),
    });
    streams.collect()
}

fn header(text: &str) -> HeaderFooter {
    let mut hf = HeaderFooter::default();
    hf.text[0] = text.into();
    hf
}

#[test]
fn a_mark_draws_what_helvetica_lacks_from_a_document_face() {
    add_chinese_face();
    let cx = Context::default();
    let mut doc = two_pages();
    add_header_footer(&mut doc, &[0, 1], &header("Q1 图书馆"), false, &cx).unwrap();
    let name = drawn(&doc, 0);
    assert!(name.len() == 1 && name == drawn(&doc, 1), "one font for both pages: {name:?}");
    let written = content(&doc, 0);
    assert!(written.contains("(Q1 ) Tj") && written.contains(&format!("/{} ", name[0])) && !written.contains("(?"), "{written}");

    // A font of the page has the name the next one would take.
    let taken = format!("PCTf{}", doc.clone().add(Object::Null).num + 1);
    for object in kition_pdf_model::pages(&doc).iter().map(|page| page.obj) {
        let mut own = doc.get(object).as_dict().and_then(|page| page.get(b"Resources")?.as_dict().cloned()).unwrap();
        let mut named = doc.resolve(own.get(b"Font").unwrap()).as_dict().cloned().unwrap();
        for n in 0..8 {
            let name = format!("PCTf{}", taken["PCTf".len()..].parse::<u32>().unwrap() + n);
            named.set(name.into_bytes(), Object::Null);
        }
        own.set(b"Font".to_vec(), Object::Dict(named));
        doc.update_dict(object, |page| page.set(b"Resources".to_vec(), Object::Dict(own))).unwrap();
    }
    let watermark = |text: &str| Watermark { text: text.into(), ..Watermark::default() };
    add_watermark(&mut doc, &[0, 1], &watermark("机密"), false).unwrap();
    let both = drawn(&doc, 0);
    assert!(both.len() == 2 && both.iter().any(|name| name.ends_with("_1")), "{both:?}");

    // The fonts of a mark go with it.
    remove_marks(&mut doc, &[0], MarkKind::Watermark).unwrap();
    assert_eq!((drawn(&doc, 0), drawn(&doc, 1).len()), (name.clone(), 2));
    add_header_footer(&mut doc, &[0], &header("Q1"), true, &cx).unwrap();
    assert!(drawn(&doc, 0).is_empty() && fonts(&doc, 0).contains(b"F1"), "{:?}", drawn(&doc, 0));

    // What Helvetica draws is written as it was: one string, no other font.
    let mut plain = two_pages();
    add_header_footer(&mut plain, &[0], &header("Café 5€"), false, &cx).unwrap();
    let written = content(&plain, 0);
    assert_eq!(written.matches(" Tj").count(), 1, "{written}");
    assert_eq!(written.matches(" Tf").count(), 1, "{written}");
}
