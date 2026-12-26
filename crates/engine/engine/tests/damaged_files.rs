//! What an edit does to a damaged file: a file with an object that cannot be read is not saved
//! without it, and a file that numbers its objects to the limit keeps them all.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_pdf_cos::{Document, ObjRef};
use kition_pdf_engine::{DocId, Edit, FillMark, NewAnnotation, Protection, Session, Shape, Style, Watermark, rect_quad};

const CONTENT: &str = "1 0 0 rg 20 20 60 60 re f";

/// A page with a red square, and `more` objects, one of them instead of the page's own where it has
/// its number. The trailer says `size`, and `startxref` is where the cross-reference table is, or
/// nowhere.
fn file(more: &[(u32, &str)], size: &str, indexed: bool) -> Arc<Vec<u8>> {
    let content = format!("<< /Length {} >>\nstream\n{CONTENT}\nendstream", CONTENT.len());
    let mut objects = vec![
        (1, "<< /Type /Catalog /Pages 2 0 R /Extension 5 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents 4 0 R >>"),
        (4, content.as_str()),
    ];
    objects.retain(|(num, _)| more.iter().all(|(other, _)| other != num));
    objects.extend(more);
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows = String::from("xref\n0 1\n0000000000 65535 f \n");
    for (num, body) in objects {
        rows.push_str(&format!("{num} 1\n{:010} 00000 n \n", out.len()));
        out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    }
    let xref = if indexed { out.len() } else { 0 };
    out.extend(format!("{rows}trailer\n<< /Root 1 0 R /Size {size} >>\nstartxref\n{xref}\n%%EOF\n").bytes());
    Arc::new(out)
}

fn mark() -> Edit {
    comment(Shape::Mark { rect: [20.0, 40.0, 40.0, 60.0], mark: FillMark::Check })
}

fn comment(shape: Shape) -> Edit {
    let style = Style::default_for(&shape);
    Edit::AddAnnotation(NewAnnotation { page: 0, shape, style, contents: String::new(), author: "Test".into() })
}

fn open(bytes: &Arc<Vec<u8>>) -> (Session, DocId) {
    let mut session = Session::new();
    let id = session.open("damaged.pdf", None, bytes.clone(), None).unwrap();
    (session, id)
}

#[test]
fn an_edit_that_would_lose_an_unreadable_object_is_refused_with_its_number() {
    let bytes = file(&[(5, "<< /Token (kept) /Key <48ZZ> >>")], "6", false);
    let (mut session, id) = open(&bytes);
    let doc = session.get(id).unwrap();
    assert_eq!(doc.info.pages.len(), 1, "the document is shown");
    // Said when it opens: no edit of it could be saved, whichever it is.
    let reason = doc.read_only_reason.clone().unwrap();
    assert!(reason.starts_with("object 5 is in the file but could not be read"), "{reason}");
    assert!(!doc.editable());
    let refused = session.apply(id, mark()).unwrap_err().to_string();
    assert!(refused.contains("object 5 is in the file but could not be read"), "{refused}");
    let doc = session.get(id).unwrap();
    assert!(!doc.dirty && doc.can_undo().is_none(), "nothing was changed");
    assert_eq!(session.save_bytes(id).unwrap(), bytes);
    // Its pages can still be copied out: they do not use the object.
    let copy = Document::open(session.extract(id, &[0]).unwrap()).unwrap();
    assert_eq!(kition_pdf_organize::page_count(&copy).unwrap(), 1);

    // An edit is appended to a file with an intact index, so there the object stays where it is.
    let bytes = file(&[(5, "<< /Token (kept) /Key <48ZZ> >>")], "6", true);
    let (mut session, id) = open(&bytes);
    assert_eq!(session.get(id).unwrap().read_only_reason, None);
    session.apply(id, mark()).unwrap();
    assert!(session.save_bytes(id).unwrap().starts_with(&bytes));

    // The same file with the object readable takes the edit, and is saved with the object.
    let (mut session, id) = open(&file(&[(5, "<< /Token (kept) >>")], "6", false));
    session.apply(id, mark()).unwrap();
    let saved = Document::open(session.save_bytes(id).unwrap()).unwrap();
    let root = saved.get(saved.root().unwrap());
    let kept = saved.resolve(root.as_dict().unwrap().get(b"Extension").unwrap());
    assert!(kept.as_dict().unwrap().contains(b"Token"));
}

#[test]
fn a_file_at_the_limit_of_object_numbers_keeps_its_objects() {
    // Only the trailer says so: the document is edited like any other.
    let (mut session, id) = open(&file(&[(5, "<< /Token (kept) >>")], "4294967295", true));
    assert_eq!(session.get(id).unwrap().read_only_reason, None);
    for _ in 0..3 {
        session.apply(id, mark()).unwrap();
    }
    let saved = Document::open(session.save_bytes(id).unwrap()).unwrap();
    for (num, kind) in [(1, "Catalog"), (2, "Pages"), (3, "Page")] {
        assert_eq!(saved.get(ObjRef::new(num, 0)).as_dict().unwrap().name(b"Type"), Some(kind.as_bytes()), "object {num}");
    }
    let page = saved.get(ObjRef::new(3, 0));
    assert_eq!(saved.resolve(page.as_dict().unwrap().get(b"Annots").unwrap()).as_array().unwrap().len(), 3);

    // An object really has such a number: shown, not edited, and the reason is said.
    let bytes = file(&[(5, "<< /Token (kept) >>"), (2_147_483_600, "<< /Token (last) >>")], "2147483601", true);
    let (mut session, id) = open(&bytes);
    let doc = session.get(id).unwrap();
    assert_eq!(doc.info.pages.len(), 1);
    assert_eq!(doc.read_only_reason.as_deref(), Some("it numbers an object 2147483600, which leaves no numbers for new objects"));
    let refused = session.apply(id, mark()).unwrap_err().to_string();
    assert!(refused.contains("leaves no numbers for new objects"), "{refused}");
    assert_eq!(session.save_bytes(id).unwrap(), bytes);
}

/// `file` with a revision after it that adds object `num`.
fn with_revision(file: &[u8], num: u32) -> Arc<Vec<u8>> {
    let mark = b"startxref\n";
    let last = file.windows(mark.len()).rposition(|w| w == mark).unwrap() + mark.len();
    let prev = std::str::from_utf8(&file[last..]).unwrap().lines().next().unwrap();
    let mut out = file.to_vec();
    let at = out.len();
    out.extend(format!("{num} 0 obj\n<< /Token (later) >>\nendobj\n").bytes());
    let xref = out.len();
    let trailer = format!("trailer\n<< /Root 1 0 R /Size {} /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n", num + 1);
    out.extend(format!("xref\n0 1\n0000000000 65535 f \n{num} 1\n{at:010} 00000 n \n{trailer}").bytes());
    Arc::new(out)
}

/// A file another program saved while it was open here joins the session, but not one that can
/// only be read: opened again, it says why.
#[test]
fn a_file_changed_to_one_that_cannot_be_edited_does_not_join_the_session() {
    for (num, joins) in [(50, true), (2_147_483_600, false)] {
        let (mut session, id) = open(&file(&[], "5", true));
        session.version(id).unwrap();
        session.apply(id, mark()).unwrap();
        let saved = session.save_bytes(id).unwrap();
        session.mark_saved(id, saved.clone(), None).unwrap();
        let changed = with_revision(&saved, num);
        assert_eq!(session.reconcile_file(id, changed.clone()).unwrap(), joins, "object {num}");
        assert_eq!(session.save_bytes(id).unwrap(), if joins { changed.clone() } else { saved });
        let (again, id) = open(&changed);
        assert_eq!(again.get(id).unwrap().editable(), joins, "object {num}");
    }
}

/// What stops `edits` on a page whose `key` is object 5, which cannot be read. The file has an
/// intact index: an edit of anything else would be saved.
fn stopped(key: &str, damaged: &str, edits: &[Edit]) -> String {
    let page = format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R {key} 5 0 R >>");
    let bytes = file(&[(1, "<< /Type /Catalog /Pages 2 0 R >>"), (3, &page), (5, damaged)], "6", true);
    let (mut session, id) = open(&bytes);
    assert_eq!(session.get(id).unwrap().read_only_reason, None);
    let (last, first) = edits.split_last().unwrap();
    for edit in first {
        session.apply(id, edit.clone()).unwrap();
    }
    let before = session.save_bytes(id).unwrap();
    let refused = session.apply(id, last.clone()).unwrap_err().to_string();
    assert_eq!(session.save_bytes(id).unwrap(), before, "nothing was changed");
    refused
}

#[test]
fn an_edit_does_not_replace_what_it_could_not_read() {
    let says = "object 5 is in the file but could not be read";
    let comments = stopped("/Annots", "[<< /Type /Annot /Contents <48ZZ> >>]", &[mark()]);
    assert!(comments.contains(says), "{comments}");
    let resources = "<< /Font << >> /Key <48ZZ> >>";
    let watermark =
        Edit::AddWatermark { pages: vec![0], settings: Watermark { text: "SECRET".into(), ..Watermark::default() }, file: None, replace: false };
    let stamped = stopped("/Resources", resources, &[watermark]);
    assert!(stamped.contains(says), "{stamped}");
    let area = Shape::Redact { quads: vec![rect_quad([10.0, 10.0, 50.0, 50.0])], overlay: String::new(), look: Default::default() };
    let redacted = stopped("/Resources", resources, &[comment(area), Edit::ApplyRedactions { pages: None }]);
    assert!(redacted.contains(says), "{redacted}");
}

/// A page only refers to the private data another program keeps for it. The kit's own entry, which
/// a rewrite adds, goes beside it.
#[test]
fn protecting_a_file_keeps_the_private_data_of_other_programs() {
    let protect = Edit::Protect(Protection { open_password: Some("pw".into()), ..Protection::default() });
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents 4 0 R /PieceInfo 5 0 R >>";
    let catalog = (1, "<< /Type /Catalog /Pages 2 0 R >>");
    let other = "<< /Other << /LastModified (D:20260101000000Z) /Private 6 0 R >> >>";
    let (mut session, id) = open(&file(&[catalog, (3, page), (5, other), (6, "<< /Token (kept) >>")], "7", true));
    session.apply(id, protect.clone()).unwrap();
    let saved = Document::open_with_password(session.save_bytes(id).unwrap(), Some("pw")).unwrap();
    let page_now = saved.get(kition_pdf_organize::pages(&saved).unwrap()[0].obj);
    let data = saved.resolve(page_now.as_dict().unwrap().get(b"PieceInfo").unwrap());
    let other = saved.resolve(data.as_dict().unwrap().get(b"Other").expect("the other program's entry stays"));
    let private = saved.resolve(other.as_dict().unwrap().get(b"Private").unwrap());
    assert!(private.as_dict().unwrap().contains(b"Token"));
    assert!(data.as_dict().unwrap().contains(b"KitionPDF"), "and the kit's is there too");

    let refused = stopped("/PieceInfo", "<< /Other << /Key <48ZZ> >> >>", &[protect]);
    assert!(refused.contains("object 5 is in the file but could not be read"), "{refused}");
}
