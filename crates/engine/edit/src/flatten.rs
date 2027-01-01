//! Flatten (Fill & Sign ▸ flatten, Print production ▸ Flattener, Prepare form ▸
//! Flatten): annotation appearances become ordinary page content and the annotations go away.
//!
//! Each visible annotation's normal appearance (for check boxes and radio buttons, the one its
//! `/AS` selects) is drawn into the page with the matrix of ISO 32000-2 §12.5.5 (Algorithm 8.1:
//! the appearance's bounding box, transformed by its `/Matrix`, mapped onto `/Rect`). Hidden
//! annotations are left alone; links are kept (they have no ink and stay clickable). Flattened
//! comments take their pop-ups and replies with them; flattened widgets are removed from the
//! form's field tree. A comment of which nothing can be drawn (a sound, a movie, a stamp of another
//! program without its appearance, or with one that is empty or cannot be read) stays a comment with
//! its whole thread: removed, it would be gone without a trace.
//!
//! What is merged is all that is left of the text of a field, a text box or a stamp. An appearance
//! that shows `?` for some of it (no font had the character when it was drawn) is drawn again with the
//! fonts there are now, and when one still shows `?` the flattening is refused ([`undrawn`]).

use std::collections::{BTreeSet, HashMap, HashSet};

use kition_pdf_cos::{Dict, Document, ObjRef, Object};
use kition_pdf_forms::{Field, Widget};

use crate::{EditError, check, n, page_list, place_tagged, shown};

const HIDDEN: i64 = 2;
const NO_VIEW: i64 = 32;
const NO_ROTATE: i64 = 16;

fn nums(doc: &Document, o: Option<&Object>) -> Option<Vec<f64>> {
    let o = doc.resolve(o?);
    o.as_array()?.iter().map(|x| doc.resolve(x).as_f64()).collect()
}

/// The appearance stream to draw for an annotation, if it has one.
fn appearance(doc: &Document, d: &Dict) -> Option<ObjRef> {
    let ap = doc.resolve(d.get(b"AP")?);
    let n = ap.as_dict()?.get(b"N")?.clone();
    match &n {
        Object::Ref(r) if matches!(&*doc.get(*r), Object::Stream(_)) => Some(*r),
        _ => {
            let states = doc.resolve(&n);
            let state = d.name(b"AS")?;
            states.as_dict()?.get(state)?.as_ref().filter(|r| matches!(&*doc.get(*r), Object::Stream(_)))
        }
    }
}

/// Algorithm 8.1: the matrix that maps the form's bounding box onto the annotation rectangle.
fn placement(doc: &Document, form: &Dict, rect: [f64; 4]) -> Option<[f64; 6]> {
    let bbox = nums(doc, form.get(b"BBox")).filter(|b| b.len() == 4)?;
    let m = nums(doc, form.get(b"Matrix")).filter(|m| m.len() == 6).unwrap_or_else(|| vec![1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let pts = [(bbox[0], bbox[1]), (bbox[2], bbox[1]), (bbox[0], bbox[3]), (bbox[2], bbox[3])]
        .map(|(x, y)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]));
    let (x0, x1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.0), b.max(p.0)));
    let (y0, y1) = pts.iter().fold((f64::MAX, f64::MIN), |(a, b), p| (a.min(p.1), b.max(p.1)));
    if x1 - x0 < 1e-9 || y1 - y0 < 1e-9 {
        return None; // empty appearance (e.g. replies): nothing to draw
    }
    let (sx, sy) = ((rect[2] - rect[0]) / (x1 - x0), (rect[3] - rect[1]) / (y1 - y0));
    Some([sx, 0.0, 0.0, sy, rect[0] - x0 * sx, rect[1] - y0 * sy])
}

/// The annotations a page lists, with the object of each that is one of its own.
fn annotations_of(doc: &Document, list: &[Object]) -> Vec<(Option<ObjRef>, Dict)> {
    list.iter().map(|entry| (entry.as_ref(), doc.resolve(entry).as_dict().cloned().unwrap_or_default())).collect()
}

pub(crate) fn hidden(doc: &Document, d: &Dict) -> bool {
    d.get(b"F").and_then(|f| doc.resolve(f).as_int()).unwrap_or(0) & (HIDDEN | NO_VIEW) != 0
}

/// An annotation's rectangle, its corners in order.
fn rect_of(doc: &Document, d: &Dict) -> Option<[f64; 4]> {
    let r = nums(doc, d.get(b"Rect")).filter(|r| r.len() == 4)?;
    Some([r[0].min(r[2]), r[1].min(r[3]), r[0].max(r[2]), r[1].max(r[3])])
}

/// Something of the comment `d` shows once its appearance is merged into the page.
fn draws(doc: &Document, d: &Dict, ink: &mut HashMap<ObjRef, bool>) -> bool {
    let Some((form, rect)) = appearance(doc, d).zip(rect_of(doc, d)) else { return false };
    let bbox = doc.get(form).as_dict().and_then(|form| placement(doc, form, rect));
    // The placement written by `n` must still have area after rounding.
    bbox.is_some_and(|m| m.iter().all(|v| v.is_finite()) && n(m[0]) != "0" && n(m[3]) != "0")
        && *ink.entry(form).or_insert_with(|| shown::has_ink(doc, form))
}

/// The first comment of each one's thread, both by their places among `annotations` (a page's list): the
/// one it answers (`/IRT`), or the one that answers in turn. One that answers none `of` them is the first
/// of its own.
fn thread_roots(annotations: &[(Option<ObjRef>, Dict)], of: impl Fn(&Dict) -> bool) -> Vec<usize> {
    let places: HashMap<ObjRef, usize> =
        annotations.iter().enumerate().filter(|(_, (_, d))| of(d)).filter_map(|(k, (r, _))| Some(((*r)?, k))).collect();
    let answers = |k: usize| annotations.get(k).and_then(|(_, d)| places.get(&d.reference(b"IRT")?)).copied();
    let mut roots: Vec<Option<usize>> = vec![None; annotations.len()];
    for start in 0..annotations.len() {
        let mut path = Vec::new();
        let mut at = start;
        let root = loop {
            if let Some(known) = roots.get(at).copied().flatten() {
                break known;
            }
            // A damaged file's comments may answer each other in a ring: one of them stands for it.
            if let Some(ring) = path.iter().position(|k| *k == at) {
                break path.iter().skip(ring).copied().min().unwrap_or(at);
            }
            path.push(at);
            match answers(at) {
                Some(to) => at = to,
                None => break at,
            }
        };
        for k in path {
            if let Some(slot) = roots.get_mut(k) {
                *slot = Some(root);
            }
        }
    }
    roots.into_iter().enumerate().map(|(k, root)| root.unwrap_or(k)).collect()
}

/// The exact placement command emitted when flattening a normal appearance. `turn` is that of
/// [`upright_turn`].
pub fn appearance_placement(doc: &Document, form: &Dict, rect: [f64; 4], turn: i64) -> Option<String> {
    let [sx, _, _, sy, x, y] = placement(doc, form, rect)?;
    // Counterclockwise about the upper-left corner of the rectangle.
    let (left, top) = (rect[0], rect[3]);
    let m = match turn {
        90 => [0.0, sx, -sy, 0.0, left + top - y, top - left + x],
        180 => [-sx, 0.0, 0.0, -sy, 2.0 * left - x, 2.0 * top - y],
        270 => [0.0, -sx, sy, 0.0, left - top + y, top + left - x],
        _ => [sx, 0.0, 0.0, sy, x, y],
    };
    Some(format!("q {} {} {} {} {} {} cm", n(m[0]), n(m[1]), n(m[2]), n(m[3]), n(m[4]), n(m[5])))
}

/// How far the annotation `d` is turned to stay upright on a page shown turned by `rotation`: it has the
/// `NoRotate` flag. The icon of a note or an attached file stays within its rectangle, as it is shown.
pub fn upright_turn(doc: &Document, d: &Dict, rotation: i64) -> i64 {
    let upright = d.get(b"F").and_then(|f| doc.resolve(f).as_int()).unwrap_or(0) & NO_ROTATE != 0;
    if upright && !matches!(d.name(b"Subtype"), Some(b"Text" | b"FileAttachment")) { rotation } else { 0 }
}

#[derive(Clone, Copy)]
enum Which {
    /// Every comment and/or every form field.
    Comments { comments: bool, fields: bool },
    /// Fill & Sign text, marks and signatures only.
    FillSign,
}

fn selected(doc: &Document, d: &Dict, which: Which) -> bool {
    let subtype = d.name(b"Subtype").unwrap_or_default();
    match which {
        Which::Comments { comments, fields } => {
            let widget = subtype == b"Widget";
            !matches!(subtype, b"Link" | b"Popup") && (!widget || fields) && (widget || comments)
        }
        Which::FillSign => !matches!(subtype, b"Link" | b"Popup" | b"Widget") && kition_pdf_annot::is_fill_sign(doc, d),
    }
}

/// An XObject name that is not already on the page, so a later flatten cannot replace `PCFl0`.
fn xobject_name(existing: &Dict, pending: &Dict, n: &mut u32) -> String {
    loop {
        let name = format!("PCFl{n}");
        if *n == u32::MAX {
            return format!("PCFl{}", existing.len().saturating_add(pending.len()));
        }
        *n += 1;
        if !existing.contains(name.as_bytes()) && !pending.contains(name.as_bytes()) {
            return name;
        }
    }
}

/// The form's fields, found by the objects of their widgets.
#[derive(Default)]
struct Fields {
    fields: Vec<Field>,
    /// A widget's field and its place among the field's widgets.
    widgets: HashMap<ObjRef, (usize, usize)>,
}

impl Fields {
    fn of(doc: &Document) -> Self {
        let fields = kition_pdf_forms::fields(doc);
        let places = |(at, field): (usize, &Field)| field.widgets.iter().enumerate().map(move |(k, w)| (w.obj, (at, k))).collect::<Vec<_>>();
        Self { widgets: fields.iter().enumerate().flat_map(places).collect(), fields }
    }

    fn get(&self, widget: ObjRef) -> Option<(&Field, &Widget)> {
        let (at, k) = self.widgets.get(&widget)?;
        let field = self.fields.get(*at)?;
        Some((field, field.widgets.get(*k)?))
    }
}

/// The characters of its text that the annotation `d` shows as `?`: a widget's as its field in
/// `fields` has it, another's as the annotation has it. Judged by what the appearance shows, whoever
/// drew it.
fn undrawn(doc: &Document, r: Option<ObjRef>, d: &Dict, fields: &Fields) -> BTreeSet<char> {
    let text = match r.and_then(|r| fields.get(r)) {
        Some((f, w)) => kition_pdf_forms::appearance::shown_text(doc, f, w),
        None => kition_pdf_annot::appearance::shown_text(d),
    };
    // Every font writes these: nothing of them is lost.
    if text.chars().all(|c| c.is_whitespace() || kition_pdf_fonts::win_ansi_encodable(c)) {
        return BTreeSet::new();
    }
    appearance(doc, d).map(|form| shown::question_marks(&text, &shown::text(doc, form))).unwrap_or_default()
}

/// Flatten comments and/or form fields on `pages`. Returns how many annotations were merged
/// into page content.
///
/// A field whose appearance the file leaves to its viewer (none stored, or `/NeedAppearances`) is
/// drawn from its value first: what the person saw in it becomes the page content.
pub fn flatten(doc: &mut Document, pages: &[usize], comments: bool, fields: bool) -> Result<usize, EditError> {
    if fields {
        kition_pdf_forms::draw_missing(doc).map_err(|e| EditError::Invalid(e.to_string()))?;
    }
    flatten_which(doc, pages, Which::Comments { comments, fields })
}

/// Bake Fill & Sign text, marks and signatures into `pages` and remove those annotations.
/// Other comments, links and form fields stay. Returns how many appearances were drawn.
/// Does not modify the document when nothing matches.
pub fn flatten_fill_sign(doc: &mut Document, pages: &[usize]) -> Result<usize, EditError> {
    flatten_which(doc, pages, Which::FillSign)
}

fn flatten_which(doc: &mut Document, pages: &[usize], which: Which) -> Result<usize, EditError> {
    let all = page_list(doc);
    check(pages, all.len())?;
    let fields = match which {
        Which::Comments { fields: true, .. } => Fields::of(doc),
        _ => Fields::default(),
    };
    // Each page that has the list of another one gets its own: what is merged into one page is still to be seen on the other.
    let shared = kition_pdf_model::shared_annots(doc);
    let mut drawn = 0;
    let mut removed_widgets: HashSet<ObjRef> = HashSet::new();
    for &i in pages {
        let page = all[i].clone();
        let annots_obj = page.dict.get(b"Annots").cloned();
        let Some(list) = annots_obj.as_ref().map(|a| doc.resolve(a)).and_then(|a| a.as_array().cloned()) else { continue };
        let mut content = String::new();
        let mut xobjects = Dict::new();
        let mut name_n = 0u32;
        let existing_xo = page
            .dict
            .get(b"Resources")
            .map(|r| doc.resolve(r))
            .and_then(|r| r.as_dict().cloned())
            .and_then(|r| r.get(b"XObject").map(|x| doc.resolve(x)).and_then(|x| x.as_dict().cloned()))
            .unwrap_or_default();
        let mut gone: HashSet<ObjRef> = HashSet::new();
        let mut gone_inline: HashSet<usize> = HashSet::new();
        // A viewer draws many comments from their dictionary even when the file stores no
        // appearance (notes, FreeText, ink, stamps…). Build the appearance it would show, so
        // flattening keeps a comment that still has ink on screen instead of deleting it.
        for entry in &list {
            let Some(r) = entry.as_ref() else { continue };
            let d = doc.resolve(entry).as_dict().cloned().unwrap_or_default();
            let subtype = d.name(b"Subtype").unwrap_or_default();
            if subtype == b"Widget" || !selected(doc, &d, which) {
                continue;
            }
            if hidden(doc, &d) || appearance(doc, &d).is_some() {
                continue;
            }
            // A subtype this build cannot draw only fails here, and stays below.
            let _ = kition_pdf_annot::set_appearance(doc, r);
        }
        // What goes: a form field, which may show nothing (a check box that is off), and a comment whose
        // thread begins with one that can be drawn. A thread is not parted, whatever is in it.
        let annotations = annotations_of(doc, &list);
        let concerned = |doc: &Document, d: &Dict| selected(doc, d, which) && !hidden(doc, d);
        let widget = |d: &Dict| d.name(b"Subtype") == Some(b"Widget");
        // Fill & Sign takes marks one by one: what they answer is no concern of it.
        let roots = thread_roots(&annotations, |d| match which {
            Which::Comments { .. } => selected(doc, d, which) && !widget(d),
            Which::FillSign => concerned(doc, d),
        });
        let mut ink = HashMap::new();
        let merging = |doc: &Document, annotations: &[(Option<ObjRef>, Dict)], ink: &mut HashMap<ObjRef, bool>| {
            let mut drawn_at = |k: usize| annotations.get(k).is_some_and(|(_, d)| concerned(doc, d) && draws(doc, d, ink));
            annotations.iter().zip(&roots).map(|((_, d), root)| concerned(doc, d) && (widget(d) || drawn_at(*root))).collect::<Vec<_>>()
        };
        let mut goes = merging(doc, &annotations, &mut ink);
        let mut redrawn = false;
        for (entry, _) in list.iter().zip(&goes).filter(|(_, goes)| **goes) {
            let d = doc.resolve(entry).as_dict().cloned().unwrap_or_default();
            let r = entry.as_ref();
            let mut lost = undrawn(doc, r, &d, &fields);
            if lost.is_empty() {
                continue;
            }
            // A font may have come since it was drawn. What can't be drawn again shows as it did.
            if let Some(r) = r {
                redrawn = true;
                match fields.get(r) {
                    Some((f, w)) => kition_pdf_forms::redraw_widget(doc, f, w).map_err(|e| EditError::Invalid(e.to_string()))?,
                    None => {
                        let _ = kition_pdf_annot::set_appearance(doc, r);
                    }
                }
                let d = doc.resolve(entry).as_dict().cloned().unwrap_or_default();
                lost = undrawn(doc, Some(r), &d, &fields);
            }
            if !lost.is_empty() {
                return Err(EditError::Undrawn { page: i + 1, characters: kition_pdf_fonts::undrawn::name(&lost) });
            }
        }
        // What is about to go into the page may have changed since the first rendering.
        if redrawn {
            ink.clear();
            goes = merging(doc, &annotations_of(doc, &list), &mut ink);
        }
        for (k, entry) in list.iter().enumerate().filter(|(k, _)| goes.get(*k) == Some(&true)) {
            let obj = doc.resolve(entry);
            let Some(d) = obj.as_dict() else { continue };
            let widget = widget(d);
            if let Some((ap, rect)) = appearance(doc, d).zip(rect_of(doc, d)).filter(|_| widget || draws(doc, d, &mut ink)) {
                let form = doc.get(ap).as_dict().cloned().unwrap_or_default();
                let turn = upright_turn(doc, d, page.rotation(doc));
                if let Some(placement) = appearance_placement(doc, &form, rect, turn) {
                    let name = xobject_name(&existing_xo, &xobjects, &mut name_n);
                    content.push_str(&format!("{placement} /{name} Do Q\n"));
                    xobjects.set(name.into_bytes(), Object::Ref(ap));
                    drawn += 1;
                }
            }
            match entry.as_ref() {
                Some(r) => {
                    gone.insert(r);
                    if widget {
                        removed_widgets.insert(r);
                    }
                }
                None => {
                    gone_inline.insert(k);
                }
            }
        }
        if gone.is_empty() && gone_inline.is_empty() {
            continue;
        }
        // Pop-ups and replies of what was flattened go too, and the replies to those replies, which may
        // stand before them.
        loop {
            let before = gone.len();
            for entry in &list {
                let Some(r) = entry.as_ref() else { continue };
                let obj = doc.get(r);
                let Some(d) = obj.as_dict() else { continue };
                let points_at = |k: &[u8]| d.reference(k).is_some_and(|t| gone.contains(&t));
                if points_at(b"Parent") && d.name(b"Subtype") == Some(b"Popup") || points_at(b"IRT") {
                    gone.insert(r);
                }
            }
            if gone.len() == before {
                break;
            }
        }
        let kept: Vec<Object> = list
            .iter()
            .enumerate()
            .filter(|(k, e)| !gone_inline.contains(k) && !e.as_ref().is_some_and(|r| gone.contains(&r)))
            .map(|(_, e)| e.clone())
            .collect();
        if !content.is_empty() {
            // The page's own resources, with the appearances as XObjects.
            let mut res = doc.read_dict(&page.dict, b"Resources")?;
            let mut xo = doc.read_dict(&res, b"XObject")?;
            for (k, v) in xobjects.iter() {
                xo.set(k.clone(), v.clone());
            }
            res.set(b"XObject".to_vec(), Object::Dict(xo));
            doc.update_dict(page.obj, |d| d.set(b"Resources".to_vec(), Object::Dict(res)))?;
            let page = page_list(doc)[i].clone();
            place_tagged(doc, &page, "Flattened", content.into_bytes(), false)?;
        }
        let page_now = page_list(doc)[i].clone();
        match page_now.dict.reference(b"Annots").filter(|r| !shared.contains(r) && doc.get(*r).as_array().is_some()) {
            Some(r) => doc.set(r, Object::Array(kept)),
            None => doc.update_dict(page.obj, |d| {
                if kept.is_empty() {
                    d.remove(b"Annots");
                } else {
                    d.set(b"Annots".to_vec(), Object::Array(kept));
                }
            })?,
        }
    }
    if !removed_widgets.is_empty() {
        prune_fields(doc, &removed_widgets)?;
    }
    Ok(drawn)
}

/// The page of each comment [`flatten`] left because nothing of it can be drawn. Hidden ones, which it
/// leaves alone, and replies, which stay with what they reply to, are not among them.
pub fn unflattened(doc: &Document) -> Vec<usize> {
    let mut left = Vec::new();
    for (i, page) in page_list(doc).iter().enumerate() {
        let list = page.dict.get(b"Annots").map(|a| doc.resolve(a)).and_then(|a| a.as_array().cloned()).unwrap_or_default();
        let comment = |d: &Dict| selected(doc, d, Which::Comments { comments: true, fields: false });
        let annotations = annotations_of(doc, &list);
        let roots = thread_roots(&annotations, comment);
        let first = annotations.iter().zip(roots).enumerate().filter(|(k, (_, root))| k == root).map(|(_, ((_, d), _))| d);
        left.extend(first.filter(|d| comment(d) && !hidden(doc, d)).map(|_| i));
    }
    left
}

/// Remove flattened widgets from the AcroForm field tree, and fields left without widgets.
fn prune_fields(doc: &mut Document, widgets: &HashSet<ObjRef>) -> Result<(), EditError> {
    let Some(root) = doc.root() else { return Ok(()) };
    let Some(af) = doc.get(root).as_dict().and_then(|d| d.get(b"AcroForm").cloned()) else { return Ok(()) };
    let af_ref = af.as_ref();
    let mut af_dict = doc.resolve(&af).as_dict().cloned().unwrap_or_default();
    let fields = af_dict.get(b"Fields").map(|f| doc.resolve(f)).and_then(|f| f.as_array().cloned()).unwrap_or_default();
    // Returns whether the node survives.
    fn keep(doc: &mut Document, r: ObjRef, widgets: &HashSet<ObjRef>, depth: usize) -> bool {
        if widgets.contains(&r) || depth > 64 {
            return depth > 64;
        }
        let Some(d) = doc.get(r).as_dict().cloned() else { return true };
        let Some(kids) = d.get(b"Kids").map(|k| doc.resolve(k)).and_then(|k| k.as_array().cloned()) else { return true };
        let survivors: Vec<Object> = kids.iter().filter(|k| k.as_ref().is_none_or(|kr| keep(doc, kr, widgets, depth + 1))).cloned().collect();
        if survivors.len() != kids.len() {
            let _ = doc.update_dict(r, |d| d.set(b"Kids".to_vec(), Object::Array(survivors.clone())));
        }
        !survivors.is_empty()
    }
    let survivors: Vec<Object> = fields.iter().filter(|f| f.as_ref().is_none_or(|r| keep(doc, r, widgets, 0))).cloned().collect();
    af_dict.set(b"Fields".to_vec(), Object::Array(survivors));
    match af_ref {
        Some(r) => doc.set(r, Object::Dict(af_dict)),
        None => doc.update_dict(root, |d| d.set(b"AcroForm".to_vec(), Object::Dict(af_dict)))?,
    }
    Ok(())
}
