//! Save as PDF/A writes the fonts a file names and does not hold into it, from what the renderer
//! draws their text with. The page looks as before, its text reads as before, and Undo takes it back.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_pdf_engine::{Edit, Session};
use kition_pdf_preflight::Level;
use kition_pdf_render::{PageRenderer, RenderConfig, RenderRequest, RequestKind};

/// The fonts of the page: twelve that name a Latin encoding or none, and the two of symbols.
const FONTS: [(&str, &str); 14] = [
    ("Helvetica", "/WinAnsiEncoding"),
    ("Helvetica-Bold", "/WinAnsiEncoding"),
    ("Helvetica-Oblique", "/MacRomanEncoding"),
    ("Helvetica-BoldOblique", "/WinAnsiEncoding"),
    ("Times-Roman", ""),
    ("Times-Bold", "/WinAnsiEncoding"),
    ("Times-Italic", "<< /Type /Encoding /Differences [65 /B /A] >>"),
    ("Times-BoldItalic", "/WinAnsiEncoding"),
    ("Courier", "/WinAnsiEncoding"),
    ("Courier-Bold", "/WinAnsiEncoding"),
    ("Courier-Oblique", ""),
    ("Courier-BoldOblique", "/WinAnsiEncoding"),
    ("Symbol", ""),
    ("ZapfDingbats", ""),
];

/// A page with a line in each of [`FONTS`]; in WinAnsi the line has a euro sign, quotes and accents,
/// whose glyphs are not as wide in every face as in the standard font.
fn page() -> Vec<u8> {
    let mut content = Vec::new();
    let mut fonts = String::new();
    let mut objects = Vec::new();
    for (at, (name, encoding)) in FONTS.iter().enumerate() {
        fonts.push_str(&format!("/F{at} {} 0 R ", at + 5));
        let said = if encoding.is_empty() { String::new() } else { format!(" /Encoding {encoding}") };
        objects.push(format!("<< /Type /Font /Subtype /Type1 /BaseFont /{name}{said} >>").into_bytes());
        content.extend(format!("BT /F{at} 18 Tf 20 {} Td (ABC abc 0123456789 @%&", 760 - 40 * at).bytes());
        if *encoding == "/WinAnsiEncoding" {
            content.extend([0x80, b' ', 0xAB, 0xBB, b' ', 0xD8, 0xF8, 0xE9]);
        }
        content.extend(b") Tj ET\n");
    }
    let mut stream = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    stream.extend(content);
    stream.extend(b"\nendstream");
    let mut all = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << {fonts}>> >> >>").into_bytes(),
        stream,
    ];
    all.extend(objects);
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (at, object) in all.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n", at + 1).bytes());
        out.extend(object);
        out.extend(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", all.len() + 1).bytes());
    for offset in offsets {
        out.extend(format!("{offset:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", all.len() + 1).bytes());
    out
}

/// The picture of the first page, and its text.
fn seen(bytes: Arc<Vec<u8>>) -> (Vec<u8>, String) {
    let mut renderer = PageRenderer::new(bytes, RenderConfig::default());
    let mut render = |kind| {
        let page = renderer.render(RenderRequest { page: 0, kind, tile: None, scale: 2.0, tag: 0 });
        assert!(page.error.is_none(), "{:?}", page.error);
        page
    };
    let picture = render(RequestKind::Pixels).rgba.to_vec();
    (picture, render(RequestKind::Text).text.unwrap().plain_text())
}

#[test]
fn a_page_looks_and_reads_the_same_with_its_fonts_written_in() {
    let mut session = Session::new();
    let id = session.open("Fonts.pdf", None, Arc::new(page()), None).unwrap();
    let missing =
        |session: &Session| session.get(id).unwrap().pdfa_verify(Level::A2b).iter().filter(|issue| issue.message.starts_with("The font")).count();
    assert_eq!(missing(&session), FONTS.len());
    let (before, text) = seen(session.save_bytes(id).unwrap());
    // The two fonts of symbols say "abc" in their own encodings.
    assert!(text.contains("αβχ") && text.contains("❁❂❃"), "{text}");
    assert!(before.iter().any(|value| *value < 100), "the page has text");

    session.apply(id, Edit::ConvertPdfA { level: Level::A2b }).unwrap();
    assert_eq!(session.get(id).unwrap().pdfa_verify(Level::A2b), Vec::new());
    let (after, read) = seen(session.save_bytes(id).unwrap());
    assert_eq!(read, text);
    // Outlines are written in whole thousandths of an em, so the edge of a letter may differ by a
    // shade nobody sees.
    let most = before.iter().zip(&after).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
    assert!(before.len() == after.len() && most <= 8, "the most a pixel differs by is {most}");

    session.undo(id).unwrap();
    assert_eq!(missing(&session), FONTS.len());
}
