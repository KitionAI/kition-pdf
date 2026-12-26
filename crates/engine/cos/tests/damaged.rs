//! Files with an object nothing here can read, and files that number their objects up to where the
//! numbers end. Every file is written here.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_pdf_cos::{CosError, Dict, Document, ObjRef, Object, SaveOptions, write_full, write_incremental};

/// A file with the objects given, a classic cross-reference table and what the trailer says.
fn file(objects: &[(u32, &str)], trailer: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows = String::from("xref\n0 1\n0000000000 65535 f \n");
    for (num, body) in objects {
        rows.push_str(&format!("{num} 1\n{:010} 00000 n \n", out.len()));
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    }
    let xref = out.len();
    out.extend(format!("{rows}trailer\n<< /Root 1 0 R {trailer} >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

/// The same file with nothing at the place its cross-reference table is said to be.
fn without_index(mut bytes: Vec<u8>) -> Vec<u8> {
    let at = bytes.windows(9).rposition(|w| w == b"startxref").unwrap();
    bytes.truncate(at);
    bytes.extend(b"startxref\n0\n%%EOF\n");
    bytes
}

const CATALOG: (u32, &str) = (1, "<< /Type /Catalog /Pages 2 0 R /Extension 4 0 R /Missing 90 0 R >>");
const PAGES: (u32, &str) = (2, "<< /Type /Pages /Kids [] /Count 0 >>");
const READABLE: (u32, &str) = (4, "<< /Token (kept) >>");
/// A string in hexadecimal with a letter that is no digit: another program may still show it.
const UNREADABLE: (u32, &str) = (4, "<< /Token (kept) /Key <48ZZ> >>");

fn open(bytes: Vec<u8>) -> Document {
    Document::open(Arc::new(bytes)).unwrap()
}

/// `doc` with an edit of its catalog.
fn edited(doc: &Document) -> Document {
    let mut doc = doc.clone();
    doc.update_dict(ObjRef::new(1, 0), |d| d.set(b"Lang".to_vec(), Object::name("en"))).unwrap();
    doc
}

#[test]
fn a_full_rewrite_refuses_to_lose_an_object_it_cannot_read() {
    let bytes = file(&[CATALOG, PAGES, UNREADABLE], "/Size 5");
    let doc = edited(&open(bytes.clone()));
    let refused = write_full(&doc, &SaveOptions::default()).unwrap_err();
    assert!(matches!(&refused, CosError::UnreadableObject { num: 4, .. }), "{refused:?}");
    assert!(refused.to_string().contains("object 4 is in the file but could not be read"), "{refused}");
    // An incremental save keeps the object's bytes, so it goes on.
    let saved = write_incremental(&doc, &SaveOptions::default()).unwrap();
    assert_eq!(&saved[..bytes.len()], &bytes[..]);
    // A copy made to be printed shows what could be read.
    let printed = write_full(&doc, &SaveOptions { leave_out_unreadable: true, ..SaveOptions::default() }).unwrap();
    let printed = open(printed);
    let root = printed.get(printed.root().unwrap());
    assert_eq!(root.as_dict().unwrap().get(b"Lang"), Some(&Object::name("en")));
    assert!(matches!(root.as_dict().unwrap().get(b"Extension"), None | Some(Object::Null)));
}

#[test]
fn a_rebuilt_file_is_not_saved_without_the_object_that_could_not_be_read() {
    let doc = open(without_index(file(&[CATALOG, PAGES, UNREADABLE], "/Size 5")));
    assert!(doc.revisions().is_empty() && !doc.repair_log().is_empty(), "the file was rebuilt");
    let refused = write_incremental(&edited(&doc), &SaveOptions::default()).unwrap_err();
    assert!(matches!(refused, CosError::UnreadableObject { num: 4, .. }), "{refused:?}");
    // The object readable, the same file is saved: a reference to nothing (90) is no loss.
    let doc = open(without_index(file(&[CATALOG, PAGES, READABLE], "/Size 5")));
    let saved = open(write_incremental(&edited(&doc), &SaveOptions::default()).unwrap());
    let root = saved.get(saved.root().unwrap());
    let kept = saved.resolve(root.as_dict().unwrap().get(b"Extension").unwrap());
    assert_eq!(kept.as_dict().unwrap().get(b"Token").and_then(Object::as_string).map(|s| s.bytes.clone()), Some(b"kept".to_vec()));
    assert!(matches!(root.as_dict().unwrap().get(b"Missing"), None | Some(Object::Null)));
}

/// A file whose object 4 is in object stream 3, written with `dict` and `data`.
fn file_with_object_stream(dict: &str, data: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows: Vec<[u8; 4]> = vec![[0, 0, 0, 255]];
    let stream = format!("<< /Type /ObjStm {dict} /Length {} >>\nstream\n{data}\nendstream", data.len());
    for (num, body) in [CATALOG, PAGES, (3, stream.as_str())] {
        let [high, low] = u16::try_from(out.len()).unwrap().to_be_bytes();
        rows.push([1, high, low, 0]);
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    }
    rows.push([2, 0, 3, 0]);
    let xref = out.len();
    let [high, low] = u16::try_from(xref).unwrap().to_be_bytes();
    rows.push([1, high, low, 0]);
    let rows = rows.concat();
    out.extend(format!("5 0 obj\n<< /Type /XRef /Root 1 0 R /Size 6 /W [1 2 1] /Length {} >>\nstream\n", rows.len()).bytes());
    out.extend(rows);
    out.extend(format!("\nendstream\nendobj\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

#[test]
fn an_object_in_a_stream_that_cannot_be_read_is_not_lost_either() {
    let healthy = open(file_with_object_stream("/N 1 /First 4", "4 0 << /Token (kept) >>"));
    assert!(healthy.repair_log().is_empty(), "{:?}", healthy.repair_log());
    let options = SaveOptions { object_streams: false, ..SaveOptions::default() };
    let saved = write_full(&edited(&healthy), &options).unwrap();
    assert!(saved.windows(6).any(|w| w == b"(kept)"));
    for (what, dict, data) in [
        ("a filter no one knows", "/N 1 /First 4 /Filter /Nonesuch", "4 0 << /Token (kept) >>"),
        ("an index cut short", "/N 2 /First 4", "9 0 << /Token (kept) >>"),
        ("an object that reads wrong", "/N 1 /First 4", "4 0 << /Token (kept) /Key <48ZZ> >>"),
    ] {
        let doc = edited(&open(file_with_object_stream(dict, data)));
        let refused = write_full(&doc, &options).unwrap_err();
        assert!(matches!(refused, CosError::UnreadableObject { num: 4, .. }), "{what}: {refused:?}");
        assert!(write_incremental(&doc, &options).is_ok(), "{what}");
    }
    // The stream lists other objects only: the file has no object 4, and nothing is lost.
    let doc = edited(&open(file_with_object_stream("/N 1 /First 4", "9 0 << /Token (kept) >>")));
    assert!(write_full(&doc, &options).is_ok());
}

/// Three new objects in `doc`, saved and opened again: none has a number the file uses, and the
/// file's own objects are as they were.
fn takes_new_objects(doc: &Document, own: &[u32], what: &str) -> Vec<u32> {
    let mut doc = edited(doc);
    let new: Vec<u32> = (0..3)
        .map(|i| {
            let mut dict = Dict::new();
            dict.set(b"New".to_vec(), Object::Int(i));
            doc.add(dict).num
        })
        .collect();
    for (at, num) in new.iter().enumerate() {
        assert!(*num != 0 && !own.contains(num) && !new[..at].contains(num), "{what}: {num} of {new:?}");
    }
    let saved = open(write_incremental(&doc, &SaveOptions::default()).unwrap());
    assert!(saved.repair_log().is_empty(), "{what}: {:?}", saved.repair_log());
    assert_eq!(saved.get(ObjRef::new(1, 0)).as_dict().unwrap().name(b"Type"), Some(b"Catalog".as_slice()), "{what}");
    assert_eq!(saved.get(ObjRef::new(2, 0)).as_dict().unwrap().name(b"Type"), Some(b"Pages".as_slice()), "{what}");
    for (i, num) in new.iter().enumerate() {
        assert_eq!(saved.get(ObjRef::new(*num, 0)).as_dict().unwrap().int(b"New"), Some(i as i64), "{what}");
    }
    new
}

#[test]
fn a_size_no_file_can_have_numbers_nothing() {
    for size in ["4294967295", "4294967296", "9999999999999", "2147483647", "-1", "/None"] {
        let doc = open(file(&[CATALOG, PAGES, READABLE], &format!("/Size {size}")));
        assert_eq!(doc.check_numbers_left(), Ok(()), "/Size {size}");
        assert_eq!(takes_new_objects(&doc, &[1, 2, 4], &format!("/Size {size}")), [5, 6, 7], "/Size {size}");
    }
    // One that can be true is honoured: the numbers below it are the file's.
    let doc = open(file(&[CATALOG, PAGES, READABLE], "/Size 40"));
    assert_eq!(takes_new_objects(&doc, &[1, 2, 4], "/Size 40"), [40, 41, 42]);
}

#[test]
fn a_file_numbered_to_the_limit_has_no_room_and_loses_nothing() {
    for highest in [2_147_483_647, 4_294_967_294, 4_294_967_295] {
        let doc = open(file(&[CATALOG, PAGES, READABLE, (highest, "<< /Last true >>")], "/Size 5"));
        assert_eq!(doc.check_numbers_left(), Err(CosError::NoNumbersLeft(highest)));
        takes_new_objects(&doc, &[1, 2, 4, highest], &format!("object {highest}"));
    }
    let doc = open(file(&[CATALOG, PAGES, READABLE, (2_000_000_000, "<< /Last true >>")], "/Size 5"));
    assert_eq!(doc.check_numbers_left(), Ok(()));
}
