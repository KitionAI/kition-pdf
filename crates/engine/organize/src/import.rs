//! Copying pages between documents: the basis of Combine Files, Insert Pages from File,
//! Extract Pages and Split.
//!
//! A page is deep-copied with everything it references (content streams, resources, fonts,
//! images, annotations), renumbered into the destination. Objects shared between the copied
//! pages (a font used on every page) are copied once. The copy never follows `/Parent` from a
//! page, so the source page tree does not come along. It rewires what points *back* into the
//! document:
//! - an annotation's `/P` points at its new page;
//! - link and GoTo destinations that target a copied page point at the copy. Links to pages that
//!   were not copied are dropped, so they don't dangle;
//! - form-field widgets keep their field hierarchy, and the top-level fields are registered in the
//!   destination `/AcroForm`;
//! - structure-tree links (`/StructParent(s)`) and article beads (`/B`) are removed, because the
//!   source structure tree is not copied;
//! - named destinations are resolved against the source's name tree and become explicit ones;
//! - layers (optional content groups) used by the pages are registered in the destination's
//!   `/OCProperties`, keeping their default on/off state;
//! - a page keeps the label it has in its document, when that or the destination labels its pages
//!   otherwise than 1, 2, 3 ….
//!
//! What the source holds and nothing here can read stops the copy with an error that names it: the
//! new document would be without it, and nobody would know. A reference to nothing stays one.

use std::collections::HashMap;
use std::sync::Arc;

use kition_pdf_cos::{CosError, Dict, Document, ObjRef, Object};

use crate::labels::{self, Label};
use crate::{INHERITABLE, OrganizeError, page_count, pages_root, rebuild, whole_tree};

/// Keys that must not be followed when copying: they point back up or across the source
/// document, and following them would drag in unrelated objects.
const SKIP_ON_PAGE: &[&[u8]] = &[b"Parent", b"B", b"StructParents", b"Thumb", b"PieceInfo"];
const SKIP_ON_ANNOT: &[&[u8]] = &[b"StructParent", b"P"];

struct Copier<'a> {
    src: &'a Document,
    map: HashMap<ObjRef, ObjRef>,
    /// Source page → destination page, for rewriting `/P` and destinations.
    pages: HashMap<ObjRef, ObjRef>,
    /// Destination objects that are annotation dictionaries (fixed up after copying).
    annots: Vec<ObjRef>,
    /// Top-level form fields reached through widgets.
    fields: Vec<ObjRef>,
    /// Optional content groups copied: (source, destination).
    ocgs: Vec<(ObjRef, ObjRef)>,
}

impl Copier<'_> {
    /// Copy an indirect object (once), returning its destination reference.
    fn copy_ref(&mut self, dst: &mut Document, r: ObjRef) -> Result<ObjRef, CosError> {
        if let Some(d) = self.map.get(&r) {
            return Ok(*d);
        }
        // Reserve the number first so cycles (field ↔ widget) terminate.
        let new = dst.add(Object::Null);
        self.map.insert(r, new);
        let obj = self.src.read(r)?;
        if obj.as_dict().is_some_and(|d| d.name(b"Type") == Some(b"OCG")) {
            self.ocgs.push((r, new));
        }
        let copied = self.copy_value(dst, &obj, Some(new))?;
        dst.set(new, copied);
        Ok(new)
    }

    fn copy_value(&mut self, dst: &mut Document, o: &Object, this: Option<ObjRef>) -> Result<Object, CosError> {
        Ok(match o {
            Object::Ref(r) => Object::Ref(self.copy_ref(dst, *r)?),
            Object::Array(a) => Object::Array(a.iter().map(|x| self.copy_value(dst, x, None)).collect::<Result<_, _>>()?),
            Object::Dict(d) => Object::Dict(self.copy_dict(dst, d, this)?),
            Object::Stream(s) => {
                let mut s = s.clone();
                s.dict = self.copy_dict(dst, &s.dict, None)?;
                Object::Stream(s)
            }
            other => other.clone(),
        })
    }

    fn copy_dict(&mut self, dst: &mut Document, d: &Dict, this: Option<ObjRef>) -> Result<Dict, CosError> {
        let is_annot = d.name(b"Type") == Some(b"Annot") || (d.contains(b"Subtype") && d.contains(b"Rect") && !d.contains(b"Type"));
        let is_field = d.contains(b"FT") || (d.contains(b"T") && d.contains(b"Kids"));
        let mut out = Dict::new();
        for (k, v) in d.iter() {
            if is_annot && SKIP_ON_ANNOT.contains(&k.as_slice()) {
                continue;
            }
            // Destinations are rewritten afterwards (they may target pages copied later).
            if is_annot && (k.as_slice() == b"Dest" || k.as_slice() == b"A") {
                out.set(k.clone(), v.clone());
                continue;
            }
            out.set(k.clone(), self.copy_value(dst, v, None)?);
        }
        if let Some(this) = this {
            if is_annot {
                self.annots.push(this);
            }
            // A field (or widget) without a parent is a top-level field.
            if is_field && !d.contains(b"Parent") {
                self.fields.push(this);
            }
        }
        Ok(out)
    }

    /// Map a source destination (explicit array or reference to one) to the destination
    /// document; `None` if it targets a page that was not copied.
    fn map_dest(&self, dest: &Object) -> Result<Option<Object>, CosError> {
        self.map_dest_depth(dest, 0)
    }

    fn map_dest_depth(&self, dest: &Object, depth: u8) -> Result<Option<Object>, CosError> {
        let next = match dest {
            _ if depth > 4 => None,
            Object::Name(n) => named_dest(self.src, n)?,
            Object::String(s) => named_dest(self.src, &s.bytes)?,
            Object::Ref(r) => Some(self.src.read(*r)?.as_ref().clone()),
            Object::Dict(d) => d.get(b"D").cloned(),
            Object::Array(a) => {
                let page = a.first().and_then(Object::as_ref).and_then(|page| self.pages.get(&page));
                return Ok(page.map(|page| Object::Array(std::iter::once(Object::Ref(*page)).chain(a.iter().skip(1).cloned()).collect())));
            }
            _ => None,
        };
        next.map_or(Ok(None), |next| self.map_dest_depth(&next, depth + 1))
    }

    /// Rewrite `/P`, `/Dest` and GoTo actions on copied annotations.
    fn fix_annotations(&self, dst: &mut Document, annot_pages: &HashMap<ObjRef, ObjRef>) -> Result<(), OrganizeError> {
        for &a in &self.annots {
            let src_dict = dst.get(a).as_dict().cloned();
            let Some(d) = src_dict else { continue };
            let mut d = d;
            if let Some(p) = annot_pages.get(&a) {
                d.set(b"P".to_vec(), Object::Ref(*p));
            }
            if let Some(dest) = d.get(b"Dest").cloned() {
                let dest = self.src.read_value(&dest)?;
                match self.map_dest(&dest)? {
                    Some(nd) => d.set(b"Dest".to_vec(), nd),
                    None => {
                        d.remove(b"Dest");
                    }
                }
            }
            if let Some(action) = d.get(b"A").cloned() {
                let action = self.src.read_value(&action)?;
                if let Some(ad) = action.as_dict() {
                    if ad.name(b"S") == Some(b"GoTo") {
                        let target = ad.get(b"D").map(|x| self.src.read_value(x)).transpose()?;
                        let target = target.map(|target| self.map_dest(&target)).transpose()?;
                        match target.flatten() {
                            Some(nd) => {
                                let mut na = Dict::new();
                                na.set(b"S".to_vec(), Object::name("GoTo"));
                                na.set(b"D".to_vec(), nd);
                                d.set(b"A".to_vec(), Object::Dict(na));
                            }
                            None => {
                                d.remove(b"A");
                            }
                        }
                    } else {
                        // Other actions (URI, Launch, JavaScript…) carry no page references.
                        let mut c = Copier {
                            src: self.src,
                            map: self.map.clone(),
                            pages: HashMap::new(),
                            annots: Vec::new(),
                            fields: Vec::new(),
                            ocgs: Vec::new(),
                        };
                        let copied = c.copy_value(dst, &Object::Dict(ad.clone()), None)?;
                        d.set(b"A".to_vec(), copied);
                    }
                }
            }
            dst.set(a, Object::Dict(d));
        }
        Ok(())
    }
}

/// Copy `o` from `src` into `dst`, reusing the copies listed in `map` (source → destination), so
/// an object the copied pages already brought along (an ICC profile) is not stored twice.
pub(crate) fn copy_object(dst: &mut Document, src: &Document, o: &Object, map: HashMap<ObjRef, ObjRef>) -> Result<Object, CosError> {
    let mut c = Copier { src, map, pages: HashMap::new(), annots: Vec::new(), fields: Vec::new(), ocgs: Vec::new() };
    c.copy_value(dst, o, None)
}

/// Copy pages `src_pages` (0-based, in the given order) of `src` into `dst`, inserting them at
/// position `at`. Returns the new page references in order.
///
/// Resources identical to ones already in `dst` (the same fonts, images, colour profiles) are
/// shared rather than stored twice (see `dedupe`).
pub fn import_pages(dst: &mut Document, src: &Document, src_pages: &[usize], at: usize) -> Result<Vec<ObjRef>, OrganizeError> {
    let ours = labels::labels(dst, page_count(dst)?);
    let theirs = labels::of_source(src, page_count(src)?)?;
    let pages = import_unlabelled(dst, src, src_pages, at)?;
    if let Ok(mut ours) = ours
        && !(labels::are_positions(&ours) && labels::are_positions(&theirs))
    {
        let at = at.min(ours.len());
        ours.splice(at..at, chosen(&theirs, src_pages));
        labels::put(dst, &ours)?;
    }
    Ok(pages)
}

/// The labels in `labels`, a document's, of its pages `pages`.
fn chosen(labels: &[Label], pages: &[usize]) -> Vec<Label> {
    pages.iter().map(|page| labels.get(*page).cloned().unwrap_or_else(Label::none)).collect()
}

/// [`import_pages`] that leaves the destination's `/PageLabels` as it is.
pub(crate) fn import_unlabelled(dst: &mut Document, src: &Document, src_pages: &[usize], at: usize) -> Result<Vec<ObjRef>, OrganizeError> {
    let first_new = dst.object_numbers().last().map_or(1, |n| n + 1);
    let pages = import_pages_mapped(dst, src, src_pages, at)?.pages;
    let created: Vec<ObjRef> = dst.object_numbers().into_iter().filter(|n| *n >= first_new).map(|n| ObjRef::new(n, dst.generation(n))).collect();
    crate::dedupe::dedupe_resources(dst, &created, true);
    Ok(pages)
}

/// What `import_pages_mapped` copied.
struct Imported {
    /// The new pages, in order.
    pages: Vec<ObjRef>,
    /// Source page → destination page.
    page_map: HashMap<ObjRef, ObjRef>,
    /// Every source object copied → its copy.
    objects: HashMap<ObjRef, ObjRef>,
}

/// `import_pages`, also returning what was copied from where.
fn import_pages_mapped(dst: &mut Document, src: &Document, src_pages: &[usize], at: usize) -> Result<Imported, OrganizeError> {
    let source = whole_tree(src)?;
    if let Some(bad) = src_pages.iter().find(|i| **i >= source.len()) {
        return Err(OrganizeError::NoSuchPage(*bad));
    }
    let drawn: Vec<ObjRef> = src_pages.iter().map(|&i| source[i].0).collect();
    kition_pdf_cos::check_drawn_objects(src, &drawn)?;
    let mut existing = whole_tree(dst)?;
    let root = pages_root(dst)?;
    let mut copier = Copier { src, map: HashMap::new(), pages: HashMap::new(), annots: Vec::new(), fields: Vec::new(), ocgs: Vec::new() };
    // Allocate every destination page first, so destinations between copied pages resolve.
    let targets: Vec<(ObjRef, ObjRef, Dict)> = src_pages
        .iter()
        .map(|&i| {
            let (page, inherited) = &source[i];
            let new = match copier.pages.get(page) {
                Some(n) => *n, // the same page requested twice gets a second copy below
                None => dst.add(Object::Null),
            };
            copier.pages.insert(*page, new);
            (*page, new, inherited.clone())
        })
        .collect();
    let mut annot_pages = HashMap::new();
    let mut new_pages = Vec::new();
    let mut done: HashMap<ObjRef, ObjRef> = HashMap::new();
    for (page, new, inherited) in targets {
        // A page listed twice: make a second, independent page object sharing resources, and
        // with copies of its own annotations (an annotation belongs to one page: its `/P`, its
        // popup, a widget's place). Destinations still map to the pages copied.
        let repeat = done.contains_key(&page);
        let new = if repeat { dst.add(Object::Null) } else { new };
        let mut own = repeat.then(|| Copier {
            src,
            map: HashMap::new(),
            pages: copier.pages.clone(),
            annots: Vec::new(),
            fields: Vec::new(),
            ocgs: Vec::new(),
        });
        let src_dict = src.read(page)?.as_dict().cloned().unwrap_or_default();
        let mut d = Dict::new();
        for (k, v) in src_dict.iter() {
            if SKIP_ON_PAGE.contains(&k.as_slice()) {
                continue;
            }
            if k.as_slice() == b"Annots" {
                let list = src.read_value(v)?.as_array().cloned().unwrap_or_default();
                let mut out = Vec::new();
                for a in list {
                    // On a repeated page a form field's widget becomes one more widget of the
                    // same field (copied already with the page's first copy): one field, one
                    // value, shown on both pages. Copying the field again would make two fields
                    // of one name, filled in separately.
                    let resolved = src.read_value(&a)?;
                    let field = resolved.as_dict().filter(|d| d.name(b"Subtype") == Some(b"Widget")).and_then(|d| d.reference(b"Parent"));
                    if repeat
                        && let Some(parent) = field
                        && let Some(copied) = copier.map.get(&parent).copied()
                    {
                        let r = dst.add(Object::Null);
                        let c = copier.copy_value(dst, &resolved, Some(r))?;
                        dst.set(r, c);
                        // `/Kids` may be an array object of its own: add to it there, so the
                        // field keeps its other widgets.
                        match dst.get(copied).as_dict().and_then(|f| f.get(b"Kids").cloned()) {
                            Some(Object::Ref(list)) => {
                                let mut kids = dst.get(list).as_array().cloned().unwrap_or_default();
                                kids.push(Object::Ref(r));
                                dst.set(list, Object::Array(kids));
                            }
                            _ => dst.update_dict(copied, |f| {
                                let mut kids = f.get(b"Kids").and_then(|k| k.as_array()).cloned().unwrap_or_default();
                                kids.push(Object::Ref(r));
                                f.set(b"Kids".to_vec(), Object::Array(kids));
                            })?,
                        }
                        annot_pages.insert(r, new);
                        out.push(Object::Ref(r));
                        continue;
                    }
                    // A widget that is its own field (no parent to hang a second widget on) stays
                    // the one object, shown on both pages, so the field stays one.
                    let own_field = resolved.as_dict().is_some_and(|d| d.name(b"Subtype") == Some(b"Widget") && !d.contains(b"Parent"));
                    let annots = if own_field { &mut copier } else { own.as_mut().unwrap_or(&mut copier) };
                    // Direct (inline) annotation dictionaries become indirect objects, so every
                    // copied annotation can be fixed up the same way.
                    let r = match a {
                        Object::Ref(r) => annots.copy_ref(dst, r)?,
                        Object::Dict(_) => {
                            let r = dst.add(Object::Null);
                            let c = annots.copy_value(dst, &a, Some(r))?;
                            dst.set(r, c);
                            r
                        }
                        _ => continue,
                    };
                    annot_pages.insert(r, new);
                    out.push(Object::Ref(r));
                }
                d.set(b"Annots".to_vec(), Object::Array(out));
                continue;
            }
            d.set(k.clone(), copier.copy_value(dst, v, None)?);
        }
        for k in INHERITABLE {
            if !d.contains(k)
                && let Some(v) = inherited.get(k)
            {
                let v = copier.copy_value(dst, v, None)?;
                d.set(k.to_vec(), v);
            }
        }
        d.set(b"Type".to_vec(), Object::name("Page"));
        d.set(b"Parent".to_vec(), Object::Ref(root));
        dst.set(new, Object::Dict(d));
        // The repeat's own annotations are fixed up, its fields and layers registered, with the rest.
        if let Some(own) = own {
            copier.annots.extend(own.annots);
            copier.fields.extend(own.fields);
            copier.ocgs.extend(own.ocgs);
        }
        done.insert(page, new);
        new_pages.push(new);
    }
    copier.fix_annotations(dst, &annot_pages)?;
    register_fields(dst, &copier.fields)?;
    register_layers(dst, src, &copier.ocgs)?;
    let at = at.min(existing.len());
    let inserted: Vec<(ObjRef, Dict)> = new_pages.iter().map(|r| (*r, Dict::new())).collect();
    existing.splice(at..at, inserted);
    rebuild(dst, &existing)?;
    Ok(Imported { pages: new_pages, page_map: copier.pages, objects: copier.map })
}

/// A dictionary's entry `key`, followed if it is a reference.
fn entry(src: &Document, d: Option<&Dict>, key: &[u8]) -> Result<Option<Arc<Object>>, CosError> {
    d.and_then(|d| d.get(key)).map(|v| src.read_value(v)).transpose()
}

/// The source's catalog.
fn catalog(src: &Document) -> Result<Option<Dict>, CosError> {
    Ok(src.root().map(|r| src.read(r)).transpose()?.and_then(|c| c.as_dict().cloned()))
}

/// Look up a named destination in the source (`/Dests` dictionary or `/Names /Dests` tree).
fn named_dest(src: &Document, name: &[u8]) -> Result<Option<Object>, CosError> {
    let catalog = catalog(src)?;
    let dests = entry(src, catalog.as_ref(), b"Dests")?;
    if let Some(v) = entry(src, dests.as_ref().and_then(|d| d.as_dict()), name)? {
        return Ok(Some(v.as_ref().clone()));
    }
    let names = entry(src, catalog.as_ref(), b"Names")?;
    match names.as_ref().and_then(|n| n.as_dict()).and_then(|n| n.get(b"Dests")) {
        Some(tree) => name_tree_lookup(src, tree, name, 0),
        None => Ok(None),
    }
}

fn name_tree_lookup(src: &Document, node: &Object, key: &[u8], depth: u8) -> Result<Option<Object>, CosError> {
    if depth > 32 {
        return Ok(None);
    }
    let node = src.read_value(node)?;
    if let Some(names) = entry(src, node.as_dict(), b"Names")?.and_then(|n| n.as_array().cloned()) {
        for pair in names.chunks(2) {
            if let [k, v] = pair
                && src.read_value(k)?.as_string().is_some_and(|s| s.bytes == key)
            {
                return Ok(Some(src.read_value(v)?.as_ref().clone()));
            }
        }
    }
    for kid in entry(src, node.as_dict(), b"Kids")?.and_then(|k| k.as_array().cloned()).unwrap_or_default() {
        if let Some(found) = name_tree_lookup(src, &kid, key, depth + 1)? {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// All (key, value) pairs of a name tree, in order.
fn name_tree_entries(src: &Document, node: &Object, depth: u8, out: &mut Vec<(Vec<u8>, Object)>) -> Result<(), CosError> {
    if depth > 32 {
        return Ok(());
    }
    let node = src.read_value(node)?;
    if let Some(names) = entry(src, node.as_dict(), b"Names")?.and_then(|n| n.as_array().cloned()) {
        for pair in names.chunks(2) {
            if let [k, v] = pair
                && let Some(k) = src.read_value(k)?.as_string()
            {
                out.push((k.bytes.clone(), v.clone()));
            }
        }
    }
    for kid in entry(src, node.as_dict(), b"Kids")?.and_then(|k| k.as_array().cloned()).unwrap_or_default() {
        name_tree_entries(src, &kid, depth + 1, out)?;
    }
    Ok(())
}

/// Register copied optional content groups in the destination's `/OCProperties`, keeping each
/// layer's default visibility from the source.
fn register_layers(dst: &mut Document, src: &Document, ocgs: &[(ObjRef, ObjRef)]) -> Result<(), OrganizeError> {
    if ocgs.is_empty() {
        return Ok(());
    }
    let properties = entry(src, catalog(src)?.as_ref(), b"OCProperties")?;
    let config = entry(src, properties.as_ref().and_then(|p| p.as_dict()), b"D")?;
    let off = entry(src, config.as_ref().and_then(|d| d.as_dict()), b"OFF")?;
    let src_off: Vec<Object> = off.and_then(|o| o.as_array().cloned()).unwrap_or_default();
    let root = dst.root().ok_or(OrganizeError::NoPageTree)?;
    let catalog = dst.get(root).as_dict().cloned().ok_or(OrganizeError::NoPageTree)?;
    let (props_ref, mut props) = match catalog.get(b"OCProperties") {
        Some(Object::Ref(r)) => (Some(*r), dst.read(*r)?.as_dict().cloned().unwrap_or_default()),
        Some(Object::Dict(d)) => (None, d.clone()),
        _ => (None, Dict::new()),
    };
    let list =
        |d: &Dict, k: &[u8]| -> Result<Vec<Object>, CosError> { Ok(entry(dst, Some(d), k)?.and_then(|v| v.as_array().cloned()).unwrap_or_default()) };
    let mut all = list(&props, b"OCGs")?;
    let mut config = entry(dst, Some(&props), b"D")?.and_then(|d| d.as_dict().cloned()).unwrap_or_default();
    let (mut on, mut off, mut order) = (list(&config, b"ON")?, list(&config, b"OFF")?, list(&config, b"Order")?);
    for (from, to) in ocgs {
        let r = Object::Ref(*to);
        if all.contains(&r) {
            continue;
        }
        all.push(r.clone());
        order.push(r.clone());
        if src_off.contains(&Object::Ref(*from)) { off.push(r) } else { on.push(r) }
    }
    props.set(b"OCGs".to_vec(), Object::Array(all));
    config.set(b"ON".to_vec(), Object::Array(on));
    config.set(b"OFF".to_vec(), Object::Array(off));
    config.set(b"Order".to_vec(), Object::Array(order));
    props.set(b"D".to_vec(), Object::Dict(config));
    match props_ref {
        Some(r) => dst.set(r, Object::Dict(props)),
        None => dst.update_dict(root, |c| c.set(b"OCProperties".to_vec(), Object::Dict(props)))?,
    }
    Ok(())
}

/// Add top-level fields to the destination's `/AcroForm /Fields` (creating the form if needed).
fn register_fields(dst: &mut Document, fields: &[ObjRef]) -> Result<(), OrganizeError> {
    if fields.is_empty() {
        return Ok(());
    }
    let root = dst.root().ok_or(OrganizeError::NoPageTree)?;
    let catalog = dst.get(root).as_dict().cloned().ok_or(OrganizeError::NoPageTree)?;
    let (form_ref, mut form) = match catalog.get(b"AcroForm") {
        Some(Object::Ref(r)) => (Some(*r), dst.read(*r)?.as_dict().cloned().unwrap_or_default()),
        Some(Object::Dict(d)) => (None, d.clone()),
        _ => (None, Dict::new()),
    };
    let mut list = entry(dst, Some(&form), b"Fields")?.and_then(|f| f.as_array().cloned()).unwrap_or_default();
    for f in fields {
        if !list.contains(&Object::Ref(*f)) {
            list.push(Object::Ref(*f));
        }
    }
    form.set(b"Fields".to_vec(), Object::Array(list));
    match form_ref {
        Some(r) => dst.set(r, Object::Dict(form)),
        None => {
            let r = dst.add(form);
            dst.update_dict(root, |c| c.set(b"AcroForm".to_vec(), Object::Ref(r)))?;
        }
    }
    Ok(())
}

/// A new document containing copies of `pages` from `src` (Extract Pages / Split).
/// Document information (title, author…) is carried over, and so is the print standard the
/// source declares (PDF/X: its output intents and identification).
pub fn extract_pages(src: &Document, pages: &[usize]) -> Result<Document, OrganizeError> {
    let mut out = Document::new_empty();
    // One source: nothing to deduplicate.
    let imported = import_pages_mapped(&mut out, src, pages, 0)?;
    let labels = labels::of_source(src, page_count(src)?)?;
    if !labels::are_positions(&labels) {
        labels::put(&mut out, &chosen(&labels, pages))?;
    }
    if let Some(info) = src.trailer().get(b"Info") {
        src.read_value(info)?;
    }
    for key in crate::INFO_KEYS {
        if let Some(v) = crate::info(src, key) {
            crate::set_info(&mut out, key, &v)?;
        }
    }
    // After the title: the XMP packet repeats it.
    crate::pdfx::carry(&mut out, src, &crate::pdfx::PrintStandard::of(src), imported.objects)?;
    // The pages share their source's resource dictionary, so the part would otherwise carry every
    // XObject the source lists — images and all. Keep only what these pages draw.
    crate::prune::prune_unused_xobjects(&mut out)?;
    Ok(out)
}

/// How to split a document.
#[derive(Clone, Debug, PartialEq)]
pub enum SplitBy {
    /// Every `n` pages.
    PageCount(usize),
    /// Before each of these 0-based page indices (e.g. `[3, 7]` → 0–2, 3–6, 7–end).
    Before(Vec<usize>),
}

/// The page ranges (0-based, end-exclusive) a split produces.
pub fn split_ranges(page_count: usize, by: &SplitBy) -> Vec<std::ops::Range<usize>> {
    let mut cuts: Vec<usize> = match by {
        SplitBy::PageCount(n) => (1..).map(|i| i * (*n).max(1)).take_while(|c| *c < page_count).collect(),
        SplitBy::Before(v) => v.iter().copied().filter(|c| *c > 0 && *c < page_count).collect(),
    };
    cuts.sort_unstable();
    cuts.dedup();
    let mut ranges = Vec::new();
    let mut start = 0;
    for c in cuts.into_iter().chain(std::iter::once(page_count)) {
        if c > start {
            ranges.push(start..c);
            start = c;
        }
    }
    ranges
}

/// Split a document into several new documents.
pub fn split(src: &Document, by: &SplitBy) -> Result<Vec<Document>, OrganizeError> {
    let n = crate::page_count(src)?;
    split_ranges(n, by).into_iter().map(|r| extract_pages(src, &r.collect::<Vec<_>>())).collect()
}

/// The labels of a combined document's pages, each as in the document it comes from.
#[derive(Default)]
struct Combined {
    labels: Vec<Label>,
    /// Whether some document labels its pages otherwise than 1, 2, 3 …: if none does, neither
    /// does the result.
    labelled: bool,
}

impl Combined {
    /// Adds those of the pages `pages` of `src`.
    fn add(&mut self, src: &Document, pages: &[usize]) -> Result<(), OrganizeError> {
        let labels = labels::of_source(src, page_count(src)?)?;
        self.labelled |= !labels::are_positions(&labels);
        self.labels.extend(chosen(&labels, pages));
        Ok(())
    }

    fn put(&self, out: &mut Document) -> Result<(), OrganizeError> {
        if self.labelled { labels::put(out, &self.labels) } else { Ok(()) }
    }
}

/// Combine whole documents, in order, into a new document. Each source gets a top-level
/// bookmark (its `title`) pointing to its first page, as Combine Files does.
/// The source's own bookmarks are nested (collapsed) under its entry, and its document-level
/// attachments are carried over. When every source declares the same print standard (PDF/X
/// with the same output intent), so does the result. A page keeps its label.
pub fn combine(sources: &[(&str, &Document)]) -> Result<Document, OrganizeError> {
    let all: Vec<(&str, &Document, Option<&[usize]>)> = sources.iter().map(|(t, d)| (*t, *d, None)).collect();
    combine_selected(&all)
}

/// Combine Files with chosen pages: each source contributes `pages` (0-based, in that order;
/// `None` for all of them). Bookmarks that point at pages left out lose their destination.
pub fn combine_selected(sources: &[(&str, &Document, Option<&[usize]>)]) -> Result<Document, OrganizeError> {
    let mut out = Document::new_empty();
    let mut marks = Vec::new();
    let mut attachments = Vec::new();
    // The first source's print standard, and what its pages brought along; it carries over
    // only when every source declares the same one.
    let mut standard: Option<(crate::pdfx::PrintStandard, &Document, HashMap<ObjRef, ObjRef>)> = None;
    let mut agreed = true;
    let mut labels = Combined::default();
    for (title, src, selected) in sources {
        let n = crate::page_count(src)?;
        let pages: Vec<usize> = match selected {
            Some(p) => {
                if let Some(bad) = p.iter().find(|i| **i >= n) {
                    return Err(OrganizeError::NoSuchPage(*bad));
                }
                p.to_vec()
            }
            None => (0..n).collect(),
        };
        let at = crate::page_count(&out)?;
        let imported = import_pages_mapped(&mut out, src, &pages, at).map_err(|e| of_file(title, e))?;
        labels.add(src, &pages).map_err(|e| of_file(title, e))?;
        if let Some(first) = imported.pages.first() {
            marks.push((title.to_string(), *first, *src, imported.page_map));
        }
        collect_attachments(&mut out, src, &mut attachments).map_err(|e| of_file(title, e.into()))?;
        let declared = crate::pdfx::PrintStandard::of(src);
        match &standard {
            None => standard = Some((declared, *src, imported.objects)),
            Some((first, _, _)) => agreed &= first.same_as(&declared),
        }
    }
    labels.put(&mut out)?;
    if let Some((declared, src, objects)) = standard.filter(|_| agreed) {
        crate::pdfx::carry(&mut out, src, &declared, objects)?;
    }
    // Sources often share fonts, images and profiles (or are the same file): store them once.
    let all: Vec<ObjRef> = out.object_numbers().into_iter().map(|n| ObjRef::new(n, out.generation(n))).collect();
    crate::dedupe::dedupe_resources(&mut out, &all, false);
    add_outline(&mut out, &marks)?;
    set_attachments(&mut out, attachments)?;
    Ok(out)
}

/// One run of pages for [`combine_grouped`]: the file it comes from (`group`: runs with the same
/// group are one file split around, and give the same document), its title, the document, and
/// its pages (0-based, in that order; `None` for all of them).
pub type Run<'a> = (usize, &'a str, &'a Document, Option<&'a [usize]>);

/// Combine Files where a file's pages may be split into several runs with other files' pages
/// between them. Each file (group) is copied once, all its pages together, then the pages are put
/// in the runs' order: its links between its own pages, its form fields and its attachments stay
/// whole, and it gets one top-level bookmark (the title of its first run) at its first page, its
/// own bookmarks nested. Otherwise as [`combine_selected`] (print standard, shared resources).
pub fn combine_grouped(runs: &[Run<'_>]) -> Result<Document, OrganizeError> {
    // Each file's pages, in the order its runs list them, and each run's place in that list.
    struct File<'a> {
        title: &'a str,
        src: &'a Document,
        pages: Vec<usize>,
    }
    let mut files: Vec<(usize, File<'_>)> = Vec::new();
    let mut slices: Vec<(usize, usize, usize)> = Vec::with_capacity(runs.len());
    for (group, title, src, selected) in runs {
        let at = match files.iter().position(|(g, _)| g == group) {
            Some(at) => at,
            None => {
                files.push((*group, File { title, src, pages: Vec::new() }));
                files.len() - 1
            }
        };
        let Some((_, file)) = files.get_mut(at) else { continue };
        let n = crate::page_count(file.src)?;
        let pages: Vec<usize> = match selected {
            Some(p) => {
                if let Some(bad) = p.iter().find(|i| **i >= n) {
                    return Err(OrganizeError::NoSuchPage(*bad));
                }
                p.to_vec()
            }
            None => (0..n).collect(),
        };
        slices.push((at, file.pages.len(), pages.len()));
        file.pages.extend(pages);
    }
    let mut out = Document::new_empty();
    let mut marks = Vec::new();
    let mut attachments = Vec::new();
    let mut copies: Vec<Vec<ObjRef>> = Vec::with_capacity(files.len());
    let mut standard: Option<(crate::pdfx::PrintStandard, &Document, HashMap<ObjRef, ObjRef>)> = None;
    let mut agreed = true;
    for (_, file) in &files {
        let at = crate::page_count(&out)?;
        let imported = import_pages_mapped(&mut out, file.src, &file.pages, at).map_err(|e| of_file(file.title, e))?;
        copies.push(imported.pages.clone());
        if let Some(first) = imported.pages.first() {
            marks.push((file.title.to_string(), *first, file.src, imported.page_map));
        }
        collect_attachments(&mut out, file.src, &mut attachments).map_err(|e| of_file(file.title, e.into()))?;
        let declared = crate::pdfx::PrintStandard::of(file.src);
        match &standard {
            None => standard = Some((declared, file.src, imported.objects)),
            Some((first, _, _)) => agreed &= first.same_as(&declared),
        }
    }
    // The pages in the runs' order. A file's first run comes before its others, and its pages
    // were copied in run order, so its bookmark (its first copied page) is its first page shown.
    let mut order: Vec<(ObjRef, Dict)> = Vec::new();
    let mut labels = Combined::default();
    for (file, start, len) in slices {
        let within = start..start.saturating_add(len);
        if let Some((_, file)) = files.get(file) {
            labels.add(file.src, file.pages.get(within.clone()).unwrap_or_default()).map_err(|e| of_file(file.title, e))?;
        }
        let run = copies.get(file).and_then(|c| c.get(within)).unwrap_or_default();
        order.extend(run.iter().map(|r| (*r, Dict::new())));
    }
    rebuild(&mut out, &order)?;
    labels.put(&mut out)?;
    if let Some((declared, src, objects)) = standard.filter(|_| agreed) {
        crate::pdfx::carry(&mut out, src, &declared, objects)?;
    }
    let all: Vec<ObjRef> = out.object_numbers().into_iter().map(|n| ObjRef::new(n, out.generation(n))).collect();
    crate::dedupe::dedupe_resources(&mut out, &all, false);
    add_outline(&mut out, &marks)?;
    set_attachments(&mut out, attachments)?;
    Ok(out)
}

/// The error of copying the file `name` of several: which file it is, when something in it could not
/// be read.
fn of_file(name: &str, e: OrganizeError) -> OrganizeError {
    match e {
        OrganizeError::Cos(error) => OrganizeError::Source { name: name.to_string(), error },
        other => other,
    }
}

/// Copy a source's document-level attachments (`/Names /EmbeddedFiles`) into `dst`.
fn collect_attachments(dst: &mut Document, src: &Document, out: &mut Vec<(Vec<u8>, Object)>) -> Result<(), CosError> {
    let names = entry(src, catalog(src)?.as_ref(), b"Names")?;
    let Some(tree) = names.as_ref().and_then(|n| n.as_dict()).and_then(|n| n.get(b"EmbeddedFiles")) else { return Ok(()) };
    let mut entries = Vec::new();
    name_tree_entries(src, tree, 0, &mut entries)?;
    let mut copier = Copier { src, map: HashMap::new(), pages: HashMap::new(), annots: Vec::new(), fields: Vec::new(), ocgs: Vec::new() };
    for (k, v) in entries {
        out.push((k, copier.copy_value(dst, &v, None)?));
    }
    Ok(())
}

/// Write attachments as a flat, sorted `/EmbeddedFiles` name tree; duplicate names get " (2)"…
fn set_attachments(dst: &mut Document, mut entries: Vec<(Vec<u8>, Object)>) -> Result<(), OrganizeError> {
    if entries.is_empty() {
        return Ok(());
    }
    let mut seen = std::collections::HashSet::new();
    for (k, _) in entries.iter_mut() {
        let base = k.clone();
        let mut n = 2;
        while !seen.insert(k.clone()) {
            *k = [base.as_slice(), format!(" ({n})").as_bytes()].concat();
            n += 1;
        }
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut names = Vec::new();
    for (k, v) in entries {
        names.push(Object::String(kition_pdf_cos::PdfString::literal(k)));
        names.push(v);
    }
    let mut tree = Dict::new();
    tree.set(b"Names".to_vec(), Object::Array(names));
    let tree = dst.add(tree);
    let root = dst.root().ok_or(OrganizeError::NoPageTree)?;
    dst.update_dict(root, |c| {
        let mut n = match c.get(b"Names") {
            Some(Object::Dict(d)) => d.clone(),
            _ => Dict::new(),
        };
        n.set(b"EmbeddedFiles".to_vec(), Object::Ref(tree));
        c.set(b"Names".to_vec(), Object::Dict(n));
    })?;
    Ok(())
}

type Mark<'a> = (String, ObjRef, &'a Document, HashMap<ObjRef, ObjRef>);

/// Replace the outline with one bookmark per source (title → its first page), each holding a
/// collapsed copy of that source's own bookmarks with destinations mapped to the copied pages.
fn add_outline(doc: &mut Document, marks: &[Mark<'_>]) -> Result<(), OrganizeError> {
    if marks.is_empty() {
        return Ok(());
    }
    let outlines = doc.add(Object::Null);
    let items: Vec<ObjRef> = marks.iter().map(|_| doc.add(Object::Null)).collect();
    let (Some(&first_item), Some(&last_item)) = (items.first(), items.last()) else { return Ok(()) };
    for (i, ((title, page, src, page_map), r)) in marks.iter().zip(&items).enumerate() {
        let mut d = Dict::new();
        d.set(b"Title".to_vec(), Object::String(kition_pdf_cos::PdfString::text(title)));
        d.set(b"Parent".to_vec(), Object::Ref(outlines));
        d.set(b"Dest".to_vec(), Object::Array(vec![Object::Ref(*page), Object::name("Fit")]));
        if i > 0 {
            d.set(b"Prev".to_vec(), Object::Ref(items[i - 1]));
        }
        if let Some(next) = items.get(i + 1) {
            d.set(b"Next".to_vec(), Object::Ref(*next));
        }
        let read = |e: CosError| of_file(title, e.into());
        let bookmarks = entry(src, catalog(src).map_err(read)?.as_ref(), b"Outlines").map_err(read)?;
        let first = bookmarks.and_then(|o| o.as_dict().and_then(|d| d.reference(b"First")));
        let mapper = Copier { src, map: HashMap::new(), pages: page_map.clone(), annots: Vec::new(), fields: Vec::new(), ocgs: Vec::new() };
        let mut budget = 10_000usize;
        if let Some((f, l, n)) = copy_outline_level(doc, &mapper, first, *r, 0, &mut budget).map_err(read)? {
            d.set(b"First".to_vec(), Object::Ref(f));
            d.set(b"Last".to_vec(), Object::Ref(l));
            d.set(b"Count".to_vec(), Object::Int(-(n as i64))); // collapsed
        }
        doc.set(*r, Object::Dict(d));
    }
    let mut o = Dict::new();
    o.set(b"Type".to_vec(), Object::name("Outlines"));
    o.set(b"First".to_vec(), Object::Ref(first_item));
    o.set(b"Last".to_vec(), Object::Ref(last_item));
    o.set(b"Count".to_vec(), Object::Int(items.len() as i64));
    doc.set(outlines, Object::Dict(o));
    let root = doc.root().ok_or(OrganizeError::NoPageTree)?;
    doc.update_dict(root, |c| {
        c.set(b"Outlines".to_vec(), Object::Ref(outlines));
        c.set(b"PageMode".to_vec(), Object::name("UseOutlines"));
    })?;
    Ok(())
}

/// Copy one level of a source outline (siblings from `first`) under `parent`, recursing into
/// children. Returns (first, last, visible count). Cycle- and size-safe.
fn copy_outline_level(
    dst: &mut Document,
    m: &Copier<'_>,
    first: Option<ObjRef>,
    parent: ObjRef,
    depth: u8,
    budget: &mut usize,
) -> Result<Option<(ObjRef, ObjRef, usize)>, CosError> {
    if depth > 32 {
        return Ok(None);
    }
    let mut seen = std::collections::HashSet::new();
    let mut made: Vec<ObjRef> = Vec::new();
    let mut total = 0;
    let mut cur = first;
    while let Some(r) = cur {
        if !seen.insert(r) || *budget == 0 {
            break;
        }
        *budget -= 1;
        let Some(item) = m.src.read(r)?.as_dict().cloned() else { break };
        cur = item.reference(b"Next");
        let new = dst.add(Object::Null);
        let mut d = Dict::new();
        for k in [&b"Title"[..], b"C", b"F"] {
            if let Some(v) = entry(m.src, Some(&item), k)? {
                d.set(k.to_vec(), v.as_ref().clone());
            }
        }
        let target = match item.get(b"Dest") {
            Some(dest) => Some(dest.clone()),
            None => entry(m.src, Some(&item), b"A")?
                .and_then(|a| a.as_dict().filter(|a| a.name(b"S") == Some(b"GoTo")).and_then(|a| a.get(b"D").cloned())),
        };
        if let Some(dest) = target.map(|t| m.map_dest(&t)).transpose()?.flatten() {
            d.set(b"Dest".to_vec(), dest);
        }
        d.set(b"Parent".to_vec(), Object::Ref(parent));
        if let Some(prev) = made.last() {
            d.set(b"Prev".to_vec(), Object::Ref(*prev));
            dst.update_dict(*prev, |p| p.set(b"Next".to_vec(), Object::Ref(new)))?;
        }
        if let Some((f, l, n)) = copy_outline_level(dst, m, item.reference(b"First"), new, depth + 1, budget)? {
            d.set(b"First".to_vec(), Object::Ref(f));
            d.set(b"Last".to_vec(), Object::Ref(l));
            // Keep the source's open/closed state.
            let open = item.int(b"Count").is_some_and(|c| c > 0);
            d.set(b"Count".to_vec(), Object::Int(if open { n as i64 } else { -(n as i64) }));
        }
        dst.set(new, Object::Dict(d));
        made.push(new);
        total += 1;
    }
    Ok(made.first().zip(made.last()).map(|(first, last)| (*first, *last, total)))
}

/// Page `page` of `src` as a form XObject in `dst` (its content and resources, no annotations),
/// for backgrounds and watermarks taken from a PDF. The form's `/BBox` is the page's crop box
/// and its `/Matrix` undoes the page rotation, so it draws upright as displayed. Content that is
/// damaged is there as far as it can be read ([`Document::data_of`]). Returns the form and its
/// displayed size in points.
pub fn page_as_form(dst: &mut Document, src: &Document, page: usize) -> Result<(ObjRef, (f64, f64)), OrganizeError> {
    use kition_pdf_cos::Stream;
    let all = whole_tree(src)?;
    // The tree gives the inheritable attributes (resources, boxes, rotation); the content is
    // the page's own.
    let (pr, d) = all.get(page).cloned().ok_or(OrganizeError::NoSuchPage(page))?;
    let own = src.read(pr)?.as_dict().cloned().unwrap_or_default();
    let rect = |k: &[u8]| -> Option<[f64; 4]> {
        let a = src.resolve(d.get(k)?);
        let v: Vec<f64> = a.as_array()?.iter().filter_map(|x| src.resolve(x).as_f64()).collect();
        (v.len() == 4).then(|| [v[0].min(v[2]), v[1].min(v[3]), v[0].max(v[2]), v[1].max(v[3])])
    };
    let bbox = rect(b"CropBox").or_else(|| rect(b"MediaBox")).unwrap_or([0.0, 0.0, 612.0, 792.0]);
    let (w, h) = (bbox[2] - bbox[0], bbox[3] - bbox[1]);
    let rotate = d.get(b"Rotate").and_then(|r| src.resolve(r).as_int()).unwrap_or(0).rem_euclid(360);
    // Content: the page's streams, decoded and joined.
    let mut content = Vec::new();
    if let Some(c) = own.get(b"Contents") {
        let list = match &*src.read_value(c)? {
            Object::Array(a) => a.clone(),
            _ => vec![c.clone()],
        };
        for o in list {
            if let Object::Stream(s) = &*src.read_value(&o)? {
                src.check_whole(s)?;
                content.extend(src.data_of(s).0);
                content.push(b'\n');
            }
        }
    }
    let mut copier = Copier { src, map: HashMap::new(), pages: HashMap::new(), annots: Vec::new(), fields: Vec::new(), ocgs: Vec::new() };
    let resources = d.get(b"Resources").map(|r| copier.copy_value(dst, r, None)).transpose()?.unwrap_or(Object::Dict(Dict::new()));
    register_layers(dst, src, &copier.ocgs)?;
    let mut fd = Dict::new();
    fd.set(b"Type".to_vec(), Object::name("XObject"));
    fd.set(b"Subtype".to_vec(), Object::name("Form"));
    fd.set(b"BBox".to_vec(), Object::Array(bbox.iter().map(|v| Object::Real(*v)).collect()));
    // Map the crop box to (0, 0)–(w, h) as displayed (turning a rotated page upright).
    let m: [f64; 6] = match rotate {
        90 => [0.0, -1.0, 1.0, 0.0, -bbox[1], bbox[2]],
        180 => [-1.0, 0.0, 0.0, -1.0, bbox[2], bbox[3]],
        270 => [0.0, 1.0, -1.0, 0.0, bbox[3], -bbox[0]],
        _ => [1.0, 0.0, 0.0, 1.0, -bbox[0], -bbox[1]],
    };
    fd.set(b"Matrix".to_vec(), Object::Array(m.iter().map(|v| Object::Real(*v)).collect()));
    fd.set(b"Resources".to_vec(), resources);
    let r = dst.add(Object::Stream(Stream::flate(fd, &content)));
    let size = if rotate == 90 || rotate == 270 { (h, w) } else { (w, h) };
    Ok((r, size))
}
