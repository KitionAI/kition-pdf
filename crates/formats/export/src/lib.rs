//! kition-pdf-export — Export a PDF ▸ Word, HTML, RTF (L4).
//!
//! The engine reduces each page to [`ReadPage`]: the pieces of its lines (text, box, size, bold/italic),
//! its images (encoded bytes and box), and what stands in its header and footer. Pieces are put together
//! to lines ([`lines`]), lines to tables ([`tables`]) and paragraphs ([`layout`]), all by the direction the
//! text reads in, however the page is turned. The writers turn that
//! into a flowing document: headings are the paragraphs set larger than the body text, and images sit
//! where they fall between paragraphs.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

mod layout;
mod lines;
mod tables;
mod zip;

use layout::{Laid, Margin, Part, Source, once_for_all};
use lines::Text;
pub use zip::Zip;

/// A paragraph of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub text: String,
    /// [x0, y0, x1, y1] in user space (y up).
    pub rect: [f64; 4],
    /// Font size in points.
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    /// Text fill colour as sRGB components in 0..=1 (black when unknown).
    pub color: [f64; 3],
}

/// An image of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    /// "png" or "jpg".
    pub ext: &'static str,
    pub bytes: Vec<u8>,
    pub rect: [f64; 4],
}

/// A page with its paragraphs put together already.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    pub blocks: Vec<Block>,
    pub images: Vec<Image>,
}

/// A piece of a line of a page, in one style.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub text: String,
    /// How far it is turned counter-clockwise on the page as it is shown, in hundredths of a degree.
    pub turn: u16,
    /// [x0, y0, x1, y1] (y up), from its first sign to its last one, on the page turned so that the text runs
    /// to the right: from the lower left corner of what the page covers then.
    pub rect: [f64; 4],
    /// The height of its baseline, on that page.
    pub baseline: f64,
    /// Whether it goes on with the piece before it, after a wide space.
    pub goes_on: bool,
    /// What its font is called.
    pub font: String,
    /// Font size in points.
    pub size: f64,
    pub bold: bool,
    pub italic: bool,
    /// Text fill colour as sRGB components in 0..=1 (black when unknown).
    pub color: [f64; 3],
    /// Which part of the page's content shows it.
    pub stream: usize,
}

/// A page as it was read: the pieces of its lines in the order they are drawn, pieces of only spaces too.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ReadPage {
    /// Which page of its file it is, from 0.
    pub number: usize,
    /// What the file calls that page: its label, or its number from 1.
    pub label: String,
    pub width: f64,
    pub height: f64,
    pub blocks: Vec<Piece>,
    pub images: Vec<Image>,
    pub header: Edge,
    pub footer: Edge,
}

/// What stands in the header or the footer of a page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Edge {
    pub blocks: Vec<Piece>,
    pub images: Vec<Image>,
}

/// A stretch of text in one style.
#[derive(Clone, Debug, PartialEq)]
struct Span {
    text: String,
    size: f64,
    bold: bool,
    italic: bool,
    color: [f64; 3],
}

/// One cell of a detected table. `span` is how many grid columns the cell covers (a header
/// row that stretches over sub-columns).
#[derive(Clone, Debug, PartialEq)]
struct Cell {
    spans: Vec<Span>,
    span: usize,
}

impl Cell {
    fn is_empty(&self) -> bool {
        self.spans.iter().all(|span| span.text.is_empty())
    }
}

/// A table detected from the page's text layout: rows of cells, and the left edge of each
/// grid column (y up) so the writers can size the columns.
#[derive(Clone, Debug, PartialEq)]
struct Table {
    rect: [f64; 4],
    cols: Vec<f64>,
    rows: Vec<Vec<Cell>>,
}

/// What goes into the output, in order.
enum Item<'a> {
    /// A paragraph and its heading level.
    Para(&'a Text, u8),
    Table(&'a Table),
    Img(&'a Image),
    PageBreak,
}

/// The body text size: the size most of the document's characters are set in.
fn body_size(pages: &[Laid]) -> f64 {
    let mut by: Vec<(i64, usize)> = Vec::new();
    for &(size, chars) in pages.iter().flat_map(|page| &page.sizes) {
        match by.iter_mut().find(|e| e.0 == size) {
            Some(e) => e.1 += chars,
            None => by.push((size, chars)),
        }
    }
    by.into_iter().max_by_key(|e| e.1).map_or(11.0, |e| e.0 as f64 / 2.0)
}

/// Heading level for a paragraph: 1 for ≥ 1.6× the body size, 2 for ≥ 1.25×, 0 for body text.
fn level(text: &Text, body: f64) -> u8 {
    let chars = text.chars().count();
    let sentence = matches!(text.chars().next_back(), Some('.' | '\u{3002}'));
    if chars < 200 && text.size >= body * 1.6 {
        1
    } else if chars < 200 && (text.size >= body * 1.25 || (text.bold() && text.size >= body && chars < 80 && !sentence)) {
        2
    } else {
        0
    }
}

fn items<'a>(pages: &'a [Laid]) -> Vec<Item<'a>> {
    let body = body_size(pages);
    let mut out = Vec::new();
    for (i, page) in pages.iter().enumerate() {
        if i > 0 {
            out.push(Item::PageBreak);
        }
        out.extend(page.parts.iter().map(|part| match part {
            Part::Text(text) => Item::Para(text, level(text, body)),
            Part::Table(table, _) => Item::Table(table),
            Part::Image(image, _) => Item::Img(image),
        }));
    }
    out
}

/// The colour all of `spans` have.
fn one_color(spans: &[Span]) -> Option<[f64; 3]> {
    let first = spans.first()?.color;
    spans.iter().all(|span| rgb8(span.color) == rgb8(first)).then_some(first)
}

/// Whether a character may appear in the output. XML 1.0 forbids the C0 controls other than tab,
/// line feed and carriage return, and U+FFFE/U+FFFF. Text extracted from PDFs often holds them
/// (fonts without a usable `/ToUnicode`), and Word refuses a whole document over one.
fn allowed(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r') || !(c.is_ascii_control() || c == '\u{FFFE}' || c == '\u{FFFF}')
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars().filter(|c| allowed(*c)) {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            c => o.push(c),
        }
    }
    o
}

fn base64(data: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        s.push(A[(n >> 18) as usize & 63] as char);
        s.push(A[(n >> 12) as usize & 63] as char);
        s.push(if c.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' });
        s.push(if c.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    s
}

/// The spans in HTML, and the attribute with the colour of all of them for the element around.
fn html_spans(spans: &[Span], strong: bool) -> (String, String) {
    let style = |color: [f64; 3]| hex(color).map_or(String::new(), |h| format!(" style=\"color:#{h}\""));
    let common = one_color(spans);
    let mut out = String::new();
    for span in spans {
        let mut t = esc(&span.text);
        if span.italic {
            t = format!("<em>{t}</em>");
        }
        if span.bold && strong {
            t = format!("<strong>{t}</strong>");
        }
        if common.is_none() && hex(span.color).is_some() {
            t = format!("<span{}>{t}</span>", style(span.color));
        }
        out.push_str(&t);
    }
    (out, common.map_or(String::new(), style))
}

fn html_image(im: &Image) -> String {
    let mime = if im.ext == "jpg" { "image/jpeg" } else { "image/png" };
    format!("<p><img alt=\"\" src=\"data:{mime};base64,{}\"></p>\n", base64(&im.bytes))
}

/// The headers or the footers of all pages, each text and picture once.
fn html_margin<'a>(tag: &str, margins: impl Iterator<Item = (&'a Laid<'a>, &'a Margin<'a>)> + Clone) -> String {
    let mut inside = String::new();
    for spans in once_for_all(margins.clone()) {
        let (text, style) = html_spans(spans, true);
        inside.push_str(&format!("<p{style}>{text}</p>\n"));
    }
    let mut images: Vec<&Image> = Vec::new();
    for &image in margins.flat_map(|(_, margin)| &margin.images) {
        if !images.iter().any(|seen| seen.bytes == image.bytes) {
            images.push(image);
            inside.push_str(&html_image(image));
        }
    }
    if inside.is_empty() { inside } else { format!("<{tag}>\n{inside}</{tag}>\n") }
}

/// One HTML file: headings and paragraphs, tables as real `<table>` elements, images inline, a
/// rule between pages; the header before all of it and the footer after.
pub fn html(pages: &[impl Source], title: &str) -> String {
    let pages: Vec<Laid> = pages.iter().map(Source::laid).collect();
    let mut s = format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n<title>{}</title>\n<style>body{{max-width:46em;margin:2em auto;font-family:sans-serif;line-height:1.45}}\
img{{max-width:100%}}hr{{border:0;border-top:1px solid #ccc;margin:2em 0}}\
table{{border-collapse:collapse;margin:1em 0}}td,th{{border:1px solid #999;padding:2px 6px;vertical-align:top}}</style>\n</head>\n<body>\n",
        esc(title)
    );
    s.push_str(&html_margin("header", pages.iter().map(|page| (page, &page.header))));
    for it in items(&pages) {
        match it {
            Item::Para(text, lvl) => {
                let (t, style) = html_spans(&text.spans, lvl == 0);
                match lvl {
                    0 => s.push_str(&format!("<p{style}>{t}</p>\n")),
                    l => s.push_str(&format!("<h{l}{style}>{t}</h{l}>\n")),
                }
            }
            Item::Table(t) => {
                s.push_str("<table>\n");
                for row in &t.rows {
                    s.push_str("<tr>");
                    for c in row {
                        let (body, style) = html_spans(&c.spans, true);
                        let span = if c.span > 1 { format!(" colspan=\"{}\"", c.span) } else { String::new() };
                        s.push_str(&format!("<td{span}{style}>{body}</td>"));
                    }
                    s.push_str("</tr>\n");
                }
                s.push_str("</table>\n");
            }
            Item::Img(im) => s.push_str(&html_image(im)),
            Item::PageBreak => s.push_str("<hr>\n"),
        }
    }
    s.push_str(&html_margin("footer", pages.iter().map(|page| (page, &page.footer))));
    s.push_str("</body>\n</html>\n");
    s
}

/// A colour's 8-bit sRGB components (NaN and out-of-range values clamp; NaN reads as 0).
fn rgb8(c: [f64; 3]) -> [u8; 3] {
    // The value is clamped to 0..=255 before the cast, so it cannot truncate.
    c.map(|v| if v.is_finite() { (v.clamp(0.0, 1.0) * 255.0).round() as u8 } else { 0 })
}

/// The colour as `RRGGBB`, or `None` for black (the default every format already uses).
fn hex(c: [f64; 3]) -> Option<String> {
    let [r, g, b] = rgb8(c);
    (r | g | b != 0).then(|| format!("{r:02X}{g:02X}{b:02X}"))
}

/// A formatted text run (shared by paragraphs, table cells and the margins).
fn run_xml(Span { text, size, bold, italic, color }: &Span) -> String {
    let mut rpr = String::new();
    if *bold {
        rpr.push_str("<w:b/>");
    }
    if *italic {
        rpr.push_str("<w:i/>");
    }
    if let Some(h) = hex(*color) {
        rpr.push_str(&format!("<w:color w:val=\"{h}\"/>"));
    }
    let half_points = if size.is_finite() { (size * 2.0).round().clamp(2.0, 3276.0) as i64 } else { 24 };
    rpr.push_str(&format!("<w:sz w:val=\"{half_points}\"/>"));
    format!("<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{}</w:t></w:r>", esc(text))
}

fn runs_xml(spans: &[Span]) -> String {
    spans.iter().map(run_xml).collect()
}

/// A picture in a paragraph of its own, at its size on the page or as wide as the text at most
/// (`text_w` points): the `n`th of the file, and the `id`th that is shown.
fn picture_xml(im: &Image, n: usize, id: usize, text_w: f64) -> String {
    // In EMU (12700 per point).
    let (w, h) = ((im.rect[2] - im.rect[0]).max(1.0), (im.rect[3] - im.rect[1]).max(1.0));
    let k = (text_w / w).min(1.0);
    let (cx, cy) = ((w * k * 12700.0) as i64, (h * k * 12700.0) as i64);
    let ext = im.ext;
    format!(
        "<w:p><w:r><w:drawing><wp:inline><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\"/>\
<a:graphic xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\"><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\">\
<pic:pic xmlns:pic=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"image{n}.{ext}\"/><pic:cNvPicPr/></pic:nvPicPr>\
<pic:blipFill><a:blip r:embed=\"rIdImg{n}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill>\
<pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>\
</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>"
    )
}

/// The relationship of the `n`th picture of the file.
fn picture_rel(im: &Image, n: usize) -> String {
    format!(
        "<Relationship Id=\"rIdImg{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/image\" Target=\"media/image{n}.{}\"/>",
        im.ext
    )
}

const RELS: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">";

/// The names a part with text and pictures uses.
const PART_NAMES: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
xmlns:wp=\"http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing\"";

/// The pictures of a Word document: the files, and how many times one is shown. Each time has a number of
/// its own, in the text and the margins together.
#[derive(Default)]
struct Pictures<'a> {
    files: Vec<&'a Image>,
    shown: usize,
}

/// A header or footer part of a Word document.
struct MarginPart {
    /// `header` or `footer`, and its number.
    kind: &'static str,
    n: usize,
    xml: String,
    /// The relationships of its pictures.
    rels: Option<String>,
}

impl MarginPart {
    /// `text_w` is the width of the text in twips; `pictures` gets its pictures.
    fn new<'a>(kind: &'static str, n: usize, margin: &Margin<'a>, text_w: i64, pictures: &mut Pictures<'a>) -> Self {
        let tag = if kind == "header" { "hdr" } else { "ftr" };
        let mut xml = format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:{tag} {PART_NAMES}>");
        let mut rels = String::from(RELS);
        for [left, centre, right] in &margin.lines {
            xml.push_str(&format!(
                "<w:p><w:pPr><w:tabs><w:tab w:val=\"center\" w:pos=\"{}\"/><w:tab w:val=\"right\" w:pos=\"{text_w}\"/></w:tabs></w:pPr>{}",
                text_w / 2,
                runs_xml(left)
            ));
            if !(centre.is_empty() && right.is_empty()) {
                xml.push_str(&format!("<w:r><w:tab/></w:r>{}", runs_xml(centre)));
            }
            if !right.is_empty() {
                xml.push_str(&format!("<w:r><w:tab/></w:r>{}", runs_xml(right)));
            }
            xml.push_str("</w:p>");
        }
        for &image in &margin.images {
            // A picture on every page is in the file once.
            let at = pictures.files.iter().position(|seen| seen.bytes == image.bytes).unwrap_or_else(|| {
                pictures.files.push(image);
                pictures.files.len() - 1
            });
            pictures.shown += 1;
            xml.push_str(&picture_xml(image, at + 1, pictures.shown, text_w as f64 / 20.0));
            let rel = picture_rel(image, at + 1);
            if !rels.contains(&rel) {
                rels.push_str(&rel);
            }
        }
        if margin.is_empty() {
            xml.push_str("<w:p/>");
        }
        xml.push_str(&format!("</w:{tag}>"));
        rels.push_str("</Relationships>");
        MarginPart { kind, n, xml, rels: (!margin.images.is_empty()).then_some(rels) }
    }

    /// Its relationship in the document.
    fn id(&self) -> String {
        format!("rId{}{}", self.kind, self.n)
    }

    fn name(&self) -> String {
        format!("{}{}.xml", self.kind, self.n)
    }
}

/// The sections of a Word document: each the pages after each other that have the same header and footer.
struct Sections<'a> {
    pages: &'a [Laid<'a>],
    /// The width and height of the pages, and their margins at the sides and at the top and bottom, in twips.
    paper: [i64; 4],
    /// Whether any page has a header or a footer.
    marked: bool,
    parts: Vec<MarginPart>,
    pictures: Pictures<'a>,
    /// How the section now refers to its header and its footer.
    refs: [String; 2],
}

impl<'a> Sections<'a> {
    fn new(pages: &'a [Laid<'a>], paper: [i64; 4]) -> Self {
        let marked = pages.iter().any(|page| !(page.header.is_empty() && page.footer.is_empty()));
        Sections { pages, paper, marked, parts: Vec::new(), pictures: Pictures::default(), refs: Default::default() }
    }

    /// What the section of the page `now` is, which comes after the page `before`. It refers to a header and a
    /// footer, empty ones too: Word gives a section without them those of the section before.
    fn next(&mut self, before: Option<usize>, now: usize) -> String {
        let [width, height, side, end] = self.paper;
        let pages = self.pages;
        for (kind, reference) in ["header", "footer"].into_iter().zip(&mut self.refs).filter(|_| self.marked) {
            let of = |page: usize| pages.get(page).map(|page| if kind == "header" { &page.header } else { &page.footer });
            if before.is_none_or(|before| of(before) != of(now))
                && let Some(margin) = of(now)
            {
                let part = MarginPart::new(kind, self.parts.len() + 1, margin, width - 2 * side, &mut self.pictures);
                *reference = format!("<w:{kind}Reference w:type=\"default\" r:id=\"{}\"/>", part.id());
                self.parts.push(part);
            }
        }
        format!(
            "<w:sectPr>{}<w:pgSz w:w=\"{width}\" w:h=\"{height}\"/><w:pgMar w:top=\"{end}\" w:right=\"{side}\" w:bottom=\"{end}\" w:left=\"{side}\" w:header=\"{}\" w:footer=\"{}\" w:gutter=\"0\"/></w:sectPr>",
            self.refs.concat(),
            end / 2,
            end / 2
        )
    }
}

/// One Word table: explicit single borders (so it renders without a table style), a grid sized
/// from the detected column edges, `gridSpan` for spanning cells, empty cells for holes.
fn docx_table(t: &Table) -> String {
    let mut edges = t.cols.clone();
    edges.push(t.rect[2]);
    let widths: Vec<i64> = edges.windows(2).map(|w| ((w[1] - w[0]).max(20.0) * 20.0).round().clamp(60.0, 31680.0) as i64).collect();
    let border = "<w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"999999\"/>";
    let mut s = String::from("<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders>");
    for b in [
        border,
        "<w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"999999\"/>",
        "<w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"999999\"/>",
        "<w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"999999\"/>",
        "<w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"999999\"/>",
        "<w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"999999\"/>",
    ] {
        s.push_str(b);
    }
    s.push_str("</w:tblBorders></w:tblPr><w:tblGrid>");
    for w in &widths {
        s.push_str(&format!("<w:gridCol w:w=\"{w}\"/>"));
    }
    s.push_str("</w:tblGrid>");
    for row in &t.rows {
        s.push_str("<w:tr>");
        for c in row {
            let span = if c.span > 1 { format!("<w:gridSpan w:val=\"{}\"/>", c.span) } else { String::new() };
            let w: i64 = widths.iter().take(c.span.min(widths.len())).sum();
            s.push_str(&format!("<w:tc><w:tcPr><w:tcW w:w=\"{w}\" w:type=\"dxa\"/>{span}</w:tcPr><w:p>{}</w:p></w:tc>", runs_xml(&c.spans)));
        }
        // Pad the grid so every row covers all columns (Word rejects short rows).
        let used: usize = row.iter().map(|c| c.span).sum();
        for _ in used..t.cols.len() {
            s.push_str("<w:tc><w:tcPr><w:tcW w:w=\"0\" w:type=\"auto\"/></w:tcPr><w:p/></w:tc>");
        }
        s.push_str("</w:tr>");
    }
    s.push_str("</w:tbl>");
    s
}

/// A Word document (.docx, Office Open XML): Heading 1/2 and Normal paragraphs, images inline at
/// their size on the page, page breaks between pages. Pages with the same header and footer are one
/// section, so each page has its own. An `Err` says that it can't hold that many pages.
pub fn docx(pages: &[impl Source], title: &str) -> Result<Vec<u8>, String> {
    let pages: Vec<Laid> = pages.iter().map(Source::laid).collect();
    // The first page's size, within what Word accepts (0.1 to 22 in; a long receipt is taller),
    // in twips. Margins are 1 in, less on small pages so text keeps room.
    let twips = |pt: f64| if pt.is_finite() { (pt * 20.0).round().clamp(144.0, 31680.0) as i64 } else { 12240 };
    let (pw, ph) = pages.first().map_or((12240, 15840), |p| (twips(p.width), twips(p.height)));
    let (mx, my) = ((pw / 8).min(1440), (ph / 8).min(1440));
    // Images are at most the text width, in points.
    let text_w = (pw - 2 * mx) as f64 / 20.0;
    let mut sections = Sections::new(&pages, [pw, ph, mx, my]);
    let mut now = sections.next(None, 0);
    let mut page = 0;
    let mut body = String::new();
    let mut doc_rels = String::from(RELS);
    doc_rels.push_str(
        "<Relationship Id=\"rIdStyles\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
    );
    // Word needs a paragraph between adjacent tables and after the last one in the body.
    let mut after_table = false;
    for it in items(&pages) {
        match &it {
            Item::Para(text, lvl) => {
                let style = match lvl {
                    1 => "<w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr>",
                    2 => "<w:pPr><w:pStyle w:val=\"Heading2\"/></w:pPr>",
                    _ => "",
                };
                body.push_str(&format!("<w:p>{style}{}</w:p>", runs_xml(&text.spans)));
            }
            Item::Table(t) => {
                if after_table {
                    body.push_str("<w:p/>");
                }
                body.push_str(&docx_table(t));
            }
            Item::Img(im) => {
                sections.pictures.files.push(im);
                sections.pictures.shown += 1;
                let n = sections.pictures.files.len();
                body.push_str(&picture_xml(im, n, sections.pictures.shown, text_w));
                doc_rels.push_str(&picture_rel(im, n));
            }
            Item::PageBreak => {
                let next = sections.next(Some(page), page + 1);
                if next == now {
                    body.push_str("<w:p><w:r><w:br w:type=\"page\"/></w:r></w:p>");
                } else {
                    // The last paragraph of a section says what the section is.
                    body.push_str(&format!("<w:p><w:pPr>{}</w:pPr></w:p>", std::mem::replace(&mut now, next)));
                }
                page += 1;
            }
        }
        after_table = matches!(it, Item::Table(_));
    }
    if after_table {
        body.push_str("<w:p/>");
    }
    let Sections { parts, pictures, .. } = sections;
    let doc =
        format!("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:document {PART_NAMES}><w:body>{body}{now}</w:body></w:document>");
    let mut types = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpg\" ContentType=\"image/jpeg\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/docProps/core.xml\" ContentType=\"application/vnd.openxmlformats-package.core-properties+xml\"/>",
    );
    for part in &parts {
        let (kind, name) = (part.kind, part.name());
        types.push_str(&format!(
            "<Override PartName=\"/word/{name}\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.{kind}+xml\"/>"
        ));
        doc_rels.push_str(&format!(
            "<Relationship Id=\"{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/{kind}\" Target=\"{name}\"/>",
            part.id()
        ));
    }
    types.push_str("</Types>");
    doc_rels.push_str("</Relationships>");
    let rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"word/document.xml\"/>\
<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/></Relationships>";
    let styles = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:pPr><w:spacing w:after=\"120\"/></w:pPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading1\"><w:name w:val=\"heading 1\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"240\"/><w:outlineLvl w:val=\"0\"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>\
<w:style w:type=\"paragraph\" w:styleId=\"Heading2\"><w:name w:val=\"heading 2\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/><w:pPr><w:keepNext/><w:spacing w:before=\"200\"/><w:outlineLvl w:val=\"1\"/></w:pPr><w:rPr><w:b/></w:rPr></w:style>\
</w:styles>";
    let core = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\"><dc:title>{}</dc:title></cp:coreProperties>",
        esc(title)
    );
    let mut z = Zip::default();
    z.add("[Content_Types].xml", types.as_bytes(), true);
    z.add("_rels/.rels", rels.as_bytes(), true);
    z.add("docProps/core.xml", core.as_bytes(), true);
    z.add("word/document.xml", doc.as_bytes(), true);
    z.add("word/styles.xml", styles.as_bytes(), true);
    z.add("word/_rels/document.xml.rels", doc_rels.as_bytes(), true);
    for part in &parts {
        z.add(&format!("word/{}", part.name()), part.xml.as_bytes(), true);
        if let Some(rels) = &part.rels {
            z.add(&format!("word/_rels/{}.rels", part.name()), rels.as_bytes(), true);
        }
    }
    for (i, im) in pictures.files.iter().enumerate() {
        z.add(&format!("word/media/image{}.{}", i + 1, im.ext), &im.bytes, false);
    }
    if z.is_too_large() {
        return Err(format!(
            "one Word file can't hold {} pages with all their headers, footers and pictures: export fewer pages at a time",
            pages.len()
        ));
    }
    Ok(z.finish())
}

fn rtf_text(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars().filter(|c| allowed(*c)) {
        match c {
            '\\' | '{' | '}' => {
                o.push('\\');
                o.push(c);
            }
            c if (c as u32) < 128 => o.push(c),
            c => {
                // \uN with a ? fallback; UTF-16 units as signed 16-bit numbers.
                let mut buf = [0u16; 2];
                for u in c.encode_utf16(&mut buf) {
                    o.push_str(&format!("\\u{}?", *u as i16));
                }
            }
        }
    }
    o
}

/// The colours of an RTF file: entry 0 is the default (auto) colour, then each non-black colour once.
struct Colors(Vec<[u8; 3]>);

impl Colors {
    fn of<'a>(spans: impl Iterator<Item = &'a Span>) -> Self {
        let mut colors: Vec<[u8; 3]> = Vec::new();
        for c in spans.map(|span| rgb8(span.color)) {
            if c != [0, 0, 0] && !colors.contains(&c) {
                colors.push(c);
            }
        }
        Colors(colors)
    }

    /// The controls that set text like `span`; black keeps the default colour.
    fn format(&self, span: &Span) -> String {
        let mut fmt = format!("\\fs{}", (span.size * 2.0).round() as i64);
        if span.bold {
            fmt.push_str("\\b");
        }
        if span.italic {
            fmt.push_str("\\i");
        }
        let c = rgb8(span.color);
        if let Some(i) = self.0.iter().position(|e| *e == c) {
            fmt.push_str(&format!("\\cf{}", i + 1));
        }
        fmt
    }

    /// `spans` after the controls `before` of their paragraph: a group for each when there are several.
    fn text(&self, before: &str, spans: &[Span]) -> String {
        match spans {
            [span] => format!("{before}{} {}", self.format(span), rtf_text(&span.text)),
            _ => {
                let groups: String = spans.iter().map(|span| format!("{{{} {}}}", self.format(span), rtf_text(&span.text))).collect();
                format!("{before} {groups}")
            }
        }
    }

    /// The headers and footers of a section.
    fn margins(&self, header: &Margin, footer: &Margin) -> String {
        let mut s = String::from("\\sectd");
        for (name, margin) in [("header", header), ("footer", footer)] {
            s.push_str(&format!("{{\\{name} "));
            for [left, centre, right] in &margin.lines {
                // The text is 8640 twips wide: 8.5 inches without margins of 1.25.
                s.push_str("{\\pard\\tqc\\tx4320\\tqr\\tx8640 ");
                for (i, part) in [left, centre, right].into_iter().enumerate() {
                    s.push_str(if i == 0 { "" } else { "\\tab " });
                    s.push_str(&part.iter().map(|span| format!("{{{} {}}}", self.format(span), rtf_text(&span.text))).collect::<String>());
                }
                s.push_str("\\par}");
            }
            if margin.lines.is_empty() {
                s.push_str("\\pard\\par");
            }
            s.push('}');
        }
        s.push('\n');
        s
    }
}

/// Rich Text Format: paragraphs with their sizes and bold/italic, real table rows, page breaks
/// between pages, a section for the pages with the same header and footer (images are left out).
pub fn rtf(pages: &[impl Source]) -> String {
    let pages: Vec<Laid> = pages.iter().map(Source::laid).collect();
    let items = items(&pages);
    let margins = || pages.iter().flat_map(|page| [&page.header, &page.footer]);
    let marked = margins().any(|margin| !margin.lines.is_empty());
    let in_margins = margins().flat_map(|margin| margin.lines.iter().flatten().flatten());
    let in_text = items.iter().flat_map(|item| match item {
        Item::Para(text, _) => text.spans.iter().collect::<Vec<_>>(),
        Item::Table(t) => t.rows.iter().flatten().flat_map(|c| &c.spans).collect(),
        Item::Img(_) | Item::PageBreak => Vec::new(),
    });
    let colors = Colors::of(in_text.chain(in_margins));
    let mut s = String::from("{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0 Helvetica;}}\n");
    if !colors.0.is_empty() {
        s.push_str("{\\colortbl;");
        for [r, g, b] in &colors.0 {
            s.push_str(&format!("\\red{r}\\green{g}\\blue{b};"));
        }
        s.push_str("}\n");
    }
    let mut section = pages.first().filter(|_| marked);
    if let Some(page) = section {
        s.push_str(&colors.margins(&page.header, &page.footer));
    }
    let mut next = pages.iter().skip(1);
    for it in items {
        match it {
            Item::Para(text, _) => s.push_str(&format!("{{{}\\par}}\n", colors.text("\\pard", &text.spans))),
            Item::Table(t) => {
                let mut edges = t.cols.clone();
                edges.push(t.rect[2]);
                let cellx: Vec<i64> = edges.iter().skip(1).map(|e| (e * 20.0).round() as i64).collect();
                for row in &t.rows {
                    s.push_str("\\trowd\\trgaph108");
                    // The row's cell boundaries come first: each cell ends at the right edge of
                    // the last grid column it spans.
                    let mut column = 0;
                    for c in row {
                        column += c.span.max(1);
                        if let Some(x) = cellx.get(column.min(cellx.len()).saturating_sub(1)) {
                            s.push_str(&format!("\\cellx{x}"));
                        }
                    }
                    for c in row {
                        s.push_str(&format!("{{{}}}\\cell", colors.text("\\intbl", &c.spans)));
                    }
                    s.push_str("\\row\n");
                }
            }
            Item::Img(_) => {}
            Item::PageBreak => match (section, next.next()) {
                (Some(before), Some(page)) if (&before.header.lines, &before.footer.lines) != (&page.header.lines, &page.footer.lines) => {
                    section = Some(page);
                    s.push_str("\\sect\n");
                    s.push_str(&colors.margins(&page.header, &page.footer));
                }
                _ => s.push_str("\\page\n"),
            },
        }
    }
    s.push('}');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tables::MAX_COLS;

    fn docx(pages: &[impl Source], title: &str) -> Vec<u8> {
        super::docx(pages, title).unwrap()
    }

    fn tables(blocks: &[Block]) -> (Vec<Table>, Vec<bool>) {
        let texts: Vec<Text> = blocks.iter().map(Text::from).collect();
        crate::tables::detect(&texts)
    }

    fn page() -> Page {
        let b = |t: &str, y: f64, size: f64, bold: bool| Block {
            text: t.into(),
            rect: [72.0, y, 500.0, y + size],
            size,
            bold,
            italic: false,
            color: [0.0; 3],
        };
        Page {
            width: 612.0,
            height: 792.0,
            blocks: vec![
                b("Body text after the picture, which is long enough to be the main text size of the page.", 400.0, 11.0, false),
                b("Annual Report", 700.0, 24.0, true),
                b("Overview", 650.0, 14.0, true),
                b("Some <body> text & more of it so that eleven points is the body size here.", 620.0, 11.0, false),
            ],
            images: vec![Image {
                ext: "png",
                bytes: b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x02\0\0\0\x03".to_vec(),
                rect: [72.0, 450.0, 272.0, 600.0],
            }],
        }
    }

    #[test]
    fn html_has_headings_paragraphs_and_images_in_order() {
        let h = html(&[page(), page()], "Report");
        let order: Vec<usize> = ["<h1>Annual Report</h1>", "<h2>Overview</h2>", "<p>Some &lt;body&gt; text &amp;", "<img", "<p>Body text after"]
            .iter()
            .map(|x| h.find(x).unwrap_or_else(|| panic!("{x} missing in {h}")))
            .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{order:?}");
        assert_eq!(h.matches("<hr>").count(), 1);
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
    }

    /// The pieces of one line in two fonts, whichever reaches higher, come out left to right; a
    /// line below and a paragraph of two lines beside them keep their places.
    #[test]
    fn pieces_of_a_line_come_out_left_to_right() {
        let b = |text: &str, x: f64, baseline: f64, up: f64, down: f64| Block {
            text: text.into(),
            rect: [x, baseline - down, x + 60.0, baseline + up],
            size: 12.0,
            bold: false,
            italic: false,
            color: [0.0; 3],
        };
        let mut page = page();
        page.images.clear();
        page.blocks = vec![
            b("left", 72.0, 700.0, 8.6, 2.5),
            b("middle", 140.0, 700.0, 10.8, 3.0),
            b("right", 210.0, 700.0, 9.0, 2.0),
            b("below", 72.0, 684.0, 10.8, 3.0),
            b("two lines", 300.0, 600.0, 11.0, 17.0),
            b("beside them", 72.0, 600.0, 9.0, 3.0),
        ];
        // The large one is a heading.
        let read = |page: Page| -> Vec<String> {
            let html = html(&[page], "");
            let shown = html.lines().filter(|line| line.starts_with("<p") || line.starts_with("<h1"));
            shown.filter_map(|line| Some(line.split_once('>')?.1.split_once("</")?.0.to_owned())).collect()
        };
        assert_eq!(read(page.clone()), ["left", "middle", "right", "below", "two lines", "beside them"]);
        // One large piece beside two small lines, each in two pieces.
        page.blocks = vec![
            Block { size: 22.0, ..b("large", 140.0, 700.0, 20.0, 8.0) },
            b("upper left", 72.0, 710.0, 9.0, 2.0),
            b("upper right", 210.0, 710.0, 9.0, 2.0),
            b("lower left", 72.0, 696.0, 9.0, 2.0),
            b("lower right", 210.0, 696.0, 9.0, 2.0),
        ];
        assert_eq!(read(page.clone()), ["upper left", "large", "upper right", "lower left", "lower right"]);
        page.blocks = vec![b("\u{5D1}", 72.0, 700.0, 8.6, 2.5), b("\u{5D0}", 140.0, 700.0, 9.0, 2.0)];
        assert_eq!(read(page.clone()), ["\u{5D0}", "\u{5D1}"], "read from right to left");
        let narrow = |text: &str, x: f64, up: f64| Block { rect: [x, 697.0, x + 4.0, 700.0 + up], ..b(text, x, 700.0, up, 3.0) };
        page.blocks = vec![narrow("t", 75.5, 8.6), narrow("i", 72.0, 8.6), narrow("\u{B4}", 71.3, 8.0)];
        assert_eq!(read(page.clone()), ["i", "\u{B4}", "t"], "an accent of another size stays with its letter");
        page.blocks = vec![narrow("e", 72.0, 8.6), narrow("\u{B4}", 73.5, 10.0)];
        assert_eq!(read(page.clone()), ["e", "\u{B4}"], "one that reaches higher too");
        let from_to = |text: &str, x: f64, to: f64| Block { rect: [x, 697.0, to, 708.0], ..b(text, x, 700.0, 8.0, 3.0) };
        page.blocks = vec![from_to("i", 72.0, 75.0), from_to("t", 75.0, 78.0), from_to("\u{B4}", 71.0, 77.0)];
        assert_eq!(read(page.clone()), ["i", "\u{B4}", "t"], "one over a part of the next letter too");
        page.blocks = vec![from_to("i", 72.0, 75.0), from_to("t", 75.0, 78.0), from_to("\u{B4}", 74.0, 79.0)];
        assert_eq!(read(page.clone()), ["i", "t", "\u{B4}"], "one that begins over the letter before");
        page.blocks = vec![from_to("i", 72.0, 74.7), from_to("j", 74.7, 77.4), from_to("^", 70.5, 76.1), from_to("^", 73.2, 78.8)];
        assert_eq!(read(page), ["i", "^", "j", "^"], "two that touch, each over its own");
    }

    #[test]
    fn docx_is_a_word_package() {
        let d = docx(&[page()], "Report");
        assert!(d.starts_with(b"PK"));
        let names: Vec<&str> =
            ["[Content_Types].xml", "word/document.xml", "word/styles.xml", "word/_rels/document.xml.rels", "word/media/image1.png", "_rels/.rels"]
                .to_vec();
        for n in names {
            assert!(d.windows(n.len()).any(|w| w == n.as_bytes()), "{n}");
        }
    }

    /// One part of a package written by [`Zip`], inflated.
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

    /// Every picture that is shown has a number of its own, also when it is one in the margins of several pages,
    /// whose file is there once. A part without pictures has no list of them.
    #[test]
    fn pictures_in_word_have_a_number_each() {
        let image = |byte: u8| Image { ext: "png", bytes: vec![byte], rect: [0.0, 0.0, 20.0, 10.0] };
        let text = |text: &str| Piece {
            text: text.into(),
            turn: 0,
            rect: [72.0, 20.0, 100.0, 30.0],
            baseline: 22.0,
            goes_on: false,
            font: "Helvetica".into(),
            size: 10.0,
            bold: false,
            italic: false,
            color: [0.0; 3],
            stream: 0,
        };
        let page = |number: usize| ReadPage {
            number,
            width: 612.0,
            height: 792.0,
            images: vec![image(number as u8), image(9)],
            header: Edge { blocks: Vec::new(), images: vec![image(7), image(7)] },
            footer: Edge { blocks: vec![text(&format!("Page {number}"))], images: if number == 2 { vec![image(7)] } else { Vec::new() } },
            ..Default::default()
        };
        let file = docx(&[page(0), page(1), page(2)], "Pictures");
        let names = String::from_utf8_lossy(&file).into_owned();
        let parts = ["document", "header1", "footer2", "footer3", "footer4"].map(|name| part(&file, &format!("word/{name}.xml")));
        let ids = |key: &str| -> Vec<usize> {
            let mut ids: Vec<usize> =
                parts.iter().flat_map(|part| part.split(key).skip(1)).map(|rest| rest.split('"').next().unwrap().parse().unwrap()).collect();
            ids.sort_unstable();
            ids
        };
        // Two in the header, which all pages share, two on each page, and one in the last footer.
        assert_eq!(ids("<wp:docPr id=\""), (1..10).collect::<Vec<_>>());
        assert_eq!(ids("<pic:cNvPr id=\""), (1..10).collect::<Vec<_>>());
        // The file of the one in the margins, and those on the pages; each is named twice in the archive.
        assert_eq!(names.matches("word/media/image").count(), 2 * 7);
        let lists = ["header1", "footer2", "footer3", "footer4"].map(|name| names.contains(&format!("word/_rels/{name}.xml.rels")));
        assert_eq!(lists, [true, false, false, true]);
    }

    /// More pages with headers and footers of their own than a Word file has room for are refused.
    #[test]
    fn a_word_file_of_too_many_parts_is_refused() {
        let page = |number: usize| {
            let edge = |byte: u8| Edge {
                blocks: Vec::new(),
                images: vec![Image { ext: "png", bytes: vec![byte, number as u8, (number >> 8) as u8], rect: [0.0; 4] }],
            };
            ReadPage { number, width: 612.0, height: 792.0, header: edge(0), footer: edge(1), ..Default::default() }
        };
        let pages: Vec<ReadPage> = (0..11_000).map(page).collect();
        assert!(super::docx(&pages[..100], "Book").is_ok());
        let refused = super::docx(&pages, "Book").unwrap_err();
        assert!(refused.contains("11000 pages") && refused.contains("fewer pages"), "{refused}");
    }

    #[test]
    fn word_opens_text_with_control_characters_and_long_pages() {
        // Text extracted without a usable /ToUnicode holds C0 controls, which XML forbids;
        // Word then refused the whole file. A till receipt is also taller than Word's 22 in.
        let mut p = page();
        p.height = 2400.0;
        p.blocks.push(Block {
            text: "Total\u{0}\u{3}\u{c} 4.50\u{FFFF}\tGBP".into(),
            rect: [72.0, 100.0, 300.0, 110.0],
            size: f64::NAN,
            bold: false,
            italic: false,
            color: [0.0; 3],
        });
        let xml = part(&docx(&[p.clone()], "Receipt\u{1}"), "word/document.xml");
        assert!(xml.contains(">Total 4.50\tGBP</w:t>"), "{xml}");
        assert!(!xml.chars().any(|c| !allowed(c)));
        assert!(xml.contains("<w:pgSz w:w=\"12240\" w:h=\"31680\"/>"), "clamped to 22 in: {xml}");
        assert!(xml.contains("<w:sz w:val=\"24\"/>"), "a non-finite size falls back to 12 pt");
        assert!(rtf(&[p]).contains("Total 4.50\tGBP"));
        // A narrow page keeps room for text: margins shrink.
        let narrow = Page { width: 100.0, height: 200.0, ..page() };
        let xml = part(&docx(&[narrow], "Narrow"), "word/document.xml");
        assert!(xml.contains("<w:pgMar w:top=\"500\" w:right=\"250\" w:bottom=\"500\" w:left=\"250\""), "{xml}");
    }

    #[test]
    fn text_colour_survives_every_format() {
        // A dark green heading (0.05 0.23 0.18 rg) came out black in Word.
        let mut p = page();
        p.blocks[1].color = [0.05, 0.23, 0.18];
        p.blocks[3].color = [f64::NAN, 2.0, -1.0];
        let xml = part(&docx(&[p.clone()], "Colour"), "word/document.xml");
        assert!(xml.contains("<w:color w:val=\"0D3B2E\"/>"), "{xml}");
        assert!(xml.contains("<w:color w:val=\"00FF00\"/>"), "out-of-range values clamp: {xml}");
        // Black text keeps Word's default colour.
        assert_eq!(xml.matches("<w:color ").count(), 2, "{xml}");
        let h = html(&[p.clone()], "Colour");
        assert!(h.contains("<h1 style=\"color:#0D3B2E\">Annual Report</h1>"), "{h}");
        assert!(h.contains("<p style=\"color:#00FF00\">"), "{h}");
        let r = rtf(&[p]);
        assert!(r.contains("{\\colortbl;\\red13\\green59\\blue46;\\red0\\green255\\blue0;}"), "{r}");
        assert!(r.contains("\\cf1 Annual Report"), "{r}");
        // A table cell keeps its colour too.
        let mut t = table_page();
        t.blocks[0].color = [1.0, 0.0, 0.0];
        let xml = part(&docx(&[t.clone()], "Grid"), "word/document.xml");
        assert!(xml.contains("<w:color w:val=\"FF0000\"/>"), "{xml}");
        assert!(html(&[t], "Grid").contains("style=\"color:#FF0000\""));
    }

    #[test]
    fn rtf_escapes_and_sizes() {
        let mut p = page();
        p.blocks.push(Block { text: "Café {x}".into(), rect: [72.0, 100.0, 200.0, 110.0], size: 10.0, bold: false, italic: true, color: [0.0; 3] });
        let r = rtf(&[p]);
        assert!(r.starts_with("{\\rtf1") && r.ends_with('}'));
        assert!(r.contains("\\fs48\\b Annual Report"));
        assert!(r.contains("\\fs20\\i Caf\\u233? \\{x\\}"), "{r}");
    }

    /// A 3-column table with a spanning header row and a hole in the last row.
    fn table_page() -> Page {
        let cell = |t: &str, x: f64, y: f64, w: f64| Block {
            text: t.into(),
            rect: [x, y, x + w, y + 12.0],
            size: 11.0,
            bold: false,
            italic: false,
            color: [0.0; 3],
        };
        Page {
            width: 612.0,
            height: 792.0,
            blocks: vec![
                cell("Meter", 72.0, 620.0, 120.0),
                cell("Unit", 232.0, 620.0, 80.0),
                cell("Reading", 392.0, 620.0, 100.0),
                cell("A1", 72.0, 590.0, 120.0),
                cell("kWh", 232.0, 590.0, 80.0),
                cell("37414.00", 392.0, 590.0, 100.0),
                cell("A2", 72.0, 560.0, 120.0),
                cell("kW", 232.0, 560.0, 80.0),
                // A2's row is missing its third cell (an empty cell in the grid).
                cell("Totals", 72.0, 530.0, 240.0),
                Block {
                    text: "Notes follow the table and are long enough to be the body text size of the page here.".into(),
                    rect: [72.0, 460.0, 500.0, 471.0],
                    size: 11.0,
                    bold: false,
                    italic: false,
                    color: [0.0; 3],
                },
            ],
            images: Vec::new(),
        }
    }

    #[test]
    fn grid_text_becomes_a_real_table_in_every_format() {
        let p = table_page();
        let h = html(std::slice::from_ref(&p), "Bill");
        assert!(h.contains("<table>"), "{h}");
        assert!(h.contains("<td colspan=\"2\">Totals</td>"), "spanning cell: {h}");
        assert_eq!(h.matches("<tr>").count(), 4, "{h}");
        assert!(h.contains("<td></td>"), "the hole is an empty cell: {h}");
        assert!(h.contains("<p>Notes follow"), "the paragraph after the table stays: {h}");

        let d = docx(std::slice::from_ref(&p), "Bill");
        assert!(d.starts_with(b"PK"));
        assert!(d.windows(b"word/document.xml".len()).any(|w| w == b"word/document.xml"));
        let (tables, _) = tables(&p.blocks);
        assert_eq!(tables.len(), 1);
        let table_xml = docx_table(&tables[0]);
        assert!(table_xml.contains("<w:tblGrid>"));
        assert!(table_xml.contains("<w:gridSpan w:val=\"2\"/>"), "{table_xml}");
        assert_eq!(table_xml.matches("<w:tr>").count(), 4);

        let r = rtf(&[p]);
        assert!(r.contains("\\trowd"), "{r}");
        assert_eq!(r.matches("\\row").count(), 4);
        // Boundaries precede the cells; "Totals" spans two columns, so it ends at the third edge.
        assert!(r.contains("\\trowd\\trgaph108\\cellx4640\\cellx7840\\cellx9920{"), "{r}");
        assert!(r.contains("\\trowd\\trgaph108\\cellx7840{\\intbl\\fs22 Totals}\\cell\\row"), "{r}");
    }

    #[test]
    fn a_staircase_of_blocks_is_not_a_huge_table() {
        // Row k holds blocks in columns k and k + 1: every column has two members and every row
        // two columns, so without a cap this would be one table of (n / 2)² cells.
        let n = 4000;
        let blocks: Vec<Block> = (0..n)
            .map(|i| {
                let (row, col) = (i / 2, i / 2 + i % 2);
                let (x, y) = (10.0 + col as f64 * 20.0, 10_000.0 - row as f64 * 14.0);
                Block { text: "x".into(), rect: [x, y, x + 8.0, y + 12.0], size: 11.0, bold: false, italic: false, color: [0.0; 3] }
            })
            .collect();
        let started = std::time::Instant::now();
        let (tables, _) = tables(&blocks);
        assert!(tables.iter().all(|t| t.cols.len() <= MAX_COLS), "{} columns", tables.iter().map(|t| t.cols.len()).max().unwrap_or(0));
        assert!(started.elapsed() < std::time::Duration::from_secs(5), "took {:?}", started.elapsed());
    }

    #[test]
    fn word_opens_tables_up_to_its_column_limit() {
        // Rows of short numbers on a regular grid, n columns wide.
        let grid = |n: usize| Page {
            width: 1500.0,
            height: 792.0,
            blocks: (0..3)
                .flat_map(|row| {
                    (0..n).map(move |col| {
                        let (x, y) = (20.0 + col as f64 * 22.0, 700.0 - row as f64 * 14.0);
                        Block { text: (col + 1).to_string(), rect: [x, y, x + 8.0, y + 8.0], size: 8.0, bold: false, italic: false, color: [0.0; 3] }
                    })
                })
                .collect(),
            images: Vec::new(),
        };
        let grid_cols = |p: &Page| part(&docx(std::slice::from_ref(p), "Grid"), "word/document.xml").matches("<w:gridCol ").count();
        assert_eq!(grid_cols(&grid(63)), 63, "63 columns is still a table");
        // Word refuses to open a document with a 64-column table, so that grid stays text.
        assert_eq!(grid_cols(&grid(64)), 0);
    }

    #[test]
    fn two_column_body_text_is_not_mistaken_for_a_table() {
        let para = |t: &str, x: f64, y: f64| Block {
            text: t.into(),
            rect: [x, y, x + 200.0, y + 90.0], // nine lines tall: body text, not a cell
            size: 11.0,
            bold: false,
            italic: false,
            color: [0.0; 3],
        };
        let p = Page {
            width: 612.0,
            height: 792.0,
            blocks: vec![
                para("Left column text of the page, long enough to be a flowing paragraph.", 72.0, 500.0),
                para("Right column text of the page, long enough to be a flowing paragraph.", 320.0, 500.0),
                para("Second left block, still a tall flowing paragraph rather than a cell.", 72.0, 400.0),
                para("Second right block, still a tall flowing paragraph rather than a cell.", 320.0, 400.0),
            ],
            images: Vec::new(),
        };
        let h = html(&[p], "Paper");
        assert!(!h.contains("<table>"), "tall two-column text must stay paragraphs: {h}");
    }
}
