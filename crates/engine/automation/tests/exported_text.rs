//! Regressions `issue-font-without-unicode-map-is-read`, `issue-export-line-in-reading-order` and
//! `issue-export-tables-and-lines`: what a page shows is in the Word, HTML and text files exported from
//! it, in its order.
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
    file(&["BT /F1 12 Tf 72 700 Td ($) Tj 30.6 0 Td (/mo) Tj ET BT /F2 14 Tf 79 700 Td (100) Tj ET \
            BT /F3 12 Tf 72 600 Td <41D5C5D2BB> Tj ET BT /F4 12 Tf 72 500 Td <4E2D6587> Tj ET"])
}

/// A file with a page for each of `contents`, which have Helvetica as `/F1`, its bold as `/F2`, and two
/// Chinese fonts: `/F3` with the codes of a Chinese character set and `/F4` with Unicode ones.
fn file(contents: &[&str]) -> Vec<u8> {
    let map = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Part def /CMapType 2 def \
               1 begincodespacerange <0000> <ffff> endcodespacerange 1 beginbfchar <4E2D> <4E2D> endbfchar endcmap end end";
    let descendant =
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Any-Light /DW 1000 /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> >>";
    let kids: Vec<String> = (0..contents.len()).map(|page| format!("{} 0 R", 11 + 2 * page)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len()),
        "<< /Font << /F1 5 0 R /F2 6 0 R /F3 7 0 R /F4 8 0 R >> >>".to_owned(),
        "null".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_owned(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /GBK-EUC-H /DescendantFonts [9 0 R] >>".to_owned(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /UniGB-UCS2-H /DescendantFonts [9 0 R] /ToUnicode 10 0 R >>".to_owned(),
        descendant.to_owned(),
        stream(map),
    ];
    for (page, content) in contents.iter().enumerate() {
        let contents = 12 + 2 * page;
        objects.push(format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents {contents} 0 R /Resources 3 0 R >>"));
        objects.push(stream(content));
    }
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

/// How wide Helvetica sets `text` at one point: of the letters these tests centre.
fn wide(text: &str) -> f64 {
    let of = |c: char| match c {
        'R' | 'C' => 0.722,
        'W' => 0.944,
        '0'..='9' => 0.556,
        other => panic!("{other}"),
    };
    text.chars().map(of).sum()
}

/// `text` at 10 points in the font `font`, on its own, as programs write the cells of a table.
fn shown(font: &str, x: f64, y: f64, text: &str) -> String {
    format!("BT /{font} 10 Tf {x} {y} Td ({text}) Tj ET\n")
}

/// Exports a file with the pages `contents`, as `ext`.
fn exported(contents: &[&str], ext: &str) -> Vec<u8> {
    static FILES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let number = FILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kition-pdf-exported-text-{}-{number}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("page.pdf"), file(contents)).unwrap();
    let mut a = Automation::new().with_root(&dir).unwrap();
    let doc = tool(&mut a, "doc_open", json!({ "path": "page.pdf" }))["doc"].as_u64().unwrap();
    tool(&mut a, "doc_export_office", json!({ "doc": doc, "path": format!("out.{ext}") }));
    let out = std::fs::read(dir.join(format!("out.{ext}"))).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    out
}

/// What a Word file holds, in order: a paragraph with its style, or the cells of each row of a table, one
/// that covers three columns as `text*3`.
#[derive(Debug, PartialEq)]
enum Part {
    Text(String, String),
    Table(Vec<Vec<String>>),
}

fn parts(docx: &[u8]) -> Vec<Part> {
    let document = part(docx, "word/document.xml");
    let after = |markup: &str, key: &str| Some(markup.split_once(key)?.1.split('"').next()?.to_owned());
    let body = document.split_once("<w:body>").unwrap().1.rsplit_once("<w:sectPr>").unwrap().0;
    let text = |markup: &str| markup.split('<').filter_map(|part| Some(part.strip_prefix("w:t ")?.split_once('>')?.1)).collect::<String>();
    let mut out = Vec::new();
    for (i, piece) in body.split("<w:tbl>").enumerate() {
        let mut rest = piece;
        if i > 0 {
            let (table, after_it) = piece.split_once("</w:tbl>").unwrap();
            let cell = |cell: &str| match after(cell, "<w:gridSpan w:val=\"") {
                Some(span) => format!("{}*{span}", text(cell)),
                None => text(cell),
            };
            out.push(Part::Table(table.split("<w:tr>").skip(1).map(|row| row.split("<w:tc>").skip(1).map(cell).collect()).collect()));
            rest = after_it;
        }
        let paragraphs = rest.split("</w:p>").map(|p| Part::Text(after(p, "<w:pStyle w:val=\"").unwrap_or_default(), text(p)));
        out.extend(paragraphs.filter(|p| !matches!(p, Part::Text(_, text) if text.is_empty())));
    }
    out
}

fn said(text: &str) -> Part {
    Part::Text(String::new(), text.to_owned())
}

fn grid(rows: &[&[&str]]) -> Part {
    Part::Table(rows.iter().map(|row| row.iter().map(|cell| (*cell).to_owned()).collect()).collect())
}

const HEAD: [&str; 4] = ["Name", "Q1", "Quarter two", "Total"];
const NORTH: [&str; 4] = ["North region", "3", "4", "7"];
const SOUTH: [&str; 4] = ["S", "1000", "2", "1002"];

/// A row of a table whose columns begin at 72 and are 110 wide.
fn row(y: f64, cells: &[&str]) -> String {
    cells.iter().enumerate().map(|(column, text)| shown("F1", 72.0 + 110.0 * column as f64, y, text)).collect()
}

/// A table under text that begins where its first column does keeps every cell, and the text over it, under
/// it and between it and the next one is no part of it. Each text is written once.
#[test]
fn a_table_keeps_its_cells_and_the_text_around_it_stays_text() {
    let over = "Some body text here for the test of a table.";
    let between = "One sentence between the tables.";
    let table = |top: f64| row(top, &HEAD) + &row(top - 18.0, &NORTH) + &row(top - 36.0, &SOUTH);
    let page =
        shown("F1", 72.0, 700.0, over) + &table(682.0) + &shown("F1", 72.0, 626.0, between) + &table(608.0) + &shown("F1", 72.0, 552.0, "End.");
    let cells = || grid(&[&HEAD, &NORTH, &SOUTH]);
    assert_eq!(parts(&exported(&[&page], "docx")), [said(over), cells(), said(between), cells(), said("End.")]);
    // A web page and an RTF file hold the same.
    for ext in ["html", "rtf"] {
        let file = String::from_utf8(exported(&[&page], ext)).unwrap();
        let count = |text: &str| {
            file.matches(&format!("{text}<")).count() + file.matches(&format!("{text}}}")).count() + file.matches(&format!("{text}\\par")).count()
        };
        assert_eq!((count("Quarter two"), count("Q1"), count(over), count(between)), (2, 2, 1, 1), "{ext}: {file}");
        assert_eq!(file.matches(if ext == "html" { "<table>" } else { "\\row" }).count(), if ext == "html" { 2 } else { 6 }, "{file}");
    }
    // A first cell filled up with spaces does not cover the one beside it.
    let filled = shown("F1", 72.0, 700.0, &format!("Name{}", " ".repeat(36))) + &row(700.0, &HEAD).replacen("(Name)", "( )", 1);
    let page = filled + &row(682.0, &NORTH) + &row(664.0, &SOUTH);
    assert_eq!(parts(&exported(&[&page], "docx")), [cells()]);
    // A cell that stands away from its column, beside one that reaches into it.
    let moved = "R0C0WWWWWWWWWW";
    let first = shown("F1", 60.0, 640.0, moved)
        + &shown("F1", 230.0, 640.0, "R0C1")
        + &shown("F1", 276.0, 640.0, "R0C2")
        + &shown("F1", 384.0, 640.0, "R0C3");
    let other = |r: usize| (0..4).map(|c| shown("F1", 60.0 + 108.0 * c as f64, 640.0 - 22.0 * r as f64, &format!("R{r}C{c}"))).collect::<String>();
    let table = grid(&[&[moved, "R0C1", "R0C2", "R0C3"], &["R1C0", "R1C1", "R1C2", "R1C3"], &["R2C0", "R2C1", "R2C2", "R2C3"]]);
    assert_eq!(parts(&exported(&[&(first + &other(1) + &other(2))], "docx")), [table]);
}

/// Tables of three rows or more are tables whichever side their columns are aligned to, and in whichever
/// order their cells are drawn.
#[test]
fn a_table_is_known_by_its_rows() {
    let cell = |r: usize, c: usize| format!("{}R{r}C{c}", "W".repeat(3 * r));
    let cells = |left: &dyn Fn(f64, usize) -> f64, by_column: bool| -> String {
        let mut order: Vec<(usize, usize)> = (0..3).flat_map(|r| (0..4).map(move |c| (r, c))).collect();
        if by_column {
            order.sort_by_key(|(r, c)| (*c, *r));
        }
        let at = |(r, c): (usize, usize)| shown("F1", left(wide(&cell(r, c)) * 10.0, c), 614.0 - 20.0 * r as f64, &cell(r, c));
        shown("F1", 39.0, 700.0, "Before") + &order.into_iter().map(at).collect::<String>() + &shown("F1", 41.0, 448.0, "After")
    };
    let texts: Vec<Vec<String>> = (0..3).map(|r| (0..4).map(|c| cell(r, c)).collect()).collect();
    let left = |_: f64, c: usize| 62.0 + 108.0 * c as f64;
    let centred = |width: f64, c: usize| 110.0 + 108.0 * c as f64 - width / 2.0;
    let right = |width: f64, c: usize| 160.0 + 108.0 * c as f64 - width;
    for page in [cells(&left, false), cells(&left, true), cells(&centred, false), cells(&centred, true), cells(&right, false), cells(&right, true)] {
        assert_eq!(parts(&exported(&[&page], "docx")), [said("Before"), Part::Table(texts.clone()), said("After")], "{page}");
    }
    // The header and the total of a centred table that leave cells empty are rows of it.
    let centre =
        |y: f64, cells: &[(usize, &str)]| cells.iter().map(|(c, text)| shown("F1", centred(wide(text) * 10.0, *c), y, text)).collect::<String>();
    let page = centre(640.0, &[(1, "R1"), (2, "R2"), (3, "R3")])
        + &centre(620.0, &[(0, "C1"), (1, "10"), (2, "20"), (3, "30")])
        + &centre(600.0, &[(0, "C2"), (1, "1"), (2, "2"), (3, "3")])
        + &centre(580.0, &[(0, "C3"), (1, "111"), (2, "222"), (3, "333")])
        + &centre(560.0, &[(0, "CCC"), (3, "366")]);
    let table =
        grid(&[&["", "R1", "R2", "R3"], &["C1", "10", "20", "30"], &["C2", "1", "2", "3"], &["C3", "111", "222", "333"], &["CCC", "", "", "366"]]);
    assert_eq!(parts(&exported(&[&page], "docx")), [table]);
    // Three columns of running text are no table.
    let words = "running words of a column that go on";
    let column = |c: usize| (0..9).map(|line| shown("F1", 40.0 + 180.0 * c as f64, 700.0 - 12.0 * line as f64, words)).collect::<String>();
    let running = vec![words; 9].join(" ");
    assert_eq!(parts(&exported(&[&(column(0) + &column(1) + &column(2))], "docx")), [said(&running), said(&running), said(&running)]);
}

/// A cell of two lines is one cell, also between cells of one.
#[test]
fn a_wrapped_cell_is_one_cell() {
    let line = |r: usize| {
        let y = 700.0 - 30.0 * r as f64;
        let words = [format!("Row {r}"), "a description".to_owned(), "of two lines".to_owned(), format!("{r}00")];
        shown("F1", 72.0, y, &words[0])
            + &shown("F1", 160.0, y, &words[1])
            + &shown("F1", 160.0, y - 12.0, &words[2])
            + &shown("F1", 300.0, y, &words[3])
    };
    let page: String = (0..3).map(line).collect();
    let two = "a description of two lines";
    assert_eq!(parts(&exported(&[&page], "docx")), [grid(&[&["Row 0", two, "000"], &["Row 1", two, "100"], &["Row 2", two, "200"]])]);
}

/// The pieces a line is drawn in, a font each, are one line with each piece in its own style; no spaces
/// come between Chinese characters, there or where a line wraps. A heading is short by its characters.
#[test]
fn a_line_in_several_fonts_is_one_line() {
    let at = |font: &str, size: f64, x: f64, y: f64, codes: &str| format!("BT /{font} {size} Tf {x} {y} Td <{codes}> Tj ET\n");
    let utf16 = |text: &str| text.encode_utf16().map(|unit| format!("{unit:04X}")).collect::<String>();
    let chinese = |size: f64, x: f64, y: f64, text: &str| at("F4", size, x, y, &utf16(text));
    let sentence =
        ["\u{4E0B}\u{9762}\u{662F}\u{5404}\u{5B63}\u{5EA6}\u{7684}\u{6570}\u{636E}", "\u{4F9B}\u{56DE}\u{5F52}", "\u{6D4B}\u{8BD5}\u{4F7F}\u{7528}"];
    let long = "\u{5B63}\u{5EA6}\u{5C0F}\u{7ED3}".repeat(18);
    let body = "Enough words in the size of the body text that it is the one most of this page is set in, as on any other page of a report.";
    let page = [
        // The last character of a heading in another font.
        chinese(20.0, 72.0, 740.0, "\u{5B63}\u{5EA6}\u{5C0F}"),
        at("F3", 20.0, 132.0, 740.0, "BDE1"),
        // The signs of a sentence of two lines too.
        chinese(10.0, 72.0, 700.0, sentence[0]),
        at("F3", 10.0, 162.0, 700.0, "A3AC"),
        chinese(10.0, 172.0, 700.0, sentence[1]),
        chinese(10.0, 72.0, 686.0, sentence[2]),
        at("F3", 10.0, 112.0, 686.0, "A1A3"),
        // A number between two characters.
        chinese(10.0, 72.0, 640.0, "\u{7B2C}"),
        shown("F1", 82.0, 640.0, "1"),
        chinese(10.0, 90.0, 640.0, "\u{9875}"),
        // Two words, and the space between them that is drawn on its own.
        shown("F1", 72.0, 600.0, "The"),
        shown("F1", 89.2, 600.0, " "),
        shown("F2", 95.0, 600.0, "total"),
        shown("F1", 72.0, 560.0, body),
        chinese(5.0, 72.0, 520.0, &long),
        chinese(14.0, 72.0, 480.0, &long[..210]),
    ];
    let file = exported(&[&page.concat()], "docx");
    let heading = |level: u8, text: &str| Part::Text(format!("Heading{level}"), text.to_owned());
    let expected = [
        heading(1, "\u{5B63}\u{5EA6}\u{5C0F}\u{7ED3}"),
        said(&format!("{}\u{FF0C}{}{}\u{3002}", sentence[0], sentence[1], sentence[2])),
        said("\u{7B2C}1\u{9875}"),
        said("The total"),
        said(body),
        said(&long),
        heading(2, &long[..210]),
    ];
    assert_eq!(parts(&file), expected);
    let document = part(&file, "word/document.xml");
    assert!(
        document.contains(">The </w:t></w:r><w:r><w:rPr><w:b/><w:sz w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\">total</w:t>"),
        "{document}"
    );
}

/// Opens a file with the pages `contents`, runs `edits` on it and exports it as a Word file, a web page and
/// an RTF file.
fn exported_after(file: &[u8], edits: &[(&str, Value)]) -> (Vec<u8>, String, String) {
    static FILES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let number = FILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kition-pdf-exported-marks-{}-{number}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("page.pdf"), file).unwrap();
    let mut a = Automation::new().with_root(&dir).unwrap();
    let doc = tool(&mut a, "doc_open", json!({ "path": "page.pdf" }))["doc"].as_u64().unwrap();
    for (name, args) in edits {
        let mut args = args.clone();
        args["doc"] = json!(doc);
        a.call(name, &args).unwrap();
    }
    let [docx, html, rtf] = ["docx", "html", "rtf"].map(|ext| {
        tool(&mut a, "doc_export_office", json!({ "doc": doc, "path": format!("out.{ext}") }));
        std::fs::read(dir.join(format!("out.{ext}"))).unwrap()
    });
    std::fs::remove_dir_all(&dir).unwrap();
    (docx, String::from_utf8(html).unwrap(), String::from_utf8(rtf).unwrap())
}

/// The headers and footers of the sections of a Word file, in order: their texts, with a tab between what
/// stands on the left, in the middle and on the right.
fn margins(docx: &[u8]) -> Vec<(String, String)> {
    let (document, rels) = (part(docx, "word/document.xml"), part(docx, "word/_rels/document.xml.rels"));
    let types = part(docx, "[Content_Types].xml");
    let of = |section: &str, kind: &str| {
        let id = section.split_once(&format!("<w:{kind}Reference w:type=\"default\" r:id=\"")).unwrap().1.split('"').next().unwrap();
        let target = rels.split_once(&format!("Id=\"{id}\"")).unwrap().1.split_once("Target=\"").unwrap().1.split('"').next().unwrap();
        assert!(types.contains(&format!("PartName=\"/word/{target}\"")), "{types}");
        let margin = part(docx, &format!("word/{target}")).replace("<w:tab/>", "<w:t >\t<");
        margin.split('<').filter_map(|part| Some(part.strip_prefix("w:t ")?.split_once('>')?.1)).collect::<String>()
    };
    document.split("<w:sectPr>").skip(1).map(|section| (of(section, "header"), of(section, "footer"))).collect()
}

/// Headers, footers and watermarks are no part of the text of the pages: they take no part in what is a
/// heading or a table. Word and RTF files have them as their own headers and footers, with the number of
/// each page, a web page once before and once after the text.
#[test]
fn headers_and_footers_are_exported_as_such() {
    let table: String = ["R0", "R1", "R2"].iter().enumerate().map(|(r, text)| row(500.0 - 20.0 * r as f64, &[text, "C1", "C2"])).collect();
    let pages = ["One", "Two", "Three"].map(|text| shown("F1", 72.0, 700.0, text) + &table);
    let marks = [
        ("file.setWatermark", json!({ "text": "DRAFT COPY" })),
        (
            "file.setHeaderFooter",
            json!({ "headerLeft": "Internal report of the year", "headerRight": "R\u{E9}sum\u{E9}", "footerCenter": "Page <<1>> of three", "fontSize": 19 }),
        ),
    ];
    let (docx, html, rtf) = exported_after(&file(&pages.each_ref().map(String::as_str)), &marks);
    let table = || grid(&[&["R0", "C1", "C2"], &["R1", "C1", "C2"], &["R2", "C1", "C2"]]);
    assert_eq!(parts(&docx), [said("One"), table(), said("Two"), table(), said("Three"), table()]);
    let header = "Internal report of the year\t\tR\u{E9}sum\u{E9}";
    let expected: Vec<(String, String)> = (1..4).map(|page| (header.to_owned(), format!("\tPage {page} of three"))).collect();
    assert_eq!(margins(&docx), expected);
    let text = html.split_once("<body>").unwrap().1;
    assert!(text.trim_start().starts_with("<header>\n<p>Internal report of the year</p>\n<p>R\u{E9}sum\u{E9}</p>\n</header>\n<p>One</p>"), "{html}");
    assert!(text.contains("</table>\n<footer>\n<p>Page 1 of three</p>\n</footer>\n</body>"), "{html}");
    assert!(!html.contains("DRAFT") && !rtf.contains("DRAFT"));
    assert_eq!((html.matches("Internal").count(), html.matches("of three").count()), (1, 1), "{html}");
    for page in 1..4 {
        assert_eq!(rtf.matches(&format!("Page {page} of three")).count(), 1, "{rtf}");
    }
    assert_eq!((rtf.matches("{\\header ").count(), rtf.matches("{\\footer ").count(), rtf.matches("\\sect\n").count()), (3, 3, 2), "{rtf}");

    // The same on every page: one section, with a page break between the pages.
    let marks = [("file.setHeaderFooter", json!({ "footerLeft": "Acme" }))];
    let (docx, _, rtf) = exported_after(&file(&pages.each_ref().map(String::as_str)), &marks);
    assert_eq!(margins(&docx), [(String::new(), "Acme".to_owned())]);
    assert_eq!(part(&docx, "word/document.xml").matches("w:type=\"page\"").count(), 2);
    assert_eq!((rtf.matches("Acme").count(), rtf.matches("\\page\n").count()), (1, 2), "{rtf}");

    // On a page without one it is empty, not the one of the page before; and on a page shown turned it
    // is the header.
    let marks = [
        ("page.rotate", json!({ "pages": [1], "degrees": 90 })),
        ("file.setHeaderFooter", json!({ "headerCenter": "Acme", "footerRight": "End", "pages": [1, 3] })),
    ];
    let (docx, ..) = exported_after(&file(&pages.each_ref().map(String::as_str)), &marks);
    let marked = || ("\tAcme".to_owned(), "\t\tEnd".to_owned());
    assert_eq!(margins(&docx), [marked(), (String::new(), String::new()), marked()]);
}

/// Files say of a footer that it is a header, and other programs' files name the marks in their own way;
/// where one stands on the page tells which it is. Text without a mark is text of the page.
#[test]
fn marks_in_other_files_are_told_apart_by_their_place() {
    let marked = |properties: &str, text: &str| format!("/Artifact {properties} BDC\n{text}EMC\n");
    let both = shown("F1", 72.0, 770.0, "Top") + &shown("F1", 300.0, 20.0, "7");
    let page = shown("F1", 72.0, 400.0, "Text")
        + &marked("<</Type /Pagination /Subtype /Header /PCMark /HeaderFooter>>", &both)
        + &marked("<</Type /Pagination>>", &shown("F1", 500.0, 20.0, "Low"))
        + &marked("<</Type /Pagination /Subtype /Watermark>>", &shown("F1", 72.0, 300.0, "Seal"))
        + &marked("<</Type /Pagination /Subtype /Header>>", &format!("/Span <</Lang (en)>> BDC\n{}EMC\n", shown("F1", 500.0, 770.0, "Right")))
        + &marked("<</Type /Layout>>", &shown("F1", 72.0, 200.0, "Layout"))
        + &shown("F1", 72.0, 10.0, "Unmarked");
    let (docx, html, _) = exported_after(&file(&[&page]), &[]);
    assert_eq!(parts(&docx), [said("Text"), said("Layout"), said("Unmarked")]);
    assert_eq!(margins(&docx), [("Top\t\tRight".to_owned(), "\t7\tLow".to_owned())]);
    assert!(!html.contains("Seal"), "{html}");
}
