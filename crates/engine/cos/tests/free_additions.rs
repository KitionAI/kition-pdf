//! `Document::free_unreferenced_additions`: what the edits added for objects taken out again is
//! freed, unless something kept still refers to it; objects of the file are never freed.

use std::sync::Arc;

use kition_pdf_cos::{Dict, Document, ObjRef, Object, PdfString, SaveOptions, write_incremental};

/// One page in a classic file: catalog 1, pages 2, page 3.
fn fixture() -> Vec<u8> {
    let objs =
        ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 300] >>", "<< /Type /Page /Parent 2 0 R >>"];
    let mut out = b"%PDF-1.4\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

fn dict(entries: &[(&[u8], Object)]) -> Object {
    let mut d = Dict::new();
    for (k, v) in entries {
        d.set(k.to_vec(), v.clone());
    }
    Object::Dict(d)
}

fn text(s: &str) -> Object {
    Object::String(PdfString::literal(s.as_bytes().to_vec()))
}

fn holds(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|w| w == needle.as_bytes())
}

#[test]
fn what_only_a_taken_object_reached_is_freed_and_what_others_share_stays() {
    let original = fixture();
    let mut doc = Document::open(Arc::new(original.clone())).unwrap();
    let page = ObjRef::new(3, 0);
    // A resource both annotations use, and one each of their own.
    let shared = doc.add(dict(&[(b"Shared", text("Shared resource"))]));
    let own_gone = doc.add(dict(&[(b"Own", text("Secret appearance")), (b"Uses", Object::Ref(shared))]));
    let own_kept = doc.add(dict(&[(b"Own", text("Kept appearance")), (b"Uses", Object::Ref(shared))]));
    let gone = doc.add(dict(&[(b"Contents", text("Secret comment")), (b"AP", Object::Ref(own_gone))]));
    let kept = doc.add(dict(&[(b"Contents", text("Kept comment")), (b"AP", Object::Ref(own_kept))]));
    doc.update_dict(page, |d| d.set(b"Annots".to_vec(), Object::Array(vec![Object::Ref(gone), Object::Ref(kept)]))).unwrap();
    // The comment taken out again, and the page itself named too: objects of the file stay.
    doc.update_dict(page, |d| d.set(b"Annots".to_vec(), Object::Array(vec![Object::Ref(kept)]))).unwrap();
    assert_eq!(doc.free_unreferenced_additions(&[gone, page]), 2, "the comment and its own appearance");

    let saved = write_incremental(&doc, &SaveOptions::default()).unwrap();
    assert!(saved.starts_with(&original));
    assert!(!holds(&saved, "Secret comment") && !holds(&saved, "Secret appearance"), "what was taken out is not written");
    assert!(holds(&saved, "Kept comment") && holds(&saved, "Kept appearance") && holds(&saved, "Shared resource"), "what stays is written");
    let back = Document::open(Arc::new(saved)).unwrap();
    assert!(back.repair_log().is_empty(), "{:?}", back.repair_log());
    assert!(matches!(*back.get(page), Object::Dict(_)), "the page of the file stays");
    assert_eq!(*back.get(gone), Object::Null, "a freed number reads as null");
}

#[test]
fn an_object_still_referred_to_is_not_freed() {
    let mut doc = Document::open(Arc::new(fixture())).unwrap();
    let page = ObjRef::new(3, 0);
    let note = doc.add(dict(&[(b"Contents", text("Still listed"))]));
    doc.update_dict(page, |d| d.set(b"Annots".to_vec(), Object::Array(vec![Object::Ref(note)]))).unwrap();
    assert_eq!(doc.free_unreferenced_additions(&[note]), 0, "the page still lists it");
    assert!(holds(&write_incremental(&doc, &SaveOptions::default()).unwrap(), "Still listed"));
}
