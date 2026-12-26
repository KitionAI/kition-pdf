//! Redaction. Layer L4.
//!
//! Content is marked for redaction with Redact annotations (§12.5.6.23); `kition-pdf-annot`
//! creates them. [`apply`] then removes everything under the marks, for good:
//! - text glyphs (the rest of each line keeps its position), inline images, and paths that the
//!   marks cover; images and vectors partly under a mark lose the covered part;
//! - content inside form XObjects (rewritten as new objects, so pages sharing them keep theirs);
//! - what stands in for removed content: replacement text of marked content and of tags;
//! - comments, links and form fields whose rectangle overlaps a mark, with replies and pop-ups;
//! - an XFA form's XML when a mark lies on the form: it repeats the form and its values, and what of
//!   it stands for one place can't be told (the pages and the other fields stay);
//! - the marks themselves, replaced by boxes in their fill colour (with their overlay text)
//!   drawn into the page.
//!
//! What was removed is then taken out of the file wherever it is still named ([`leftovers`]), and
//! a verification pass re-reads every redacted page; if any glyph, inline image or outline is
//! still under a region the whole operation fails (callers keep the previous document:
//! fail-closed).

#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use kition_pdf_cos::{Dict, Document, ObjRef, Object, Stream};
use kition_pdf_fonts::{HostFont, Outlined};

pub mod codes;
mod cut;
mod image;
mod interp;
mod leftovers;
pub mod patterns;
pub mod sanitize;
mod tags;
#[cfg(test)]
mod tests;

use interp::{Mode, Scope, process};

pub type Rgb = [f64; 3];

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum RedactError {
    #[error("there are no redaction marks to apply")]
    NothingToApply,
    #[error("page {0} has content that can't be read, so it can't be redacted safely")]
    Unreadable(usize),
    #[error("redaction could not be verified: {0} item(s) were still found under the marks, so nothing was changed")]
    Residue(usize),
    #[error(
        "page {page} has text in the font \"{font}\" on the line of a mark, and the file does not say how wide its characters are, so which of them the mark covers can't be told and nothing was changed; mark the page's other parts only (redaction.clear takes away the marks there are)"
    )]
    Unmeasured { page: usize, font: String },
    #[error(
        "this is an XFA form whose layout could not be worked out, so what a mark on one of its fields covers can't be taken out of the form's own data and nothing was changed; marks that lie on no field can be applied"
    )]
    UnreadXfa,
    #[error("no font here can draw \"{0}\" (U+{code:04X}) of a redaction mark's overlay text, so nothing was changed; use other overlay text (redaction.clear takes away the marks there are)", code = u32::from(*.0))]
    Overlay(char),
    #[error(transparent)]
    Edit(#[from] kition_pdf_edit::EditError),
    #[error(transparent)]
    Form(#[from] kition_pdf_forms::FormError),
    #[error(transparent)]
    Cos(#[from] kition_pdf_cos::CosError),
}

/// A redaction mark on a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    /// 0-based page index.
    pub page: usize,
    pub obj: ObjRef,
    /// The marked areas in user space (one per quadrilateral).
    pub rects: Vec<[f64; 4]>,
    /// The box colour once applied (`/IC`; none = no box).
    pub fill: Option<Rgb>,
    pub overlay: String,
    /// How the overlay text is drawn (`/DA`, `/Q`, `/Repeat`).
    pub look: kition_pdf_annot::OverlayLook,
}

/// The overlay look of a Redact annotation: font, size and colour from `/DA`, alignment from
/// `/Q`, repetition from `/Repeat`.
fn overlay_look(doc: &Document, d: &Dict) -> kition_pdf_annot::OverlayLook {
    let mut look = kition_pdf_annot::OverlayLook::default();
    if let Some(da) = d.get(b"DA").and_then(|o| doc.resolve(o).as_string().map(|s| String::from_utf8_lossy(&s.bytes).into_owned())) {
        let t: Vec<&str> = da.split_whitespace().collect();
        for (i, w) in t.iter().enumerate() {
            match *w {
                "rg" if i >= 3 => {
                    if let (Ok(r), Ok(g), Ok(b)) = (t[i - 3].parse::<f64>(), t[i - 2].parse::<f64>(), t[i - 1].parse::<f64>()) {
                        look.color = [r, g, b];
                    }
                }
                "g" if i >= 1 => {
                    if let Ok(g) = t[i - 1].parse::<f64>() {
                        look.color = [g; 3];
                    }
                }
                "Tf" if i >= 2 => {
                    look.font = kition_pdf_annot::OverlayFont::from_resource(t[i - 2].trim_start_matches('/'));
                    look.size = t[i - 1].parse::<f64>().unwrap_or(0.0).max(0.0);
                }
                _ => {}
            }
        }
    }
    look.align = d.int(b"Q").unwrap_or(1).clamp(0, 2) as u8;
    look.repeat = matches!(d.get(b"Repeat"), Some(Object::Bool(true)));
    look
}

/// What [`apply`] removed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub marks: usize,
    pub pages: usize,
    pub glyphs: usize,
    pub images_removed: usize,
    pub images_cleared: usize,
    pub paths_removed: usize,
    pub paths_clipped: usize,
    pub forms_rewritten: usize,
    pub forms_removed: usize,
    pub annotations: usize,
    pub fields: usize,
    /// Structure elements that lost alternate/actual text or emptied marked content.
    pub tags: usize,
    /// The document was an XFA form too and a mark lay on the form: its XML is gone.
    pub xfa: bool,
}

impl Report {
    /// How many things of pages' content went, or lost a part.
    fn content(&self) -> usize {
        self.glyphs + self.images_removed + self.images_cleared + self.paths_removed + self.paths_clipped + self.forms_rewritten + self.forms_removed
    }
}

fn rect_of(doc: &Document, o: Option<&Object>) -> Option<[f64; 4]> {
    let v: Vec<f64> = doc.resolve(o?).as_array()?.iter().filter_map(|x| doc.resolve(x).as_f64()).collect();
    (v.len() == 4 && v.iter().all(|x| x.is_finite())).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
}

fn color(doc: &Document, d: &Dict, key: &[u8]) -> Option<Rgb> {
    let v: Vec<f64> = doc.resolve(d.get(key)?).as_array()?.iter().filter_map(Object::as_f64).collect();
    match v.len() {
        1 => Some([v[0]; 3]),
        3 => Some([v[0], v[1], v[2]]),
        4 => Some([(1.0 - v[0]) * (1.0 - v[3]), (1.0 - v[1]) * (1.0 - v[3]), (1.0 - v[2]) * (1.0 - v[3])]),
        _ => None,
    }
}

pub(crate) fn annots_of(doc: &Document, page: &Dict) -> Vec<Object> {
    page.get(b"Annots").map(|a| doc.resolve(a)).and_then(|a| a.as_array().cloned()).unwrap_or_default()
}

/// Every redaction mark in the document, page by page.
pub fn marks(doc: &Document) -> Vec<Mark> {
    let mut out = Vec::new();
    for (pi, p) in kition_pdf_model::pages(doc).iter().enumerate() {
        for a in annots_of(doc, &p.dict) {
            let Some(r) = a.as_ref() else { continue };
            let obj = doc.get(r);
            let Some(d) = obj.as_dict() else { continue };
            if d.name(b"Subtype") != Some(b"Redact") {
                continue;
            }
            let quads: Vec<f64> = d
                .get(b"QuadPoints")
                .and_then(|q| doc.resolve(q).as_array().map(|a| a.iter().filter_map(Object::as_f64).collect()))
                .unwrap_or_default();
            let mut rects: Vec<[f64; 4]> = quads
                .as_chunks::<8>()
                .0
                .iter()
                .map(|q| {
                    let xs = [q[0], q[2], q[4], q[6]];
                    let ys = [q[1], q[3], q[5], q[7]];
                    [
                        xs.iter().copied().fold(f64::MAX, f64::min),
                        ys.iter().copied().fold(f64::MAX, f64::min),
                        xs.iter().copied().fold(f64::MIN, f64::max),
                        ys.iter().copied().fold(f64::MIN, f64::max),
                    ]
                })
                .filter(|r| r.iter().all(|v| v.is_finite()))
                .collect();
            if rects.is_empty()
                && let Some(r) = rect_of(doc, d.get(b"Rect"))
            {
                rects.push(r);
            }
            if rects.is_empty() {
                continue;
            }
            let overlay = d.get(b"OverlayText").and_then(|t| doc.resolve(t).as_string().map(|s| s.to_text())).unwrap_or_default();
            out.push(Mark { page: pi, obj: r, rects, fill: color(doc, d, b"IC"), overlay, look: overlay_look(doc, d) });
        }
    }
    out
}

/// A page's content streams: (the references or inline objects as listed, their decoded data). What
/// cannot be read whole is an error: another program may show what is in it.
pub(crate) fn page_streams(doc: &Document, page: &Dict, index: usize) -> Result<(Vec<Object>, Vec<Vec<u8>>), RedactError> {
    let unreadable = |_: kition_pdf_cos::CosError| RedactError::Unreadable(index + 1);
    let list: Vec<Object> = match page.get(b"Contents") {
        None => Vec::new(),
        Some(c) => match &*doc.read_value(c).map_err(unreadable)? {
            Object::Array(a) => a.clone(),
            _ => vec![c.clone()],
        },
    };
    let mut data = Vec::new();
    for o in &list {
        match &*doc.read_value(o).map_err(unreadable)? {
            Object::Stream(s) => data.push(doc.check_whole(s).and_then(|()| s.decoded()).map_err(unreadable)?),
            Object::Null => data.push(Vec::new()),
            _ => return Err(RedactError::Unreadable(index + 1)),
        }
    }
    Ok((list, data))
}

/// What the overlay `texts` need beside the standard fonts. Refuses text that nothing here can draw:
/// written anyway, each such character would be a `?` on the page for good.
pub fn plan_overlays(texts: &[&str]) -> Result<Outlined, RedactError> {
    let outlined = Outlined::plan(texts, "PCHelv");
    outlined.undrawn(texts).map_or(Ok(outlined), |c| Err(RedactError::Overlay(c)))
}

/// The boxes and overlay text drawn for the applied marks; `outlined` draws what the standard fonts
/// can't.
fn overlay_content(marks: &[&Mark], outlined: &Outlined) -> Vec<u8> {
    let n = |v: f64| {
        let s = format!("{:.3}", v);
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    };
    let mut c: Vec<u8> = Vec::new();
    for m in marks {
        let Some(fill) = m.fill else { continue };
        c.extend(format!("q {} {} {} rg\n", n(fill[0]), n(fill[1]), n(fill[2])).bytes());
        for r in &m.rects {
            c.extend(format!("{} {} {} {} re f\n", n(r[0]), n(r[1]), n(r[2] - r[0]), n(r[3] - r[1])).bytes());
        }
        c.extend_from_slice(b"Q\n");
        if m.overlay.is_empty() {
            continue;
        }
        // The overlay text: its font, colour and alignment; auto-sized to fit unless a size is
        // set; repeated to fill the area when asked.
        let look = &m.look;
        let (res, standard_width): (&str, fn(&str, f64) -> f64) = match look.font {
            kition_pdf_annot::OverlayFont::Helvetica => ("PCHelv", kition_pdf_fonts::helvetica_width),
            // Approximations of the standard metrics (no font program is bundled).
            kition_pdf_annot::OverlayFont::Times => ("PCTimes", |s, size| kition_pdf_fonts::helvetica_width(s, size) * 0.9),
            kition_pdf_annot::OverlayFont::Courier => ("PCCour", |s, size| s.chars().count() as f64 * size * 0.6),
        };
        let width = |text: &str, size: f64| outlined.width(text, size, standard_width);
        let [cr, cg, cb] = look.color.map(|v| v.clamp(0.0, 1.0));
        for r in &m.rects {
            let (w, h) = (r[2] - r[0], r[3] - r[1]);
            let mut size = if look.size > 0.0 { look.size } else { (h * 0.7).min(12.0) };
            let tw = width(&m.overlay, size);
            if look.size <= 0.0 && tw > w - 2.0 && tw > 0.0 {
                size *= (w - 2.0).max(0.0) / tw;
            }
            if size < 2.0 {
                continue;
            }
            // One line, or as many repeated lines as fit (each line the text repeated across).
            let lines: Vec<String> = if look.repeat {
                let unit = width(&format!("{} ", m.overlay), size).max(0.01);
                let per_line = ((w - 2.0) / unit).floor().max(1.0) as usize;
                let count = ((h / (size * 1.2)).floor() as usize).max(1);
                vec![vec![m.overlay.as_str(); per_line].join(" "); count]
            } else {
                vec![m.overlay.clone()]
            };
            let block = lines.len() as f64 * size * 1.2;
            let mut y = r[1] + (h + block) / 2.0 - size * 0.95;
            c.extend(
                format!("q {} {} {} {} re W n BT {} {} {} rg /{res} {} Tf ", n(r[0]), n(r[1]), n(w), n(h), n(cr), n(cg), n(cb), n(size)).bytes(),
            );
            for line in &lines {
                let lw = width(line, size);
                let x = match look.align {
                    0 => r[0] + 1.0,
                    2 => r[2] - 1.0 - lw,
                    _ => r[0] + (w - lw) / 2.0,
                };
                if outlined.is_empty() {
                    c.extend(format!("1 0 0 1 {} {} Tm ", n(x), n(y)).bytes());
                    c.extend_from_slice(&kition_pdf_fonts::literal(&kition_pdf_fonts::win_ansi(line)));
                    c.extend_from_slice(b" Tj ");
                } else {
                    outlined.show(&mut c, (x, y), line, size, &HostFont { name: res, encode: &kition_pdf_fonts::win_ansi, measure: &standard_width });
                }
                y -= size * 1.2;
            }
            c.extend_from_slice(b"ET Q\n");
        }
    }
    c
}

/// Apply every redaction mark (or only those on `pages`, 0-based). Irreversible for the saved
/// file; callers keep the previous document for undo.
pub fn apply(doc: &mut Document, pages: Option<&[usize]>) -> Result<Report, RedactError> {
    let all_marks = marks(doc);
    let chosen: Vec<&Mark> = all_marks.iter().filter(|m| pages.is_none_or(|p| p.contains(&m.page))).collect();
    if chosen.is_empty() {
        return Err(RedactError::NothingToApply);
    }
    // What the words over the areas are drawn with: known, or refused, before anything is removed.
    let overlays: Vec<&str> = chosen.iter().filter(|m| m.fill.is_some()).map(|m| m.overlay.as_str()).collect();
    let mut outlined = plan_overlays(&overlays)?;
    let mut report = Report { marks: chosen.len(), ..Report::default() };
    let mut by_page: Vec<usize> = chosen.iter().map(|m| m.page).collect();
    by_page.sort_unstable();
    by_page.dedup();
    report.pages = by_page.len();
    // Fields by object: a document may have several of one name (a page copied with its form).
    let mut doomed_fields: Vec<ObjRef> = Vec::new();
    let widget_owner: Vec<(ObjRef, ObjRef)> =
        kition_pdf_forms::fields(doc).into_iter().flat_map(|f| f.widgets.iter().map(|w| (w.obj, f.obj)).collect::<Vec<_>>()).collect();
    let mut gone = leftovers::Gone::default();
    // A mark lies on the form when it covers a field, or something of a page that was laid out from
    // the form's XML: other programs draw such a page from the XML again.
    let (laid_out, unread) = (kition_pdf_xfa::existing_layout(doc).is_some(), xfa_is_unread(doc));
    let mut on_form = false;

    for &pi in &by_page {
        let page = kition_pdf_model::pages(doc).swap_remove(pi);
        let page_marks: Vec<&Mark> = chosen.iter().copied().filter(|m| m.page == pi).collect();
        let rects: Vec<[f64; 4]> = page_marks.iter().flat_map(|m| m.rects.iter().copied()).collect();

        // 1. Content.
        let (list, data) = page_streams(doc, &page.dict, pi)?;
        let resources = doc.read_dict(&page.dict, b"Resources")?;
        let lists = resources.get(b"Properties").and_then(|p| doc.resolve(p).as_dict().cloned()).unwrap_or_default();
        let (out, mut page_gone) = {
            let mut scope = Scope::new(&rects, Mode::Apply, &mut report);
            let out = process(doc, &mut scope, &data, &resources, kition_pdf_content::Matrix::IDENTITY);
            if let Some(font) = scope.unmeasured {
                return Err(RedactError::Unmeasured { page: pi + 1, font });
            }
            (out, scope.gone)
        };
        on_form |= laid_out && report.content() > 0;
        let (mut changed_ids, mut empty_ids) = Default::default();
        let mut new_list = list.clone();
        let mut changed = false;
        for (i, new) in out.streams.into_iter().enumerate() {
            let Some(bytes) = new else { continue };
            let mut dict = match &*doc.resolve(&list[i]) {
                Object::Stream(s) => s.dict.clone(),
                _ => Dict::new(),
            };
            dict.remove(b"Length");
            // Edit ▸ Add content keeps an added item's source text in `/PCAdded`; once its glyphs
            // are redacted, keeping it would leave the redacted text in the file. The item stays
            // as plain drawn content but is no longer editable.
            dict.remove(b"PCAdded");
            // A new object: the original may be shared with other pages.
            new_list[i] = Object::Ref(doc.add(Object::Stream(Stream::flate(dict, &bytes))));
            changed = true;
        }
        if changed || !out.xobjects.is_empty() {
            let mut res = resources;
            if !out.xobjects.is_empty() {
                let mut xo = doc.read_dict(&res, b"XObject")?;
                for (n, r) in &out.xobjects {
                    xo.set(n.clone(), Object::Ref(*r));
                }
                res.set(b"XObject".to_vec(), Object::Dict(xo));
            }
            doc.update_dict(page.obj, |d| {
                d.set(b"Contents".to_vec(), Object::Array(new_list));
                d.set(b"Resources".to_vec(), Object::Dict(res));
            })?;
            // Tags must not keep what the page no longer shows.
            let after = doc.get(page.obj).as_dict().cloned().unwrap_or_default();
            let (_, new_data) = page_streams(doc, &after, pi)?;
            (changed_ids, empty_ids) = tags::touched(doc, &data.join(&b'\n'), &new_data.join(&b'\n'), &lists);
        }
        // Copies of what the page showed: its small picture, and programs' own data, but the id.
        if leftovers::SOURCE_KEYS.iter().any(|k| page.dict.contains(k)) {
            let id = leftovers::page_id(doc, &page.dict);
            doc.update_dict(page.obj, |d| {
                leftovers::SOURCE_KEYS.iter().for_each(|k| drop(d.remove(k)));
                if let Some(id) = id {
                    d.set(b"PieceInfo".to_vec(), id);
                }
            })?;
        }

        // 2. Annotations: the marks, and whatever lies under them (with their pop-ups).
        let annots = annots_of(doc, &doc.get(page.obj).as_dict().cloned().unwrap_or_default());
        let mut removed: Vec<ObjRef> = Vec::new();
        for a in &annots {
            let Some(r) = a.as_ref() else { continue };
            let obj = doc.get(r);
            let Some(d) = obj.as_dict() else { continue };
            let subtype = d.name(b"Subtype").unwrap_or(b"");
            if subtype == b"Redact" {
                if page_marks.iter().any(|m| m.obj == r) {
                    removed.push(r);
                }
                continue;
            }
            if subtype == b"Popup" {
                continue;
            }
            if rect_of(doc, d.get(b"Rect")).is_some_and(|b| rects.iter().any(|x| kition_pdf_content::overlaps(*x, b, 0.0))) {
                removed.push(r);
                if subtype == b"Widget" {
                    on_form = true;
                    if let Some((_, field)) = widget_owner.iter().find(|(w, _)| *w == r)
                        && !doomed_fields.contains(field)
                    {
                        doomed_fields.push(*field);
                    }
                } else {
                    report.annotations += 1;
                }
            }
        }
        // Replies to removed annotations and their pop-ups go too, wherever they are.
        loop {
            let before = removed.len();
            for r in annots.iter().filter_map(Object::as_ref) {
                let obj = doc.get(r);
                let Some(d) = obj.as_dict().filter(|_| !removed.contains(&r)) else { continue };
                let of_removed = |k: &[u8]| d.reference(k).is_some_and(|p| removed.contains(&p));
                if d.name(b"Subtype") == Some(b"Popup") {
                    if of_removed(b"Parent") {
                        removed.push(r);
                    }
                } else if of_removed(b"IRT") {
                    removed.push(r);
                    report.annotations += 1;
                }
            }
            if removed.len() == before {
                break;
            }
        }
        let kept: Vec<Object> = annots.into_iter().filter(|a| !a.as_ref().is_some_and(|r| removed.contains(&r))).collect();
        removed.iter().for_each(|r| page_gone.annotation(*r));
        doc.update_dict(page.obj, |d| {
            if kept.is_empty() {
                d.remove(b"Annots");
            } else {
                d.set(b"Annots".to_vec(), Object::Array(kept));
            }
        })?;
        report.tags += tags::clean(doc, page.obj, &changed_ids, &empty_ids, &page_gone)?;
        gone.merge(page_gone);
    }

    // 3. Form fields with a widget under a mark (all their widgets go).
    for field in doomed_fields {
        if let Some(f) = kition_pdf_forms::fields(doc).into_iter().find(|f| f.obj == field) {
            kition_pdf_forms::delete_field_at(doc, field)?;
            f.widgets.iter().for_each(|w| gone.annotation(w.obj));
            gone.annotation(field);
            report.fields += 1;
        }
    }
    if on_form {
        report.xfa = drop_xfa(doc)?;
        if report.xfa && unread {
            return Err(RedactError::UnreadXfa);
        }
    }
    gone.take_out(doc);

    // 4. The boxes.
    let fonts = kition_pdf_edit::fonts_for_pages(doc, &by_page, &mut outlined);
    for &pi in &by_page {
        let page_marks: Vec<&Mark> = chosen.iter().copied().filter(|m| m.page == pi).collect();
        let content = overlay_content(&page_marks, &outlined);
        if !content.is_empty() {
            kition_pdf_edit::stamp(doc, pi, "Redaction", content, &fonts)?;
        }
    }

    // 5. Verify: nothing readable may remain under a region.
    let mut residue = 0;
    for &pi in &by_page {
        let page = kition_pdf_model::pages(doc).swap_remove(pi);
        let rects: Vec<[f64; 4]> = chosen.iter().filter(|m| m.page == pi).flat_map(|m| m.rects.iter().copied()).collect();
        let (list, data) = page_streams(doc, &page.dict, pi)?;
        // The overlay stream (last) draws text of its own: the overlay label is allowed.
        let original: Vec<Vec<u8>> = list
            .iter()
            .zip(data)
            .filter(|(o, _)| doc.resolve(o).as_dict().and_then(|d| d.name(b"PCMark")) != Some(b"Redaction"))
            .map(|(_, d)| d)
            .collect();
        let resources = page.dict.get(b"Resources").and_then(|r| doc.resolve(r).as_dict().cloned()).unwrap_or_default();
        let mut scratch = Report::default();
        let mut scope = Scope::new(&rects, Mode::Verify, &mut scratch);
        residue += process(doc, &mut scope, &original, &resources, kition_pdf_content::Matrix::IDENTITY).residue;
    }
    if residue > 0 {
        return Err(RedactError::Residue(residue));
    }
    // The previous revision still holds the removed content: the next save must rewrite.
    doc.require_full_save();
    Ok(report)
}

/// Whether the document is an XFA form whose pages only stand for the form: it is still to be laid
/// out from its XML, or that failed, and nobody saw what the XML holds.
fn xfa_is_unread(doc: &Document) -> bool {
    kition_pdf_xfa::existing_layout(doc).is_none()
        && match kition_pdf_xfa::read_packets(doc) {
            Ok(None) => false,
            Ok(Some(packets)) => packets.needs_rendering || !packets.has_fields,
            Err(_) => true,
        }
}

/// Takes an XFA form's XML out: it holds the form's texts and values a second time, and what of it
/// stands for a removed place can't be told. The pages and their fields stay as they are.
fn drop_xfa(doc: &mut Document) -> Result<bool, RedactError> {
    let Some(root) = doc.root() else { return Ok(false) };
    let Some(entry) = doc.get(root).as_dict().and_then(|c| c.get(b"AcroForm").cloned()) else { return Ok(false) };
    let Some(mut form) = doc.resolve(&entry).as_dict().cloned() else { return Ok(false) };
    if form.remove(b"XFA").is_none() {
        return Ok(false);
    }
    form.remove(kition_pdf_xfa::LAYOUT_KEY);
    form.remove(kition_pdf_xfa::OVERRIDES_KEY);
    match entry.as_ref() {
        Some(r) => doc.set(r, Object::Dict(form)),
        None => doc.update_dict(root, |c| c.set(b"AcroForm".to_vec(), Object::Dict(form)))?,
    }
    doc.update_dict(root, |c| drop(c.remove(b"NeedsRendering")))?;
    Ok(true)
}

/// Remove redaction marks without applying them (`None` = all).
pub fn clear_marks(doc: &mut Document, pages: Option<&[usize]>) -> Result<usize, RedactError> {
    let all = marks(doc);
    let doomed: Vec<ObjRef> = all.iter().filter(|m| pages.is_none_or(|p| p.contains(&m.page))).map(|m| m.obj).collect();
    if doomed.is_empty() {
        return Err(RedactError::NothingToApply);
    }
    for p in kition_pdf_model::pages(doc) {
        let annots = annots_of(doc, &p.dict);
        let kept: Vec<Object> = annots
            .iter()
            .filter(|a| {
                let Some(r) = a.as_ref() else { return true };
                let parent = doc.get(r).as_dict().and_then(|d| d.get(b"Parent")).and_then(Object::as_ref);
                !doomed.contains(&r) && !parent.is_some_and(|p| doomed.contains(&p))
            })
            .cloned()
            .collect();
        if kept.len() != annots.len() {
            doc.update_dict(p.obj, |d| d.set(b"Annots".to_vec(), Object::Array(kept)))?;
        }
    }
    Ok(doomed.len())
}
