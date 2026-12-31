//! Files with an object nothing here can read, and files that number their objects up to where the
//! numbers end. Every file is written here.
#![allow(clippy::unwrap_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_pdf_cos::{CosError, Dict, Document, ObjRef, Object, SaveOptions, check_rewrite_keeps_objects, write_full, write_incremental};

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

/// A page (3) that draws the content 4 and names the pictures 5 and 6; nothing in the file is object 6.
const DRAWING: [(u32, &str); 5] = [
    (1, "<< /Type /Catalog /Pages 2 0 R >>"),
    (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 9 9] /Resources << /XObject 7 0 R >> >>"),
    (3, "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>"),
    (4, "<< /Length 7 >>\nstream\n/Im1 Do\nendstream"),
    (7, "<< /Im1 5 0 R /Im2 6 0 R >>"),
];
const PICTURE: (u32, &str) = (5, "<< /Subtype /Image /Length 7 >>\nstream\npicture\nendstream");

/// `bytes` with a free entry for object `num`, which stays in the file.
fn unlisted(bytes: &[u8], num: u32) -> Vec<u8> {
    let row = format!("\n{num} 1\n");
    let at = bytes.windows(row.len()).rposition(|w| w == row.as_bytes()).unwrap() + row.len();
    [&bytes[..at], b"0000000000 00000 f \n", &bytes[at + 20..]].concat()
}

#[test]
fn a_page_is_not_written_without_what_it_draws() {
    let whole = file(&[&DRAWING[..], &[PICTURE]].concat(), "/Size 8");
    assert!(write_full(&open(whole.clone()), &SaveOptions::default()).is_ok(), "a reference to what is nowhere in the file is no loss");
    for num in [4, 5] {
        let doc = open(unlisted(&whole, num));
        assert!(doc.repair_log().is_empty(), "{:?}", doc.repair_log());
        let refused = write_full(&doc, &SaveOptions::default()).unwrap_err();
        assert!(matches!(&refused, CosError::UnreadableObject { num: named, .. } if *named == num), "{refused:?}");
        assert_eq!(kition_pdf_cos::check_drawn_objects(&doc, &[ObjRef::new(3, 0)]), Err(refused));
        assert!(write_full(&doc, &SaveOptions { leave_out_unreadable: true, ..SaveOptions::default() }).is_ok(), "a print shows the rest");
        assert!(write_incremental(&edited(&doc), &SaveOptions::default()).is_ok(), "the object stays in the file");
        // An edit that takes it out of the page and deletes it is not one that loses it.
        let mut doc = doc;
        doc.free(ObjRef::new(num, 0));
        assert!(write_full(&doc, &SaveOptions::default()).is_ok());
    }
}

/// A file as some scanners write it: the table begins with the entry of object 0 and says that it is
/// object 1's, so every object has the number before the one it is listed under.
fn numbered_too_high(objects: &[(u32, &str)], newer: bool) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows = String::from("0000000000 65535 f \n");
    for (at, (num, body)) in objects.iter().enumerate() {
        assert_eq!(at as u32 + 1, *num);
        rows.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    }
    let (xref, count) = (out.len(), objects.len() + 1);
    out.extend(format!("xref\n1 {count}\n{rows}trailer\n<< /Root 1 0 R /Size {count} >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    if newer {
        let (num, body) = objects[1];
        let at = out.len();
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
        let next = out.len();
        out.extend(format!("xref\n0 1\n0000000000 65535 f \n{num} 1\n{at:010} 00000 n \n").bytes());
        out.extend(format!("trailer\n<< /Root 1 0 R /Size {count} /Prev {xref} >>\nstartxref\n{next}\n%%EOF\n").bytes());
    }
    out
}

#[test]
fn a_table_that_numbers_every_object_one_too_high_loses_none() {
    let objects = [
        (1, "<< /Type /Catalog /Pages 2 0 R /Picture 3 0 R >>"),
        (2, "<< /Type /Pages /Kids [] /Count 0 >>"),
        (3, "<< /Length 7 >>\nstream\npicture\nendstream"),
    ];
    for newer in [false, true] {
        let doc = open(numbered_too_high(&objects, newer));
        assert!(!doc.repair_log().is_empty(), "newer: {newer}");
        for saved in [write_full(&doc, &SaveOptions::default()), write_incremental(&edited(&doc), &SaveOptions::default())] {
            let saved = open(saved.unwrap());
            assert!(saved.repair_log().is_empty(), "the saved file has a table that is right");
            let root = saved.get(saved.root().unwrap());
            assert!(root.as_dict().unwrap().contains(b"Pages"), "newer: {newer}");
            let Object::Stream(picture) = &*saved.resolve(root.as_dict().unwrap().get(b"Picture").unwrap()) else { panic!("no picture") };
            assert_eq!(picture.decoded().unwrap().as_slice(), b"picture");
        }
    }
}

#[test]
fn a_table_that_begins_with_a_free_object_1_is_read_as_it_is() {
    let objects = [(2, "<< /Type /Catalog /Pages 3 0 R /Deleted 1 0 R >>"), (3, "<< /Type /Pages /Kids [] /Count 0 >>")];
    let mut out = b"%PDF-1.7\n1 0 obj\n(deleted)\nendobj\n".to_vec();
    let mut rows = String::from("0000000000 65535 f \n");
    for (num, body) in objects {
        rows.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n1 3\n{rows}trailer\n<< /Root 2 0 R /Size 4 >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    let doc = open(out);
    assert!(doc.repair_log().is_empty() && doc.revisions().len() == 1, "{:?}", doc.repair_log());
    assert_eq!(*doc.get(ObjRef::new(1, 0)), Object::Null);
}

/// A file whose object 4 is in object stream 3, written with `dict` and `data`.
fn file_with_object_stream(dict: &str, data: &str) -> Vec<u8> {
    file_with_object_stream_and(dict, data, None)
}

/// The same file, whose cross-reference stream also numbers `last`: an object, or a free entry.
fn file_with_object_stream_and(dict: &str, data: &str, last: Option<(u32, Option<&str>)>) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows: Vec<[u8; 4]> = vec![[0, 0, 0, 255]];
    let stream = format!("<< /Type /ObjStm {dict} /Length {} >>\nstream\n{data}\nendstream", data.len());
    for (num, body) in [CATALOG, PAGES, (3, stream.as_str())] {
        let [high, low] = u16::try_from(out.len()).unwrap().to_be_bytes();
        rows.push([1, high, low, 0]);
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    }
    rows.push([2, 0, 3, 0]);
    let at_last = out.len();
    if let Some((num, Some(body))) = last {
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    }
    let xref = out.len();
    let [high, low] = u16::try_from(xref).unwrap().to_be_bytes();
    rows.push([1, high, low, 0]);
    let mut index = "0 6".to_string();
    if let Some((num, body)) = last {
        let [high, low] = u16::try_from(at_last).unwrap().to_be_bytes();
        rows.push(if body.is_some() { [1, high, low, 0] } else { [0, 0, 0, 0] });
        index.push_str(&format!(" {num} 1"));
    }
    let rows = rows.concat();
    out.extend(format!("5 0 obj\n<< /Type /XRef /Root 1 0 R /Size 6 /W [1 2 1] /Index [{index}] /Length {} >>\nstream\n", rows.len()).bytes());
    out.extend(rows);
    out.extend(format!("\nendstream\nendobj\nstartxref\n{xref}\n%%EOF\n").bytes());
    out
}

/// Brotli data that holds `data` as it is (RFC 7932 §9.2, ISUNCOMPRESSED).
fn brotli(data: &[u8]) -> Vec<u8> {
    let head = (u32::try_from(data.len()).unwrap() - 1) << 4 | 1 << 20;
    [&head.to_le_bytes()[..3], data, &[3]].concat()
}

#[test]
fn a_file_whose_index_and_objects_are_brotli_opens() {
    let mut out = b"%PDF-2.0\n".to_vec();
    let objects = brotli(b"1 0 2 34 << /Type /Catalog /Pages 2 0 R >> << /Type /Pages /Kids [] /Count 0 >>");
    let at = u8::try_from(out.len()).unwrap();
    out.extend(format!("3 0 obj\n<< /Type /ObjStm /N 2 /First 9 /Filter /BrotliDecode /Length {} >>\nstream\n", objects.len()).bytes());
    out.extend(objects);
    out.extend(b"\nendstream\nendobj\n");
    let [high, low] = u16::try_from(out.len()).unwrap().to_be_bytes();
    let rows = [[0, 0, 0, 0], [2, 0, 3, 0], [2, 0, 3, 1], [1, 0, at, 0], [1, high, low, 0]];
    // The rows again as differences to the row above, each with its PNG tag.
    let mut above = [0u8; 4];
    let tagged: Vec<u8> = rows
        .iter()
        .flat_map(|row| {
            let up: Vec<u8> = row.iter().zip(above).map(|(b, a)| b.wrapping_sub(a)).collect();
            above = *row;
            [vec![2], up].concat()
        })
        .collect();
    for (parms, data) in [("", rows.concat()), ("/DecodeParms << /Predictor 12 /Columns 4 >>", tagged)] {
        let data = brotli(&data);
        let mut bytes = out.clone();
        bytes.extend(
            format!("4 0 obj\n<< /Type /XRef /Root 1 0 R /Size 5 /W [1 2 1] /Filter /BrotliDecode {parms} /Length {} >>\nstream\n", data.len())
                .bytes(),
        );
        bytes.extend(data);
        bytes.extend(format!("\nendstream\nendobj\nstartxref\n{}\n%%EOF\n", out.len()).bytes());
        let doc = open(bytes);
        assert!(doc.repair_log().is_empty(), "{parms}: {:?}", doc.repair_log());
        assert_eq!(doc.get(ObjRef::new(2, 0)).as_dict().unwrap().int(b"Count"), Some(0), "{parms}");
        // What is written anew opens as well, and holds the same.
        let saved = open(write_full(&edited(&doc), &SaveOptions::default()).unwrap());
        assert!(saved.repair_log().is_empty() && saved.get(saved.root().unwrap()).as_dict().unwrap().get(b"Lang").is_some(), "{parms}");
    }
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
        ("no /N", "/First 4", "4 0 << /Token (kept) >>"),
        ("an /N that is no count", "/N -1 /First 4", "4 0 << /Token (kept) >>"),
        ("an /N that leaves a member out", "/N 1 /First 8", "9 0 4 2 1 << /Token (kept) >>"),
        ("no /First", "/N 1", "4 0 << /Token (kept) >>"),
        ("a /First inside the index", "/N 1 /First 2", "4 0 << /Token (kept) >>"),
        ("a /First past the start of the objects", "/N 1 /First 16", "4 0 << /Token (kept) /Other 5 >>"),
        ("a /First past the end", "/N 1 /First 400", "4 0 << /Token (kept) >>"),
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
    // More members promised than there are: the ones the index lists are read as before.
    let doc = edited(&open(file_with_object_stream("/N 2 /First 4", "4 0 << /Token (kept) >>")));
    assert!(write_full(&doc, &options).unwrap().windows(6).any(|w| w == b"(kept)"));
}

#[test]
fn a_rebuilt_file_says_which_object_stream_it_could_not_list() {
    let options = SaveOptions { object_streams: false, ..SaveOptions::default() };
    let member = "4 0 << /Token (kept) >>";
    // Its members are found again, and a reference to nothing (90) is one still.
    let doc = open(without_index(file_with_object_stream("/N 1 /First 4", member)));
    assert!(doc.revisions().is_empty(), "the file was rebuilt");
    assert!(write_full(&edited(&doc), &options).unwrap().windows(6).any(|w| w == b"(kept)"));
    // Nothing says that object 4 was in a stream that cannot be listed: the stream is named.
    let mut cut = file_with_object_stream("/N 1 /First 4", member);
    cut.truncate(cut.windows(6).position(|w| w == b"(kept)").unwrap());
    for (what, bytes) in [("no /N", without_index(file_with_object_stream("/First 4", member))), ("a file cut short in it", cut)] {
        let doc = open(bytes);
        assert!(doc.revisions().is_empty(), "{what}");
        let refused = write_full(&edited(&doc), &options).unwrap_err();
        assert!(matches!(refused, CosError::UnreadableObject { num: 3, .. }), "{what}: {refused:?}");
    }
}

/// `bytes`, a file [`file`] made, saved again with a new object 4: its row says it is `shift` bytes
/// after where it is.
fn with_newer(bytes: &[u8], body: &str, shift: usize) -> Vec<u8> {
    let prev = open(bytes.to_vec()).revisions().last().unwrap().xref_offset;
    let mut out = bytes.to_vec();
    let at = out.len() + shift;
    out.extend(format!("4 0 obj\n{body}\nendobj\n").bytes());
    let xref = out.len();
    let trailer = format!("trailer\n<< /Root 1 0 R /Size 5 /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n");
    out.extend(format!("xref\n4 1\n{at:010} 00000 n \n{trailer}").bytes());
    out
}

#[test]
fn an_older_revision_does_not_stand_in_for_an_object_that_cannot_be_read() {
    let old = file(&[CATALOG, PAGES, (4, "<< /Token (old) >>")], "/Size 5");
    for shift in [0, 4] {
        // Readable, the newer object is the object, also where the index is off by some bytes.
        let doc = open(with_newer(&old, "<< /Token (new) >>", shift));
        assert!(
            write_full(&edited(&doc), &SaveOptions { object_streams: false, ..SaveOptions::default() }).unwrap().windows(5).any(|w| w == b"(new)")
        );
        let bytes = with_newer(&old, "<< /Token (new) /Key <48ZZ> >>", shift);
        for (what, bytes) in [("as it is", bytes.clone()), ("rebuilt", without_index(bytes))] {
            let doc = open(bytes);
            assert!(matches!(doc.read(ObjRef::new(4, 0)), Err(CosError::UnreadableObject { num: 4, .. })), "{what}, {shift}");
            let refused = write_full(&edited(&doc), &SaveOptions::default()).unwrap_err();
            assert!(matches!(refused, CosError::UnreadableObject { num: 4, .. }), "{what}, {shift}: {refused:?}");
        }
    }
}

/// Any white space parts the numbers of a header (ISO 32000-2 §7.2.3), also where the header is looked
/// for because the index is off by some bytes.
#[test]
fn a_header_is_found_whatever_white_space_is_in_it() {
    let old = file(&[CATALOG, PAGES, (4, "<< /Token (old) >>")], "/Size 5");
    let newer = with_newer(&old, "<< /Token (new) >>", 4);
    let at = newer.windows(7).rposition(|w| w == b"4 0 obj").unwrap();
    for space in *b" \t\n\r\x0c\0" {
        let mut bytes = newer.clone();
        (bytes[at + 1], bytes[at + 3]) = (space, space);
        let object = open(bytes).read(ObjRef::new(4, 0)).unwrap();
        assert_eq!(token(&object), b"new", "{space:?}");
    }
    let mut bytes = with_newer(&old, "<< /Token (new) /Key <48ZZ> >>", 4);
    bytes[at + 1] = b'\t';
    assert!(matches!(open(bytes).read(ObjRef::new(4, 0)), Err(CosError::UnreadableObject { num: 4, .. })));
}

fn token(object: &Object) -> Vec<u8> {
    object.as_dict().unwrap().get(b"Token").and_then(Object::as_string).unwrap().bytes.clone()
}

#[test]
fn the_last_definition_in_a_rebuilt_file_is_the_object() {
    let alone = |token: &str| format!("4 0 obj\n<< /Token {token} >>\nendobj\n");
    let packed = |num: u32, token: &str| {
        let member = format!("4 0 << /Token {token} >>");
        format!("{num} 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n{member}\nendstream\nendobj\n", member.len())
    };
    let rebuilt = |older: String, newer: String| {
        let head = format!("%PDF-1.7\n1 0 obj\n{}\nendobj\n2 0 obj\n{}\nendobj\n", CATALOG.1, PAGES.1);
        let doc = open(format!("{head}{older}{newer}trailer\n<< /Root 1 0 R /Size 7 >>\nstartxref\n0\n%%EOF\n").into_bytes());
        assert!(doc.revisions().is_empty(), "the file was rebuilt");
        doc
    };
    for (what, older, newer) in [
        ("in a stream, after one that is not", alone("(old)"), packed(3, "(new)")),
        ("in no stream, after one that is", packed(3, "(old)"), alone("(new)")),
        ("in a stream, after one in another", packed(5, "(old)"), packed(3, "(new)")),
    ] {
        assert_eq!(token(&rebuilt(older, newer).read(ObjRef::new(4, 0)).unwrap()), b"new", "{what}");
    }
    // One that cannot be read is not replaced by the older one here either.
    let doc = rebuilt(alone("(old)"), packed(3, "<48ZZ>"));
    assert!(matches!(doc.read(ObjRef::new(4, 0)), Err(CosError::UnreadableObject { num: 4, .. })));
}

const WORDS: &str = "(the word endstream is a part of this)";

/// A file whose object 4 is a stream of [`WORDS`] and takes its length from object 6.
fn with_length(length: Option<&str>) -> Vec<u8> {
    let catalog = (1, "<< /Type /Catalog /Pages 2 0 R /Extension 4 0 R >>");
    let stream = format!("<< /Length 6 0 R >>\nstream\n{WORDS}\nendstream");
    let mut objects = vec![catalog, PAGES, (4, stream.as_str())];
    objects.extend(length.map(|length| (6, length)));
    file(&objects, "/Size 7")
}

fn raw(doc: &Document) -> Vec<u8> {
    let object = doc.read(ObjRef::new(4, 0)).unwrap();
    let Object::Stream(stream) = &*object else { panic!("object 4 is a stream") };
    stream.raw.to_vec()
}

#[test]
fn a_stream_cut_for_want_of_its_length_is_shown_and_not_written() {
    let options = SaveOptions { object_streams: false, ..SaveOptions::default() };
    let keeps = |saved: &[u8]| saved.windows(WORDS.len()).any(|w| w == WORDS.as_bytes());
    let length = WORDS.len().to_string();
    let touched = |doc: &Document| {
        let mut doc = doc.clone();
        doc.update_dict(ObjRef::new(4, 0), |d| d.set(b"Lang".to_vec(), Object::name("en"))).unwrap();
        doc
    };
    let doc = open(with_length(Some(&length)));
    assert_eq!(raw(&doc), WORDS.as_bytes());
    assert!(keeps(&write_full(&doc, &options).unwrap()));

    let bytes = with_length(Some("<48ZZ>"));
    let doc = open(bytes.clone());
    assert_eq!(raw(&doc), b"(the word ", "what comes before the word is shown");
    for refused in [
        write_full(&doc, &options).unwrap_err(),
        write_incremental(&touched(&doc), &options).unwrap_err(),
        check_rewrite_keeps_objects(&open(without_index(bytes.clone()))).unwrap_err(),
    ] {
        assert!(matches!(refused, CosError::UnreadableObject { num: 6, .. }), "{refused:?}");
    }
    // An edit of something else leaves the file's own bytes of it.
    let saved = write_incremental(&edited(&doc), &options).unwrap();
    assert_eq!(&saved[..bytes.len()], &bytes[..]);
    // A length that is nowhere in the file says nothing more than the stream does.
    let doc = open(with_length(None));
    assert!(write_full(&doc, &options).is_ok() && write_incremental(&touched(&doc), &options).is_ok());
    // Found by looking for its header, the stream has the length the file gives it too.
    let stream = format!("<< /Length 6 0 R /Token (new) >>\nstream\n{WORDS}\nendstream");
    assert_eq!(raw(&open(with_newer(&with_length(Some(&length)), &stream, 4))), WORDS.as_bytes());
}

#[test]
fn a_reference_with_a_generation_the_file_does_not_have_is_one_to_nothing() {
    // Object 4 has generation 1 and cannot be read. The catalog asks for generation 0 of it.
    let text = String::from_utf8(without_index(file(&[CATALOG, PAGES, UNREADABLE], "/Size 5"))).unwrap().replace("4 0 obj", "4 1 obj");
    let doc = open(text.clone().into_bytes());
    assert!(matches!(*doc.read(ObjRef::new(4, 0)).unwrap(), Object::Null));
    let saved = open(write_full(&edited(&doc), &SaveOptions::default()).unwrap());
    let root = saved.get(saved.root().unwrap());
    assert!(matches!(root.as_dict().unwrap().get(b"Extension"), None | Some(Object::Null)));
    // Asked for the generation it has, it is an object that would be lost.
    let doc = open(text.replace("4 0 R", "4 1 R").into_bytes());
    let refused = write_full(&edited(&doc), &SaveOptions::default()).unwrap_err();
    assert!(matches!(refused, CosError::UnreadableObject { num: 4, .. }), "{refused:?}");
}

#[test]
fn whether_a_rewrite_keeps_every_object_is_known_before_the_edit() {
    let unreadable = file(&[CATALOG, PAGES, UNREADABLE], "/Size 5");
    // The file's own bytes stay when it is edited: nothing to say.
    assert_eq!(check_rewrite_keeps_objects(&open(unreadable.clone())), Ok(()));
    let refused = check_rewrite_keeps_objects(&open(without_index(unreadable))).unwrap_err();
    assert!(matches!(refused, CosError::UnreadableObject { num: 4, .. }), "{refused:?}");
    assert_eq!(check_rewrite_keeps_objects(&open(without_index(file(&[CATALOG, PAGES, READABLE], "/Size 5")))), Ok(()));
    // One nothing refers to is not written, and not missed.
    let unused = file(&[CATALOG, PAGES, READABLE, (6, "<< /Key <48ZZ> >>")], "/Size 7");
    assert_eq!(check_rewrite_keeps_objects(&open(without_index(unused))), Ok(()));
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
    // One that leaves numbers above it is honoured, however high: the numbers below it are the
    // file's, and what refers to one of them refers to nothing still.
    for size in [40_u32, 2_140_000_000, 2_147_418_112] {
        let doc = open(file(&[CATALOG, PAGES, READABLE], &format!("/Size {size}")));
        assert_eq!(takes_new_objects(&doc, &[1, 2, 4], &format!("/Size {size}")), [size, size + 1, size + 2]);
    }
}

#[test]
fn a_file_numbered_to_the_limit_has_no_room_and_loses_nothing() {
    for highest in [2_147_483_647, 4_294_967_294, 4_294_967_295] {
        let doc = open(file(&[CATALOG, PAGES, READABLE, (highest, "<< /Last true >>")], "/Size 5"));
        assert_eq!(doc.check_numbers_left(), Err(CosError::NoNumbersLeft(highest)));
        takes_new_objects(&doc, &[1, 2, 4, highest], &format!("object {highest}"));
        // The same with a cross-reference stream, which is an object that needs a number too.
        let last = Some((highest, Some("<< /Last true >>")));
        let doc = open(file_with_object_stream_and("/N 1 /First 4", "4 0 << /Token (kept) >>", last));
        assert!(doc.repair_log().is_empty(), "{:?}", doc.repair_log());
        assert_eq!(doc.check_numbers_left(), Err(CosError::NoNumbersLeft(highest)));
        let mut new = edited(&doc);
        new.add(Dict::new());
        let saved = open(write_incremental(&new, &SaveOptions::default()).unwrap());
        assert_eq!(saved.get(ObjRef::new(highest, 0)).as_dict().unwrap().get(b"Last"), Some(&Object::Bool(true)));
        takes_new_objects(&doc, &[1, 2, 3, 4, 5, highest], &format!("object {highest} in a stream"));
    }
    // One that leaves numbers for an edit and its save is edited like any other.
    for highest in [2_140_000_000, 2_147_418_111] {
        let doc = open(file(&[CATALOG, PAGES, READABLE, (highest, "<< /Last true >>")], "/Size 5"));
        assert_eq!(doc.check_numbers_left(), Ok(()));
        assert_eq!(takes_new_objects(&doc, &[1, 2, 4, highest], &format!("object {highest}")), [highest + 1, highest + 2, highest + 3]);
    }
}

#[test]
fn a_free_entry_with_a_number_at_the_limit_takes_no_room() {
    for free in [2_147_483_647, 4_294_967_295] {
        let text = String::from_utf8(file(&[CATALOG, PAGES, READABLE], "/Size 5")).unwrap();
        let table = text.replace("trailer\n", &format!("{free} 1\n0000000000 00001 f \ntrailer\n")).into_bytes();
        let stream = file_with_object_stream_and("/N 1 /First 4", "4 0 << /Token (kept) >>", Some((free, None)));
        for (what, bytes, next) in [("a table", table, 5), ("a stream", stream, 6)] {
            let doc = open(bytes);
            assert!(doc.repair_log().is_empty(), "{what}: {:?}", doc.repair_log());
            assert_eq!(doc.check_numbers_left(), Ok(()), "{what}");
            assert_eq!(takes_new_objects(&doc, &[1, 2, 4], &format!("free {free} in {what}")), [next, next + 1, next + 2]);
        }
    }
}

/// `bytes`, whose index is lost, with a later save after them: an object stream (3) written with `dict`
/// that holds a newer object 4, and no index either.
fn with_newer_stream(mut bytes: Vec<u8>, dict: &str) -> Vec<u8> {
    let member = "4 0 << /Token (new) >>";
    let stream = format!("<< /Type /ObjStm {dict} /First 4 /Length {} >>\nstream\n{member}\nendstream", member.len());
    bytes.extend(format!("3 0 obj\n{stream}\nendobj\ntrailer\n<< /Root 1 0 R /Size 5 >>\nstartxref\n0\n%%EOF\n").bytes());
    bytes
}

/// A rebuilt file with an object stream that cannot be listed shows the objects it can find, and is not
/// written anew when a newer one of them may be in the stream.
#[test]
fn a_rebuilt_file_is_not_written_with_what_may_be_an_older_object() {
    let options = SaveOptions { object_streams: false, ..SaveOptions::default() };
    let catalog = (1, "<< /Type /Catalog /Pages 2 0 R /Extension 4 0 R >>");
    let old = without_index(file(&[catalog, PAGES, (4, "<< /Token (old) >>")], "/Size 5"));
    let doc = open(with_newer_stream(old.clone(), "/N 1"));
    assert!(doc.revisions().is_empty(), "the file was rebuilt");
    assert_eq!(token(&doc.read(ObjRef::new(4, 0)).unwrap()), b"new");
    assert!(check_rewrite_keeps_objects(&doc).is_ok() && write_full(&edited(&doc), &options).is_ok());

    let doc = open(with_newer_stream(old, ""));
    assert_eq!(token(&doc.read(ObjRef::new(4, 0)).unwrap()), b"old", "what can be read is shown");
    for refused in [check_rewrite_keeps_objects(&doc).unwrap_err(), write_full(&edited(&doc), &options).unwrap_err()] {
        assert!(matches!(refused, CosError::UnreadableObject { num: 3, .. }), "{refused:?}");
    }
    let printed = SaveOptions { leave_out_unreadable: true, ..options.clone() };
    assert!(write_full(&doc, &printed).unwrap().windows(5).any(|w| w == b"(old)"));

    // The file was saved once: nothing in it is older than the stream, which holds what nothing refers to.
    let once =
        file(&[catalog, PAGES, (4, "<< /Token (kept) >>"), (3, "<< /Type /ObjStm /First 4 /Length 10 >>\nstream\n7 0 (more)\nendstream")], "/Size 5");
    let doc = open(without_index(once));
    assert!(doc.revisions().is_empty(), "the file was rebuilt");
    assert!(write_full(&edited(&doc), &options).unwrap().windows(6).any(|w| w == b"(kept)"));
}

/// An object that only an older index lists is not taken for one the file does not have when that index
/// cannot be read.
#[test]
fn what_an_unreadable_older_index_lists_is_not_missing() {
    let options = SaveOptions { object_streams: false, ..SaveOptions::default() };
    let old = file(&[CATALOG, PAGES, READABLE], "/Size 5");
    let right = open(old.clone()).revisions().last().unwrap().xref_offset;
    let saved_again = |prev: u64| {
        let mut out = old.clone();
        let mut rows = String::from("xref\n1 2\n");
        for (num, body) in [CATALOG, PAGES] {
            rows.push_str(&format!("{:010} 00000 n \n", out.len()));
            out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
        }
        let xref = out.len();
        out.extend(format!("{rows}trailer\n<< /Root 1 0 R /Size 5 /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n").bytes());
        out
    };
    // A reference to nothing (90) is one while the whole index can be read.
    let doc = open(saved_again(right));
    assert_eq!(*doc.read(ObjRef::new(90, 0)).unwrap(), Object::Null);
    assert!(write_full(&edited(&doc), &options).unwrap().windows(6).any(|w| w == b"(kept)"));

    let bytes = saved_again(right + 2);
    let doc = open(bytes.clone());
    assert_eq!(doc.revisions().len(), 1);
    assert!(matches!(doc.read(ObjRef::new(4, 0)), Err(CosError::UnreadableObject { num: 4, .. })));
    let refused = write_full(&edited(&doc), &options).unwrap_err();
    assert!(matches!(refused, CosError::UnreadableObject { .. }), "{refused:?}");
    // A save that adds to the file leaves all of it there.
    assert_eq!(&write_incremental(&edited(&doc), &options).unwrap()[..bytes.len()], &bytes[..]);

    // A /Prev of 0 is no index: the file has none before this one.
    let doc = open(file(&[CATALOG, PAGES, READABLE], "/Size 5 /Prev 0"));
    assert!(doc.repair_log().is_empty(), "{:?}", doc.repair_log());
    assert_eq!(*doc.read(ObjRef::new(90, 0)).unwrap(), Object::Null);
    assert!(write_full(&edited(&doc), &options).is_ok());
}

/// `old`, saved again with a newer object 4 that only the cross-reference stream (5) lists: `rows` of the
/// two it counts are there.
fn with_newer_in_stream(old: &[u8], rows: usize) -> Vec<u8> {
    let prev = open(old.to_vec()).revisions().last().unwrap().xref_offset;
    let mut out = old.to_vec();
    let newer = u16::try_from(out.len()).unwrap().to_be_bytes();
    out.extend(b"4 0 obj\n<< /Token (new) >>\nendobj\n");
    let at = out.len();
    let section = u16::try_from(at).unwrap().to_be_bytes();
    let rows = [[1, section[0], section[1], 0], [1, newer[0], newer[1], 0]][..rows].concat();
    let dict = format!("/Type /XRef /Root 1 0 R /Size 6 /Prev {prev} /W [1 2 1] /Index [5 1 4 1] /Length {}", rows.len());
    out.extend(format!("5 0 obj\n<< {dict} >>\nstream\n").bytes());
    out.extend(rows);
    out.extend(format!("\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n").bytes());
    out
}

/// `old`, saved again by a hybrid file's rules: the newer object 4 is in object stream 3, which the table
/// does not list or lists as free (`table`), and the cross-reference stream `/XRefStm` names does. It is
/// `shift` bytes after where it is said to be.
fn with_newer_in_hybrid(old: &[u8], table: &str, shift: usize) -> Vec<u8> {
    let prev = open(old.to_vec()).revisions().last().unwrap().xref_offset;
    let mut out = old.to_vec();
    let [high, low] = u16::try_from(out.len()).unwrap().to_be_bytes();
    let member = "4 0 << /Token (new) >>";
    out.extend(format!("3 0 obj\n<< /Type /ObjStm /N 1 /First 4 /Length {} >>\nstream\n{member}\nendstream\nendobj\n", member.len()).bytes());
    let hidden = out.len();
    out.extend(b"5 0 obj\n<< /Type /XRef /Size 6 /W [1 2 1] /Index [3 2] /Length 8 >>\nstream\n");
    out.extend([1, high, low, 0, 2, 0, 3, 0]);
    out.extend(b"\nendstream\nendobj\n");
    let at = out.len();
    let trailer = format!("trailer\n<< /Root 1 0 R /Size 6 /Prev {prev} /XRefStm {} >>\nstartxref\n{at}\n%%EOF\n", hidden - shift);
    out.extend(format!("xref\n0 1\n0000000000 65535 f \n{table}{trailer}").bytes());
    out
}

/// The part of an index that is not there may give a newer object than the one an older section gives: the
/// older one is shown, is not written in its place, and stays in a save that adds to the file.
#[test]
fn an_object_a_lost_part_of_the_index_may_replace_is_not_written() {
    let options = SaveOptions { object_streams: false, ..SaveOptions::default() };
    let catalog = (1, "<< /Type /Catalog /Pages 2 0 R /Extension 4 0 R >>");
    let old = file(&[catalog, PAGES, (4, "<< /Token (old) >>")], "/Size 5");
    let free = "4 1\n0000000000 65535 f \n";
    for (what, bytes) in [
        ("a stream", with_newer_in_stream(&old, 2)),
        ("a hybrid file", with_newer_in_hybrid(&old, "", 0)),
        ("free", with_newer_in_hybrid(&old, free, 0)),
    ] {
        let doc = open(bytes);
        assert!(doc.repair_log().is_empty(), "{what}: {:?}", doc.repair_log());
        assert_eq!(token(&doc.read(ObjRef::new(4, 0)).unwrap()), b"new", "{what}");
        assert!(write_full(&edited(&doc), &options).unwrap().windows(5).any(|w| w == b"(new)"), "{what}");
    }
    let short = with_newer_in_stream(&old, 1);
    let hybrid = with_newer_in_hybrid(&old, "", 2);
    let hidden = with_newer_in_hybrid(&old, free, 2);
    for (what, bytes, shown) in [("a stream", short, true), ("a hybrid file", hybrid, true), ("free", hidden, false)] {
        let doc = open(bytes.clone());
        assert!(doc.revisions().len() == 2 && !doc.repair_log().is_empty(), "{what}: {:?}", doc.repair_log());
        match doc.read(ObjRef::new(4, 0)) {
            Ok(object) => assert!(shown && token(&object) == b"old", "{what}"),
            Err(e) => assert!(!shown && matches!(e, CosError::UnreadableObject { num: 4, .. }), "{what}: {e:?}"),
        }
        let refused = write_full(&doc, &options).unwrap_err();
        assert!(matches!(refused, CosError::UnreadableObject { .. }), "{what}: {refused:?}");
        assert!(doc.clone().update_dict(ObjRef::new(4, 0), |d| d.set(b"Lang".to_vec(), Object::name("en"))).is_err(), "{what}");
        let mut added = doc.clone();
        added.add(Dict::new());
        assert_eq!(&write_incremental(&added, &options).unwrap()[..bytes.len()], &bytes[..], "{what}");
        let mut replaced = doc.clone();
        replaced.set(ObjRef::new(4, 0), Dict::new());
        assert!(matches!(write_incremental(&replaced, &options), Err(CosError::UnreadableObject { num: 4, .. })), "{what}");
    }
}

#[test]
fn an_older_null_does_not_hide_a_newer_object() {
    let old = file(&[(1, "<< /Type /Catalog /Pages 2 0 R /Extension 4 0 R >>"), PAGES, (4, "null")], "/Size 5");
    let doc = open(with_newer_in_stream(&old, 1));
    assert_eq!(*doc.read(ObjRef::new(4, 0)).unwrap(), Object::Null);
    assert!(matches!(write_full(&doc, &SaveOptions::default()), Err(CosError::UnreadableObject { num: 4, .. })));
    assert!(write_full(&open(old), &SaveOptions::default()).is_ok());
}

/// A number the index counts and has no row for is the file's: a new object does not take it.
#[test]
fn a_number_whose_row_is_missing_is_not_given_to_a_new_object() {
    let rows = [0, 0, 0, 255];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut table = rows.to_vec();
    for (num, body) in [(1, "<< /Type /Catalog /Pages 2 0 R /Missing 9 0 R >>"), PAGES] {
        let [high, low] = u16::try_from(out.len()).unwrap().to_be_bytes();
        table.extend([1, high, low, 0]);
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    }
    let at = out.len();
    let [high, low] = u16::try_from(at).unwrap().to_be_bytes();
    table.extend([1, high, low, 0]);
    out.extend(format!("3 0 obj\n<< /Type /XRef /Root 1 0 R /Size 4 /W [1 2 1] /Index [0 12] /Length {} >>\nstream\n", table.len()).bytes());
    out.extend(table);
    out.extend(format!("\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n").bytes());
    let doc = open(out);
    assert_eq!(doc.next_num(), 12);
    assert!(matches!(doc.read(ObjRef::new(9, 0)), Err(CosError::UnreadableObject { num: 9, .. })));
    assert!(matches!(doc.read(ObjRef::new(9, 3)), Err(CosError::UnreadableObject { num: 9, .. })), "nothing says its generation");
    assert_eq!(*doc.read(ObjRef::new(12, 0)).unwrap(), Object::Null);
}

#[test]
fn unique_headers_do_not_prove_a_single_revision() {
    let catalog = (1, "<< /Type /Catalog /Pages 2 0 R /Extension 4 0 R >>");
    let old = without_index(file(&[catalog, PAGES, (4, "<< /Token (old) >>")], "/Size 5"));
    let damaged = String::from_utf8(old).unwrap().replace("startxref", "%").replace("%%EOF", "%").replace("trailer", "%");
    let doc = open(with_newer_stream(damaged.into_bytes(), ""));
    assert_eq!(token(&doc.read(ObjRef::new(4, 0)).unwrap()), b"old");
    assert!(matches!(write_full(&edited(&doc), &SaveOptions::default()), Err(CosError::UnreadableObject { num: 3, .. })));
}

/// Where a revision ends is told by any of the things a save ends with, and by an object defined twice.
#[test]
fn a_revision_ends_at_whatever_is_left_of_its_end() {
    let catalog = (1, "<< /Type /Catalog /Pages 2 0 R /Extension 4 0 R >>");
    let without = |objects: &[(u32, &str)], lost: &[&str]| {
        let mut text = String::from_utf8(without_index(file(objects, "/Size 5"))).unwrap();
        for word in lost {
            assert!(text.contains(word));
            text = text.replace(word, "%");
        }
        open(with_newer_stream(text.into_bytes(), ""))
    };
    let old = (4, "<< /Token (old) >>");
    for (what, doc) in [
        ("no startxref", without(&[catalog, PAGES, old], &["startxref"])),
        ("only the trailer", without(&[catalog, PAGES, old], &["startxref", "%%EOF"])),
        ("only the end of the file", without(&[catalog, PAGES, old], &["startxref", "trailer"])),
        ("an object defined twice", without(&[catalog, PAGES, PAGES, old], &["startxref", "%%EOF", "trailer"])),
    ] {
        assert_eq!(token(&doc.read(ObjRef::new(4, 0)).unwrap()), b"old", "{what}");
        let refused = write_full(&edited(&doc), &SaveOptions::default()).unwrap_err();
        assert!(matches!(refused, CosError::UnreadableObject { num: 3, .. }), "{what}: {refused:?}");
    }
}
