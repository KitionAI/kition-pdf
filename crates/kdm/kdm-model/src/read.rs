//! Reading a `kit.pdf` KDM state back as a COS document: its base (opened once per base and kept,
//! [`Bases`]) with the current epoch's overlay entries applied, references to added objects
//! that are gone dropped from the page tree ([`crate::dangling`]), and the pages' `/Annots`
//! repaired after concurrent additions ([`crate::lists`]).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use kition_kit::kdm::asset::AssetRef;
use kition_kit::kdm::{KdmError, KdmState};
use kition_kit::session::BlobSource;
use kition_pdf_cos::{Document, ObjRef, Object};
use serde_json::Value;

use crate::codec::Decoder;
use crate::ids::{Ids, base_number};
use crate::write::SAVE_KEYS;
use crate::{KdmResult, TRAILER, kdm_err, root_id};

/// How many opened bases a view keeps (the current one, and those an undo or a peer's rebase
/// may bring back).
const KEPT_BASES: usize = 4;

/// Bases opened afresh, by blob hash, most recent last. A base is opened (its cross-reference
/// data parsed) once; the view is a clone of it with the overlay applied.
#[derive(Clone, Default)]
pub struct Bases {
    open: VecDeque<(String, Document)>,
}

impl std::fmt::Debug for Bases {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bases").field("open", &self.open.len()).finish()
    }
}

impl Bases {
    pub fn get(&self, hash: &str) -> Option<&Document> {
        self.open.iter().find(|(h, _)| h == hash).map(|(_, doc)| doc)
    }

    /// Keeps `pristine` (a base with no edits) as the base whose blob hash is `hash`.
    pub fn insert(&mut self, hash: String, pristine: Document) {
        self.open.retain(|(h, _)| *h != hash);
        self.open.push_back((hash, pristine));
        while self.open.len() > KEPT_BASES {
            self.open.pop_front();
        }
    }

    /// The base with blob hash `hash`, opened from `blobs` with `password` if not open yet.
    pub fn open(&mut self, hash: &str, blobs: &dyn BlobSource, password: Option<&str>) -> KdmResult<Document> {
        if let Some(doc) = self.get(hash) {
            return Ok(doc.clone());
        }
        let bytes = blobs.get(hash).ok_or_else(|| KdmError::Engine(format!("the base PDF {hash} is missing")))?;
        let doc =
            Document::open_with_password(Arc::new(bytes.to_vec()), password).map_err(|e| kdm_err(format!("the base PDF does not open: {e}")))?;
        self.insert(hash.to_owned(), doc.clone());
        Ok(doc)
    }
}

/// The KDM state's base: its blob (an asset reference, `KitModel` M30), highest object number and
/// epoch.
pub(crate) struct Base {
    pub blob: AssetRef,
    pub max: u32,
    pub epoch: String,
}

pub(crate) fn base_of(kdm_state: &KdmState) -> KdmResult<Base> {
    let root = root_id();
    let blob: AssetRef = serde_json::from_value(kdm_state.get(&root, "base")?).map_err(|e| kdm_err(format!("base: {e}")))?;
    if blob.hash().is_none() {
        return Err(kdm_err(format!("base: {} is not an asset reference", blob.asset)));
    }
    let max = kdm_state.get(&root, "baseMax")?.as_u64().and_then(|n| u32::try_from(n).ok()).unwrap_or(0);
    let epoch = kdm_state.get(&root, "epoch")?.as_str().unwrap_or_default().to_owned();
    Ok(Base { blob, max, epoch })
}

/// The KDM state as a COS document: its base with the current epoch's edits, numbered through
/// `ids` (which keeps the numbers it gave before). Also answers the opened base.
pub fn read_document(
    kdm_state: &KdmState,
    blobs: &dyn BlobSource,
    bases: &mut Bases,
    ids: &mut Ids,
    password: Option<&str>,
) -> KdmResult<(Document, Document)> {
    let base = base_of(kdm_state)?;
    let pristine = bases.open(base.blob.hash().unwrap_or_default(), blobs, password)?;
    ids.enter(&base.epoch, base.max);
    let mut doc = pristine.clone();
    let floor = pristine.next_num();
    let entries: Vec<(String, Value)> = kdm_state
        .map_entries(&root_id(), "overlay")?
        .into_iter()
        .filter(|(_, value)| value.get("epoch").and_then(Value::as_str) == Some(base.epoch.as_str()))
        .collect();
    // Number every added object first, in key order, so references between them resolve.
    let mut added = Vec::new();
    let mut freed = HashSet::new();
    // The highest number any entry references, plus one: a number referenced stays reserved even
    // when no entry holds its object (a peer's reference to an object an undo took back).
    let mut referenced = 0u32;
    for (key, value) in &entries {
        if key == TRAILER {
            continue;
        }
        let num = ids.num_of(key, floor);
        if let Some(num) = num
            && base_number(key).is_none()
            && value.get("object").is_some()
        {
            added.push((num, key.clone(), crate::lists::marks_of(value)));
        }
    }
    for (key, value) in &entries {
        if key == TRAILER {
            let Some(object) = value.get("object") else { continue };
            let mut num = |k: &str| reference(ids.num_of(k, floor), &mut referenced);
            let mut trailer = Decoder { num: &mut num, blobs }.dict(object).map_err(|e| kdm_err(format!("trailer: {e}")))?;
            for save_key in SAVE_KEYS {
                trailer.remove(save_key);
                if let Some(v) = pristine.trailer().get(save_key) {
                    trailer.set(save_key.to_vec(), v.clone());
                }
            }
            *doc.trailer_mut() = trailer;
            continue;
        }
        let Some(target) = ids.num_of(key, floor) else { continue };
        let generation = value.get("gen").and_then(Value::as_u64).and_then(|g| u16::try_from(g).ok()).unwrap_or(0);
        if value.get("freed").and_then(Value::as_bool) == Some(true) {
            doc.set_freed(target, generation);
            freed.insert(target);
            continue;
        }
        let Some(object) = value.get("object") else { continue };
        let mut num = |k: &str| reference(ids.num_of(k, floor), &mut referenced);
        let object = Decoder { num: &mut num, blobs }.object(object).map_err(|e| kdm_err(format!("object {key}: {e}")))?;
        doc.set(ObjRef::new(target, generation), object);
    }
    // Objects that are gone while a peer's write may still list them: added objects this
    // numbering knows with no live entry (an undo took back the addition), and freed ones (a
    // deleted page). The page tree and the pages' `/Annots` stop listing them.
    let live: HashSet<u32> = added.iter().map(|(num, _, _)| *num).collect();
    let mut missing: HashSet<u32> = ids.added().map(|(_, num)| num).filter(|num| !live.contains(num)).collect();
    missing.extend(freed);
    crate::dangling::drop_missing(&mut doc, &missing);
    crate::lists::repair(&mut doc, &added);
    if !entries.is_empty() {
        apply_rotations(kdm_state, &mut doc, ids)?;
    }
    // The binary dictionary and its appearance reflect the individual author's view.
    // Materialize character-wise composition (including personal undo) in the PDF itself. The
    // annotation keeps its modification date (`/M`) as the file writes it.
    let mut bodies = HashMap::new();
    for id in kdm_state.objects_of_type("Annotation") {
        let key = kdm_state.get(&id, "id")?;
        if let Some(key) = key.as_str() {
            bodies.insert(key.to_string(), kdm_state.text(&id, "body")?);
        }
    }
    if !bodies.is_empty() {
        let projection = crate::projection::project_keyed(&doc, &crate::projection::keyer(ids));
        for (page, view) in projection.pages.iter().enumerate() {
            for comment in &view.comments {
                if let Some(body) = bodies.get(&comment.id)
                    && comment.fields.get("body").and_then(Value::as_str).unwrap_or_default() != body
                {
                    let meta = kition_pdf_annot::Meta { date: None, id: String::new(), author_id: None };
                    kition_pdf_annot::set_contents(&mut doc, page, comment.index - 1, body, &meta).map_err(kdm_err)?;
                }
            }
        }
    }
    // The next object takes the number after every number the view holds (an object or a freed
    // entry) or references, never one of the base's: not after the numbers of added objects an
    // undo took back (ISO 32000-1 7.5.5: `/Size` is one greater than the highest object number the
    // file defines). So a view equals the one the same edits make without the undone ones, saves
    // as its bytes (`/Size` and all), and its next edit numbers its objects as there.
    let held = doc.overlay_entries().map(|(num, _, _)| num.saturating_add(1)).max().unwrap_or(0);
    let next = floor.max(ids.base_max().saturating_add(1)).max(held).max(referenced);
    doc.raise_next_num(next);
    ids.retire_from(doc.next_num());
    Ok((doc, pristine))
}

/// A later edit can copy /Rotate when it rewrites a page dictionary. Undo and Redo
/// change the page's rotation field while keeping the rest of that dictionary.
fn apply_rotations(state: &KdmState, doc: &mut Document, ids: &Ids) -> KdmResult<()> {
    let mut edited = HashMap::new();
    let mut seen = HashSet::new();
    let key = crate::projection::keyer(ids);
    for (obj, angle) in kition_pdf_organize::pages_with_rotation(doc).unwrap_or_default() {
        let page = doc.get(obj);
        let Some(dict) = page.as_dict() else { continue };
        let (id, _) = crate::projection::page_id(doc, dict, obj, &key, &mut seen);
        // A rewrite can reuse object numbers. Only change pages edited on this base.
        if doc.is_edited(obj.num) {
            edited.insert(id, (obj, angle));
        }
    }
    if edited.is_empty() {
        return Ok(());
    }
    for page in state.objects_of_type("Page") {
        if let Some(id) = state.get(&page, "id")?.as_str()
            && let Some(&(obj, angle)) = edited.get(id)
            && let Some(rotation @ (0 | 90 | 180 | 270)) = state.get(&page, "rotation")?.as_i64()
            && rotation != angle
        {
            doc.update_dict(obj, |dict| dict.set(b"Rotate".to_vec(), Object::Int(rotation))).map_err(kdm_err)?;
        }
    }
    Ok(())
}

/// `num` (a reference's number), counted into `referenced` (one past the highest seen).
fn reference(num: Option<u32>, referenced: &mut u32) -> Option<u32> {
    if let Some(num) = num {
        *referenced = (*referenced).max(num.saturating_add(1));
    }
    num
}
