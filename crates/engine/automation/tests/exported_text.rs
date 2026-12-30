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

/// A file with a page for each of `contents`, which have Helvetica as `/F1`, its bold as `/F2`, and two
/// Chinese fonts: `/F3` with the codes of a Chinese character set and `/F4` with Unicode ones.
fn file(contents: &[&str]) -> Vec<u8> {
    let map = "/CIDInit /ProcSet findresource begin 12 dict begin begincmap /CMapName /Part def /CMapType 2 def \
               1 begincodespacerange <0000> <ffff> endcodespacerange 1 beginbfchar <4E2D> <4E2D> endbfchar endcmap end end";
    let descendant =
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Any-Light /DW 1000 /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> >>";
    let kids: Vec<String> = (0..contents.len()).map(|page| format!("{} 0 R", 10 + 2 * page)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Kids [{}] /Count {} >>", kids.join(" "), kids.len()),
        "<< /Font << /F1 4 0 R /F2 5 0 R /F3 6 0 R /F4 7 0 R >> >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_owned(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".to_owned(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /GBK-EUC-H /DescendantFonts [8 0 R] >>".to_owned(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /UniGB-UCS2-H /DescendantFonts [8 0 R] /ToUnicode 9 0 R >>".to_owned(),
        descendant.to_owned(),
        stream(map),
    ];
    for (page, content) in contents.iter().enumerate() {
        let contents = 11 + 2 * page;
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

/// What a file is exported to.
struct Exported {
    docx: Vec<u8>,
    html: String,
    rtf: String,
}

/// Opens `file`, runs `edits` on it and exports it.
fn exported_after(file: &[u8], edits: &[(&str, Value)]) -> Exported {
    static FILES: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let number = FILES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kition-pdf-exported-files-{}-{number}", std::process::id()));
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
    Exported { docx, html: String::from_utf8(html).unwrap(), rtf: String::from_utf8(rtf).unwrap() }
}

/// Exports a file with the pages `contents`.
fn exported(contents: &[&str]) -> Exported {
    exported_after(&file(contents), &[])
}

/// What a Word file holds, in order: a paragraph with its style, or the cells of each row of a table, one
/// that covers three columns as `text*3`.
#[derive(Clone, Debug, PartialEq)]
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

/// The rows of a table, each filled up with empty cells to all its columns.
fn filled(mut rows: Vec<Vec<String>>) -> Part {
    let covers = |cell: &String| cell.rsplit_once('*').map_or(1, |(_, span)| span.parse().unwrap());
    let width = |row: &Vec<String>| row.iter().map(covers).sum::<usize>();
    let columns = rows.iter().map(width).max().unwrap_or(0);
    for row in &mut rows {
        let missing = columns - width(row);
        row.extend(std::iter::repeat_n(String::new(), missing));
    }
    Part::Table(rows)
}

/// `markup` without its tags.
fn untagged(markup: &str) -> String {
    markup.split('<').enumerate().map(|(i, part)| if i == 0 { part } else { part.split_once('>').unwrap().1 }).collect()
}

/// What a web page holds, in order; and what is before and after all of it as its header and footer.
fn web_parts(html: &str) -> (Vec<Part>, [Vec<String>; 2]) {
    let mut body = html.split_once("<body>").unwrap().1.split_once("</body>").unwrap().0.trim().to_owned();
    let margin = |body: &mut String, tag: &str| {
        let (open, close) = (format!("<{tag}>"), format!("</{tag}>"));
        let Some((before, rest)) = body.split_once(&open) else { return Vec::new() };
        let (inside, after) = rest.split_once(&close).unwrap();
        assert!(if tag == "header" { before.is_empty() } else { after.is_empty() }, "{body}");
        let texts = inside.split("</p>").map(|text| untagged(text).trim().to_owned()).filter(|text| !text.is_empty()).collect();
        *body = format!("{before}{after}");
        texts
    };
    let margins = [margin(&mut body, "header"), margin(&mut body, "footer")];
    let mut out = Vec::new();
    for (i, piece) in body.split("<table>").enumerate() {
        let mut rest = piece;
        if i > 0 {
            let (table, after) = piece.split_once("</table>").unwrap();
            let cell = |cell: &str| {
                let text = untagged(&format!("<{}", cell.split_once("</td>").unwrap().0));
                match cell.strip_prefix(" colspan=\"") {
                    Some(span) => format!("{text}*{}", span.split('"').next().unwrap()),
                    None => text,
                }
            };
            out.push(filled(table.split("<tr>").skip(1).map(|row| row.split("<td").skip(1).map(cell).collect()).collect()));
            rest = after;
        }
        for line in rest.lines().filter(|line| !line.is_empty() && *line != "<hr>" && !line.contains("<img ")) {
            let style = line.strip_prefix("<h").map_or(String::new(), |level| format!("Heading{}", &level[..1]));
            out.push(Part::Text(style, untagged(line)));
        }
    }
    (out, margins)
}

/// What an RTF file holds, in order; and the header and footer of each of its sections.
fn rtf_parts(rtf: &str) -> (Vec<Part>, Vec<(String, String)>) {
    let (mut out, mut sections): (Vec<Part>, Vec<(String, String)>) = (Vec::new(), Vec::new());
    // The rows of the table being read: the text of each cell and where it ends.
    let mut rows: Vec<Vec<(String, i64)>> = Vec::new();
    let (mut ends, mut cells, mut text) = (Vec::new(), Vec::new(), String::new());
    fn table(rows: &mut Vec<Vec<(String, i64)>>) -> Option<Part> {
        let mut edges: Vec<i64> = rows.iter().flatten().map(|(_, end)| *end).collect();
        edges.sort_unstable();
        edges.dedup();
        let row = |row: Vec<(String, i64)>| {
            let mut from = 0;
            let cell = |(text, end): (String, i64)| {
                let to = edges.iter().position(|edge| *edge == end).unwrap() + 1;
                let span = to - std::mem::replace(&mut from, to);
                if span > 1 { format!("{text}*{span}") } else { text }
            };
            row.into_iter().map(cell).collect()
        };
        let rows: Vec<Vec<String>> = std::mem::take(rows).into_iter().map(row).collect();
        (!rows.is_empty()).then(|| filled(rows))
    }
    // Where the text of each open group goes.
    let mut into = vec!["body"];
    let mut rest = rtf;
    while let Some(c) = rest.chars().next() {
        let after = &rest[c.len_utf8()..];
        match c {
            '{' => into.push(into.last().unwrap()),
            '}' => {
                into.pop();
            }
            '\n' => {}
            '\\' if after.starts_with(['\\', '{', '}']) => {
                text.push_str(&after[..1]);
                rest = &after[1..];
                continue;
            }
            '\\' => {
                let word = &after[..after.find(|c: char| !c.is_ascii_alphabetic()).unwrap()];
                let after = &after[word.len()..];
                let number = &after[..after.find(|c: char| !(c.is_ascii_digit() || c == '-')).unwrap()];
                rest = after[number.len()..].strip_prefix(' ').unwrap_or(&after[number.len()..]);
                let place = into.last_mut().unwrap();
                match word {
                    "fonttbl" | "colortbl" => *place = "nowhere",
                    "header" | "footer" => *place = if word == "header" { "header" } else { "footer" },
                    "sectd" => sections.push(Default::default()),
                    "u" => {
                        // A sign past the first plane is two units; these tests have none.
                        text.push(char::from_u32(u32::from(number.parse::<i32>().unwrap() as u16)).unwrap());
                        rest = rest.strip_prefix('?').unwrap();
                    }
                    "tab" => text.push('\t'),
                    "cellx" => ends.push(number.parse().unwrap()),
                    "cell" => cells.push(std::mem::take(&mut text)),
                    "row" => rows.push(cells.drain(..).zip(ends.drain(..)).collect()),
                    "par" => {
                        let text = std::mem::take(&mut text);
                        match *place {
                            "body" => {
                                out.extend(table(&mut rows));
                                out.push(Part::Text(String::new(), text));
                            }
                            place => {
                                let (header, footer) = sections.last_mut().unwrap();
                                let margin = if place == "header" { header } else { footer };
                                *margin = format!("{margin}\n{}", text.trim_end_matches('\t')).trim_start_matches('\n').to_owned();
                            }
                        }
                    }
                    _ => {}
                }
                continue;
            }
            c if *into.last().unwrap() != "nowhere" => text.push(c),
            _ => {}
        }
        rest = after;
    }
    assert!(text.is_empty() && cells.is_empty(), "{text:?}, {cells:?}");
    out.extend(table(&mut rows));
    (out, sections)
}

impl Exported {
    /// Every paragraph and every cell of the three files is as `expected`. RTF files have no headings.
    fn holds(&self, expected: &[Part], what: &str) {
        assert_eq!(parts(&self.docx), expected, "{what}, docx");
        assert_eq!(web_parts(&self.html).0, expected, "{what}, html: {}", self.html);
        let plain = |part: &Part| match part {
            Part::Text(_, text) => said(text),
            Part::Table(rows) => Part::Table(rows.clone()),
        };
        assert_eq!(rtf_parts(&self.rtf).0, expected.iter().map(plain).collect::<Vec<_>>(), "{what}, rtf: {}", self.rtf);
    }

    /// The header and the footer of each page after one with others, in Word and RTF files; and the texts
    /// before and after the text of the web page.
    fn is_marked(&self, sections: &[(String, String)], header: &[&str], footer: &[&str]) {
        assert_eq!(margins(&self.docx), sections, "docx");
        assert_eq!(rtf_parts(&self.rtf).1, sections, "rtf: {}", self.rtf);
        assert_eq!(web_parts(&self.html).1, [header, footer], "html: {}", self.html);
    }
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
    exported(&[&page]).holds(&[said(over), cells(), said(between), cells(), said("End.")], "between text");
    // A first cell filled up with spaces does not cover the one beside it.
    let filled = shown("F1", 72.0, 700.0, &format!("Name{}", " ".repeat(36))) + &row(700.0, &HEAD).replacen("(Name)", "( )", 1);
    let page = filled + &row(682.0, &NORTH) + &row(664.0, &SOUTH);
    exported(&[&page]).holds(&[cells()], "a cell filled up with spaces");
    // A cell that stands away from its column, beside one that reaches into it.
    let moved = "R0C0WWWWWWWWWW";
    let first = shown("F1", 60.0, 640.0, moved)
        + &shown("F1", 230.0, 640.0, "R0C1")
        + &shown("F1", 276.0, 640.0, "R0C2")
        + &shown("F1", 384.0, 640.0, "R0C3");
    let other = |r: usize| (0..4).map(|c| shown("F1", 60.0 + 108.0 * c as f64, 640.0 - 22.0 * r as f64, &format!("R{r}C{c}"))).collect::<String>();
    let table = grid(&[&[moved, "R0C1", "R0C2", "R0C3"], &["R1C0", "R1C1", "R1C2", "R1C3"], &["R2C0", "R2C1", "R2C2", "R2C3"]]);
    exported(&[&(first + &other(1) + &other(2))]).holds(&[table], "a cell away from its column");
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
        exported(&[&page]).holds(&[said("Before"), Part::Table(texts.clone()), said("After")], &page);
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
    exported(&[&page]).holds(&[table], "rows with empty cells");
    // Three columns of running text are no table.
    let words = "running words of a column that go on";
    let column = |c: usize| (0..9).map(|line| shown("F1", 40.0 + 180.0 * c as f64, 700.0 - 12.0 * line as f64, words)).collect::<String>();
    let running = [words; 9].join(" ");
    exported(&[&(column(0) + &column(1) + &column(2))]).holds(&[said(&running), said(&running), said(&running)], "running text");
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
    exported(&[&page]).holds(&[grid(&[&["Row 0", two, "000"], &["Row 1", two, "100"], &["Row 2", two, "200"]])], "wrapped cells");
}

/// A word that a hyphen parts at the end of a line is one word. A hyphen between two numbers is kept.
#[test]
fn a_hyphen_at_the_end_of_a_line_is_kept_unless_it_parts_a_word() {
    let lines = ["The report of the years 2024-", "2025 is a docu-", "ment of 12-", "point letters."];
    let page: String = lines.iter().enumerate().map(|(line, text)| shown("F1", 72.0, 700.0 - 12.0 * line as f64, text)).collect();
    exported(&[&page]).holds(&[said("The report of the years 2024-2025 is a document of 12-point letters.")], "hyphens");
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
    let files = exported(&[&page.concat()]);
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
    files.holds(&expected, "several fonts");
    let document = part(&files.docx, "word/document.xml");
    assert!(
        document.contains(">The </w:t></w:r><w:r><w:rPr><w:b/><w:sz w:val=\"20\"/></w:rPr><w:t xml:space=\"preserve\">total</w:t>"),
        "{document}"
    );
}

/// The cells of a row may be shown by one text object, which moves from one to the next. A wide space in a
/// line that is no row of a table is a space.
#[test]
fn cells_drawn_as_one_text_are_cells() {
    // Each row in a text object of its own, and all of them in one.
    let cells = [["a", "b", "c"], ["d", "e", "f"], ["g", "h", "i"]];
    let row = |cells: &[&str; 3]| format!("({}) Tj 30 0 Td ({}) Tj 30 0 Td ({}) Tj", cells[0], cells[1], cells[2]);
    let apart: String = cells.iter().enumerate().map(|(r, cells)| format!("BT /F1 10 Tf 72 {} Td {} ET\n", 700 - 30 * r, row(cells))).collect();
    let one = format!("BT /F1 10 Tf 72 700 Td {} ET\n", cells.each_ref().map(row).join(" -60 -30 Td "));
    // The spaces between the cells as moves of one operator.
    let moves: String = cells
        .iter()
        .enumerate()
        .map(|(r, c)| format!("BT /F1 10 Tf 72 {} Td [({}) -3000 ({}) -3000 ({})] TJ ET\n", 700 - 30 * r, c[0], c[1], c[2]))
        .collect();
    let table = || grid(&[&cells[0], &cells[1], &cells[2]]);
    for page in [apart, one, moves] {
        let page = shown("F1", 72.0, 740.0, "Before") + &page + &shown("F1", 72.0, 600.0, "After");
        exported(&[&page]).holds(&[said("Before"), table(), said("After")], &page);
    }
    // One that leaves a cell empty is a row all the same.
    let rows =
        ["[(a) -3000 (b) -3000 (c)]", "[(d) -3000 (e) -3000 (f)]", "[(g) -3000 (h) -3000 (i)]", "[(j) -6890 (l)]", "[(m) -3000 (n) -3000 (o)]"];
    let page: String = rows.iter().enumerate().map(|(r, row)| format!("BT /F1 10 Tf 72 {} Td {row} TJ ET\n", 700 - 30 * r)).collect();
    let table = grid(&[&cells[0], &cells[1], &cells[2], &["j", "", "l"], &["m", "n", "o"]]);
    exported(&[&page]).holds(&[table], "a row with an empty cell");
    // Three lines of Chinese characters that are spaced out.
    let line = |r: usize| format!("BT /F4 10 Tf 72 {} Td [<53D1> -1500 <6587> -1500 <673A> -1500 <5173>] TJ ET\n", 700 - 30 * r);
    let spaced = || said("\u{53D1} \u{6587} \u{673A} \u{5173}");
    exported(&[&(0..3).map(line).collect::<String>()]).holds(&[spaced(), spaced(), spaced()], "letters spaced out");
    // The number of a clause and its words, and a line of three parts: text.
    let list: String = (1..4).map(|n| format!("BT /F1 10 Tf 72 {} Td ({n}.) Tj 30 0 Td (Clause number {n}) Tj ET\n", 700 - 40 * n)).collect();
    let line = "BT /F1 10 Tf 72 500 Td (Date:) Tj 40 0 Td (Place:) Tj 45 0 Td (Name:) Tj ET\n";
    let clauses = [said("1. Clause number 1"), said("2. Clause number 2"), said("3. Clause number 3"), said("Date: Place: Name:")];
    exported(&[&(list + line)]).holds(&clauses, "clauses");
}

/// A sentence between two tables is a sentence, also when it ends where a column of the table under it does,
/// and when the tables are found in different ways: the one over it by its rows, the other by its columns.
#[test]
fn a_sentence_between_two_tables_is_in_neither() {
    let table = |top: f64, rows: usize, first: usize| -> String {
        let cells = (0..rows * 3).map(|cell| {
            let (r, c) = (cell / 3, cell % 3);
            shown("F1", 72.0 + 108.0 * c as f64, top - 30.0 * r as f64, &(first + cell).to_string())
        });
        cells.collect()
    };
    let cells = |rows: usize, first: usize| Part::Table((0..rows).map(|r| (0..3).map(|c| (first + 3 * r + c).to_string()).collect()).collect());
    // Set as wide as it takes to end with the second column of the table under it: a number of three digits,
    // 16.68 wide, from 180.
    let sentence = "This is a sentence.";
    let (is, ends) = (83.37, 196.68);
    let between = format!("BT /F1 10 Tf {:.3} Tz 72 610 Td ({sentence}) Tj ET\n", (ends - 72.0) / is * 100.0);
    for (over, under) in [(3, 2), (2, 3), (3, 3), (2, 2)] {
        let page = table(610.0 + 30.0 * over as f64, over, 101) + &between + &table(580.0, under, 201);
        exported(&[&page]).holds(&[cells(over, 101), said(sentence), cells(under, 201)], &format!("{over} rows over it, {under} under it"));
    }
    // One with wide spaces, and what follows them under the columns of the tables.
    for (third, sentence) in [(216.0, "[(This) -800 (is a sentence.)]"), (116.0, "[(This) -800 (is) -988.9 (a sentence.)]")] {
        let table = |top: f64, first: usize| -> String {
            let digit = |cell: usize| shown("F1", [72.0, 98.89, third][cell % 3], top - 30.0 * (cell / 3) as f64, &(first + cell).to_string());
            (0..9).map(digit).collect()
        };
        let page = table(700.0, 10) + &format!("BT /F1 10 Tf 72 610 Td {sentence} TJ ET\n") + &table(580.0, 20);
        exported(&[&page]).holds(&[cells(3, 10), said("This is a sentence."), cells(3, 20)], sentence);
    }
}

/// The columns of a table may stand as close as the words of a line. They are told by their rows: one side
/// of the space between two of them is straight. Words that stand under each other are still a line each.
#[test]
fn columns_that_stand_close_are_columns() {
    let numbers = |r: usize, columns: usize| -> Vec<String> { (0..columns).map(|c| (12_345 + 1_111 * (3 * r + c)).to_string()).collect() };
    // Five digits, 27.8 wide, and 1.5 to the next ones.
    let row = |r: usize, cells: &[String]| -> String {
        let shown = |(c, text): (usize, &String)| shown("F1", 72.0 + 29.3 * c as f64, 700.0 - 30.0 * r as f64, text);
        cells.iter().enumerate().filter(|(_, text)| !text.is_empty()).map(shown).collect()
    };
    for (columns, rows) in [(3, 3), (2, 3), (5, 4)] {
        let cells: Vec<Vec<String>> = (0..rows).map(|r| numbers(r, columns)).collect();
        let page: String = cells.iter().enumerate().map(|(r, cells)| row(r, cells)).collect();
        exported(&[&page]).holds(&[Part::Table(cells)], &format!("{rows} rows of {columns}"));
    }
    // Rows that leave a cell empty.
    let mut cells: Vec<Vec<String>> = (0..6).map(|r| numbers(r, 4)).collect();
    (cells[0][1], cells[4][0]) = (String::new(), String::new());
    let page: String = cells.iter().enumerate().map(|(r, cells)| row(r, cells)).collect();
    exported(&[&page]).holds(&[Part::Table(cells)], "rows with an empty cell");
    // Names of other widths, the widest of which nearly meets the number after it.
    let names = ["WWWWWWWW", "C", "WRC"].map(|name| [name.to_owned(), format!("{}", 7 * name.len()), "C".to_owned()]);
    let page: String = (0..3)
        .map(|r| {
            let y = 700.0 - 30.0 * r as f64;
            shown("F1", 72.0, y, &names[r][0]) + &shown("F1", 149.5, y, &names[r][1]) + &shown("F1", 200.0, y, &names[r][2])
        })
        .collect();
    exported(&[&page]).holds(&[Part::Table(names.map(Vec::from).to_vec())], "names and numbers");
    // Three lines of the same words but for a number, and three with a number between two characters.
    let step = |r: usize| {
        let y = 700.0 - 30.0 * r as f64;
        shown("F1", 72.0, y, "Step") + &shown("F1", 95.35, y, &format!("1{r}")) + &shown("F1", 109.25, y, "done")
    };
    let clause = |r: usize| {
        let y = 600.0 - 30.0 * r as f64;
        format!("BT /F4 10 Tf 72 {y} Td <7B2C> Tj ET\n{}BT /F4 10 Tf 92.56 {y} Td <7AE0> Tj ET\n", shown("F1", 84.5, y, &r.to_string()))
    };
    let page = (0..3).map(step).chain((0..3).map(clause)).collect::<String>();
    let lines: Vec<Part> = (0..3).map(|r| said(&format!("Step 1{r} done"))).chain((0..3).map(|r| said(&format!("\u{7B2C}{r}\u{7AE0}")))).collect();
    exported(&[&page]).holds(&lines, "lines alike");
}

/// However a page is turned, its text is read along its own lines: the pieces of a line are one line, the
/// cells of a table a table, and paragraphs follow each other as they are read.
#[test]
fn a_turned_page_says_the_same() {
    let page = shown("F1", 72.0, 700.0, "One line in")
        + &shown("F2", 122.58, 700.0, "two fonts.")
        + &row(660.0, &HEAD)
        + &row(642.0, &NORTH)
        + &row(624.0, &SOUTH)
        + &shown("F1", 72.0, 560.0, "The first line of a paragraph and")
        + &shown("F1", 72.0, 548.0, "the second one.");
    let expected = [said("One line in two fonts."), grid(&[&HEAD, &NORTH, &SOUTH]), said("The first line of a paragraph and the second one.")];
    exported(&[&page]).holds(&expected, "upright");
    for degrees in [90, 180, 270] {
        let edits = [("page.rotate", json!({ "pages": [1], "degrees": degrees }))];
        exported_after(&file(&[&page]), &edits).holds(&expected, &format!("the page turned by {degrees}"));
    }
    // Turned in the content itself, on a page that is not; by a slant as well.
    for (degrees, x, y) in [(90, 600.0, 0.0), (180, 600.0, 800.0), (270, 0.0, 800.0), (20, 200.0, -100.0), (200, 400.0, 900.0)] {
        let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
        let turned = format!("q {cos:.6} {sin:.6} {:.6} {cos:.6} {x} {y} cm\n{page}Q\n", -sin);
        exported(&[&turned]).holds(&expected, &format!("the text turned by {degrees}"));
    }
    // A slanted line in several pieces on an upright page is one line of it.
    let slanted = format!("q 0.866025 0.5 -0.5 0.866025 300 300 cm\n{}{}Q\n", shown("F2", 0.0, 0.0, "Not for"), shown("F1", 35.6, 0.0, "sale"));
    exported(&[&(slanted + &page)]).holds(&[&expected[..], &[said("Not for sale")]].concat(), "a slanted line");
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
        let line = |line: &str| line.split('<').filter_map(|part| Some(part.strip_prefix("w:t ")?.split_once('>')?.1)).collect::<String>();
        margin.split("</w:p>").map(line).filter(|line| !line.is_empty()).collect::<Vec<_>>().join("\n")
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
    let pages = || file(&pages.each_ref().map(String::as_str));
    let files = exported_after(&pages(), &marks);
    let table = || grid(&[&["R0", "C1", "C2"], &["R1", "C1", "C2"], &["R2", "C1", "C2"]]);
    files.holds(&[said("One"), table(), said("Two"), table(), said("Three"), table()], "with marks");
    let header = "Internal report of the year\t\tR\u{E9}sum\u{E9}";
    let sections: Vec<(String, String)> = (1..4).map(|page| (header.to_owned(), format!("\tPage {page} of three"))).collect();
    files.is_marked(&sections, &["Internal report of the year", "R\u{E9}sum\u{E9}"], &["Page 1 of three"]);
    assert_eq!(files.rtf.matches("\\sect\n").count(), 2, "{}", files.rtf);

    // The same on every page: one section, with a page break between the pages.
    let marks = [("file.setHeaderFooter", json!({ "footerLeft": "Acme" }))];
    let files = exported_after(&pages(), &marks);
    files.is_marked(&[(String::new(), "Acme".to_owned())], &[], &["Acme"]);
    assert_eq!(files.rtf.matches("Acme").count(), 1, "{}", files.rtf);
    assert_eq!(part(&files.docx, "word/document.xml").matches("w:type=\"page\"").count(), 2);
    assert_eq!(files.rtf.matches("\\page\n").count(), 2, "{}", files.rtf);

    // On a page without one it is empty, not the one of the page before; and on a page shown turned it
    // is the header.
    let marks = [
        ("page.rotate", json!({ "pages": [1], "degrees": 90 })),
        ("file.setHeaderFooter", json!({ "headerCenter": "Acme", "footerRight": "End", "pages": [1, 3] })),
    ];
    let files = exported_after(&pages(), &marks);
    let marked = || ("\tAcme".to_owned(), "\t\tEnd".to_owned());
    files.is_marked(&[marked(), (String::new(), String::new()), marked()], &["Acme"], &["End"]);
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
        + &marked("<</Type /Pagination>>", &marked("<</Type /Pagination /Subtype /Watermark>>", &shown("F1", 72.0, 250.0, "Copy")))
        + &marked("<</Type /Pagination /Subtype /Header>>", &format!("/Span <</Lang (en)>> BDC\n{}EMC\n", shown("F1", 500.0, 770.0, "Right")))
        + &marked("<</Type /Layout>>", &shown("F1", 72.0, 200.0, "Layout"))
        + &shown("F1", 72.0, 10.0, "Unmarked");
    let files = exported(&[&page]);
    files.holds(&[said("Text"), said("Layout"), said("Unmarked")], "marks of other programs");
    files.is_marked(&[("Top\t\tRight".to_owned(), "\t7\tLow".to_owned())], &["Top", "Right"], &["7", "Low"]);
}

/// A header stays the header and a footer the footer when the page is turned after they were set, also in
/// files that call both a header: which one it is, is told in the direction it reads in.
#[test]
fn headers_and_footers_hold_on_a_page_turned_later() {
    let text = shown("F1", 72.0, 400.0, "Text");
    let set = ("file.setHeaderFooter", json!({ "headerCenter": "Top", "footerRight": "Foot" }));
    let old = format!(
        "{text}/Artifact <</Type /Pagination /Subtype /Header /PCMark /HeaderFooter>> BDC\n{}{}EMC\n",
        shown("F1", 292.0, 770.0, "Top"),
        shown("F1", 520.0, 20.0, "Foot")
    );
    for degrees in [90, 180, 270] {
        let turn = ("page.rotate", json!({ "pages": [1], "degrees": degrees }));
        for files in [exported_after(&file(&[&text]), &[set.clone(), turn.clone()]), exported_after(&file(&[&old]), &[turn])] {
            files.holds(&[said("Text")], &format!("turned by {degrees}"));
            files.is_marked(&[("\tTop".to_owned(), "\t\tFoot".to_owned())], &["Top"], &["Foot"]);
        }
    }
    // One that says at which edge of the page it is, is there, wherever it stands; each for itself.
    let marked = |what: &str, text: &str| format!("/Artifact <</Type /Pagination {what}>> BDC\n{text}EMC\n");
    let page = shown("F1", 72.0, 500.0, "Text")
        + &marked("/Subtype /Header /Attached [/Top]", &shown("F1", 72.0, 300.0, "Low"))
        + &marked("/Attached [/Bottom]", &shown("F1", 72.0, 600.0, "High"))
        + &marked("/Subtype /Header", &shown("F1", 272.0, 600.0, "Old"));
    exported(&[&page]).is_marked(&[("\tOld\nLow".to_owned(), "High".to_owned())], &["Old", "Low"], &["High"]);
    let low = ("file.setHeaderFooter", json!({ "headerCenter": "Low", "margins": { "left": 72, "top": 500, "right": 72, "bottom": 36 } }));
    exported_after(&file(&[&text]), &[low]).is_marked(&[("\tLow".to_owned(), String::new())], &["Low"], &[]);
    // A footer added to a page with the marks of an older file.
    let old = old.replace("520 20", "520 36");
    let files = exported_after(&file(&[&old]), &[("file.setHeaderFooter", json!({ "footerCenter": "New" }))]);
    files.is_marked(&[("\tTop".to_owned(), "\tNew\tFoot".to_owned())], &["Top"], &["New", "Foot"]);
}

/// The numbers of the lines beside a text are no part of it. What is written over a redaction is: it stands
/// for words of the text.
#[test]
fn the_numbers_of_the_lines_are_left_out() {
    let numbers: String = (0..3).map(|line| shown("F1", 40.0, 700.0 - 40.0 * line as f64, &(line + 1).to_string())).collect();
    let lines: String =
        (0..3).map(|line| shown("F1", 72.0, 700.0 - 40.0 * line as f64, &format!("Line {}", ["one", "two", "three"][line]))).collect();
    let page = format!("/Artifact <</Type /Pagination /Subtype /LineNum>> BDC\n{numbers}EMC\n{lines}")
        + &format!("/Artifact <</Type /Pagination /Subtype /Redaction>> BDC\n{}EMC\n", shown("F1", 72.0, 540.0, "Name withheld"));
    let files = exported(&[&page]);
    files.holds(&[said("Line one"), said("Line two"), said("Line three"), said("Name withheld")], "line numbers");
    assert_eq!(web_parts(&files.html).1, [Vec::<String>::new(), Vec::new()], "{}", files.html);
}

/// A web page says a header once when the pages differ by their number alone, or by what the file calls them.
/// Other numbers are other texts, also when they go up with the pages: the reports of three years are three.
#[test]
fn a_web_page_has_each_header_once() {
    let header = |text: &str| format!("/Artifact <</Type /Pagination /Subtype /Header>> BDC\n{}EMC\n", shown("F1", 72.0, 770.0, text));
    let labelled = |headers: &[&str], labels: Option<Value>| {
        let pages: Vec<String> = headers.iter().map(|text| header(text) + &shown("F1", 72.0, 400.0, "Text")).collect();
        let labels = labels.into_iter().map(|mut labels| {
            (labels["from"], labels["to"]) = (json!(1), json!(headers.len()));
            ("page.number", labels)
        });
        let edits: Vec<(&str, Value)> = labels.collect();
        web_parts(&exported_after(&file(&pages.iter().map(String::as_str).collect::<Vec<_>>()), &edits).html).1[0].clone()
    };
    let texts = |headers: &[&str]| labelled(headers, None);
    let years = ["Annual report 2024", "Annual report 2025", "Annual report 2026"];
    assert_eq!(texts(&years), years);
    assert_eq!(texts(&["Page 1 of 3", "Page 2 of 3", "Page 3 of 3"]), ["Page 1 of 3"]);
    assert_eq!(texts(&["Report 2025, 1", "Report 2025, 2"]), ["Report 2025, 1"]);
    let journal = ["1019", "1020", "1021"];
    assert_eq!(texts(&journal), journal, "nothing says that these are the numbers of the pages");
    assert_eq!(labelled(&journal, Some(json!({ "start": 1019 }))), ["1019"]);
    assert_eq!(labelled(&["Page 10", "Page 11"], Some(json!({ "start": 10 }))), ["Page 10"]);
    assert_eq!(labelled(&["- i -", "- ii -", "- iii -"], Some(json!({ "style": "lowerRoman" }))), ["- i -"]);
    assert_eq!(labelled(&["Sheet A-1", "Sheet A-2"], Some(json!({ "prefix": "A-", "start": 1 }))), ["Sheet A-1"]);
    assert_eq!(texts(&["Part 1", "Part 1", "Part 2", "Part 2"]), ["Part 1", "Part 2"]);
}
