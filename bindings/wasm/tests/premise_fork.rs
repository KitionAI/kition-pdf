//! The copy of a document that a run with a `basis` is planned on (`KitDocument::fork_for_premises`): it knows who
//! wrote each comment and what the person may do with them, as the document does, and nothing done on it reaches the
//! document.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::comments::{CommentMembers, Role};
use kition_kit::kdm::Origin;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

fn agent() -> Origin {
    Origin::agent("person:local")
}

fn threads(doc: &mut PdfDocument) -> Vec<Value> {
    doc.execute_as("comment.list", json!({}), &agent()).unwrap()["threads"].as_array().unwrap().clone()
}

/// The comments' words, sorted.
fn bodies(doc: &mut PdfDocument) -> Vec<String> {
    let mut all: Vec<String> = threads(doc)
        .iter()
        .flat_map(|thread| thread["comments"].as_array().unwrap().clone())
        .map(|comment| comment["body"].as_str().unwrap().to_owned())
        .collect();
    all.sort();
    all
}

/// The thread whose first comment says `body`.
fn thread(doc: &mut PdfDocument, body: &str) -> Value {
    threads(doc).iter().find(|thread| thread["comments"][0]["body"] == body).unwrap_or_else(|| panic!("no comment says {body}"))["id"].clone()
}

/// A comment of Ann's and two of the agent's, one with a reply of the agent's, saved.
fn commented() -> PdfDocument {
    let mut doc = PdfDocument::create("Plan.pdf", 612, 792).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [300, 100], "body": "Ann's", "author": "user:ann", "name": "Ann" })).unwrap();
    let page = doc.agent_inspect().unwrap()["pages"][0]["id"].clone();
    for (y, body) in [(100, "one"), (200, "two")] {
        let at = json!({ "page": page, "point": { "x": 100, "y": y } });
        doc.execute_as("comment.add", json!({ "anchor": at, "body": body }), &agent()).unwrap();
    }
    let one = thread(&mut doc, "one");
    doc.execute_as("comment.reply", json!({ "id": one, "body": "reply" }), &agent()).unwrap();
    doc.save(None).unwrap();
    doc.mark_saved();
    doc
}

/// The agent changes its own comments on `doc`, one after the other, and is refused Ann's.
fn changes_its_own_only(doc: &mut PdfDocument, when: &str) {
    let (ann, one, two) = (thread(doc, "Ann's"), thread(doc, "one"), thread(doc, "two"));
    let reply = threads(doc).iter().find(|thread| thread["id"] == one).unwrap()["comments"][1]["id"].clone();
    for params in [
        json!({ "id": one, "body": "one, edited" }),
        json!({ "id": two, "body": "two, edited" }),
        json!({ "id": two, "body": "two, edited twice" }),
        json!({ "id": one, "comment": reply, "body": "reply, edited" }),
    ] {
        doc.execute_as("comment.edit", params.clone(), &agent()).unwrap_or_else(|error| panic!("{when}: {params}: {error}"));
    }
    let refused = doc.execute_as("comment.edit", json!({ "id": ann, "body": "the agent's now" }), &agent()).unwrap_err();
    assert!(refused.contains("only by its author"), "{when}: {refused}");
    assert_eq!(bodies(doc), ["Ann's", "one, edited", "reply, edited", "two, edited twice"], "{when}");
}

// regressions/issue-own-comments-with-a-basis
#[test]
fn a_plan_changes_the_agents_own_comments_and_nobody_elses() {
    let mut doc = commented();
    for when in ["saved", "written anew"] {
        if when == "written anew" {
            // Applying a redaction writes the whole file anew, and no file holds who wrote a comment.
            doc.execute("redaction.mark", json!({ "page": 1, "frame": { "x": 400, "y": 700, "width": 50, "height": 20 } })).unwrap();
            doc.execute("redaction.apply", json!({})).unwrap();
        }
        let (version, dirty, undo) = (doc.version().unwrap(), doc.dirty(), doc.can_undo());
        let mut plan = doc.fork_for_premises().unwrap();
        assert_eq!(plan.version().unwrap(), version);
        assert!(!plan.can_undo(), "the copy has no history of its own");
        changes_its_own_only(&mut plan, when);
        assert_eq!((doc.version().unwrap(), doc.dirty(), doc.can_undo()), (version, dirty, undo), "{when}: the document is as it was");
        assert_eq!(bodies(&mut doc), ["Ann's", "one", "reply", "two"], "{when}");
    }
    changes_its_own_only(&mut doc, "without a plan");
}

// regressions/issue-own-comments-with-a-basis
#[test]
fn a_plan_allows_the_person_no_more_than_the_document_does() {
    let mut doc = commented();
    doc.set_comment_role(Role::Comment);
    doc.version().unwrap();
    let ann = thread(&mut doc, "Ann's");
    let mut plan = doc.fork_for_premises().unwrap();
    for doc in [&mut plan, &mut doc] {
        let refused = doc.execute_as("comment.delete", json!({ "ids": [ann] }), &agent()).unwrap_err();
        assert!(refused.contains("only its author changes it"), "{refused}");
        assert_eq!(bodies(doc).len(), 4);
    }
}

/// A document opened from another's KDM state (a draft, a colleague's editor) knows who wrote the comments before
/// anything is edited in it.
// regressions/issue-own-comments-with-a-basis
#[test]
fn a_document_opened_from_a_kdm_state_knows_who_wrote_its_comments() {
    let mut doc = commented();
    let (state, blobs, file) = (doc.snapshot().unwrap(), doc.blobs().unwrap(), doc.save(None).unwrap());
    for (when, file) in [("without a file", &[][..]), ("with its file", &file)] {
        let mut other = PdfDocument::open_with_kdm_state("Plan.pdf", file, &state, &blobs).unwrap();
        changes_its_own_only(&mut other, when);
    }
}
