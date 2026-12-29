//! Regression (`regressions/issue-text-before-its-fonts`): Chinese text a PDF names a font for and does not
//! hold it is shown before the kit's font came, drawn with a font of the system (engine contract E9c). A test
//! binary of its own, in one test: the fonts are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use kition_kit::KitDocument;
use kition_pdf_fonts::package;
use kition_pdf_kit::PdfDocument;
use serde_json::json;

const DROID: &str = "fonts/droid-sans-fallback/DroidSansFallbackFull.ttf";

/// Three pages, each with a text (UTF-16) in a Chinese font the file names and does not hold.
fn pdf(texts: [&str; 3]) -> Vec<u8> {
    let mut objects = String::new();
    for (at, text) in texts.iter().enumerate() {
        let content = format!("BT /F1 40 Tf 20 30 Td <{text}> Tj ET");
        objects += &format!(
            "{page} 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents {stream} 0 R /Resources << /Font << /F1 5 0 R >> >> >> endobj
{stream} 0 obj << /Length {length} >> stream\n{content}\nendstream endobj\n",
            page = 10 + at,
            stream = 20 + at,
            length = content.len()
        );
    }
    format!(
        "%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [10 0 R 11 0 R 12 0 R] /Count 3 >> endobj
5 0 obj << /Type /Font /Subtype /Type0 /BaseFont /STSong-Light /Encoding /UniGB-UCS2-H /DescendantFonts [6 0 R] >> endobj
6 0 obj << /Type /Font /Subtype /CIDFontType0 /BaseFont /STSong-Light /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> /FontDescriptor 7 0 R /DW 1000 >> endobj
7 0 obj << /Type /FontDescriptor /FontName /STSong-Light /Flags 6 /FontBBox [0 -141 1000 859] /ItalicAngle 0 /Ascent 859 /Descent -141 /CapHeight 700 /StemV 80 >> endobj
{objects}trailer << /Root 1 0 R >>
%%EOF"
    )
    .into_bytes()
}

/// The first `height` pixels of the canvas, and how many of them are dark.
fn picture(doc: &PdfDocument, height: u32) -> (Vec<u8>, usize) {
    let pixels = doc.render(0.0, 0.0, 1.0, doc.width(), height).unwrap();
    let dark = pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[0] < 100).count();
    (pixels, dark)
}

fn asked(doc: &PdfDocument) -> Vec<(String, u16, String)> {
    doc.interim_text().into_iter().map(|text| (text.path, text.weight, text.characters)).collect()
}

/// The characters as the page draws them: each a box.
fn drawn(characters: &str) -> Vec<i32> {
    characters.chars().flat_map(|c| [i32::try_from(u32::from(c)).unwrap(), 2048, 1, 4, 200, 0, 200, 1400, 1800, 1400, 1800, 0]).collect()
}

#[test]
fn a_page_shows_its_chinese_text_before_its_font_came() {
    package::fonts_from_package();
    let bytes = pdf(["4E004E8C", "4E094E0A", "4E004E0B"]);
    let mut doc = PdfDocument::open("text.pdf", &bytes).unwrap();
    assert_eq!(doc.package_resources(), [DROID]);
    let of = |characters: &str| (DROID.to_owned(), 400, characters.to_owned());
    assert_eq!(asked(&doc), [of("\u{4e00}\u{4e8c}\u{4e09}\u{4e0a}")], "the first pages, before one is shown");

    let (blank, none) = picture(&doc, 150);
    let (revision, stamps) = (doc.revision(), doc.page_stamps());
    assert!(PdfDocument::add_interim_glyphs(DROID, 400, &drawn("\u{4e00}\u{4e8c}\u{4e09}\u{4e0a}")));
    assert!(!PdfDocument::add_interim_glyphs("instruments/piano.opus", 400, &drawn("\u{4e00}")));
    doc.resources_came();
    let (shown, dark) = picture(&doc, 150);
    assert!(shown != blank && dark > none + 1000, "{dark} dark pixels, {none} before");
    assert!(doc.revision() > revision && doc.page_stamps() != stamps, "the canvas and the thumbnails draw it again");
    assert!(asked(&doc).is_empty());

    // A page further down says what it needs once it is shown.
    let all = doc.height();
    picture(&doc, all);
    assert_eq!(asked(&doc), [of("\u{4e0b}")]);
    assert_eq!(doc.package_resources(), [DROID], "the font is wanted as before");

    // Nothing is written with a font of the system.
    let refused = doc.execute("page.addText", json!({ "page": 1, "at": [40, 40], "width": 400, "text": "\u{4e00}\u{4e8c}" }));
    assert!(refused.unwrap_err().contains("U+4E00"));
    assert!(!doc.dirty());
    assert_eq!(doc.save(Some("text.pdf")).unwrap(), bytes, "the file is as it was");

    let dir = std::env::var_os("KITION_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../kition-resources")));
    let file = std::fs::read(dir.join(DROID)).expect("a kition-resources checkout next to this repository");
    assert!(PdfDocument::add_package_resource(DROID, file));
    doc.resources_came();
    let (with, _) = picture(&doc, all);
    assert!(with != shown && doc.interim_text().is_empty());
    assert!(!PdfDocument::add_interim_glyphs(DROID, 400, &drawn("\u{4e0b}")), "too late");
    assert!(picture(&PdfDocument::open("text.pdf", &bytes).unwrap(), all).0 == with, "as with the font there from the start");
}
