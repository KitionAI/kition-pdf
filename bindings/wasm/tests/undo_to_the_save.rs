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

/// A save nobody answered for may be in the file, and a later one that did not reach it says nothing of that.
#[test]
fn unanswered_then_dropped() {
    let mut doc = PdfDocument::open(NAME, &saved()).unwrap();
    note(&mut doc, 1, "given");
    doc.save(None).unwrap();
    step(&mut doc, "edit.undo", "person");
    doc.save(None).unwrap();
    doc.save_dropped();
    assert!(doc.dirty(), "the file may hold the note");
    doc.save(None).unwrap();
    doc.mark_saved();
    assert!(!doc.dirty());
    step(&mut doc, "edit.redo", "person");
    step(&mut doc, "edit.undo", "person");
    assert!(!doc.dirty(), "every save has its answer now");
}

/// The answer to a save comes after another edit: it is about what the save gave, so the edit is unsaved and nothing is
/// once it is taken back.
#[test]
fn late_ack_then_undo() {
    let mut doc = PdfDocument::open(NAME, &saved()).unwrap();
    note(&mut doc, 1, "given");
    let given = doc.save(None).unwrap();
    note(&mut doc, 1, "after");
    doc.mark_saved();
    assert!(doc.dirty(), "the second note is not in the file");
    step(&mut doc, "edit.undo", "person");
    assert!(!doc.dirty(), "the file holds the first note");
    assert!(doc.save(None).unwrap() == given, "the document is its file, byte for byte");
    step(&mut doc, "edit.undo", "person");
    assert!(doc.dirty());
    step(&mut doc, "edit.redo", "person");
    assert!(!doc.dirty());

    // Taken back before the answer came: the document is what the file holds when it comes.
    note(&mut doc, 1, "third");
    let given = doc.save(None).unwrap();
    turn(&mut doc);
    step(&mut doc, "edit.undo", "agent");
    assert!(doc.dirty(), "nobody has said that the third note is in the file");
    doc.mark_saved();
    assert!(!doc.dirty());
    assert!(doc.save(None).unwrap() == given);
}

/// The same of a file under a password, which stays protected.
#[test]
fn protected_reverse_undo() {
    let mut open = PdfDocument::open(NAME, &saved()).unwrap();
    open.execute("file.protect", json!({ "openPassword": "sesame", "permissionsPassword": "Tr0ub4dor" })).unwrap();
    let file = open.save(None).unwrap();
    let mut doc = PdfDocument::open_with_password(NAME, &file, Some("Tr0ub4dor")).unwrap();
    note(&mut doc, 1, "mine");
    turn(&mut doc);
    step(&mut doc, "edit.undo", "person");
    assert!(doc.dirty());
    step(&mut doc, "edit.undo", "agent");
    assert!(!doc.dirty());
    assert!(doc.save(None).unwrap() == file, "the document is its file, byte for byte");
    // It goes on under its passwords.
    note(&mut doc, 1, "again");
    let next = doc.save(None).unwrap();
    doc.mark_saved();
    assert!(!doc.dirty());
    assert!(PdfDocument::open(NAME, &next).is_err(), "the file opens only with its password");
    assert!(PdfDocument::open_with_password(NAME, &next, Some("sesame")).is_ok());
}

/// A collaborator's change and then its undo: the document is what the file holds again.
#[test]
fn a_collaborators_change_taken_back_leaves_nothing_unsaved() {
    let file = saved();
    let mut doc = PdfDocument::open(NAME, &file).unwrap();
    note(&mut doc, 1, "mine");
    let given = doc.save(None).unwrap();
    doc.mark_saved();
    let mut peer = PdfDocument::open_with_kdm_state(NAME, &given, &doc.snapshot().unwrap(), &doc.blobs().unwrap()).unwrap();
    let take = |doc: &mut PdfDocument, peer: &mut PdfDocument| {
        let since = doc.version().unwrap();
        doc.add_blobs(&peer.blobs_since(&since).unwrap()).unwrap();
        doc.import_changes(&peer.export_changes(&since).unwrap()).unwrap();
    };
    note(&mut peer, 2, "theirs");
    take(&mut doc, &mut peer);
    assert!(doc.dirty());
    step(&mut peer, "edit.undo", "person");
    take(&mut doc, &mut peer);
    assert!(!doc.dirty());
    assert!(doc.save(None).unwrap() == given, "the document is its file, byte for byte");
    // With the change there again, the person's undo is no state of the file.
    step(&mut peer, "edit.redo", "person");
    take(&mut doc, &mut peer);
    step(&mut doc, "edit.undo", "person");
    step(&mut doc, "edit.redo", "person");
    assert!(doc.dirty(), "the file has not the collaborator's note");
}

#[test]
fn an_unanswered_repeat_can_overwrite_an_appended_comment() {
    let mut live = PdfDocument::open(NAME, &saved()).unwrap();
    note(&mut live, 1, "mine");
    let file = live.save(None).unwrap();
    live.mark_saved();
    let mut other = PdfDocument::open(NAME, &file).unwrap();
    note(&mut other, 2, "appended");
    let updated = other.save(None).unwrap();
    assert!(updated.starts_with(&file) && updated.len() > file.len());
    let fresh = PdfDocument::open(NAME, &updated).unwrap();
    assert_eq!(live.save(None).unwrap(), file);
    assert_eq!(live.reconcile_reread(&fresh), Ok(true));
    assert!(live.can_undo() && live.dirty(), "the pending write predates the appended comment");
    live.mark_saved();
    assert!(live.dirty(), "the old file reached storage");
    assert_eq!(live.save(None).unwrap(), updated);
    live.mark_saved();
    assert!(!live.dirty());

    // A session without history opens the reread file afresh. It owes the same answers.
    for repeated in [false, true] {
        let mut doc = PdfDocument::open(NAME, &file).unwrap();
        assert_eq!(doc.save(None).unwrap(), file);
        if repeated {
            doc.save(None).unwrap();
            doc.save_dropped();
            assert_eq!(doc.reconcile_reread(&PdfDocument::open(NAME, &file).unwrap()), Ok(true));
            assert!(!doc.dirty(), "an identical reread is safe");
        }
        assert_eq!(doc.reconcile_reread(&fresh), Ok(true));
        assert!(doc.dirty(), "the original bytes could still overwrite the new comment");
        if repeated {
            doc.save(None).unwrap();
            doc.save_dropped();
            assert!(doc.dirty(), "dropping the latest save does not cancel the first");
        } else {
            doc.mark_saved();
            assert!(doc.dirty(), "the acknowledged write omitted the comment");
        }
        assert_eq!(doc.save(None).unwrap(), updated);
        doc.mark_saved();
        assert!(!doc.dirty());
    }
    let mut doc = PdfDocument::open(NAME, &file).unwrap();
    doc.save(None).unwrap();
    assert_eq!(doc.reconcile_reread(&fresh), Ok(true));
    assert_eq!(doc.reconcile_reread(&PdfDocument::open(NAME, &file).unwrap()), Ok(true));
    assert!(!doc.dirty(), "the file is back to what the pending write holds");
    assert_eq!(doc.reconcile_reread(&fresh), Ok(true));
    assert!(doc.dirty(), "the pending write still matters");
    doc.save_dropped();
    assert!(!doc.dirty(), "the only pending write failed");
}

/// A save is still being written when its file, which does not hold it yet, is read again: it may be written over that.
#[test]
fn a_save_that_may_come_after_its_file_was_read_again_leaves_the_document_unsaved() {
    let file = saved();
    let mut other = PdfDocument::open(NAME, &file).unwrap();
    note(&mut other, 2, "theirs");
    let fresh = PdfDocument::open(NAME, &other.save(None).unwrap()).unwrap();
    let mut doc = PdfDocument::open(NAME, &file).unwrap();
    note(&mut doc, 1, "given");
    doc.save(None).unwrap();
    step(&mut doc, "edit.undo", "person");
    assert_eq!(doc.reconcile_reread(&fresh), Ok(true));
    // The host marks a document it read again as saved: that is no answer to the save.
    doc.mark_saved();
    assert!(doc.dirty(), "the note may be written yet");
    doc.save(None).unwrap();
    doc.mark_saved();
    assert!(!doc.dirty());
}
