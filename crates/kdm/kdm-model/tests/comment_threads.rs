//! Comment threads (KitModel M23) read from a PDF's annotations, and the values the object model
//! writes (KitModel M28, M29): no `null`, ISO 8601 dates, colours, and frames in the view space
//! of the thread anchors.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use std::sync::Arc;

use common::{edit, first, repo_pdfs};
use kdm_model::projection::{Projection, colour, iso_date, project};
use kition_kit::kdm::comment::threads;
use kition_pdf_annot::{Meta, ReviewState};
use kition_pdf_cos::{Document, ObjRef, Object, PdfString};
use serde_json::{Value, json};

/// A PDF written by hand, its cross-reference table counted: two pages (the second 600 × 400 and
/// turned a quarter), a highlight with a reply, a reply to that reply and an `Accepted` state
/// reply; a grey note with a check reply; a CMYK square with no name, author or date; a grey
/// link; a text field; a bookmark that goes nowhere; and a note on the turned page.
fn annotated() -> Document {
    let objects: Vec<(u32, &str)> = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R /AcroForm << /Fields [40 0 R] >> >>"),
        (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 20 0 R 40 0 R] >>"),
        (4, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 400] /Rotate 90 /Annots [17 0 R] >>"),
        (5, "<< /Type /Outlines /First 30 0 R /Last 30 0 R /Count 1 >>"),
        (
            10,
            "<< /Type /Annot /Subtype /Highlight /NM (hl) /T (Ada) /Contents (Check this) /M (D:20261120100000+01'00') \
             /Rect [72 700 200 720] /QuadPoints [72 720 200 720 72 700 200 700] /C [1 1 0] /CA 0.5 >>",
        ),
        (11, "<< /Type /Annot /Subtype /Text /NM (r1) /IRT 10 0 R /T (Bob) /Contents (Agreed) /M (D:20261120113000Z) /Rect [72 700 92 720] >>"),
        (
            12,
            "<< /Type /Annot /Subtype /Text /NM (s1) /IRT 10 0 R /T (Bob) /Contents (Accepted set by Bob) /State (Accepted) /StateModel (Review) \
             /M (D:20261120113500Z) /Rect [72 700 92 720] >>",
        ),
        (13, "<< /Type /Annot /Subtype /Text /NM (r2) /IRT 11 0 R /T (Ada) /Contents (Thanks) /M (D:20261121) /Rect [72 700 92 720] >>"),
        (14, "<< /Type /Annot /Subtype /Text /NM (n1) /T (Cy) /Contents (A note) /M (D:20261121083000-05'00') /Rect [300 500 320 520] /C [0.5] >>"),
        (15, "<< /Type /Annot /Subtype /Text /NM (m1) /IRT 14 0 R /T (Cy) /State (Marked) /StateModel (Marked) /Rect [300 500 320 520] >>"),
        (16, "<< /Type /Annot /Subtype /Square /Rect [100 100 200 150] /C [0 0 0 1] /IC [0 1 0] /F 128 /BS << /W 2 >> >>"),
        (17, "<< /Type /Annot /Subtype /Text /NM (p2) /Contents (Turned) /M (D:2026) /Rect [100 50 140 70] >>"),
        (20, "<< /Type /Annot /Subtype /Link /NM (l1) /Rect [10 10 50 30] /A << /S /URI /URI (https://example.com) >> /C [0.25] >>"),
        (30, "<< /Title (Nowhere) /Parent 5 0 R >>"),
        (40, "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /Rect [72 600 300 624] /P 3 0 R >>"),
    ];
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let size = objects.iter().map(|(num, _)| *num).max().unwrap() + 1;
    let mut offsets = vec![None; size as usize];
    for (num, body) in &objects {
        offsets[*num as usize] = Some(bytes.len());
        bytes.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref = bytes.len();
    bytes.extend_from_slice(format!("xref\n0 {size}\n").as_bytes());
    for offset in &offsets {
        match offset {
            Some(at) => bytes.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes()),
            None => bytes.extend_from_slice(b"0000000000 65535 f \n"),
        }
    }
    bytes.extend_from_slice(format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    let mut doc = Document::open(Arc::new(bytes)).unwrap();
    // The highlight's author's identity, as the session writes it while the document is open (a
    // file holds none).
    doc.update_dict(ObjRef::new(10, 0), |d| d.set(b"KitionAuthor".to_vec(), Object::String(PdfString::literal(b"user:ada".to_vec())))).unwrap();
    doc
}

/// The threads as the `comment.*` tools answer them (without the kit's own members): every
/// comment has an author, empty when the file names none (the comments part requires one).
fn tool_threads(objects: &Projection) -> Value {
    Value::Array(objects.threads.iter().map(|thread| thread.tool_json()).collect())
}

/// A comment annotation's fields, by its id.
fn annotation(objects: &Projection, id: &str) -> Value {
    let (_, _, comment) = objects.comment(id).unwrap_or_else(|| panic!("no annotation {id}"));
    Value::Object(comment.fields.clone())
}

#[test]
fn threads_hold_the_annotation_its_replies_and_the_last_review_state() {
    let objects = project(&annotated());
    assert_eq!(
        tool_threads(&objects),
        json!([
            {
                "id": "thread:hl",
                "anchor": { "page": "page:p3", "point": { "x": 72, "y": 72 }, "label": "Page 1" },
                "resolved": true,
                "comments": [
                    { "id": "comment:hl", "author": "user:ada", "name": "Ada", "body": "Check this", "created": "2026-11-20T09:00:00Z" },
                    { "id": "comment:r1", "author": "Bob", "name": "Bob", "body": "Agreed", "created": "2026-11-20T11:30:00Z" },
                    { "id": "comment:r2", "author": "Ada", "name": "Ada", "body": "Thanks", "created": "2026-11-21T00:00:00Z" }
                ]
            },
            {
                "id": "thread:n1",
                "anchor": { "page": "page:p3", "point": { "x": 300, "y": 272 }, "label": "Page 1" },
                "resolved": false,
                "comments": [
                    { "id": "comment:n1", "author": "Cy", "name": "Cy", "body": "A note", "created": "2026-11-21T13:30:00Z" }
                ]
            },
            {
                "id": "thread:a16",
                "anchor": { "page": "page:p3", "point": { "x": 100, "y": 642 }, "label": "Page 1" },
                "resolved": false,
                "comments": [
                    { "id": "comment:a16", "author": "", "body": "" }
                ]
            },
            {
                "id": "thread:p2",
                "anchor": { "page": "page:p4", "point": { "x": 50, "y": 100 }, "label": "Page 2" },
                "resolved": false,
                "comments": [
                    { "id": "comment:p2", "author": "", "body": "Turned", "created": "2026-01-01T00:00:00Z" }
                ]
            }
        ])
    );
    // The thread's state and check mark, and its rectangle in view space (the turned page's
    // rectangle turned with it).
    let thread = |id: &str| objects.thread(id).unwrap_or_else(|| panic!("no thread {id}"));
    assert_eq!((thread("hl").review_state.as_deref(), thread("hl").marked), (Some("Accepted"), false));
    assert_eq!((thread("n1").review_state.as_deref(), thread("n1").marked), (None, true));
    assert_eq!(thread("hl").rect, [72.0, 72.0, 200.0, 92.0]);
    assert_eq!(thread("p2").rect, [50.0, 100.0, 70.0, 140.0]);
    // The object model's fields of each thread: its anchor, whether it is resolved, its annotation.
    assert_eq!(
        Value::Object(thread("hl").fields.clone()),
        json!({ "anchor": { "page": "page:p3", "point": { "x": 72, "y": 72 }, "label": "Page 1" }, "resolved": true, "annotation": "comment:hl", "id": "hl" })
    );
    assert_eq!(
        Value::Object(thread("hl").comments[1].fields.clone()),
        json!({ "author": "Bob", "name": "Bob", "body": "Agreed", "created": "2026-11-20T11:30:00Z", "annotation": "comment:r1" })
    );
}

#[test]
fn annotations_leave_out_what_they_do_not_have() {
    let objects = project(&annotated());
    assert_eq!(
        annotation(&objects, "hl"),
        json!({
            "id": "hl", "kind": "highlight", "body": "Check this", "author": "user:ada", "name": "Ada",
            "modified": "2026-11-20T09:00:00Z", "frame": { "x": 72, "y": 72, "width": 128, "height": 20 }, "color": { "rgb": "#FFFF00" }, "opacity": 0.5,
            "locked": false, "reviewState": "accepted", "marked": false
        })
    );
    assert_eq!(
        annotation(&objects, "s1"),
        json!({
            "id": "s1", "kind": "note", "body": "Accepted set by Bob", "author": "Bob", "name": "Bob",
            "modified": "2026-11-20T11:35:00Z", "frame": { "x": 72, "y": 72, "width": 20, "height": 20 }, "locked": false, "replyTo": "comment:hl", "state": "accepted",
            "marked": false
        })
    );
    assert_eq!(
        annotation(&objects, "n1"),
        json!({
            "id": "n1", "kind": "note", "body": "A note", "author": "Cy", "name": "Cy",
            "modified": "2026-11-21T13:30:00Z", "frame": { "x": 300, "y": 272, "width": 20, "height": 20 }, "color": { "gray": 0.5 }, "locked": false, "marked": true
        })
    );
    assert_eq!(
        annotation(&objects, "a16"),
        json!({
            "id": "a16", "kind": "rectangle", "body": "", "frame": { "x": 100, "y": 642, "width": 100, "height": 50 }, "color": { "cmyk": [0, 0, 0, 1] },
            "fill": { "rgb": "#00FF00" }, "strokeWidth": 2, "locked": true, "marked": false
        })
    );
    let page = &objects.pages[0];
    let link = &page.links[0].fields;
    assert_eq!((link["url"].clone(), link.get("toPage"), link.get("other")), (json!("https://example.com"), None, None));
    assert_eq!(link["color"], json!({ "gray": 0.25 }));
    assert_eq!(link["frame"], json!({ "x": 10, "y": 762, "width": 40, "height": 20 }));
    assert!(page.fields.get("label").is_none(), "a file without page labels gives no label: {:?}", page.fields);
    let widget = &objects.field("Name").unwrap().fields["widgets"][0];
    assert_eq!(widget["frame"], json!({ "x": 72, "y": 168, "width": 228, "height": 24 }));
    assert!(widget.get("state").is_none() && widget.get("onState").is_none(), "{widget}");
    let field = &objects.field("Name").unwrap().fields;
    assert!(field.get("maxLength").is_none() && field.get("label").is_none(), "{field:?}");
    assert_eq!(objects.bookmarks[0].fields.get("page"), None, "a bookmark that goes nowhere has no page");
}

/// Every `null` in a value, by its path.
fn nulls(value: &Value, path: &str, out: &mut Vec<String>) {
    match value {
        Value::Null => out.push(path.to_owned()),
        Value::Array(items) => items.iter().enumerate().for_each(|(at, item)| nulls(item, &format!("{path}[{at}]"), out)),
        Value::Object(members) => members.iter().for_each(|(key, item)| nulls(item, &format!("{path}.{key}"), out)),
        _ => {}
    }
}

/// Every value of a projection, by the object that holds it.
fn every_value(objects: &Projection) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for page in &objects.pages {
        out.push((format!("page {}", page.id), Value::Object(page.fields.clone())));
        out.extend(page.comments.iter().map(|comment| (format!("annotation {}", comment.id), Value::Object(comment.fields.clone()))));
        out.extend(page.links.iter().map(|link| (format!("link {}", link.id), Value::Object(link.fields.clone()))));
    }
    out.extend(objects.fields.iter().map(|field| (format!("field {}", field.id), Value::Object(field.fields.clone()))));
    out.extend(objects.all_bookmarks().into_iter().map(|bookmark| (format!("bookmark {}", bookmark.id), Value::Object(bookmark.fields.clone()))));
    for thread in &objects.threads {
        out.push((format!("thread {}", thread.id), Value::Object(thread.fields.clone())));
        out.push((format!("thread {} as the tools answer it", thread.id), thread.tool_json()));
        out.extend(thread.comments.iter().map(|comment| (format!("comment {}", comment.id), Value::Object(comment.fields.clone()))));
    }
    out
}

#[test]
fn no_projected_value_is_null() {
    let mut documents = vec![("annotated".to_owned(), annotated())];
    for path in repo_pdfs() {
        let bytes = std::fs::read(&path).unwrap();
        documents.push((path.display().to_string(), Document::open(Arc::new(bytes)).unwrap()));
    }
    let mut found = Vec::new();
    for (name, doc) in &documents {
        let objects = project(doc);
        assert!(!objects.pages.is_empty(), "{name} has pages");
        for (holder, value) in every_value(&objects) {
            nulls(&value, &format!("{name}: {holder}"), &mut found);
        }
    }
    assert!(found.is_empty(), "null values: {found:#?}");
}

#[test]
fn the_kdm_state_holds_the_threads_the_shared_reader_reads() {
    let doc = annotated();
    let mut session = first(&doc);
    let read = |session: &kdm_model::PdfSession| -> Vec<Value> {
        threads(session.kdm_state())
            .unwrap()
            .into_iter()
            .map(|thread| {
                let comments: Vec<Value> = thread
                    .comments
                    .iter()
                    .map(|comment| json!({ "author": comment.author, "name": comment.name, "body": comment.body, "created": comment.created }))
                    .collect();
                json!({ "anchor": thread.anchor, "resolved": thread.resolved, "comments": comments })
            })
            .collect()
    };
    // The shared reader orders threads by when their first comment was made (an undated one first).
    assert_eq!(
        read(&session),
        [
            json!({
                "anchor": { "page": "page:p3", "point": { "x": 100, "y": 642 }, "label": "Page 1" },
                "resolved": false,
                "comments": [{ "author": "", "name": null, "body": "", "created": null }]
            }),
            json!({
                "anchor": { "page": "page:p4", "point": { "x": 50, "y": 100 }, "label": "Page 2" },
                "resolved": false,
                "comments": [{ "author": "", "name": null, "body": "Turned", "created": "2026-01-01T00:00:00Z" }]
            }),
            json!({
                "anchor": { "page": "page:p3", "point": { "x": 72, "y": 72 }, "label": "Page 1" },
                "resolved": true,
                "comments": [
                    { "author": "user:ada", "name": "Ada", "body": "Check this", "created": "2026-11-20T09:00:00Z" },
                    { "author": "Bob", "name": "Bob", "body": "Agreed", "created": "2026-11-20T11:30:00Z" },
                    { "author": "Ada", "name": "Ada", "body": "Thanks", "created": "2026-11-21T00:00:00Z" }
                ]
            }),
            json!({
                "anchor": { "page": "page:p3", "point": { "x": 300, "y": 272 }, "label": "Page 1" },
                "resolved": false,
                "comments": [{ "author": "Cy", "name": "Cy", "body": "A note", "created": "2026-11-21T13:30:00Z" }]
            }),
        ]
    );
    // A reply and a new review state reach the KDM state's threads with the edit that makes them.
    let meta = Meta { date: Some("D:20261122100000Z".into()), id: "r3".into(), author_id: None };
    edit(&mut session, |doc| {
        kition_pdf_annot::add_reply(doc, 0, 4, "Seen", "Dee", &meta).unwrap();
    });
    let reopen = Meta { date: Some("D:20261122110000Z".into()), id: "s2".into(), author_id: None };
    edit(&mut session, |doc| {
        kition_pdf_annot::set_review_state(doc, 0, 0, ReviewState::None, "Dee", &reopen).unwrap();
    });
    let now = read(&session);
    assert_eq!(now[2]["resolved"], json!(false), "a later None reopens the thread: {now:?}");
    assert_eq!(
        now[3]["comments"],
        json!([
            { "author": "Cy", "name": "Cy", "body": "A note", "created": "2026-11-21T13:30:00Z" },
            { "author": "Dee", "name": "Dee", "body": "Seen", "created": "2026-11-22T10:00:00Z" }
        ])
    );
    // The KDM state holds what the document projects, field for field.
    assert!(!kdm_model::projection::differs(session.kdm_state(), session.document(), session.model().ids()));
    // Undo takes the reply out of its thread again.
    assert!(session.undo().unwrap().0);
    assert!(session.undo().unwrap().0);
    assert_eq!(read(&session), read(&first(&doc)));
}

#[test]
fn pdf_dates_read_as_iso_8601_in_utc() {
    for (pdf, iso) in [
        ("D:20261120100000Z", Some("2026-11-20T10:00:00Z")),
        ("D:20261120100000+01'00'", Some("2026-11-20T09:00:00Z")),
        ("D:20261120100000-05'30'", Some("2026-11-20T15:30:00Z")),
        ("D:20261231233000-01'00", Some("2027-01-01T00:30:00Z")),
        ("D:20260301003000+02'00'", Some("2026-02-28T22:30:00Z")),
        ("D:20240229", Some("2024-02-29T00:00:00Z")),
        ("D:2026", Some("2026-01-01T00:00:00Z")),
        ("20261120", Some("2026-11-20T00:00:00Z")),
        ("D:20261120100000", Some("2026-11-20T10:00:00Z")),
        ("D:20250229", None),
        ("D:20261320", None),
        ("D:202611201", None),
        ("2026-11-20 10:00", None),
        ("yesterday", None),
        ("", None),
    ] {
        assert_eq!(iso_date(pdf).as_deref(), iso, "{pdf}");
    }
}

#[test]
fn colours_are_one_object_told_apart_by_its_member() {
    assert_eq!(colour(&[1.0, 0.5, 0.0]), Some(json!({ "rgb": "#FF8000" })));
    assert_eq!(colour(&[0.5]), Some(json!({ "gray": 0.5 })));
    assert_eq!(colour(&[0.1, 0.2, 0.3, 1.5]), Some(json!({ "cmyk": [0.1, 0.2, 0.3, 1] })));
    assert_eq!(colour(&[]), None, "an empty colour is transparent");
    assert_eq!(colour(&[0.1, 0.2]), None);
}
