//! Redaction and the structure tree: tags must not keep what was removed from the page.
//!
//! Marked content (MCIDs) that applying redactions changed is found by comparing each MCID's
//! operators before and after. Elements owning such content lose their title, alternate text,
//! actual text, expansion and associated files (which may spell out the removed words), and so
//! do the elements of removed pictures, forms, links and fields; the elements above them, whose
//! texts stand for all they hold, lose theirs too. References to marked content that is now empty
//! are dropped from the element.

use std::collections::{HashMap, HashSet};

use kition_pdf_cos::{Dict, Document, ObjRef, Object};

use crate::interp::REPLACEMENT_TEXT;
use crate::leftovers::Gone;

/// Each MCID's operators (serialized), and whether anything is still drawn inside it. `lists`:
/// the property lists of the content's resources.
fn by_mcid(doc: &Document, data: &[u8], lists: &Dict) -> HashMap<i64, (Vec<u8>, bool)> {
    let mut out: HashMap<i64, (Vec<u8>, bool)> = HashMap::new();
    let mut stack: Vec<Option<i64>> = Vec::new();
    for op in kition_pdf_content::parse(data).ops {
        match op.op.as_slice() {
            b"BDC" => {
                let id = match op.operands.get(1) {
                    Some(Object::Dict(d)) => d.get(b"MCID").and_then(Object::as_int),
                    Some(Object::Name(n)) => lists.get(n).and_then(|l| doc.resolve(l).as_dict()?.int(b"MCID")),
                    _ => None,
                };
                if let Some(id) = id {
                    out.entry(id).or_default();
                }
                stack.push(id);
                continue;
            }
            b"BMC" => {
                stack.push(None);
                continue;
            }
            b"EMC" => {
                stack.pop();
                continue;
            }
            _ => {}
        }
        let draws = match op.op.as_slice() {
            b"Tj" | b"'" | b"\"" => op.operands.last().and_then(Object::as_string).is_some_and(|s| !s.bytes.is_empty()),
            b"TJ" => {
                op.operands.first().and_then(Object::as_array).is_some_and(|a| a.iter().any(|x| x.as_string().is_some_and(|s| !s.bytes.is_empty())))
            }
            b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"sh" | b"Do" | b"BI" => true,
            _ => false,
        };
        let mut bytes = Vec::new();
        kition_pdf_content::write_op(&op, &mut bytes);
        for id in stack.iter().flatten() {
            let e = out.entry(*id).or_default();
            e.0.extend_from_slice(&bytes);
            e.1 |= draws;
        }
    }
    out
}

/// The MCIDs whose content changed between `before` and `after`, and those left empty.
pub(crate) fn touched(doc: &Document, before: &[u8], after: &[u8], lists: &Dict) -> (HashSet<i64>, HashSet<i64>) {
    let (b, a) = (by_mcid(doc, before, lists), by_mcid(doc, after, lists));
    let mut changed = HashSet::new();
    let mut empty = HashSet::new();
    for (id, (ops, _)) in &b {
        match a.get(id) {
            Some((new, draws)) => {
                if new != ops {
                    changed.insert(*id);
                }
                if !draws {
                    empty.insert(*id);
                }
            }
            None => {
                changed.insert(*id);
                empty.insert(*id);
            }
        }
    }
    (changed, empty)
}

fn mcid_of(o: &Object, page: Option<ObjRef>, target: ObjRef) -> Option<i64> {
    match o {
        Object::Int(n) if page == Some(target) => Some(*n),
        Object::Dict(m) if m.name(b"Type") == Some(b"MCR") => {
            let pg = m.get(b"Pg").and_then(Object::as_ref).or(page);
            (pg == Some(target)).then(|| m.get(b"MCID").and_then(Object::as_int)).flatten()
        }
        _ => None,
    }
}

/// Clean the elements owning `changed` marked content on `page`, or something of `gone`; returns
/// how many changed.
pub(crate) fn clean(
    doc: &mut Document,
    page: ObjRef,
    changed: &HashSet<i64>,
    empty: &HashSet<i64>,
    gone: &Gone,
) -> Result<usize, kition_pdf_cos::CosError> {
    if changed.is_empty() && gone.is_empty() {
        return Ok(0);
    }
    let Some(root) = doc
        .root()
        .and_then(|r| doc.get(r).as_dict().cloned())
        .and_then(|c| c.get(b"StructTreeRoot").map(|s| doc.resolve(s)).and_then(|s| s.as_dict().cloned()))
    else {
        return Ok(0);
    };
    // Does the kid name a removed object, or content in one?
    let of_gone = |k: &Object| k.as_dict().is_some_and(|d| [&b"Obj"[..], b"Stm"].iter().any(|key| d.reference(key).is_some_and(|r| gone.has(r))));
    // Indirect elements with the page they inherit and the element they are in.
    type Todo = (Object, Option<ObjRef>, Option<ObjRef>);
    let mut todo: Vec<Todo> = root.get(b"K").map(|k| vec![(k.clone(), None, None)]).unwrap_or_default();
    let mut seen = HashSet::new();
    let mut above: HashMap<ObjRef, ObjRef> = HashMap::new();
    let mut hits: Vec<(ObjRef, Dict, Option<ObjRef>)> = Vec::new();
    while let Some((k, pg, parent)) = todo.pop() {
        match k {
            Object::Array(a) => todo.extend(a.into_iter().map(|x| (x, pg, parent))),
            Object::Ref(r) => {
                if !seen.insert(r) || seen.len() > 2_000_000 {
                    continue;
                }
                let Some(d) = doc.get(r).as_dict().cloned() else { continue };
                if !d.contains(b"S") {
                    continue;
                }
                if let Some(p) = parent {
                    above.insert(r, p);
                }
                let pg = d.get(b"Pg").and_then(Object::as_ref).or(pg);
                let kids: Vec<Object> = match d.get(b"K") {
                    Some(Object::Array(a)) => a.clone(),
                    Some(o) => vec![o.clone()],
                    None => Vec::new(),
                };
                if kids.iter().any(|x| mcid_of(x, pg, page).is_some_and(|m| changed.contains(&m)) || of_gone(&doc.resolve(x))) {
                    hits.push((r, d.clone(), pg));
                }
                todo.extend(kids.into_iter().map(|x| (x, pg, Some(r))));
            }
            _ => {}
        }
    }
    let mut upper: HashSet<ObjRef> = HashSet::new();
    for (r, ..) in &hits {
        let mut at = *r;
        while let Some(p) = above.get(&at).copied().filter(|p| upper.insert(*p)) {
            at = p;
        }
    }
    for r in upper {
        if doc.get(r).as_dict().is_some_and(|d| REPLACEMENT_TEXT.iter().any(|k| d.contains(k))) {
            doc.update_dict(r, |e| REPLACEMENT_TEXT.iter().for_each(|k| drop(e.remove(k))))?;
        }
    }
    let mut n = 0;
    for (r, d, pg) in hits {
        let kids = d.get(b"K").cloned();
        doc.update_dict(r, |e| {
            for key in REPLACEMENT_TEXT.into_iter().chain([&b"T"[..], b"AF"]) {
                e.remove(key);
            }
            // Marked content that is now empty no longer belongs to the element.
            match kids {
                Some(Object::Array(a)) => {
                    let keep: Vec<Object> = a.into_iter().filter(|x| !mcid_of(x, pg, page).is_some_and(|m| empty.contains(&m))).collect();
                    e.set(b"K".to_vec(), Object::Array(keep));
                }
                Some(o) if mcid_of(&o, pg, page).is_some_and(|m| empty.contains(&m)) => {
                    e.remove(b"K");
                }
                _ => {}
            }
        })?;
        n += 1;
    }
    Ok(n)
}
