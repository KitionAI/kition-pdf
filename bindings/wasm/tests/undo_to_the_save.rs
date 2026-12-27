//! Whether a PDF has unsaved changes after undos, redos and saves the host did not answer for (engine contract E4): it has
//! none when it is what its file holds, whichever way it came there, and has some while nobody knows what the file holds.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::json;

const NAME: &str = "Saved.pdf";

/// A saved PDF of two pages.
fn saved() -> Vec<u8> {
    let mut doc = PdfDocument::create(NAME, 420, 300).unwrap();
    doc.execute("page.insertBlank", json!({ "at": 2 })).unwrap();
    doc.save(None).unwrap()
}

fn note(doc: &mut PdfDocument, page: u32, text: &str) {
    doc.execute("comment.add", json!({ "page": page, "kind": "note", "at": [100, 100], "body": text })).unwrap();
}

/// A turn of the second page as an agent's step.
fn turn(doc: &mut PdfDocument) {
    let page = doc.agent_inspect().unwrap()["pages"][1]["id"].clone();
    doc.execute_as("page.rotate", json!({ "pages": [page], "degrees": 90 }), &kition_kit::kdm::Origin::agent("agent:test")).unwrap();
}

fn step(doc: &mut PdfDocument, command: &str, scope: &str) {
    doc.execute(command, json!({ "scope": scope })).unwrap();
}

/// The person's step was undone under the agent's, and then the agent's own: neither history came back to the state it
/// counts as the file's, and the PDF is the file all the same.
#[test]
fn undone_in_another_order_than_they_were_made_two_steps_leave_nothing_unsaved() {
    let file = saved();
    for (first, second) in [("person", "agent"), ("agent", "person")] {
        let mut doc = PdfDocument::open(NAME, &file).unwrap();
        note(&mut doc, 1, "mine");
        turn(&mut doc);
        step(&mut doc, "edit.undo", first);
        assert!(doc.dirty(), "one step of the {second} is left");
        step(&mut doc, "edit.undo", second);
        assert!(!doc.dirty(), "undone by the {first}, then the {second}");
        assert!(doc.save(None).unwrap() == file, "the document is its file, byte for byte");
        // And back: what the redos bring is unsaved, and saved once the file holds it.
        step(&mut doc, "edit.redo", first);
        step(&mut doc, "edit.redo", second);
        assert!(doc.dirty());
        doc.save(None).unwrap();
        doc.mark_saved();
        assert!(!doc.dirty());
    }
}

/// The host answers nothing when the document changed while it wrote: the file may hold what that save gave.
#[test]
fn a_save_nobody_answered_for_leaves_the_document_unsaved() {
    let mut doc = PdfDocument::open(NAME, &saved()).unwrap();
    note(&mut doc, 1, "given");
    doc.save(None).unwrap();
    note(&mut doc, 1, "after");
    step(&mut doc, "edit.undo", "person");
    step(&mut doc, "edit.undo", "person");
    assert!(doc.dirty(), "the file may hold the first note");
    let next = doc.save(None).unwrap();
    doc.mark_saved();
    assert!(!doc.dirty());
    assert_eq!(PdfDocument::open(NAME, &next).unwrap().execute("comment.list", json!({})).unwrap()["threads"], json!([]));
}

#[test]
fn a_save_that_did_not_reach_the_file_changes_nothing() {
    let mut doc = PdfDocument::open(NAME, &saved()).unwrap();
    note(&mut doc, 1, "given");
    doc.save(None).unwrap();
    doc.save_dropped();
    assert!(doc.dirty());
    doc.mark_saved();
    assert!(doc.dirty(), "there is no save to answer for");
    step(&mut doc, "edit.undo", "person");
    assert!(!doc.dirty(), "the file is as it was opened");
    step(&mut doc, "edit.redo", "person");
    assert!(doc.dirty());
}
