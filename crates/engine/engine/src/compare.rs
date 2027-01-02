//! Compare files: the text differences between two open documents, a report, and the
//! differences marked as comments in the newer one.

use std::collections::HashMap;
use std::sync::Arc;

use kition_pdf_cos::{Dict, ObjRef, Object, SaveOptions, Stream, write_full};
use kition_pdf_edit::MarkPlace;

pub use kition_pdf_compare::{Change, Comparison, Kind, Side};

use crate::unread::told;
use crate::{DocId, Edit, EditError, Markup, NewAnnotation, NoteIcon, Session, Shape};

/// The compare colours: replaced blue, inserted green, deleted red.
pub fn colour(kind: Kind) -> crate::Rgb {
    match kind {
        Kind::Replaced => [0.2, 0.45, 0.95],
        Kind::Inserted => [0.2, 0.75, 0.3],
        Kind::Deleted => [0.9, 0.25, 0.25],
    }
}

/// A file made of pages of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exported {
    pub bytes: Vec<u8>,
    /// The pages that could not be read in full, and why, for whoever asked for the file: it holds what could be read.
    pub warnings: Vec<String>,
}

impl crate::Document {
    /// Standards ▸ Verify PDF/A: the rules the document breaks for `level`.
    pub fn pdfa_verify(&self, level: kition_pdf_preflight::Level) -> Vec<kition_pdf_preflight::Issue> {
        self.editor.as_ref().map(|e| kition_pdf_preflight::verify_with(&e.cos, level, kition_pdf_render::stand_in)).unwrap_or_default()
    }

    /// Whether Save as PDF/A writes the whole file anew, which other people's edits made meanwhile
    /// do not merge with.
    pub fn pdfa_rewrites(&self) -> bool {
        self.editor.as_ref().is_some_and(|e| kition_pdf_preflight::rewrites_file(&e.cos))
    }

    /// The standards the document declares (Standards panel).
    pub fn standards(&self) -> kition_pdf_preflight::Declared {
        self.editor.as_ref().map(|e| kition_pdf_preflight::declared(&e.cos)).unwrap_or_default()
    }

    /// Every word of the document in reading order, with page and box.
    pub fn words(&self) -> Vec<kition_pdf_compare::Word> {
        let config = kition_pdf_render::RenderConfig { password: self.password.as_deref().map(Arc::from), ..Default::default() };
        let mut r = kition_pdf_render::PageRenderer::new(self.bytes.clone(), config);
        let mut out = Vec::new();
        for (page, info) in self.info.pages.iter().enumerate() {
            let res =
                r.render(kition_pdf_render::RenderRequest { page, kind: kition_pdf_render::RequestKind::Text, scale: 1.0, ..Default::default() });
            if let Some(t) = res.text {
                out.extend(crate::field_detection::page_words(&t, info).into_iter().map(|(text, rect)| kition_pdf_compare::Word {
                    text,
                    page,
                    rect,
                }));
            }
        }
        out
    }
}

impl Session {
    /// Compare files: the text differences from document `old` to document `new`.
    pub fn compare(&self, old: DocId, new: DocId) -> Result<Comparison, EditError> {
        let a = self.get(old).ok_or(EditError::NoDocument)?;
        let b = self.get(new).ok_or(EditError::NoDocument)?;
        Ok(kition_pdf_compare::compare(&a.words(), &b.words()))
    }

    /// Visual compare: regions where page n of `new` looks different from page n of `old`
    /// (rendered at `dpi`), as (page, user-space box in `new`).
    pub fn compare_visual(&self, old: DocId, new: DocId, dpi: f32) -> Result<Vec<(usize, [f64; 4])>, EditError> {
        let a = self.get(old).ok_or(EditError::NoDocument)?;
        let b = self.get(new).ok_or(EditError::NoDocument)?;
        let renderer = |d: &crate::Document| {
            kition_pdf_render::PageRenderer::new(
                d.bytes.clone(),
                kition_pdf_render::RenderConfig { password: d.password.as_deref().map(Arc::from), ..Default::default() },
            )
        };
        let (mut ra, mut rb) = (renderer(a), renderer(b));
        let scale = dpi.clamp(18.0, 150.0) / 72.0;
        let mut out = Vec::new();
        for (page, info) in b.info.pages.iter().enumerate().take(a.info.pages.len()) {
            let req = kition_pdf_render::RenderRequest { page, scale, ..Default::default() };
            let (x, y) = (ra.render(req), rb.render(req));
            if x.error.is_some() || y.error.is_some() {
                continue;
            }
            let s = y.width as f32 / info.width.max(1e-3);
            for r in kition_pdf_compare::visual_regions((&y.rgba, y.width, y.height), (&x.rgba, x.width, x.height), 24) {
                let p = info.view_to_user(r[0] as f32 / s, r[1] as f32 / s);
                let q = info.view_to_user(r[2] as f32 / s, r[3] as f32 / s);
                out.push((page, [p[0].min(q[0]) as f64, p[1].min(q[1]) as f64, p[0].max(q[0]) as f64, p[1].max(q[1]) as f64]));
            }
        }
        Ok(out)
    }

    /// The compare report as a new PDF (not opened).
    pub fn compare_report(&self, old: DocId, new: DocId) -> Result<Arc<Vec<u8>>, EditError> {
        let c = self.compare(old, new)?;
        let name = |id| self.get(id).map(|d| d.name.clone()).unwrap_or_default();
        self.create_from_text("Compare Report", &kition_pdf_compare::report(&c, &name(old), &name(new)))
    }

    /// Mark the differences in `new` as comments: highlights over replaced and inserted text
    /// (blue, green) and a note where text was deleted (red), authored "Compare". One undoable
    /// step; returns how many comments were added.
    pub fn mark_differences(&mut self, old: DocId, new: DocId) -> Result<usize, EditError> {
        let c = self.compare(old, new)?;
        let mut edits = Vec::new();
        for ch in &c.changes {
            let color = colour(ch.kind);
            let contents = match ch.kind {
                Kind::Replaced => format!("Replaced: \"{}\" with \"{}\"", ch.old.text, ch.new.text),
                Kind::Inserted => format!("Inserted: \"{}\"", ch.new.text),
                Kind::Deleted => format!("Deleted: \"{}\"", ch.old.text),
            };
            let shape = if ch.new.rects.is_empty() {
                // A document without a word has no place for what is gone from it: the top of its page is one.
                let corner = || self.get(new).and_then(|d| d.info.pages.get(ch.new.page)).map(|page| page.view_to_user(18.0, 18.0).map(f64::from));
                let Some(at) = ch.new.near.map(|r| [r[0], r[3]]).or_else(corner) else { continue };
                Shape::Note { at, icon: NoteIcon::Note }
            } else {
                Shape::TextMarkup {
                    kind: Markup::Highlight,
                    quads: ch.new.rects.iter().map(|r| [r[0], r[3], r[2], r[3], r[0], r[1], r[2], r[1]]).collect(),
                }
            };
            let mut style = crate::Style::default_for(&shape);
            style.color = color.into();
            edits.push(Edit::AddAnnotation(NewAnnotation { page: ch.new.page, shape, style, contents, author: "Compare".into() }));
        }
        let n = edits.len();
        if n > 0 {
            self.apply(new, Edit::Batch { label: "Mark differences".into(), edits })?;
        }
        Ok(n)
    }
}

/// Export a PDF ▸ Word, HTML or RTF.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OfficeFormat {
    Docx,
    Html,
    Rtf,
}

impl OfficeFormat {
    pub fn extension(self) -> &'static str {
        match self {
            OfficeFormat::Docx => "docx",
            OfficeFormat::Html => "html",
            OfficeFormat::Rtf => "rtf",
        }
    }

    pub fn from_extension(ext: &str) -> Option<OfficeFormat> {
        match ext.to_ascii_lowercase().as_str() {
            "docx" => Some(OfficeFormat::Docx),
            "html" | "htm" => Some(OfficeFormat::Html),
            "rtf" => Some(OfficeFormat::Rtf),
            _ => None,
        }
    }
}

impl crate::Document {
    /// The pages `pages` (0-based; `None`: all) as the pieces of their lines and images (for Word and
    /// HTML export), including what form XObjects draw, with what stands in their headers and footers;
    /// watermarks, backgrounds and the numbers of lines are left out. An `Err` names the pages that can't be read or
    /// whose pictures can't be had: a file without them would look whole and not be.
    pub fn export_pages(&self, pages: Option<&[usize]>) -> Result<Vec<kition_pdf_export::ReadPage>, String> {
        self.pages_read(pages, true).map(|(pages, _)| pages)
    }

    /// [`Self::export_pages`], without the images (and whatever is wrong with them) when `pictures`
    /// is false: an RTF file holds the text alone. Also what to tell of the pages that are there only
    /// as far as they could be read ([`told`]).
    fn pages_read(&self, pages: Option<&[usize]>, pictures: bool) -> Result<(Vec<kition_pdf_export::ReadPage>, Vec<String>), String> {
        let editor = self.editor.as_ref().ok_or_else(|| self.read_only_reason.clone().unwrap_or_else(|| "the document can't be read".into()))?;
        let cos = &editor.cos;
        let all: Vec<usize> = (0..self.info.pages.len()).collect();
        let pages = pages.unwrap_or(&all);
        // The page tree is read once for all of them, and a page itself when its turn comes.
        let leaves = kition_pdf_model::leaves(cos, pages);
        let mut unread = Vec::new();
        let mut in_part = Vec::new();
        let mut read = Vec::new();
        for &i in pages {
            let Some((info, leaf)) = self.info.pages.get(i).zip(leaves.get(&i)) else {
                unread.push(i);
                continue;
            };
            let page = leaf.page(cos);
            let images = if pictures { kition_pdf_edit::images_of(cos, &page) } else { Ok(Vec::new()) };
            match (kition_pdf_edit::pieces_of(cos, &page), images) {
                (Ok((pieces, lost)), Ok(mut images)) => {
                    in_part.push((i, lost));
                    images.retain(|image| image.mark != Some(MarkPlace::Backdrop));
                    read.push((i, info, pieces, images));
                }
                _ => unread.push(i),
            }
        }
        let warnings = told(in_part, read.iter().all(|(_, _, pieces, images)| pieces.is_empty() && images.is_empty()))?;
        // Pictures no program takes as they are (a fax, JBIG2 or JPEG 2000 scan) are drawn.
        let mut files: HashMap<ObjRef, Option<(&'static str, Vec<u8>)>> = HashMap::new();
        for image in read.iter().flat_map(|(_, _, _, images)| images) {
            files.entry(image.object).or_insert_with(|| kition_pdf_create::image_file(cos, image.object).ok());
        }
        let to_draw: Vec<ObjRef> = files.iter().filter(|(_, file)| file.is_none()).map(|(r, _)| *r).collect();
        for (r, png) in draw_images(cos, &to_draw, editor.keys.reopen.as_deref())? {
            files.insert(r, Some(("png", png)));
        }
        let labels = kition_pdf_organize::PageLabels::new(cos).ok();
        let mut out = Vec::new();
        'pages: for (i, info, pieces, images) in read {
            let label = labels.as_ref().and_then(|labels| labels.label(i).ok()).unwrap_or_else(|| (i + 1).to_string());
            let (width, height) = (f64::from(info.width), f64::from(info.height));
            let mut page = kition_pdf_export::ReadPage { number: i, label, width, height, ..Default::default() };
            for piece in pieces {
                let blocks = match piece.mark {
                    None => &mut page.blocks,
                    Some(MarkPlace::Header) => &mut page.header.blocks,
                    Some(MarkPlace::Footer) => &mut page.footer.blocks,
                    Some(MarkPlace::Backdrop) => continue,
                };
                let f = piece.font.to_ascii_lowercase();
                blocks.push(kition_pdf_export::Piece {
                    text: piece.text,
                    turn: piece.turn,
                    rect: piece.rect,
                    baseline: piece.baseline,
                    goes_on: piece.goes_on,
                    size: piece.size,
                    bold: f.contains("bold") || f.contains("black") || f.contains("heavy"),
                    italic: f.contains("italic") || f.contains("oblique"),
                    font: piece.font,
                    color: piece.color,
                    stream: piece.stream,
                });
            }
            for image in images {
                let Some(Some((ext, bytes))) = files.get(&image.object) else {
                    unread.push(i);
                    continue 'pages;
                };
                let placed = match image.mark {
                    Some(MarkPlace::Header) => &mut page.header.images,
                    Some(MarkPlace::Footer) => &mut page.footer.images,
                    _ => &mut page.images,
                };
                placed.push(kition_pdf_export::Image {
                    ext: if *ext == "jpg" { "jpg" } else { "png" },
                    bytes: bytes.clone(),
                    rect: as_it_is(&image),
                });
            }
            out.push(page);
        }
        if unread.is_empty() {
            return Ok((out, warnings));
        }
        unread.sort_unstable();
        let named: Vec<String> = unread.iter().map(|i| (i + 1).to_string()).collect();
        Err(format!(
            "what page {} shows can't be read whole, so the file would lack it; export the other pages, or pictures of these",
            named.join(", ")
        ))
    }

    /// The document as a Word, HTML or RTF file ([`Self::export_pages`]).
    pub fn export_office(&self, format: OfficeFormat) -> Result<Vec<u8>, String> {
        self.exported(format, None).map(|file| file.bytes)
    }

    /// The pages `pages` (0-based, in that order) as a Word, HTML or RTF file.
    pub fn export_office_of(&self, format: OfficeFormat, pages: &[usize]) -> Result<Vec<u8>, String> {
        self.exported(format, Some(pages)).map(|file| file.bytes)
    }

    /// The pages `pages` (0-based, in that order; all without) as a Word, HTML or RTF file, and what to tell with it.
    pub fn exported(&self, format: OfficeFormat, pages: Option<&[usize]>) -> Result<Exported, String> {
        let (pages, warnings) = self.pages_read(pages, format != OfficeFormat::Rtf)?;
        Ok(Exported { bytes: self.office_file(format, pages)?, warnings })
    }

    fn office_file(&self, format: OfficeFormat, pages: Vec<kition_pdf_export::ReadPage>) -> Result<Vec<u8>, String> {
        let title = self.info.title.clone().unwrap_or_else(|| self.name.trim_end_matches(".pdf").to_string());
        Ok(match format {
            OfficeFormat::Docx => kition_pdf_export::docx(&pages, &title)?,
            OfficeFormat::Html => kition_pdf_export::html(&pages, &title).into_bytes(),
            OfficeFormat::Rtf => kition_pdf_export::rtf(&pages).into_bytes(),
        })
    }
}

/// The box of `image` as wide and high as it is drawn, about the middle of where the page shows it: its
/// bytes go to the file as they are, also from a page that is turned.
fn as_it_is(image: &kition_pdf_edit::ShownImage) -> [f64; 4] {
    let [a, b, c, d, ..] = image.matrix;
    let (width, height) = (a.hypot(b), c.hypot(d));
    let (x, y) = ((image.rect[0] + image.rect[2]) / 2.0, (image.rect[1] + image.rect[3]) / 2.0);
    [x - width / 2.0, y - height / 2.0, x + width / 2.0, y + height / 2.0]
}

/// The longest side a drawn picture gets, in pixels: a page scanned at 600 dpi keeps its own.
const DRAWN_SIDE: f64 = 7200.0;

/// The image XObjects `images` of `cos` as PNGs, drawn by the renderer: each on a page of its own
/// as large as the picture, in a file with nothing else. One it can't draw is left out: it leaves
/// its page white, as a white picture does, so such a picture is drawn again over a green page.
fn draw_images(cos: &kition_pdf_cos::Document, images: &[ObjRef], password: Option<&str>) -> Result<Vec<(ObjRef, Vec<u8>)>, String> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    let mut copy = cos.clone();
    let root = copy.root().ok_or("the document has no catalog")?;
    let tree = copy.add(Object::Dict(Dict::new()));
    let mut kids = Vec::new();
    for r in images {
        let size = |key: &[u8]| cos.get(*r).as_dict().and_then(|d| d.int(key)).filter(|side| *side > 0).map(|side| side as f64);
        let (w, h) = (size(b"Width").unwrap_or(1.0), size(b"Height").unwrap_or(1.0));
        let scale = (DRAWN_SIDE / w.max(h)).min(1.0);
        let (w, h) = ((w * scale).round().max(1.0), (h * scale).round().max(1.0));
        let mut xobjects = Dict::new();
        xobjects.set(b"Im".to_vec(), Object::Ref(*r));
        let mut resources = Dict::new();
        resources.set(b"XObject".to_vec(), Object::Dict(xobjects));
        let mut page = Dict::new();
        page.set(b"Type".to_vec(), Object::name("Page"));
        page.set(b"Parent".to_vec(), Object::Ref(tree));
        page.set(b"MediaBox".to_vec(), Object::Array([0.0, 0.0, w, h].map(Object::Real).to_vec()));
        page.set(b"Resources".to_vec(), Object::Dict(resources));
        for under in [String::new(), format!("0 1 0 rg 0 0 {w} {h} re f ")] {
            let content = Stream::flate(Dict::new(), format!("{under}q {w} 0 0 {h} 0 0 cm /Im Do Q").as_bytes());
            let mut page = page.clone();
            page.set(b"Contents".to_vec(), Object::Ref(copy.add(Object::Stream(content))));
            kids.push(Object::Ref(copy.add(Object::Dict(page))));
        }
    }
    let mut pages = Dict::new();
    pages.set(b"Type".to_vec(), Object::name("Pages"));
    pages.set(b"Count".to_vec(), Object::Int(kids.len() as i64));
    pages.set(b"Kids".to_vec(), Object::Array(kids));
    copy.set(tree, Object::Dict(pages));
    let mut catalog = Dict::new();
    catalog.set(b"Type".to_vec(), Object::name("Catalog"));
    catalog.set(b"Pages".to_vec(), Object::Ref(tree));
    copy.set(root, Object::Dict(catalog));
    let opts = SaveOptions { leave_out_unreadable: true, ..SaveOptions::default() };
    let bytes = crate::guard(|| write_full(&copy, &opts))?.map_err(|e| e.to_string())?;
    let config = kition_pdf_render::RenderConfig { password: password.map(Arc::from), ..Default::default() };
    let mut renderer = kition_pdf_render::PageRenderer::new(Arc::new(bytes), config);
    let mut out = Vec::new();
    let mut render = |page: usize| renderer.render(kition_pdf_render::RenderRequest { page, scale: 1.0, ..Default::default() });
    let one_colour = |pixels: &[u8], colour: [u8; 4]| pixels.as_chunks::<4>().0.iter().all(|pixel| *pixel == colour);
    for (n, r) in images.iter().enumerate() {
        let drawn = render(2 * n);
        let shown = !one_colour(&drawn.rgba, [255; 4]) || !one_colour(&render(2 * n + 1).rgba, [0, 255, 0, 255]);
        if drawn.error.is_none() && drawn.warnings.is_empty() && shown {
            out.push((*r, crate::export::encode_png(drawn.width, drawn.height, &drawn.rgba)?));
        }
    }
    Ok(out)
}
