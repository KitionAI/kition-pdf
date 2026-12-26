//! What an edit does to a damaged file: a file with an object that cannot be read is not saved
//! without it, and a file that numbers its objects to the limit keeps them all.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_pdf_cos::{Document, ObjRef};
use kition_pdf_engine::{DocId, Edit, FillMark, NewAnnotation, Protection, Session, Shape, SignOptions, Style, Watermark, rect_quad, sign};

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
    comment_on(0, shape)
}

fn comment_on(page: usize, shape: Shape) -> Edit {
    let style = Style::default_for(&shape);
    Edit::AddAnnotation(NewAnnotation { page, shape, style, contents: String::new(), author: "Test".into() })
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
    revised(file, num, "<< /Token (later) >>")
}

/// `file` with a revision after it in which object `num` is `body`.
fn revised(file: &[u8], num: u32, body: &str) -> Arc<Vec<u8>> {
    let mark = b"startxref\n";
    let last = file.windows(mark.len()).rposition(|w| w == mark).unwrap() + mark.len();
    let prev = std::str::from_utf8(&file[last..]).unwrap().lines().next().unwrap();
    let mut out = file.to_vec();
    let at = out.len();
    out.extend(format!("{num} 0 obj\n{body}\nendobj\n").bytes());
    let xref = out.len();
    let trailer = format!("trailer\n<< /Root 1 0 R /Size {} /Prev {prev} >>\nstartxref\n{xref}\n%%EOF\n", (num + 1).max(7));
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

/// Two pages, 200 and 300 points wide: objects 3 and 6. The page tree lists `kids`.
fn two_pages(kids: &str) -> Arc<Vec<u8>> {
    let tree = format!("<< /Type /Pages /Kids [{kids}] /Count 2 >>");
    let second = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << >> /Contents 4 0 R >>";
    file(&[(2, &tree), (5, "<< /Token (kept) >>"), (6, second)], "7", true)
}

/// `bytes` opens to be read, with pages of these widths, and says the `reason`. Every change of a page,
/// whatever its number, is refused with it, and the file stays as it is.
fn only_shown(bytes: &Arc<Vec<u8>>, widths: &[f32], reason: &str) {
    let (mut session, id) = open(bytes);
    let doc = session.get(id).unwrap();
    assert_eq!(doc.info.pages.iter().map(|page| page.width).collect::<Vec<_>>(), widths, "{reason}");
    let said = doc.read_only_reason.clone().unwrap_or_default();
    assert!(said.contains(reason) && !doc.editable(), "{said:?} is not {reason:?}");
    let signer = sign::pkcs12::open(include_bytes!("../../sign/tests/data/ec-p256.p12"), "test").unwrap();
    for page in 0..widths.len() {
        let area = Shape::Redact { quads: vec![rect_quad([10.0, 10.0, 50.0, 50.0])], overlay: String::new(), look: Default::default() };
        for edit in [
            comment_on(page, Shape::Mark { rect: [20.0, 40.0, 40.0, 60.0], mark: FillMark::Check }),
            comment_on(page, area),
            Edit::ApplyRedactions { pages: Some(vec![page]) },
            Edit::EditTextLine { page, line: 0, text: "changed".into() },
            Edit::RotatePages { pages: vec![page], degrees: 90 },
            Edit::DeletePages { pages: vec![page] },
        ] {
            let refused = session.apply(id, edit.clone()).unwrap_err().to_string();
            assert!(refused.contains(reason), "{edit:?}: {refused}");
        }
        let options = SignOptions { page, rect: Some([20.0, 20.0, 160.0, 50.0]), ..SignOptions::default() };
        let refused = session.sign(id, &signer, options).unwrap_err().to_string();
        assert!(refused.contains(reason), "a signature on page {page}: {refused}");
    }
    let doc = session.get(id).unwrap();
    assert!(!doc.dirty && doc.can_undo().is_none(), "nothing was changed");
    assert_eq!(&session.save_bytes(id).unwrap(), bytes);
}

/// An edit names a page by its number. Where the page tree of the edit would lack a page that is
/// shown, or one before it, the number would be another page's.
#[test]
fn a_page_that_cannot_be_read_moves_no_edit_to_another_page() {
    let whole = two_pages("3 0 R 6 0 R");
    let damaged = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 250 200] /Key <48ZZ> >>";
    let says = "object 3 is in the file but could not be read";
    // An older revision has the page, and is what is shown of it.
    let revision = revised(&whole, 3, damaged);
    only_shown(&revision, &[200.0, 300.0], says);
    // The same file without its index.
    let at = revision.windows(9).rposition(|w| w == b"startxref").unwrap();
    only_shown(&Arc::new([&revision[..at], b"startxref\n0\n%%EOF\n"].concat()), &[200.0, 300.0], says);
    // Nothing is shown of the page: the one after it is.
    let second = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Resources << >> /Contents 4 0 R >>";
    let tree = "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 >>";
    only_shown(&file(&[(2, tree), (3, damaged), (5, "<< /Token (kept) >>"), (6, second)], "7", true), &[300.0], says);
    // A node of the page tree.
    let node = revised(&whole, 2, "<< /Type /Pages /Kids [3 0 R 6 0 R] /Count 2 /Key <48ZZ> >>");
    only_shown(&node, &[200.0, 300.0], "object 2 is in the file but could not be read");

    // The whole file is edited like any other.
    let (mut session, id) = open(&whole);
    assert_eq!(session.get(id).unwrap().read_only_reason, None);
    session.apply(id, Edit::DeletePages { pages: vec![0] }).unwrap();
    assert_eq!(session.get(id).unwrap().info.pages[0].width, 300.0);
}

/// Every object of these files can be read, and an edit would count the pages otherwise all the same.
#[test]
fn a_page_tree_that_counts_its_pages_otherwise_is_not_edited() {
    let twice = "its page tree is damaged (3 pages are shown, and 2 can be found by their number)";
    only_shown(&two_pages("3 0 R 3 0 R 6 0 R"), &[200.0, 200.0, 300.0], twice);
    let inline = "<< /Type /Page /MediaBox [0 0 100 200] /Contents 4 0 R >> 6 0 R";
    only_shown(&two_pages(inline), &[100.0, 300.0], "its page tree is damaged (2 pages are shown, and 1 can be found by their number)");
}

#[test]
fn a_file_whose_newest_catalog_cannot_be_read_is_shown() {
    let bytes = revised(&two_pages("3 0 R 6 0 R"), 1, "<< /Type /Catalog /Pages 2 0 R /Key <48ZZ> >>");
    only_shown(&bytes, &[200.0, 300.0], "object 1 is in the file but could not be read");
}

#[test]
fn a_file_changed_to_one_with_a_damaged_page_tree_does_not_join_the_session() {
    for (num, body) in [
        (1, "<< /Type /Catalog /Pages 2 0 R /Key <48ZZ> >>"),
        (2, "<< /Type /Pages /Kids [3 0 R 6 0 R 3 0 R] /Count 3 >>"),
        (6, "<< /Type /Page /Parent 2 0 R /Key <48ZZ> >>"),
    ] {
        let (mut session, id) = open(&two_pages("3 0 R 6 0 R"));
        session.version(id).unwrap();
        session.apply(id, mark()).unwrap();
        let saved = session.save_bytes(id).unwrap();
        session.mark_saved(id, saved.clone(), None).unwrap();
        let changed = revised(&saved, num, body);
        assert!(!session.reconcile_file(id, changed.clone()).unwrap(), "object {num}");
        assert_eq!(session.save_bytes(id).unwrap(), saved, "object {num}");
        let (again, id) = open(&changed);
        assert!(!again.get(id).unwrap().editable(), "object {num}");
    }
}

/// The word `endstream` is a part of what the page draws, and `length` is the object that says how long
/// that is.
fn page_with_length(length: Option<&str>) -> Arc<Vec<u8>> {
    let text = |y: i32, text: &str| format!("BT /F 12 Tf 20 {y} Td ({text}) Tj ET");
    let content = format!("{} % the word endstream\n{}", text(100, "Hello"), text(40, "below"));
    let page = "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R \
                /Resources << /Font << /F << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> >>";
    let stream = format!("<< /Length 5 0 R >>\nstream\n{content}\nendstream");
    let whole = content.len().to_string();
    let objects = [(1, "<< /Type /Catalog /Pages 2 0 R >>"), (3, page), (4, stream.as_str()), (5, length.unwrap_or(&whole))];
    file(&objects, "6", true)
}

#[test]
fn content_that_was_not_read_whole_is_not_written_anew() {
    let lines = |session: &Session, id: DocId| session.get(id).unwrap().text_lines(0).into_iter().map(|line| line.text).collect::<Vec<_>>();
    let edit = Edit::EditTextLine { page: 0, line: 0, text: "Howdy".into() };
    let (mut session, id) = open(&page_with_length(None));
    assert_eq!(lines(&session, id), ["Hello", "below"]);
    session.apply(id, edit.clone()).unwrap();
    let (session, id) = open(&session.save_bytes(id).unwrap());
    assert_eq!(lines(&session, id), ["Howdy", "below"]);

    // Nothing says how long it is: what comes before the word is shown, and nothing says that is all.
    let bytes = page_with_length(Some("<< /Key <48ZZ> >>"));
    let (mut session, id) = open(&bytes);
    assert_eq!(session.get(id).unwrap().read_only_reason, None);
    assert_eq!(lines(&session, id), ["Hello"]);
    let says = "object 5 is in the file but could not be read";
    let refused = session.apply(id, edit).unwrap_err().to_string();
    assert!(refused.contains(says), "{refused}");
    let refused = session.extract(id, &[0]).unwrap_err().to_string();
    assert!(refused.contains(says), "{refused}");
    // A comment is appended to the file, which keeps the content as it is.
    let area = Shape::Redact { quads: vec![rect_quad([10.0, 90.0, 100.0, 120.0])], overlay: String::new(), look: Default::default() };
    session.apply(id, comment(area)).unwrap();
    let refused = session.apply(id, Edit::ApplyRedactions { pages: None }).unwrap_err().to_string();
    assert!(refused.contains("page 1 has content that can't be read"), "{refused}");
    assert!(session.save_bytes(id).unwrap().starts_with(&bytes));
}
