//! Regression (`regressions/issue-hand-freetext-cjk`): Chinese typed into a text box (a
//! FreeText comment) showed on the page as `???` although the comment's text was right: the
//! appearance wrote every character in WinAnsi Helvetica. Now the characters Helvetica can't draw
//! come from a document face (here Droid Sans Fallback, added the way the web editor's host adds
//! it) as Type 3 glyphs of their outlines with a ToUnicode map, as form fields and added page
//! text draw them, and the Latin text stays in Helvetica, also after save and reopen and after the
//! text is changed. A test binary of its own: added faces are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::Arc;

use kition_pdf_annot::{Meta, NewAnnotation, Shape, Style, add_annotation, page_refs, set_contents};
use kition_pdf_cos::{Dict, Document, Object, SaveOptions, write_incremental};

/// Droid Sans Fallback from the public kition-resources: `KITION_RESOURCES_DIR`, or the checkout next to
/// the repository. A missing checkout fails the test (the fonts are public, so it never skips).
fn add_chinese_face() {
    let dir = std::env::var_os("KITION_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../kition-resources")));
    let path = dir.join("fonts/droid-sans-fallback/DroidSansFallbackFull.ttf");
    let bytes = std::fs::read(&path).unwrap_or_else(|error| {
        panic!(
            "{}: {error}. This test needs Droid Sans Fallback from the public kition-resources: clone \
             https://github.com/KitionAI/kition-resources next to this repository, or set KITION_RESOURCES_DIR to a checkout",
            path.display()
        )
    });
    assert_eq!(kition_pdf_fonts::add_document_font(bytes), 1, "the face is added");
}

fn page() -> Document {
    let objs =
        ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 612 792] >>", "<< /Type /Page /Parent 2 0 R >>"];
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

fn reopen(doc: &Document) -> Document {
    let bytes = write_incremental(doc, &SaveOptions::default()).unwrap();
    Document::open(Arc::new(bytes)).unwrap()
}

/// The text box's normal appearance: its content and its fonts (resource name and dictionary).
fn appearance(doc: &Document) -> (String, Vec<(String, Dict)>) {
    let p = page_refs(doc).unwrap()[0];
    let page = doc.get(p).as_dict().cloned().unwrap();
    let list = doc.resolve(page.get(b"Annots").unwrap()).as_array().cloned().unwrap();
    let annot = list.iter().map(|o| doc.resolve(o).as_dict().cloned().unwrap()).find(|d| d.name(b"Subtype") == Some(&b"FreeText"[..])).unwrap();
    let n = doc.resolve(annot.get(b"AP").unwrap()).as_dict().unwrap().reference(b"N").unwrap();
    let Object::Stream(s) = &*doc.get(n) else { panic!("the normal appearance is a stream") };
    let resources = doc.resolve(s.dict.get(b"Resources").unwrap()).as_dict().cloned().unwrap();
    let fonts = doc.resolve(resources.get(b"Font").unwrap()).as_dict().cloned().unwrap();
    let fonts = fonts.iter().map(|(k, v)| (String::from_utf8_lossy(k).into_owned(), doc.resolve(v).as_dict().cloned().unwrap())).collect();
    (String::from_utf8_lossy(&s.decoded().unwrap()).into_owned(), fonts)
}

/// The text a font's ToUnicode map gives for its codes, in code order.
fn to_unicode(doc: &Document, font: &Dict) -> String {
    let r = font.reference(b"ToUnicode").unwrap();
    let Object::Stream(s) = &*doc.get(r) else { panic!("ToUnicode is a stream") };
    let cmap = String::from_utf8(s.decoded().unwrap()).unwrap();
    let mut inside = false;
    cmap.lines()
        .filter(|line| {
            if line.ends_with("beginbfchar") {
                inside = true;
                return false;
            }
            if line.starts_with("endbfchar") {
                inside = false;
            }
            inside
        })
        .filter_map(|line| {
            let hex = line.split_whitespace().nth(1)?.trim_matches(|c| c == '<' || c == '>');
            char::from_u32(u32::from(u16::from_str_radix(hex, 16).ok()?))
        })
        .collect()
}

fn type3(fonts: &[(String, Dict)]) -> Vec<&(String, Dict)> {
    fonts.iter().filter(|(_, f)| f.name(b"Subtype") == Some(&b"Type3"[..])).collect()
}

#[test]
fn chinese_in_a_text_box_is_drawn_from_a_document_face() {
    add_chinese_face();
    let mut doc = page();
    let new = NewAnnotation {
        page: 0,
        shape: Shape::TextBox { rect: [100.0, 600.0, 400.0, 640.0], font_size: 12.0 },
        style: Style { color: kition_pdf_annot::DeviceColor::Rgb([0.0, 0.0, 0.0]), opacity: 1.0, width: 1.0, fill: None },
        contents: "文本框 Text box 测试".into(),
        author: "Ada".into(),
    };
    add_annotation(&mut doc, &new, &Meta { date: None, id: "t".into(), author_id: None }).unwrap();
    let doc = reopen(&doc);

    let (content, fonts) = appearance(&doc);
    assert!(!content.contains('?'), "no WinAnsi question marks: {content}");
    assert!(content.contains("Text box"), "the Latin text stays in Helvetica: {content}");
    let outlined = type3(&fonts);
    assert_eq!(outlined.len(), 1, "one Type 3 font for the Chinese characters: {:?}", fonts.iter().map(|(k, _)| k).collect::<Vec<_>>());
    let (name, font) = outlined[0];
    assert!(content.contains(&format!("/{name} ")), "the Type 3 font is used: {content}");
    assert_eq!(to_unicode(&doc, font), "文本框测试", "only the glyphs the text shows, copyable");
    let procs = doc.resolve(font.get(b"CharProcs").unwrap()).as_dict().cloned().unwrap();
    assert_eq!(procs.len(), 5);
    for (_, proc) in procs.iter() {
        let Object::Stream(s) = &*doc.resolve(proc) else { panic!("a glyph is a stream") };
        let glyph = String::from_utf8_lossy(&s.decoded().unwrap()).into_owned();
        assert!(glyph.contains(" d1") && glyph.contains(" m") && glyph.ends_with("f\n"), "the glyph's outline is drawn: {glyph}");
    }
    assert!(fonts.iter().any(|(k, f)| k == "Helv" && f.name(b"BaseFont") == Some(&b"Helvetica"[..])));

    // Changing the text redraws it the same way, and the box grows for the wider characters.
    let mut doc = doc;
    set_contents(&mut doc, 0, 0, "北极光在冬季的夜晚最常见，北极光在冬季的夜晚最常见", &Meta { date: None, id: "t".into(), author_id: None })
        .unwrap();
    let doc = reopen(&doc);
    let (content, fonts) = appearance(&doc);
    assert!(!content.contains('?'), "{content}");
    assert!(content.matches(" Tj").count() >= 2, "wrapped over lines: {content}");
    assert_eq!(type3(&fonts).len(), 1);
}
