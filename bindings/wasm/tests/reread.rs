//! A clean session reads its file again, changed by another program, without losing its undo
//! histories (kition-sdk `KitDocument::reconcile_reread`): the update the other program appended
//! is written onto the KDM state as one import, and a later undo takes back only the session's own
//! edit. A file written anew ends the histories: the session goes on with it, read afresh.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::Arc;

use kition_kit::KitDocument;
use kition_kit::comments::{CommentMembers, Role};
use kition_kit::kdm::Origin;
use kition_pdf_kit::PdfDocument;
use serde_json::json;

const NAME: &str = "Reread.pdf";

fn fixture() -> Vec<u8> {
    let mut doc = PdfDocument::create(NAME, 612, 792).unwrap();
    doc.execute("page.insertBlank", json!({ "at": 2 })).unwrap();
    doc.execute("form.addField", json!({ "page": 1, "kind": "text", "frame": { "x": 72, "y": 600, "width": 228, "height": 24 }, "name": "Name" }))
        .unwrap();
    doc.save(None).unwrap()
}

fn note(doc: &mut PdfDocument, page: u32, text: &str) {
    doc.execute("comment.add", json!({ "page": page, "kind": "note", "at": [100, 100], "body": text })).unwrap();
}

fn notes(doc: &mut PdfDocument, page: u32) -> Vec<String> {
    let listed = doc.execute("comment.list", json!({ "page": page })).unwrap();
    listed["threads"].as_array().unwrap().iter().filter_map(|c| c["comments"][0]["body"].as_str().map(str::to_owned)).collect()
}

fn field(doc: &mut PdfDocument) -> serde_json::Value {
    doc.execute("form.listFields", json!({})).unwrap()["fields"][0]["value"].clone()
}

/// The live session's saved file, with `edit` run on it by another instance of the engine and
/// saved back (an incremental update), opened afresh as the host's reread.
fn reread(saved: &[u8], edit: impl FnOnce(&mut PdfDocument)) -> (Vec<u8>, PdfDocument) {
    let mut other = PdfDocument::open(NAME, saved).unwrap();
    edit(&mut other);
    let bytes = other.save(None).unwrap();
    assert!(bytes.starts_with(saved), "the other program appended an update");
    let fresh = PdfDocument::open(NAME, &bytes).unwrap();
    (bytes, fresh)
}

#[test]
fn a_reread_keeps_the_sessions_undo_and_the_files_edit() {
    let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
    note(&mut live, 1, "mine");
    let saved = live.save(None).unwrap();
    live.mark_saved();
    let version = live.version().unwrap();
    let (file, fresh) = reread(&saved, |other| note(other, 2, "theirs"));

    assert_eq!(live.reconcile_reread(&fresh), Ok(true));
    assert!(!live.dirty(), "the reread session holds what the file holds");
    assert_ne!(live.version().unwrap(), version, "the update was written onto the KDM state");
    assert_eq!(notes(&mut live, 1), ["mine"]);
    assert_eq!(notes(&mut live, 2), ["theirs"]);
    assert!(live.can_undo(), "the session's own step is still undoable");
    let next = live.save(None).unwrap();
    assert_eq!(&next[..file.len()], file.as_slice(), "the next save appends to the file as reread");

    live.execute("edit.undo", json!({})).unwrap();
    assert_eq!(notes(&mut live, 1), Vec::<String>::new(), "undo takes back the session's edit");
    assert_eq!(notes(&mut live, 2), ["theirs"], "and keeps the other program's");
    live.execute("edit.redo", json!({})).unwrap();
    assert_eq!(notes(&mut live, 1), ["mine"]);
    assert_eq!(notes(&mut live, 2), ["theirs"]);
}

#[test]
fn an_agents_undo_after_a_reread_keeps_the_other_programs_fill() {
    let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
    let agent = Origin::agent("agent:test");
    // The agent names the page by its id, as its read gives it (the agent's form).
    let page = live.agent_inspect().unwrap()["pages"][1]["id"].clone();
    live.execute_as("comment.add", json!({ "anchor": { "page": page, "point": { "x": 10, "y": 10 } }, "body": "agent" }), &agent).unwrap();
    let saved = live.save(None).unwrap();
    live.mark_saved();
    let (_, fresh) = reread(&saved, |other| {
        other.execute("form.fill", json!({ "values": { "Name": "Bob" } })).unwrap();
    });

    assert_eq!(live.reconcile_reread(&fresh), Ok(true));
    assert_eq!(field(&mut live), json!("Bob"));
    live.execute_as("edit.undo", json!({}), &agent).unwrap();
    assert_eq!(notes(&mut live, 2), Vec::<String>::new(), "the agent's comment is undone");
    assert_eq!(field(&mut live), json!("Bob"), "the other program's fill stays");
}

#[test]
fn an_unchanged_reread_keeps_everything() {
    let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
    note(&mut live, 1, "mine");
    let saved = live.save(None).unwrap();
    live.mark_saved();
    let version = live.version().unwrap();
    let fresh = PdfDocument::open(NAME, &saved).unwrap();

    assert_eq!(live.reconcile_reread(&fresh), Ok(true));
    assert_eq!(live.version().unwrap(), version, "nothing was written");
    live.execute("edit.undo", json!({})).unwrap();
    assert_eq!(notes(&mut live, 1), Vec::<String>::new());
}

/// `bytes` as a program that writes the file anew saves it: its objects have other numbers.
fn written_anew(bytes: &[u8]) -> Vec<u8> {
    let doc = kition_pdf_cos::Document::open(Arc::new(bytes.to_vec())).unwrap();
    let rewritten = kition_pdf_cos::write_full(&doc, &kition_pdf_cos::SaveOptions::default()).unwrap();
    assert!(!rewritten.starts_with(bytes));
    rewritten
}

/// A program that writes the file anew numbers its objects again: there is no update to apply onto
/// the session, so its histories end and it goes on with the file read afresh. An undo then brings
/// nothing of the old file back.
#[test]
fn a_file_written_anew_ends_the_histories_and_is_the_document() {
    let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
    note(&mut live, 1, "mine");
    let saved = live.save(None).unwrap();
    live.mark_saved();
    let mut other = PdfDocument::open(NAME, &saved).unwrap();
    note(&mut other, 2, "theirs");
    let rewritten = written_anew(&other.save(None).unwrap());

    assert_eq!(live.reconcile_reread(&PdfDocument::open(NAME, &rewritten).unwrap()), Ok(true));
    assert!(!live.dirty());
    assert!(!live.can_undo() && !live.can_redo(), "the steps on the old file are gone");
    assert_eq!((notes(&mut live, 1), notes(&mut live, 2)), (vec!["mine".to_owned()], vec!["theirs".to_owned()]));
    assert_eq!(live.save(None).unwrap(), rewritten, "the session holds the file as the other program wrote it");

    note(&mut live, 2, "after");
    let next = live.save(None).unwrap();
    assert!(next.starts_with(&rewritten), "the next save appends to the new file");
    live.execute("edit.undo", json!({})).unwrap();
    assert_eq!(notes(&mut live, 2), ["theirs"], "undo takes back only what was done since");
    assert!(!live.can_undo());
}

/// Unsaved edits are never dropped for a file another program wrote anew: the hook declines and
/// the session stays as it was.
#[test]
fn a_file_written_anew_leaves_a_session_with_unsaved_edits_alone() {
    let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
    note(&mut live, 1, "mine");
    let saved = live.save(None).unwrap();
    live.mark_saved();
    note(&mut live, 2, "unsaved");
    let version = live.version().unwrap();

    assert_eq!(live.reconcile_reread(&PdfDocument::open(NAME, &written_anew(&saved)).unwrap()), Ok(false));
    assert!(live.dirty());
    assert_eq!(live.version().unwrap(), version);
    assert_eq!(notes(&mut live, 2), ["unsaved"]);
}

/// An earlier revision of the file put back (a backup, a checkout) is an outside change like any
/// other: what came after it goes in one import, the histories stay, and the file saved again
/// afterwards is reread too, its objects under the numbers they had.
#[test]
fn an_earlier_revision_put_back_is_reconciled() {
    let original = fixture();
    let mut live = PdfDocument::open(NAME, &original).unwrap();
    note(&mut live, 1, "mine");
    let saved = live.save(None).unwrap();
    live.mark_saved();
    assert!(saved.starts_with(&original) && saved.len() > original.len());

    assert_eq!(live.reconcile_reread(&PdfDocument::open(NAME, &original).unwrap()), Ok(true));
    assert!(!live.dirty(), "the reread session holds what the file holds");
    assert_eq!(notes(&mut live, 1), Vec::<String>::new(), "the file has no comment now");
    assert_eq!(live.save(None).unwrap(), original, "the session holds the file as it was put back");

    // The later file again.
    assert_eq!(live.reconcile_reread(&PdfDocument::open(NAME, &saved).unwrap()), Ok(true));
    assert_eq!(notes(&mut live, 1), ["mine"]);
    note(&mut live, 2, "after");
    let next = live.save(None).unwrap();
    assert!(next.starts_with(&saved), "the next save appends to the file as reread");
    live.mark_saved();
    let mut read = PdfDocument::open(NAME, &next).unwrap();
    assert_eq!((notes(&mut read, 1), notes(&mut read, 2)), (vec!["mine".to_owned()], vec!["after".to_owned()]));

    // An edit made on the earlier revision takes no number the histories still name.
    assert_eq!(live.reconcile_reread(&PdfDocument::open(NAME, &original).unwrap()), Ok(true));
    note(&mut live, 2, "on the earlier one");
    let onto = live.save(None).unwrap();
    assert!(onto.starts_with(&original));
    let mut read = PdfDocument::open(NAME, &onto).unwrap();
    assert_eq!((notes(&mut read, 1), notes(&mut read, 2)), (Vec::<String>::new(), vec!["on the earlier one".to_owned()]));
    live.execute("edit.undo", json!({})).unwrap();
    assert_eq!(notes(&mut live, 2), Vec::<String>::new(), "undo takes back the session's own edit");
}

/// Back at the state last saved by an undo, the session is clean, holds the file it saved and rereads
/// it like any clean session: it once held the undone edit's objects as changes no save would write,
/// called itself saved, and refused every reread after.
#[test]
fn a_session_stepped_back_to_the_saved_state_rereads_its_file() {
    let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
    note(&mut live, 1, "mine");
    let saved = live.save(None).unwrap();
    live.mark_saved();
    note(&mut live, 1, "taken back");
    assert!(live.dirty());
    live.execute("edit.undo", json!({})).unwrap();
    assert!(!live.dirty(), "the document is the file again");
    assert_eq!(live.save(None).unwrap(), saved, "and saves as it");
    live.save_dropped();

    let (_, fresh) = reread(&saved, |other| note(other, 2, "theirs"));
    assert_eq!(live.reconcile_reread(&fresh), Ok(true));
    assert!(!live.dirty());
    assert_eq!((notes(&mut live, 1), notes(&mut live, 2)), (vec!["mine".to_owned()], vec!["theirs".to_owned()]));

    // The histories go on from there: the redo brings its edit back beside the other program's.
    live.execute("edit.redo", json!({})).unwrap();
    assert!(live.dirty());
    assert_eq!(notes(&mut live, 1), ["mine", "taken back"]);
    assert_eq!(notes(&mut live, 2), ["theirs"]);
    let next = live.save(None).unwrap();
    let mut read = PdfDocument::open(NAME, &next).unwrap();
    assert_eq!((notes(&mut read, 1), notes(&mut read, 2)), (vec!["mine".to_owned(), "taken back".to_owned()], vec!["theirs".to_owned()]));
    live.execute("edit.undo", json!({})).unwrap();
    live.execute("edit.undo", json!({})).unwrap();
    assert_eq!((notes(&mut live, 1), notes(&mut live, 2)), (Vec::<String>::new(), vec!["theirs".to_owned()]));
}

/// The same after a redo to the saved state, and after an undo that was itself saved.
#[test]
fn a_session_redone_to_the_saved_state_or_saved_after_an_undo_rereads_its_file() {
    let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
    note(&mut live, 1, "mine");
    let saved = live.save(None).unwrap();
    live.mark_saved();
    live.execute("edit.undo", json!({})).unwrap();
    assert!(live.dirty(), "the file still holds the comment");
    live.execute("edit.redo", json!({})).unwrap();
    assert!(!live.dirty());
    assert_eq!(live.save(None).unwrap(), saved);
    let (_, fresh) = reread(&saved, |other| note(other, 2, "theirs"));
    assert_eq!(live.reconcile_reread(&fresh), Ok(true));
    assert_eq!(notes(&mut live, 2), ["theirs"]);

    live.execute("edit.undo", json!({})).unwrap();
    let without = live.save(None).unwrap();
    live.mark_saved();
    assert!(!live.dirty());
    let (_, fresh) = reread(&without, |other| note(other, 2, "again"));
    assert_eq!(live.reconcile_reread(&fresh), Ok(true));
    assert_eq!((notes(&mut live, 1), notes(&mut live, 2)), (Vec::<String>::new(), vec!["theirs".to_owned(), "again".to_owned()]));
}

/// A step that comes back to the saved state's place in one history while the other history has
/// changed the document since is not the saved state: the file holds the agent's comment and the
/// document does not.
#[test]
fn a_step_past_the_other_historys_undo_is_not_the_saved_state() {
    let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
    let agent = Origin::agent("agent:test");
    let page = live.agent_inspect().unwrap()["pages"][1]["id"].clone();
    live.execute_as("comment.add", json!({ "anchor": { "page": page, "point": { "x": 10, "y": 10 } }, "body": "agent" }), &agent).unwrap();
    live.save(None).unwrap();
    live.mark_saved();
    note(&mut live, 1, "mine");
    live.execute_as("edit.undo", json!({}), &agent).unwrap();
    assert_eq!((notes(&mut live, 1), notes(&mut live, 2)), (vec!["mine".to_owned()], Vec::<String>::new()));
    live.execute("edit.undo", json!({})).unwrap();
    assert_eq!((notes(&mut live, 1), notes(&mut live, 2)), (Vec::<String>::new(), Vec::<String>::new()));
    assert!(live.dirty(), "the file still holds the agent's comment");
    let saved = live.save(None).unwrap();
    let mut read = PdfDocument::open(NAME, &saved).unwrap();
    assert_eq!(notes(&mut read, 2), Vec::<String>::new(), "a save writes that it is gone");
}

/// What the person may do with comments and their name are the host's word, not the file's: a file written anew, or one
/// under a password, is read in a session of its own, and a viewer stays one.
#[test]
fn reread_preserves_comment_role() {
    let mut other = PdfDocument::open(NAME, &fixture()).unwrap();
    other.execute("file.protect", json!({ "openPassword": "sesame", "permissionsPassword": "Tr0ub4dor" })).unwrap();
    let protected = PdfDocument::open_with_password(NAME, &other.save(None).unwrap(), Some("Tr0ub4dor")).unwrap();
    let anew = PdfDocument::open(NAME, &written_anew(&fixture())).unwrap();
    for fresh in [anew, protected] {
        let mut live = PdfDocument::open(NAME, &fixture()).unwrap();
        note(&mut live, 1, "mine");
        live.save(None).unwrap();
        live.mark_saved();
        live.set_comment_name("Ann");
        live.set_comment_role(Role::View);
        let add = |live: &mut PdfDocument| live.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [60, 60], "body": "no" }));
        let refused = add(&mut live).unwrap_err();
        assert_eq!(live.reconcile_reread(&fresh), Ok(true));
        assert_eq!(add(&mut live).unwrap_err(), refused);
        // Their name is kept too: a comment that has only a name is theirs by it.
        live.set_comment_role(Role::Comment);
        let named = json!({ "page": 1, "kind": "note", "at": [60, 60], "body": "mine", "name": "Ann" });
        let made = live.execute("comment.add", named).unwrap()["comment"]["id"].clone();
        live.execute("comment.edit", json!({ "id": made, "body": "mine, changed" })).unwrap();
    }
}
