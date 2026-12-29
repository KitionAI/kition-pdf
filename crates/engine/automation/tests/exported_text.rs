//! Regressions `issue-font-without-unicode-map-is-read` and `issue-export-line-in-reading-order`:
//! what a page shows is in the Word, HTML and text files exported from it, in its order.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_pdf_automation::{Automation, Content};
use serde_json::{Value, json};

fn tool(a: &mut Automation, name: &str, args: Value) -> Value {
    match a.call(name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}")).into_iter().next() {
        Some(Content::Json(v)) => v,
        other => panic!("expected JSON: {other:?}"),
    }
}

fn stream(data: &str) -> String {
    format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len())
}

/// One page: a price whose number is drawn last and in another font, a line in a font that names a
/// predefined CMap and has no `ToUnicode` map, and one in a font whose map leaves a character out.
fn page() -> Vec<u8> {
    let content = "BT /F1 12 Tf 72 700 Td ($) Tj 30.6 0 Td (/mo) Tj ET BT /F2 14 Tf 79 700 Td (100) Tj ET \
                   BT /F3 12 Tf 72 600 Td <41D5C5D2BB> Tj ET BT /F4 12 Tf 72 500 Td <4E2D6587> Tj ET";
    let map = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Part def /CMapType 2 def \
               1 begincodespacerange <0000> <ffff> endcodespacerange 1 beginbfchar <4E2D> <4E2D> endbfchar endcmap end end";
    let descendant =
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Any-Light /DW 1000 /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> >>";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R /F3 7 0 R /F4 8 0 R >> >> >>"
            .to_owned(),
        stream(content),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_owned(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /GBK-EUC-H /DescendantFonts [9 0 R] >>".to_owned(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /UniGB-UCS2-H /DescendantFonts [9 0 R] /ToUnicode 10 0 R >>".to_owned(),
        descendant.to_owned(),
        stream(map),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    out.extend(offsets.iter().flat_map(|offset| format!("{offset:010} 00000 n \n").into_bytes()));
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

/// The part `name` of a Word file.
fn part(zip: &[u8], name: &str) -> String {
    let at = |i: usize, n: usize| zip[i..i + n].iter().rev().fold(0usize, |v, b| v << 8 | *b as usize);
    let mut i = 0;
    while zip[i..].starts_with(b"PK\x03\x04") {
        let (size, name_len) = (at(i + 18, 4), at(i + 26, 2));
        let data = i + 30 + name_len;
        if &zip[i + 30..data] == name.as_bytes() {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut flate2::read::DeflateDecoder::new(&zip[data..data + size]), &mut s).unwrap();
            return s;
        }
        i = data + size;
    }
    panic!("{name} missing")
}

/// The words of `markup`, without its tags.
fn words(markup: &str) -> Vec<String> {
    let texts = markup.split('<').filter_map(|part| Some(part.split_once('>')?.1.trim().to_owned()));
    texts.filter(|text| !text.is_empty()).collect()
}

#[test]
fn what_a_page_shows_is_in_the_files_exported_from_it() {
    let dir = std::env::temp_dir().join(format!("kition-pdf-exported-text-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("page.pdf"), page()).unwrap();
    let mut a = Automation::new().with_root(&dir).unwrap();
    let doc = tool(&mut a, "doc_open", json!({ "path": "page.pdf" }))["doc"].as_u64().unwrap();
    let (named, left_out) = ("A\u{5F20}\u{4E00}", "\u{4E2D}\u{6587}");
    for ext in ["docx", "html"] {
        tool(&mut a, "doc_export_office", json!({ "doc": doc, "path": format!("page.{ext}") }));
        let file = std::fs::read(dir.join(format!("page.{ext}"))).unwrap();
        let markup = if ext == "docx" { part(&file, "word/document.xml") } else { String::from_utf8(file).unwrap() };
        let body = markup.split_once("<body").or_else(|| markup.split_once("<w:body")).unwrap().1;
        assert_eq!(words(body), ["$", "100", "/mo", named, left_out], "{ext}: {markup}");
    }
    let text = tool(&mut a, "text.extract", json!({ "doc": doc }))["pages"][0]["text"].as_str().unwrap().to_owned();
    tool(&mut a, "doc_export_text", json!({ "doc": doc, "path": "page.txt" }));
    let file = std::fs::read_to_string(dir.join("page.txt")).unwrap();
    for text in [text, file] {
        assert!(["$100/mo", named, left_out].iter().all(|part| text.contains(part)), "{text}");
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
