//! A deleted comment is not in the saved file (office-comments-1214, pdf deleted-comment).
//!
//! Kition PDF saves incrementally: the file as opened (or last saved) stays byte for byte and the
//! edits are appended as a new revision. A comment made and deleted before a save, a reply deleted
//! before a save, and everything that belonged to them (pop-up, appearance, the private
//! `/KitionMentions`) must not be in the appended revision: not as an object nothing refers to,
//! and not inside a compressed stream. A comment that was already in the opened file is gone from
//! the saved document (no page lists it, `comment.list` of the reopened file does not answer it),
//! and the appended revision does not repeat its text; its bytes stay in the earlier revision, which
//! an incremental save never rewrites.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::io::Read;

use kition_kit::KitDocument;
use kition_kit::comments::{CommentMembers, Role};
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

/// A mention of `name` at UTF-16 unit `start`, covering "@" + `name`.
fn mention(person: &str, name: &str, start: usize) -> Value {
    json!({ "person": person, "name": name, "start": start, "length": name.encode_utf16().count() + 1 })
}

/// Every way a writer may put `text` into a PDF: as bytes (a literal string in PDFDocEncoding),
/// as UTF-16BE (a text string), and both as hexadecimal strings in either case.
fn spellings(text: &str) -> Vec<Vec<u8>> {
    let plain = text.as_bytes().to_vec();
    let wide: Vec<u8> = text.encode_utf16().flat_map(u16::to_be_bytes).collect();
    let hex = |bytes: &[u8], upper: bool| -> Vec<u8> {
        bytes.iter().map(|b| if upper { format!("{b:02X}") } else { format!("{b:02x}") }).collect::<String>().into_bytes()
    };
    vec![hex(&plain, true), hex(&plain, false), hex(&wide, true), hex(&wide, false), plain, wide]
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// `bytes` and the decoded content of every Flate stream in them (object streams included),
/// found by scanning for `stream` … `endstream` rather than through any cross-reference section,
/// so objects nothing refers to and earlier revisions are searched too.
fn searchable(bytes: &[u8]) -> Vec<Vec<u8>> {
    let mut out = vec![bytes.to_vec()];
    let mut at = 0;
    while let Some(start) = bytes[at..].windows(6).position(|w| w == b"stream").map(|p| at + p) {
        let mut body = start + 6;
        if bytes.get(body) == Some(&b'\r') {
            body += 1;
        }
        if bytes.get(body) == Some(&b'\n') {
            body += 1;
        }
        let Some(end) = bytes[body..].windows(9).position(|w| w == b"endstream").map(|p| body + p) else { break };
        let mut decoded = Vec::new();
        if flate2::read::ZlibDecoder::new(&bytes[body..end]).read_to_end(&mut decoded).is_ok() || !decoded.is_empty() {
            out.push(decoded);
        }
        at = end + 9;
    }
    out
}

/// Whether `bytes` hold `text` in any spelling, in the raw bytes or in a decoded stream.
fn holds(bytes: &[u8], text: &str) -> bool {
    let parts = searchable(bytes);
    spellings(text).iter().any(|needle| parts.iter().any(|part| contains(part, needle)))
}

/// Every comment body of the document, in list order.
fn bodies(doc: &mut PdfDocument) -> Vec<String> {
    let listed = doc.execute("comment.list", json!({})).unwrap();
    listed["threads"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|thread| thread["comments"].as_array().unwrap().clone())
        .map(|c| c["body"].as_str().unwrap().to_owned())
        .collect()
}

/// The thread id of the comment whose first body is `body`.
fn thread_of(doc: &mut PdfDocument, body: &str) -> Value {
    let listed = doc.execute("comment.list", json!({})).unwrap();
    listed["threads"].as_array().unwrap().iter().find(|t| t["comments"][0]["body"] == json!(body)).unwrap_or_else(|| panic!("no {body:?}"))["id"]
        .clone()
}

/// A note on page 1 at `at` with `body` and one mention of `name` at `start`; answers its id.
fn note(doc: &mut PdfDocument, at: [f64; 2], body: &str, person: &str, name: &str, start: usize) -> Value {
    let out =
        doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": at, "body": body, "mentions": [mention(person, name, start)] })).unwrap();
    out["comment"]["id"].clone()
}

/// The file a person opens: one thread that stays and one that this session deletes, each with a
/// mention, saved once.
fn opened_file() -> Vec<u8> {
    let mut doc = PdfDocument::create("Review.pdf", 612, 792).unwrap();
    note(&mut doc, [80.0, 700.0], "Kept thread for @Ada", "user:ada", "Ada", 16);
    note(&mut doc, [80.0, 600.0], "Earlier Wolfram text for @Odile Brask", "user:odile", "Odile Brask", 25);
    doc.save(None).unwrap()
}

#[test]
fn a_comment_deleted_before_saving_is_not_in_the_saved_file() {
    let original = opened_file();
    let mut doc = PdfDocument::open("Review.pdf", &original).unwrap();

    // A note with a mention and a reply with its own mention, then the whole thread deleted.
    let gone = note(&mut doc, [300.0, 500.0], "Zephyrine quokka 4417 for @Quillon Vex", "user:quillon", "Quillon Vex", 26);
    doc.execute(
        "comment.reply",
        json!({ "id": gone, "body": "Marzipan reply 9031 to @Tamsin Holt", "mentions": [mention("user:tamsin", "Tamsin Holt", 23)] }),
    )
    .unwrap();
    // A highlight with a comment on it, deleted.
    let highlight = doc
        .execute(
            "comment.add",
            json!({ "page": 1, "kind": "highlight", "quads": [[100, 100, 300, 100, 100, 120, 300, 120]], "body": "Highlighted Xylander 5520" }),
        )
        .unwrap()["comment"]["id"]
        .clone();
    // A reply deleted from a thread that stays.
    let kept = thread_of(&mut doc, "Kept thread for @Ada");
    let reply = doc
        .execute(
            "comment.reply",
            json!({ "id": kept, "body": "Withdrawn Pelagia 6684 by @Ursel Kamp", "mentions": [mention("user:ursel", "Ursel Kamp", 26)] }),
        )
        .unwrap()["comment"]["id"]
        .clone();
    doc.execute("comment.reply", json!({ "id": kept, "body": "Stays as a reply" })).unwrap();

    doc.execute("comment.delete", json!({ "id": gone })).unwrap();
    doc.execute("comment.delete", json!({ "id": highlight })).unwrap();
    doc.execute("comment.delete", json!({ "id": kept, "comment": reply })).unwrap();
    // The thread that was in the opened file, deleted.
    let earlier = thread_of(&mut doc, "Earlier Wolfram text for @Odile Brask");
    doc.execute("comment.delete", json!({ "id": earlier })).unwrap();
    assert_eq!(bodies(&mut doc), ["Kept thread for @Ada", "Stays as a reply"]);

    let saved = doc.save(None).unwrap();
    assert!(saved.starts_with(&original), "Kition PDF saves incrementally: the opened file's bytes come first");

    // Made and deleted in this session: nowhere in the saved file, its mentions neither.
    for text in [
        "Zephyrine quokka 4417",
        "Quillon Vex",
        "user:quillon",
        "Marzipan reply 9031",
        "Tamsin Holt",
        "user:tamsin",
        "Highlighted Xylander 5520",
        "Withdrawn Pelagia 6684",
        "Ursel Kamp",
        "user:ursel",
    ] {
        assert!(!holds(&saved, text), "the saved file still holds {text:?}, which was deleted before saving");
    }
    // In the opened file and deleted: the appended revision does not repeat it; the opened file's
    // own bytes keep it (an incremental save never rewrites them).
    let appended = &saved[original.len()..];
    for text in ["Earlier Wolfram text", "Odile Brask"] {
        assert!(holds(&original, text), "the opened file holds {text:?}");
        assert!(!holds(appended, text), "the appended revision repeats {text:?}, which was deleted");
    }
    // A PDF holds no user id (KitCommon CM-C13): the mentioned person's is kept beside the file.
    assert!(!holds(&saved, "user:odile"), "the saved file holds a user id");
    // What stays is saved.
    assert!(holds(&saved, "Kept thread for @Ada") && holds(&saved, "Stays as a reply"));

    let mut reopened = PdfDocument::open("Review.pdf", &saved).unwrap();
    assert_eq!(bodies(&mut reopened), ["Kept thread for @Ada", "Stays as a reply"], "the reopened file lists only what stays");
}

#[test]
fn undoing_a_deletion_after_a_save_brings_the_comment_back_into_the_next_save() {
    let original = opened_file();
    let mut doc = PdfDocument::open("Review.pdf", &original).unwrap();
    let gone = note(&mut doc, [300.0, 500.0], "Zephyrine quokka 4417 for @Quillon Vex", "user:quillon", "Quillon Vex", 26);
    doc.execute("comment.delete", json!({ "id": gone })).unwrap();
    let saved = doc.save(None).unwrap();
    doc.mark_saved();
    assert!(!holds(&saved, "Zephyrine quokka 4417"), "deleted before the save");

    doc.execute("edit.undo", json!({})).unwrap();
    assert!(bodies(&mut doc).iter().any(|b| b == "Zephyrine quokka 4417 for @Quillon Vex"), "undo brings the comment back");
    let again = doc.save(None).unwrap();
    assert!(holds(&again, "Zephyrine quokka 4417"), "a comment back by undo is saved");
    // Its mention is the session's again (a PDF holds no user id, KitCommon CM-C13).
    assert!(!holds(&again, "user:quillon"), "the saved file holds a user id");
    let listed = doc.execute("comment.list", json!({})).unwrap();
    let mentioned: Vec<&Value> = listed["threads"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|thread| thread["comments"].as_array().unwrap())
        .filter(|c| c["body"] == "Zephyrine quokka 4417 for @Quillon Vex")
        .flat_map(|c| c["mentions"].as_array().into_iter().flatten())
        .map(|m| &m["person"])
        .collect();
    assert_eq!(mentioned, [&json!("user:quillon")], "a comment back by undo has its mentions: {listed}");
    let mut reopened = PdfDocument::open("Review.pdf", &again).unwrap();
    assert!(bodies(&mut reopened).iter().any(|b| b == "Zephyrine quokka 4417 for @Quillon Vex"));
}

/// A PDF with a comment of Ann's and `replies` replies, each to the one before and the last one Bo's, threaded by
/// reference as any program threads them, and with an id of its own on each when `named`.
fn threaded(replies: usize, named: bool) -> Vec<u8> {
    use kition_pdf_cos::{Dict, ObjRef, Object, PdfString, SaveOptions, write_full};
    let blank = PdfDocument::create("Threaded.pdf", 612, 792).unwrap().save(None).unwrap();
    let mut cos = kition_pdf_cos::Document::open(std::sync::Arc::new(blank)).unwrap();
    let mut entries = Vec::new();
    let mut parent: Option<ObjRef> = None;
    for at in 0..=replies {
        let mut comment = Dict::new();
        comment.set(b"Type".to_vec(), Object::name("Annot"));
        comment.set(b"Subtype".to_vec(), Object::name("Text"));
        comment.set(b"Rect".to_vec(), Object::Array([100, 600, 120, 620].map(Object::Int).to_vec()));
        comment.set(b"Contents".to_vec(), PdfString::text(&format!("comment {at}")));
        comment.set(b"T".to_vec(), PdfString::text(if at == replies { "Bo" } else { "Ann" }));
        if named {
            comment.set(b"NM".to_vec(), PdfString::text(&format!("n{at}")));
        }
        if let Some(parent) = parent {
            comment.set(b"IRT".to_vec(), Object::Ref(parent));
        }
        let made = cos.add(Object::Dict(comment));
        entries.push(Object::Ref(made));
        parent = Some(made);
    }
    let catalog = cos.get(cos.root().unwrap()).as_dict().unwrap().clone();
    let pages = cos.get(catalog.reference(b"Pages").unwrap()).as_dict().unwrap().clone();
    let page = cos.resolve(pages.get(b"Kids").unwrap()).as_array().unwrap()[0].as_ref().unwrap();
    cos.update_dict(page, |page| page.set(b"Annots".to_vec(), Object::Array(entries))).unwrap();
    write_full(&cos, &SaveOptions::default()).unwrap()
}

/// Deleting a comment takes every reply under it, however deep and whether or not the comments have ids: so the thread
/// shows them all, and one who may only comment deletes none that has somebody else's among them.
#[test]
fn unseen_descendant_refuses_delete() {
    for (replies, named) in [(70, true), (70, false), (1, false)] {
        let mut doc = PdfDocument::open("Threaded.pdf", &threaded(replies, named)).unwrap();
        let listed = doc.execute("comment.list", json!({})).unwrap()["threads"].clone();
        assert_eq!(listed.as_array().unwrap().len(), 1, "{listed}");
        let bodies: Vec<&Value> = listed[0]["comments"].as_array().unwrap().iter().map(|comment| &comment["body"]).collect();
        assert_eq!(bodies, (0..=replies).map(|at| json!(format!("comment {at}"))).collect::<Vec<_>>().iter().collect::<Vec<_>>());
        doc.set_comment_name("Ann");
        doc.set_comment_role(Role::Comment);
        let refused = doc.execute("comment.delete", json!({ "id": listed[0]["id"] })).unwrap_err();
        assert!(refused.contains("only its author changes it"), "{refused}");
        let second = &listed[0]["comments"][1]["id"];
        let refused = doc.execute("comment.delete", json!({ "id": listed[0]["id"], "comment": second })).unwrap_err();
        assert!(refused.contains("only its author changes it"), "{refused}");
        assert_eq!(doc.execute("comment.list", json!({})).unwrap()["threads"], listed, "every reply stays");
        // One who may edit deletes the thread, with all of it.
        doc.set_comment_role(Role::Edit);
        doc.execute("comment.delete", json!({ "id": listed[0]["id"] })).unwrap();
        let mut saved = PdfDocument::open("Threaded.pdf", &doc.save(None).unwrap()).unwrap();
        assert_eq!(saved.execute("file.properties", json!({})).unwrap()["annotations"].as_array().map_or(0, Vec::len), 0);
    }
}

/// Some programs answer the pop-up of a comment. Deleting the comment takes that reply from the page too, so one who may
/// only comment does not delete it when the reply is somebody else's. Moving the comment leaves the reply as it is, and
/// so does deleting it when the reply is written in the page's list itself or is on another page.
#[test]
fn a_reply_to_a_popup_refuses_delete() {
    let file = |annots: [&str; 2]| {
        let reply = "<< /Type /Annot /Subtype /Text /Rect [100 600 120 620] /Contents (hers) /T (Bo) /IRT 6 0 R >>";
        let page = |annots: &str| format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots {} >>", annots.replace("reply", reply));
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".into(),
            page(annots[0]),
            page(annots[1]),
            "<< /Type /Annot /Subtype /Text /Rect [100 600 120 620] /Contents (mine) /T (Ann) /Popup 6 0 R >>".into(),
            "<< /Type /Annot /Subtype /Popup /Rect [200 600 300 700] /Parent 5 0 R >>".into(),
            reply.into(),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut rows = String::new();
        for (i, object) in objects.iter().enumerate() {
            rows.push_str(&format!("{:010} 00000 n \n", out.len()));
            out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 8\n0000000000 65535 f \n{rows}trailer\n<< /Size 8 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
        out
    };
    let all = ["mine", "hers"];
    let mut doc = PdfDocument::open("Pop-up.pdf", &file(["[5 0 R 6 0 R 7 0 R]", "[]"])).unwrap();
    doc.set_comment_name("Ann");
    doc.set_comment_role(Role::Comment);
    let id = thread_of(&mut doc, all[0]);
    let refused = doc.execute("comment.delete", json!({ "id": id })).unwrap_err();
    assert!(refused.contains("only its author changes it"), "{refused}");
    assert_eq!(bodies(&mut doc), all);
    doc.execute("comment.move", json!({ "id": id, "anchor": { "point": { "x": 110, "y": 110 } } })).unwrap();
    assert_eq!(bodies(&mut doc), all);
    doc.set_comment_role(Role::Edit);
    let id = thread_of(&mut doc, all[0]);
    doc.execute("comment.delete", json!({ "id": id })).unwrap();
    assert!(bodies(&mut doc).is_empty());
    for annots in [["[5 0 R 6 0 R reply]", "[]"], ["[5 0 R 6 0 R]", "[7 0 R]"]] {
        let mut doc = PdfDocument::open("Pop-up.pdf", &file(annots)).unwrap();
        doc.set_comment_name("Ann");
        doc.set_comment_role(Role::Comment);
        let id = thread_of(&mut doc, all[0]);
        doc.execute("comment.delete", json!({ "id": id })).unwrap();
        assert_eq!(bodies(&mut doc), all[1..], "{annots:?}");
    }
}

/// A pop-up that does not say whose it is may be the comment's all the same. One who may only comment does not delete the
/// comment while somebody else's reply to the pop-up would lose what it answers: both stay. Their own replies hinder
/// nothing, and one who may edit deletes the comment, with the pop-up and without the reply.
#[test]
fn a_reply_to_a_popup_of_nobody_refuses_delete() {
    let file = |parent: &str, writer: &str| {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [4 0 R 5 0 R 6 0 R] >>".into(),
            "<< /Type /Annot /Subtype /Text /Rect [100 600 120 620] /Contents (first) /T (Ann) /Popup 5 0 R >>".into(),
            format!("<< /Type /Annot /Subtype /Popup /Rect [200 600 300 700] {parent} >>"),
            format!("<< /Type /Annot /Subtype /Text /Rect [100 600 120 620] /Contents (answer) /T ({writer}) /IRT 5 0 R >>"),
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut rows = String::new();
        for (i, object) in objects.iter().enumerate() {
            rows.push_str(&format!("{:010} 00000 n \n", out.len()));
            out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 7\n0000000000 65535 f \n{rows}trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
        out
    };
    let opened = |parent: &str, writer: &str| {
        let mut doc = PdfDocument::open("Pop-up.pdf", &file(parent, writer)).unwrap();
        doc.set_comment_name("Ann");
        doc.set_comment_role(Role::Comment);
        let id = thread_of(&mut doc, "first");
        (doc, id)
    };
    // It says nothing, and it names what is not there.
    for parent in ["", "/Parent 90 0 R"] {
        let (mut doc, id) = opened(parent, "Bo");
        for (command, params) in
            [("comment.delete", json!({ "id": id })), ("edit.batch", json!({ "steps": [{ "command": "comment.delete", "params": { "id": id } }] }))]
        {
            let refused = doc.execute(command, params).unwrap_err();
            assert!(refused.contains("only its author changes it"), "{parent:?} {command}: {refused}");
            assert_eq!(bodies(&mut doc), ["first", "answer"], "{parent:?} {command}");
        }
        doc.set_comment_role(Role::Edit);
        doc.execute("comment.delete", json!({ "id": id })).unwrap();
        assert_eq!(bodies(&mut doc), ["answer"], "{parent:?}");
    }
    let (mut doc, id) = opened("", "Ann");
    doc.execute("comment.delete", json!({ "id": id })).unwrap();
    assert_eq!(bodies(&mut doc), ["answer"]);
}

/// Two comments have the same pop-up, which the page does not list and which says that it is the first one's; two replies
/// answer it. The deletion of both comments and of one of the replies is all or nothing: the first takes that reply too,
/// so the second step fails and every comment stays. This guards how it was already; the leases that such a deletion
/// takes are checked in `collab/locations.rs`.
#[test]
fn several_comments_with_one_popup_are_deleted_all_or_none() {
    let annot = |words: &str, more: &str| {
        format!("<< /Type /Annot /Subtype /Text /Rect [100 600 120 620] /Contents ({words}) /NM ({words}) /T (Ann) {more} >>")
    };
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R 7 0 R 8 0 R 9 0 R] >>".into(),
        "<< /Length 0 >>\nstream\n\nendstream".into(),
        annot("n5", "/Popup 6 0 R"),
        "<< /Type /Annot /Subtype /Popup /Rect [200 600 300 700] /Parent 5 0 R >>".into(),
        annot("n7", "/IRT 6 0 R"),
        annot("n8", "/Popup 6 0 R"),
        annot("n9", "/IRT 6 0 R"),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows = String::new();
    for (i, object) in objects.iter().enumerate() {
        rows.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 10\n0000000000 65535 f \n{rows}trailer\n<< /Size 10 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    let mut doc = PdfDocument::open("Pop-up.pdf", &out).unwrap();
    let steps: Vec<Value> =
        ["n5", "n7", "n8"].iter().map(|id| json!({ "command": "comment.delete", "params": { "id": format!("thread:{id}") } })).collect();
    assert!(doc.execute("edit.batch", json!({ "steps": steps })).is_err());
    assert_eq!(bodies(&mut doc), ["n5", "n7", "n8", "n9"]);
}
