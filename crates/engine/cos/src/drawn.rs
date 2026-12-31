//! What a page draws, for a caller that writes the file anew or copies the page: a page whose content
//! or picture was left out is a blank page, and nobody would know why.

use std::collections::HashSet;

use crate::CosError;
use crate::document::{Document, ObjectReader};
use crate::object::{Dict, ObjRef, Object};

/// Page trees and chains of parents deeper than this are damaged.
const MAX_DEPTH: usize = 64;

/// Whether `pages` find what they draw (their content, the pictures and forms they name): an object the
/// file has and its index leaves out is [`CosError::UnreadableObject`]. Such a reference is one to nothing
/// (ISO 32000-2 §7.3.10), and another program that looks for the object itself shows it. One to an object
/// that is nowhere in the file loses nothing.
pub fn check_drawn_objects(doc: &Document, pages: &[ObjRef]) -> Result<(), CosError> {
    let mut check = Check { reader: &mut doc.object_reader(), seen: HashSet::new() };
    pages.iter().try_for_each(|page| check.page(*page))
}

/// [`check_drawn_objects`] of every page of the document `reader` reads.
pub(crate) fn check_all(reader: &mut ObjectReader) -> Result<(), CosError> {
    let Some(root) = reader.document.root() else { return Ok(()) };
    let mut nodes: Vec<(ObjRef, usize)> =
        reader.get(root).as_dict().and_then(|catalog| catalog.reference(b"Pages")).map(|r| (r, 0)).into_iter().collect();
    let mut check = Check { reader, seen: HashSet::new() };
    let mut visited = HashSet::new();
    while let Some((node, depth)) = nodes.pop() {
        if depth > MAX_DEPTH || !visited.insert(node) {
            continue;
        }
        let object = check.reader.get(node);
        let Some(kids) = object.as_dict().and_then(|d| d.get(b"Kids")) else {
            check.page(node)?;
            continue;
        };
        let kids = check.value(kids)?;
        nodes.extend(kids.as_array().into_iter().flatten().filter_map(Object::as_ref).map(|kid| (kid, depth + 1)));
    }
    Ok(())
}

struct Check<'a> {
    reader: &'a mut ObjectReader,
    /// The references looked at: pages share their fonts, pictures and resources.
    seen: HashSet<ObjRef>,
}

impl Check<'_> {
    fn page(&mut self, page: ObjRef) -> Result<(), CosError> {
        let object = self.reader.get(page);
        let Some(dict) = object.as_dict() else { return Ok(()) };
        if let Some(contents) = dict.get(b"Contents") {
            let contents = self.value(contents)?;
            for part in contents.as_array().into_iter().flatten() {
                self.value(part)?;
            }
        }
        let Some(resources) = self.resources(dict.clone()) else { return Ok(()) };
        // Pages that take them from one place have them checked once.
        if resources.as_ref().is_some_and(|r| self.seen.contains(&r)) {
            return Ok(());
        }
        let resources = self.value(&resources)?;
        let Some(xobjects) = resources.as_dict().and_then(|d| d.get(b"XObject")) else { return Ok(()) };
        let xobjects = self.value(xobjects)?;
        for (_, drawn) in xobjects.as_dict().into_iter().flat_map(Dict::iter) {
            self.value(drawn)?;
        }
        Ok(())
    }

    /// The page's `/Resources`, its own or the ones of a node above it.
    fn resources(&mut self, mut node: Dict) -> Option<Object> {
        for _ in 0..MAX_DEPTH {
            if let Some(resources) = node.get(b"Resources") {
                return Some(resources.clone());
            }
            node = self.reader.get(node.reference(b"Parent")?).as_dict()?.clone();
        }
        None
    }

    fn value(&mut self, value: &Object) -> Result<std::sync::Arc<Object>, CosError> {
        let Object::Ref(r) = value else { return Ok(std::sync::Arc::new(value.clone())) };
        let object = self.reader.read(*r)?;
        if self.seen.insert(*r) && matches!(*object, Object::Null) && self.reader.document.has_unlisted(*r) {
            return Err(CosError::UnreadableObject { num: r.num, why: "the file's index does not list it".into() });
        }
        Ok(object)
    }
}
