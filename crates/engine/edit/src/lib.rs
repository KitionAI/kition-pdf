//! kition-pdf-edit — page content editing (L4). Today: page marks, Header & footer,
//! Watermark, Background and Bates numbering.
//!
//! **How marks are stored.** Each mark is one content stream appended to (or, for content behind
//! the page, prepended to) the page's `/Contents`, drawn in display space (after `/Rotate`) and
//! wrapped in a marked-content artifact (§14.8.2.2) so readers and screen readers skip it:
//! `/Artifact <</Type /Pagination /Subtype /Header /Attached [/Top] /PCMark /HeaderFooter>> BDC … EMC` (a
//! header and a footer are one each, in one stream, with the edge of the page they are of). The
//! `/PCMark` entry (also in the stream dictionary) names the kind of mark, which is how Update and
//! Remove find them again without decompressing page content. When
//! anything is drawn on top, the page's original content is wrapped in `q … Q` (two tiny streams)
//! so its graphics state can't leak into the mark.
//!
//! Text uses standard Helvetica (WinAnsi) added to the page resources as `/PCHelv`; characters it
//! lacks (Chinese, say) are drawn from the document faces as Type 3 glyphs (`kition_pdf_fonts::Outlined`),
//! in fonts all the pages of a mark share.

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use kition_pdf_cos::{Dict, Document, Object, Stream};
use kition_pdf_fonts::{HostFont, Outlined, helvetica_width, literal, win_ansi};

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum EditError {
    #[error("page {0} does not exist")]
    NoSuchPage(usize),
    #[error("{0}")]
    Invalid(String),
    /// An appearance to merge shows `?` for `characters` (as a message names them) of its text.
    #[error(
        "page {page} shows \"?\" for {characters}, which no font here can draw there, and flattening would keep the \"?\" alone, so nothing was changed; use other characters, or a font that has them"
    )]
    Undrawn { page: usize, characters: String },
    #[error("{0}")]
    Cos(#[from] kition_pdf_cos::CosError),
}

/// The kinds of page marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MarkKind {
    HeaderFooter,
    Watermark,
    Background,
}

impl MarkKind {
    fn tag(self) -> &'static str {
        match self {
            MarkKind::HeaderFooter => "HeaderFooter",
            MarkKind::Watermark => "Watermark",
            MarkKind::Background => "Background",
        }
    }
}

pub type Rgb = [f64; 3];

/// Header and footer settings (the Add Header and Footer dialog).
#[derive(Clone, Debug, PartialEq)]
pub struct HeaderFooter {
    /// Left, centre and right header text, then left, centre and right footer text. Tokens:
    /// `<<1>>` page number, `<<n>>` page count, `<<1 of n>>`, `<<1/n>>`, `<<Page 1>>`,
    /// `<<Page 1 of n>>`, dates `<<m/d/yyyy>>`, `<<mm/dd/yyyy>>`, `<<d/m/yyyy>>`, `<<yyyy-mm-dd>>`,
    /// `<<m/d/yy>>`, `<<mmmm d, yyyy>>`, and Bates numbers `<<Bates Number#6#1#PRE#SUF>>`
    /// (digits, start, prefix, suffix).
    pub text: [String; 6],
    pub font_size: f64,
    pub color: Rgb,
    pub underline: bool,
    /// Margins in points: top, bottom, left, right (the text's distance from the page edges).
    pub margins: [f64; 4],
    /// The number `<<1>>` shows on the first page of the range.
    pub start_number: u32,
}

impl Default for HeaderFooter {
    /// The defaults: 8 pt black, margins 0.5 in top and bottom, 1 in left and right.
    fn default() -> Self {
        Self { text: Default::default(), font_size: 8.0, color: [0.0; 3], underline: false, margins: [36.0, 36.0, 72.0, 72.0], start_number: 1 }
    }
}

/// A picture for a background or watermark (Source ▸ File): an XObject already in
/// the document, an image (drawn into a unit square) or a form (a page of a PDF).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MarkSource {
    pub xobject: kition_pdf_cos::ObjRef,
    /// Its natural size in points.
    pub size: (f64, f64),
    /// An image XObject (unit square); otherwise a form whose `/Matrix` maps it to `size`.
    pub image: bool,
}

/// A watermark: text, or a picture from a file (`source`; the text is then ignored).
#[derive(Clone, Debug, PartialEq)]
pub struct Watermark {
    pub text: String,
    pub source: Option<MarkSource>,
    /// Pictures: size relative to the page (1.0 fits the page).
    pub scale: f64,
    /// 0 = fit: about half the page diagonal.
    pub font_size: f64,
    pub color: Rgb,
    /// 0–1.
    pub opacity: f64,
    /// Degrees counter-clockwise (45° runs from bottom-left to top-right).
    pub rotation: f64,
    /// Draw behind the page content instead of on top.
    pub behind: bool,
    /// Offset of the centre from the page centre, in points (right, up).
    pub offset: [f64; 2],
}

impl Default for Watermark {
    fn default() -> Self {
        Self {
            text: String::new(),
            source: None,
            scale: 0.5,
            font_size: 0.0,
            color: [0.6, 0.6, 0.6],
            opacity: 0.5,
            rotation: 45.0,
            behind: false,
            offset: [0.0; 2],
        }
    }
}

/// A background behind the page content: a solid colour, or a picture from a file.
#[derive(Clone, Debug, PartialEq)]
pub struct Background {
    pub color: Rgb,
    pub opacity: f64,
    pub source: Option<MarkSource>,
    /// Pictures: size relative to the page (1.0 fits the page).
    pub scale: f64,
}

impl Default for Background {
    fn default() -> Self {
        Self { color: [1.0, 1.0, 0.85], opacity: 1.0, source: None, scale: 1.0 }
    }
}

/// Drawing a picture mark: fitted to the page at `scale`, centred (plus `offset`), turned by
/// `rotation` degrees. Returns the content and the resource name it uses.
fn picture(src: &MarkSource, page: (f64, f64), scale: f64, rotation: f64, offset: [f64; 2]) -> String {
    let (w, h) = page;
    let (sw, sh) = (src.size.0.max(0.01), src.size.1.max(0.01));
    let k = (w / sw).min(h / sh) * if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    let (dw, dh) = (sw * k, sh * k);
    let (s, c) = rotation.to_radians().sin_cos();
    let (cx, cy) = (w / 2.0 + offset[0], h / 2.0 + offset[1]);
    // Centre, rotate, then place the picture's box (unit square for images).
    let place = if src.image {
        format!("{} 0 0 {} {} {} cm", n(dw), n(dh), n(-dw / 2.0), n(-dh / 2.0))
    } else {
        format!("{} 0 0 {} {} {} cm", n(k), n(k), n(-dw / 2.0), n(-dh / 2.0))
    };
    format!("{} {} {} {} {} {} cm\n{place}\n/PCPic{} Do\n", n(c), n(s), n(-s), n(c), n(cx), n(cy), src.xobject.num)
}

/// Register a mark picture in the page's own resources (`/PCPic<num>`).
fn add_picture_resource(doc: &mut Document, page: &kition_pdf_model::Page, src: &MarkSource) -> Result<(), EditError> {
    let p = doc.get(page.obj).as_dict().cloned().unwrap_or_default();
    let mut res = doc.read_dict(&p, b"Resources")?;
    let mut xo = doc.read_dict(&res, b"XObject")?;
    xo.set(format!("PCPic{}", src.xobject.num).into_bytes(), Object::Ref(src.xobject));
    res.set(b"XObject".to_vec(), Object::Dict(xo));
    doc.update_dict(page.obj, |d| d.set(b"Resources".to_vec(), Object::Dict(res)))?;
    Ok(())
}

/// Values tokens need that come from outside the document.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Context {
    /// Today's date: (year, month 1–12, day 1–31).
    pub date: (i64, u32, u32),
}

fn n(v: f64) -> String {
    let s = format!("{:.3}", if v.abs() < 5e-4 { 0.0 } else { v });
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn rgb(c: Rgb) -> String {
    let c = c.map(|x| x.clamp(0.0, 1.0));
    format!("{} {} {} rg", n(c[0]), n(c[1]), n(c[2]))
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];

/// Expand `<<…>>` tokens for page `index` (0-based within the range) of `count`.
pub fn expand(template: &str, page_number: u32, count: usize, bates: u64, cx: &Context) -> String {
    let (y, m, d) = cx.date;
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("<<") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find(">>") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let token = &after[..end];
        let p = page_number;
        let value = match token {
            "1" => p.to_string(),
            "n" => count.to_string(),
            "1 of n" => format!("{p} of {count}"),
            "1/n" => format!("{p}/{count}"),
            "Page 1" => format!("Page {p}"),
            "Page 1 of n" => format!("Page {p} of {count}"),
            "m/d" => format!("{m}/{d}"),
            "m/d/yy" => format!("{m}/{d}/{:02}", y.rem_euclid(100)),
            "m/d/yyyy" => format!("{m}/{d}/{y}"),
            "mm/dd/yy" => format!("{m:02}/{d:02}/{:02}", y.rem_euclid(100)),
            "mm/dd/yyyy" => format!("{m:02}/{d:02}/{y}"),
            "d/m/yy" => format!("{d}/{m}/{:02}", y.rem_euclid(100)),
            "d/m/yyyy" => format!("{d}/{m}/{y}"),
            "dd/mm/yyyy" => format!("{d:02}/{m:02}/{y}"),
            "yyyy-mm-dd" => format!("{y}-{m:02}-{d:02}"),
            "mmmm d, yyyy" => format!("{} {d}, {y}", MONTHS[(m.clamp(1, 12) - 1) as usize]),
            t if t.starts_with("Bates Number") => {
                // Bates Number#digits#start#prefix#suffix (start is applied by the caller).
                let parts: Vec<&str> = t.split('#').collect();
                let digits = parts.get(1).and_then(|d| d.parse::<usize>().ok()).unwrap_or(6).clamp(1, 15);
                format!("{}{:0digits$}{}", parts.get(3).unwrap_or(&""), bates, parts.get(4).unwrap_or(&""))
            }
            _ => format!("<<{token}>>"),
        };
        out.push_str(&value);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The Bates start number in a template (`<<Bates Number#digits#start#…>>`), if any.
fn bates_start(template: &str) -> Option<u64> {
    let i = template.find("<<Bates Number")?;
    let t = &template[i + 2..];
    let t = &t[..t.find(">>")?];
    t.split('#').nth(2).and_then(|s| s.parse().ok()).or(Some(1))
}

fn page_list(doc: &Document) -> Vec<kition_pdf_model::Page> {
    kition_pdf_model::pages(doc)
}

fn check(pages: &[usize], count: usize) -> Result<(), EditError> {
    match pages.iter().find(|p| **p >= count) {
        Some(p) => Err(EditError::NoSuchPage(*p)),
        None => Ok(()),
    }
}

/// The page's `/Contents` as a list of stream references (inline content is promoted).
fn contents(doc: &mut Document, page: &kition_pdf_model::Page) -> Result<Vec<Object>, EditError> {
    let obj = doc.get(page.obj);
    let d = obj.as_dict().cloned().unwrap_or_default();
    Ok(match d.get(b"Contents").cloned() {
        None => Vec::new(),
        Some(Object::Ref(r)) => match doc.get(r).as_array() {
            // The list is written into the page: one that may not be the newest would leave out what came since.
            Some(a) => {
                doc.check_newest(r.num).map_err(|e| EditError::Invalid(format!("{e}. Open a complete copy of the file to edit this page")))?;
                a.clone()
            }
            None => vec![Object::Ref(r)],
        },
        Some(Object::Array(a)) => a,
        Some(other) => vec![Object::Ref(doc.add(other))],
    })
}

/// Whether `content` names the resource `name`.
fn names(content: &[u8], name: &[u8]) -> bool {
    content.windows(name.len() + 1).any(|w| w.first() == Some(&b'/') && w.get(1..) == Some(name))
}

/// Add the fonts `content` names (Helvetica for text marks, `content` `None`), the `outlined` ones
/// among them, and an opacity state to the page's own resources.
fn add_resources(
    doc: &mut Document,
    page: &kition_pdf_model::Page,
    opacity: Option<f64>,
    content: Option<&[u8]>,
    outlined: &Dict,
) -> Result<(), EditError> {
    let mut res = doc.read_dict(&page.dict, b"Resources")?;
    let mut fonts = doc.read_dict(&res, b"Font")?;
    for (name, base) in [(&b"PCHelv"[..], "Helvetica"), (b"PCTimes", "Times-Roman"), (b"PCCour", "Courier")] {
        // Text marks (no content given) draw in Helvetica; other content gets what it names.
        let wanted = match content {
            None => name == b"PCHelv",
            Some(content) => names(content, name),
        };
        if !wanted {
            continue;
        }
        let mut font = Dict::new();
        font.set(b"Type".to_vec(), Object::name("Font"));
        font.set(b"Subtype".to_vec(), Object::name("Type1"));
        font.set(b"BaseFont".to_vec(), Object::name(base));
        font.set(b"Encoding".to_vec(), Object::name("WinAnsiEncoding"));
        fonts.set(name.to_vec(), Object::Dict(font));
    }
    for (name, font) in outlined.iter() {
        if content.is_none_or(|content| names(content, name)) {
            fonts.set(name.clone(), font.clone());
        }
    }
    res.set(b"Font".to_vec(), Object::Dict(fonts));
    if let Some(o) = opacity {
        let mut gs = doc.read_dict(&res, b"ExtGState")?;
        let mut s = Dict::new();
        s.set(b"Type".to_vec(), Object::name("ExtGState"));
        s.set(b"CA".to_vec(), Object::Real(o));
        s.set(b"ca".to_vec(), Object::Real(o));
        let name = format!("PCGS{}", (o * 100.0).round() as i64);
        gs.set(name.into_bytes(), Object::Dict(s));
        res.set(b"ExtGState".to_vec(), Object::Dict(gs));
    }
    // The page gets its own (possibly copied) resources; shared dictionaries stay untouched.
    doc.update_dict(page.obj, |d| d.set(b"Resources".to_vec(), Object::Dict(res)))?;
    Ok(())
}

const WRAP_OPEN: &[u8] = b"q %Kition PDF\n";
const WRAP_CLOSE: &[u8] = b"Q %Kition PDF\n";

fn stream_bytes(doc: &Document, o: &Object) -> Option<Vec<u8>> {
    match &*doc.resolve(o) {
        Object::Stream(s) => s.decoded().ok(),
        _ => None,
    }
}

/// The `/PCMark` tag in a content stream's dictionary: a mark kind, or `Wrap` for the q/Q
/// wrapper. Read from the dictionary, so finding marks never decompresses page content.
fn stream_tag(doc: &Document, o: &Object) -> Option<String> {
    let obj = doc.resolve(o);
    obj.as_dict()?.name(b"PCMark").map(|n| String::from_utf8_lossy(n).into_owned())
}

fn tagged(tag: &str) -> Dict {
    let mut d = Dict::new();
    d.set(b"PCMark".to_vec(), Object::name(tag));
    d
}

/// Put a mark's content on a page: behind (prepended) or on top (appended, after wrapping the
/// original content in q/Q).
fn place(doc: &mut Document, page: &kition_pdf_model::Page, kind: MarkKind, content: Vec<u8>, behind: bool) -> Result<(), EditError> {
    place_tagged(doc, page, kind.tag(), content, behind)
}

/// Put content on a page, tagged `tag` (see [`place`]).
fn place_tagged(doc: &mut Document, page: &kition_pdf_model::Page, tag: &str, content: Vec<u8>, behind: bool) -> Result<(), EditError> {
    let mut list = contents(doc, page)?;
    let mark = Object::Ref(doc.add(Object::Stream(Stream::flate(tagged(tag), &content))));
    if behind {
        list.insert(0, mark);
    } else {
        let wrapped = list.iter().any(|o| stream_tag(doc, o).as_deref() == Some("Wrap"));
        let original = list.iter().any(|o| stream_tag(doc, o).is_none());
        if !wrapped && original {
            let open = Object::Ref(doc.add(Object::Stream(Stream::from_raw(tagged("Wrap"), WRAP_OPEN.to_vec()))));
            let close = Object::Ref(doc.add(Object::Stream(Stream::from_raw(tagged("Wrap"), WRAP_CLOSE.to_vec()))));
            // Behind-marks stay outside the wrapper.
            let split = list.iter().position(|o| stream_tag(doc, o).is_none()).unwrap_or(list.len());
            list.insert(split, open);
            list.push(close);
        }
        list.push(mark);
    }
    doc.update_dict(page.obj, |d| d.set(b"Contents".to_vec(), Object::Array(list)))?;
    Ok(())
}

/// Draw `content` on top of a page (0-based) as permanent page content, with standard Helvetica
/// available as `/PCHelv` and the `outlined` fonts ([`fonts_for_pages`]) under their names. The
/// stream is tagged `tag` (not a mark kind, so Remove never takes it away); the original content is
/// wrapped in q/Q first. Used for applied redaction boxes.
pub fn stamp(doc: &mut Document, page: usize, tag: &str, content: Vec<u8>, outlined: &Dict) -> Result<(), EditError> {
    let all = page_list(doc);
    check(&[page], all.len())?;
    add_resources(doc, &all[page], None, Some(&content), outlined)?;
    let p = page_list(doc).swap_remove(page);
    place_tagged(doc, &p, tag, content, false)
}

fn begin(kind: MarkKind, subtype: &str, matrix: [f64; 6]) -> String {
    // The edge of the page a header or a footer is of. Files say of a footer that it is a header, too:
    // one that says so is one (`text::Mark`).
    let edge = match subtype {
        "Header" => " /Attached [/Top]",
        "Footer" => " /Attached [/Bottom]",
        _ => "",
    };
    format!(
        "q\n/Artifact <</Type /Pagination /Subtype /{subtype}{edge} /PCMark /{}>> BDC\n{} {} {} {} {} {} cm\n",
        kind.tag(),
        n(matrix[0]),
        n(matrix[1]),
        n(matrix[2]),
        n(matrix[3]),
        n(matrix[4]),
        n(matrix[5])
    )
}

const END: &str = "EMC\nQ\n";

/// What the `lines` of a mark need beside Helvetica. Refuses page text that nothing here can draw:
/// written anyway, each such character would become a `?` on the page. `lines` must split the text
/// the way the caller draws it, so a `\r` that would be drawn is refused too.
fn plan_text<'a>(lines: impl IntoIterator<Item = &'a str>) -> Result<Outlined, EditError> {
    let lines: Vec<&str> = lines.into_iter().collect();
    let outlined = Outlined::plan(&lines, "PCHelv");
    match outlined.undrawn(&lines) {
        None => Ok(outlined),
        Some(c) if kition_pdf_fonts::needs_shaping(c) => Err(EditError::Invalid(format!(
            "a header, a footer or a watermark can't be written in the script of \"{c}\" (U+{:04X}); add such text to the page (page.addText)",
            u32::from(c)
        ))),
        Some(c) => Err(undrawable(c)),
    }
}

/// `outlined`'s fonts in `doc`, for `pages` (0-based) that all show them: names no font of these
/// pages has. The content drawn with `outlined` afterwards names them so.
pub fn fonts_for_pages(doc: &mut Document, pages: &[usize], outlined: &mut Outlined) -> Dict {
    if outlined.is_empty() {
        return Dict::new();
    }
    let mut taken = std::collections::HashSet::new();
    let all = page_list(doc);
    for page in pages.iter().filter_map(|i| all.get(*i)) {
        let fonts = page.dict.get(b"Resources").and_then(|r| doc.resolve(r).as_dict().and_then(|r| r.get(b"Font").map(|f| doc.resolve(f))));
        taken.extend(fonts.iter().filter_map(|f| f.as_dict()).flat_map(|f| f.iter().map(|(name, _)| name.clone())));
    }
    outlined.write_for_pages(doc, &taken)
}

/// The refusal for page text with `c`, which nothing here can draw.
pub(crate) fn undrawable(c: char) -> EditError {
    EditError::Invalid(format!(
        "no font here can draw \"{c}\" (U+{:04X}), so the text was not added; use other characters, or a font that has them",
        u32::from(c)
    ))
}

/// Show `text` at (`x`, `y`) inside `BT … ET`, where Helvetica is set at `size`.
fn text_op(outlined: &Outlined, x: f64, y: f64, text: &str, size: f64) -> Vec<u8> {
    if !outlined.is_empty() {
        let mut v = Vec::new();
        outlined.show(&mut v, (x, y), text, size, &HostFont { name: "PCHelv", encode: &win_ansi, measure: &helvetica_width });
        return v;
    }
    let mut v = format!("1 0 0 1 {} {} Tm ", n(x), n(y)).into_bytes();
    v.extend(literal(&win_ansi(text)));
    v.extend_from_slice(b" Tj\n");
    v
}

/// Add a header and footer to `pages` (0-based). With `replace`, existing headers and footers on
/// those pages are removed first (Replace Existing).
pub fn add_header_footer(doc: &mut Document, pages: &[usize], hf: &HeaderFooter, replace: bool, cx: &Context) -> Result<(), EditError> {
    let all = page_list(doc);
    check(pages, all.len())?;
    if hf.text.iter().all(|t| t.trim().is_empty()) {
        return Err(EditError::Invalid("type the header or footer text first".into()));
    }
    // Tokens only add ASCII (Bates prefixes and suffixes are part of the template), so checking
    // the templates, split as `expand`'s output is, covers every page.
    let mut outlined = plan_text(hf.text.iter().flat_map(|t| t.lines()))?;
    if !(hf.font_size.is_finite() && hf.font_size > 0.0 && hf.font_size <= 200.0 && hf.margins.iter().all(|m| m.is_finite() && *m >= 0.0)) {
        return Err(EditError::Invalid("invalid font size or margins".into()));
    }
    // Page numbers count up from start_number, so the last selected page needs the most room.
    // Refuse the whole run before drawing anything: headers applied to some pages and then a
    // failed page number would leave the document half changed.
    let last_number = u64::from(hf.start_number)
        .checked_add(pages.len().saturating_sub(1) as u64)
        .ok_or_else(|| EditError::Invalid("the header page numbers are too large".into()))?;
    if last_number > u64::from(u32::MAX) {
        return Err(EditError::Invalid(format!(
            "the header start number {} leaves no room for {} pages (page numbers stop at {})",
            hf.start_number,
            pages.len(),
            u32::MAX
        )));
    }
    if replace {
        remove_marks(doc, pages, MarkKind::HeaderFooter)?;
    }
    let fonts = fonts_for_pages(doc, pages, &mut outlined);
    let all = page_list(doc);
    let count = all.len();
    let bates0 = hf.text.iter().find_map(|t| bates_start(t)).unwrap_or(1);
    for (k, &i) in pages.iter().enumerate() {
        let page = &all[i];
        let (w, h) = page.display_size(doc);
        let number =
            u32::try_from(u64::from(hf.start_number) + k as u64).map_err(|_| EditError::Invalid("the header page numbers are too large".into()))?;
        let bates = bates0 + k as u64;
        let size = hf.font_size;
        let [top, bottom, left, right] = hf.margins;
        let mut content = Vec::new();
        for (part, slots) in hf.text.chunks(3).enumerate() {
            if slots.iter().all(|template| template.trim().is_empty()) {
                continue;
            }
            let header = part == 0;
            let mut body: Vec<u8> = format!("BT\n/PCHelv {} Tf\n{}\n", n(size), rgb(hf.color)).into_bytes();
            let mut underlines = String::new();
            for (slot, template) in slots.iter().enumerate().filter(|(_, template)| !template.trim().is_empty()) {
                let lines: Vec<String> = expand(template, number, count, bates, cx).lines().map(str::to_owned).collect();
                let line_h = size * 1.2;
                for (li, line) in lines.iter().enumerate() {
                    let tw = outlined.width(line, size, helvetica_width);
                    let x = match slot {
                        0 => left,
                        1 => (w - tw) / 2.0,
                        _ => w - right - tw,
                    };
                    // Headers hang below the top margin; footers sit on the bottom margin.
                    let y = if header { h - top - size * 0.8 - li as f64 * line_h } else { bottom + (lines.len() - 1 - li) as f64 * line_h };
                    body.extend(text_op(&outlined, x, y, line, size));
                    if hf.underline {
                        underlines.push_str(&format!("{} {} {} {} re f\n", n(x), n(y - size * 0.15), n(tw), n((size * 0.06).max(0.4))));
                    }
                }
            }
            body.extend_from_slice(b"ET\n");
            if !underlines.is_empty() {
                body.extend(format!("{}\n{underlines}", rgb(hf.color)).bytes());
            }
            content.extend(begin(MarkKind::HeaderFooter, if header { "Header" } else { "Footer" }, page.view_matrix(doc)).bytes());
            content.extend(body);
            content.extend_from_slice(END.as_bytes());
        }
        add_resources(doc, page, None, None, &fonts)?;
        let page = &page_list(doc)[i];
        place(doc, page, MarkKind::HeaderFooter, content, false)?;
    }
    Ok(())
}

/// Add a text watermark to `pages`.
pub fn add_watermark(doc: &mut Document, pages: &[usize], wm: &Watermark, replace: bool) -> Result<(), EditError> {
    let all = page_list(doc);
    check(pages, all.len())?;
    let text = wm.text.trim();
    if text.is_empty() && wm.source.is_none() {
        return Err(EditError::Invalid("type the watermark text first".into()));
    }
    let mut outlined = if wm.source.is_none() { plan_text(text.lines())? } else { Outlined::default() };
    if !(wm.opacity.is_finite() && wm.rotation.is_finite() && wm.font_size.is_finite() && wm.font_size >= 0.0) {
        return Err(EditError::Invalid("invalid watermark settings".into()));
    }
    if replace {
        remove_marks(doc, pages, MarkKind::Watermark)?;
    }
    let fonts = fonts_for_pages(doc, pages, &mut outlined);
    let opacity = wm.opacity.clamp(0.0, 1.0);
    let lines: Vec<&str> = text.lines().collect();
    for &i in pages {
        let page = page_list(doc)[i].clone();
        let (w, h) = page.display_size(doc);
        if let Some(src) = &wm.source {
            let mut content = begin(MarkKind::Watermark, "Watermark", page.view_matrix(doc));
            content.push_str(&format!("/PCGS{} gs\n", (opacity * 100.0).round() as i64));
            content.push_str(&picture(src, (w, h), wm.scale, wm.rotation, wm.offset));
            content.push_str(END);
            add_resources(doc, &page, Some(opacity), Some(content.as_bytes()), &fonts)?;
            add_picture_resource(doc, &page_list(doc)[i].clone(), src)?;
            let page = &page_list(doc)[i];
            place(doc, page, MarkKind::Watermark, content.into_bytes(), wm.behind)?;
            continue;
        }
        let widest = lines.iter().map(|l| outlined.width(l, 1.0, helvetica_width)).fold(0.0, f64::max).max(0.01);
        let size = if wm.font_size > 0.0 { wm.font_size } else { ((w * w + h * h).sqrt() * 0.5 / widest).clamp(6.0, 300.0) };
        let (s, c) = wm.rotation.to_radians().sin_cos();
        let (cx, cy) = (w / 2.0 + wm.offset[0], h / 2.0 + wm.offset[1]);
        let mut content = begin(MarkKind::Watermark, "Watermark", page.view_matrix(doc)).into_bytes();
        content.extend(
            format!(
                "/PCGS{} gs\n{} {} {} {} {} {} cm\nBT\n/PCHelv {} Tf\n{}\n",
                (opacity * 100.0).round() as i64,
                n(c),
                n(s),
                n(-s),
                n(c),
                n(cx),
                n(cy),
                n(size),
                rgb(wm.color)
            )
            .bytes(),
        );
        let line_h = size * 1.15;
        let total = line_h * (lines.len() as f64 - 1.0);
        for (li, line) in lines.iter().enumerate() {
            let tw = outlined.width(line, size, helvetica_width);
            content.extend(text_op(&outlined, -tw / 2.0, total / 2.0 - li as f64 * line_h - size * 0.35, line, size));
        }
        content.extend_from_slice(b"ET\n");
        content.extend_from_slice(END.as_bytes());
        add_resources(doc, &page, Some(opacity), None, &fonts)?;
        let page = &page_list(doc)[i];
        place(doc, page, MarkKind::Watermark, content, wm.behind)?;
    }
    Ok(())
}

/// Add a solid-colour background behind the content of `pages`.
pub fn add_background(doc: &mut Document, pages: &[usize], bg: &Background, replace: bool) -> Result<(), EditError> {
    let all = page_list(doc);
    check(pages, all.len())?;
    if replace {
        remove_marks(doc, pages, MarkKind::Background)?;
    }
    let opacity = if bg.opacity.is_finite() { bg.opacity.clamp(0.0, 1.0) } else { 1.0 };
    for &i in pages {
        let page = page_list(doc)[i].clone();
        let (w, h) = page.display_size(doc);
        let mut content = begin(MarkKind::Background, "Background", page.view_matrix(doc));
        match &bg.source {
            Some(src) => {
                content.push_str(&format!("/PCGS{} gs\n", (opacity * 100.0).round() as i64));
                content.push_str(&picture(src, (w, h), bg.scale, 0.0, [0.0; 2]));
            }
            None => content.push_str(&format!("/PCGS{} gs\n{}\n0 0 {} {} re f\n", (opacity * 100.0).round() as i64, rgb(bg.color), n(w), n(h))),
        }
        content.push_str(END);
        add_resources(doc, &page, Some(opacity), Some(content.as_bytes()), &Dict::new())?;
        if let Some(src) = &bg.source {
            add_picture_resource(doc, &page_list(doc)[i].clone(), src)?;
        }
        let page = &page_list(doc)[i];
        place(doc, page, MarkKind::Background, content.into_bytes(), true)?;
    }
    Ok(())
}

/// Remove marks of `kind` from `pages`; returns how many were removed. When no mark is left on
/// top of a page, the q/Q wrapper goes too, restoring the original content list.
pub fn remove_marks(doc: &mut Document, pages: &[usize], kind: MarkKind) -> Result<usize, EditError> {
    let all = page_list(doc);
    check(pages, all.len())?;
    let mut removed = 0;
    for &i in pages {
        let page = &all[i];
        let list = contents(doc, page)?;
        let before = list.len();
        let (gone, mut kept): (Vec<Object>, Vec<Object>) = list.into_iter().partition(|o| stream_tag(doc, o).as_deref() == Some(kind.tag()));
        removed += gone.len();
        // Marks on top come after the closing wrapper; without any, the wrapper has no purpose.
        let is_wrap = |o: &Object| stream_tag(doc, o).as_deref() == Some("Wrap");
        let close = kept.iter().rposition(&is_wrap);
        let marks_on_top = close.is_some_and(|c| kept[c + 1..].iter().any(|o| stream_tag(doc, o).is_some_and(|t| t != "Wrap")));
        if !marks_on_top {
            kept.retain(|o| !is_wrap(o));
        }
        if before != kept.len() {
            // The glyphs a mark was drawn with go with it.
            let gone: Vec<kition_pdf_cos::ObjRef> = gone.iter().filter_map(Object::as_ref).collect();
            let fonts = added::fonts_only_of(doc, &gone, &kept);
            let resources = added::without_fonts(doc, &page.dict, &fonts);
            doc.update_dict(page.obj, |d| {
                d.set(b"Contents".to_vec(), Object::Array(kept));
                if let Some(r) = resources {
                    d.set(b"Resources".to_vec(), Object::Dict(r));
                }
            })?;
        }
    }
    Ok(removed)
}

/// Which kinds of marks the document has (for enabling Update/Remove).
pub fn marks_present(doc: &Document) -> Vec<MarkKind> {
    let mut found = Vec::new();
    for page in page_list(doc) {
        let obj = doc.get(page.obj);
        let Some(c) = obj.as_dict().and_then(|d| d.get(b"Contents").cloned()) else { continue };
        let list = match &*doc.resolve(&c) {
            Object::Array(a) => a.clone(),
            _ => vec![c.clone()],
        };
        for o in list {
            if let Some(t) = stream_tag(doc, &o)
                && let Some(kind) = [MarkKind::HeaderFooter, MarkKind::Watermark, MarkKind::Background].into_iter().find(|m| m.tag() == t)
                && !found.contains(&kind)
            {
                found.push(kind);
            }
        }
    }
    found
}

pub mod objects;
pub use objects::{EditableObject, MAX_MOVE_OBJECTS, ObjectKind, ObjectTarget, editable_objects, move_objects};

mod flatten;
mod own_codes;
mod shown;
pub use flatten::{appearance_placement, flatten, flatten_fill_sign, unflattened, upright_turn};
pub mod images;
pub use images::{ImageChange, PageImage, ShownImage, change_image, images_of, page_images, rect_to_rect, turn_about_centre};
mod unread;
pub use unread::Unread;
pub mod text;
pub use text::{
    BlockStyle, LineEdit, MarkPlace, TextBlock, TextLine, TextPiece, bold_of, pieces_of, replace_block, replace_line, rewrite_block, text_blocks,
    text_lines,
};
pub mod added;
pub use added::{Added, AddedImage, AddedText, Align, Content, Family, add_content, delete_content, first_undrawable, list_added, update_content};

#[cfg(test)]
mod tests;
