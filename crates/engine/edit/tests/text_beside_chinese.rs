//! Regression (`regressions/issue-digits-beside-chinese`): page text is changed to Chinese with digits, letters
//! and signs beside it. The Chinese face has none of those, and no Japanese face has the simplified characters, so
//! no one face has the whole text: each part is drawn from a face that has it, in one font, and the line stays one
//! line. A test binary of its own: added faces are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Once};

use kition_pdf_cos::{Document, Object, SaveOptions, write_incremental};
use kition_pdf_edit::text;
use kition_pdf_fonts::TestFace::Face;

const CHINESE: &str = "DroidSansFallback-Regular";

/// Droid Sans Fallback from the public kition-resources, as the host gives it: `KITION_RESOURCES_DIR`, or the checkout
/// next to the repository. Whether the Japanese faces, which have the digits and letters, are here too: a build without
/// the variable has none by design.
fn faces() -> bool {
    static ADDED: Once = Once::new();
    ADDED.call_once(|| {
        let dir = std::env::var_os("KITION_RESOURCES_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../kition-resources")));
        let path = dir.join("fonts/droid-sans-fallback/DroidSansFallbackFull.ttf");
        let bytes = std::fs::read(&path)
            .unwrap_or_else(|e| panic!("{}: {e}. Clone https://github.com/KitionAI/kition-resources next to this repository", path.display()));
        assert_eq!(kition_pdf_fonts::add_document_font(bytes), 1, "the face is added");
    });
    kition_pdf_fonts::check_test_faces(&[Face("BIZ UDPGothic", "Regular"), Face("Shippori Mincho", "Regular")]).unwrap();
    let here = kition_pdf_fonts::document_japanese_font().is_some();
    if !here {
        eprintln!("skipping: built without kition-resources (KITION_RESOURCES_DIR unset)");
    }
    here
}

/// A page with one line, in the standard font `base`.
fn page(base: &str) -> Document {
    let content = "BT /F1 12 Tf 72 700 Td (Original) Tj ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 600 800] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        format!("<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >>"),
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

fn saved(doc: &Document) -> Document {
    Document::open(Arc::new(write_incremental(doc, &SaveOptions::default()).unwrap())).unwrap()
}

/// The page of `base` with its line, or its paragraph, changed to `text`.
fn changed(base: &str, paragraph: bool, text: &str) -> Document {
    let mut doc = page(base);
    let done = if paragraph { text::replace_block(&mut doc, 0, 0, text) } else { text::replace_line(&mut doc, 0, 0, text) };
    done.unwrap_or_else(|e| panic!("{text} in {base}: {e}"));
    saved(&doc)
}

/// What draws each character of the page's one drawn font.
fn glyphs(doc: &Document) -> BTreeMap<char, Vec<u8>> {
    let page = kition_pdf_model::pages(doc).swap_remove(0);
    let resources = doc.resolve(page.dict.get(b"Resources").unwrap()).as_dict().cloned().unwrap();
    let fonts = doc.resolve(resources.get(b"Font").unwrap()).as_dict().cloned().unwrap();
    let mut drawn = fonts.iter().filter_map(|(_, font)| doc.resolve(font).as_dict().filter(|f| f.name(b"Subtype") == Some(b"Type3")).cloned());
    let font = drawn.next().expect("a font drawn from a face");
    assert!(drawn.next().is_none(), "one font, so the line stays one");
    let stream = |object: &Object| match &*doc.resolve(object) {
        Object::Stream(stream) => stream.decoded().unwrap(),
        other => panic!("a stream, not {other:?}"),
    };
    let map = String::from_utf8(stream(font.get(b"ToUnicode").unwrap())).unwrap();
    let procs = doc.resolve(font.get(b"CharProcs").unwrap()).as_dict().cloned().unwrap();
    let code = |line: &str| {
        let (code, hex) = line.strip_prefix('<')?.strip_suffix('>')?.split_once("> <")?;
        Some((char::from_u32(u32::from_str_radix(hex, 16).ok()?)?, format!("g{code}")))
    };
    let codes = map.lines().filter(|line| !line.starts_with("<01> <FF>")).filter_map(code);
    codes.map(|(c, name)| (c, stream(procs.get(name.as_bytes()).unwrap()))).collect()
}

#[test]
fn page_text_is_changed_to_chinese_with_digits_and_letters() {
    if !faces() {
        return;
    }
    for base in ["Helvetica", "Times-Roman", "Helvetica-Bold"] {
        for text in ["2027 年度报告", "报告 2", "年度报告 A", "报告（Q2）：增长 15%，约 €3.5", "“报告”—第 2 版…", "报告 ①", "报告 Ж 2"]
        {
            for paragraph in [false, true] {
                let doc = changed(base, paragraph, text);
                let lines = text::text_lines(&doc, 0).unwrap();
                assert_eq!(lines.iter().map(|line| line.text.as_str()).collect::<Vec<_>>(), [text], "{base}, paragraph: {paragraph}");
                assert_eq!(lines[0].base_font, CHINESE, "{text}");
                assert_eq!(text::text_blocks(&doc, 0).unwrap().len(), 1, "{text}");
                assert!(glyphs(&doc).iter().all(|(c, drawn)| *c == ' ' || drawn.ends_with(b"f\n") && drawn.len() > 60), "{text}: each has its shape");
            }
        }
    }
}

/// Digits beside them do not turn Chinese characters into their Japanese forms, which a Japanese face with the whole
/// text would draw.
#[test]
fn chinese_characters_keep_their_forms_beside_digits() {
    if !faces() {
        return;
    }
    let alone = glyphs(&changed("Helvetica", true, "年度報告"));
    for paragraph in [false, true] {
        let doc = changed("Helvetica", paragraph, "年度報告 2027");
        assert_eq!(text::text_lines(&doc, 0).unwrap()[0].base_font, CHINESE);
        let beside = glyphs(&doc);
        for c in "年度報告".chars() {
            assert_eq!(beside[&c], alone[&c], "{c}");
        }
    }
    // Japanese text stays in the Japanese face, its digits too.
    let japanese = changed("Helvetica", true, "年度報告のまとめ 2027");
    assert_eq!(text::text_lines(&japanese, 0).unwrap()[0].base_font, "BIZUDPGothic-Regular");
}

/// The changed line is changed again, to what its own font has and to what it lacks.
#[test]
fn the_changed_text_is_changed_again() {
    if !faces() {
        return;
    }
    let mut doc = changed("Helvetica", true, "2027 年度报告");
    for text in ["2020 年报", "第 3 季度报告 B"] {
        text::replace_block(&mut doc, 0, 0, text).unwrap();
        doc = saved(&doc);
        assert_eq!(text::text_blocks(&doc, 0).unwrap().iter().map(|block| block.text.as_str()).collect::<Vec<_>>(), [text]);
    }
}

#[test]
fn a_character_no_face_has_is_named_and_nothing_changes() {
    if !faces() {
        return;
    }
    let mut doc = page("Helvetica");
    for paragraph in [false, true] {
        let text = "报告 2 \u{1f600}";
        let done = if paragraph { text::replace_block(&mut doc, 0, 0, text) } else { text::replace_line(&mut doc, 0, 0, text) };
        let why = done.unwrap_err().to_string();
        assert!(why.contains("\"\u{1f600}\" (U+1F600)") && why.contains("use other characters"), "{why}");
        assert_eq!(text::text_lines(&doc, 0).unwrap()[0].text, "Original");
    }
}
