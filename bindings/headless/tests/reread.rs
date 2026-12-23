//! The session survives another program's save (`regressions/issue-pdf-reread-outside-save`), through the
//! headless host: when the file changes on disk while the agent's session is clean, the kit reads
//! it again into the same session (`KitDocument::reconcile_reread`) instead of dropping the
//! session's undo history. The other program's edit is no undo step: the agent's `edit.undo`
//! takes back only its own write and keeps the other program's edit.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use serde_json::{Value, json};

/// The text of the comment threads on `page` (from 1) in the file on disk.
fn comment_on(f: &Fixture, page: u64) -> Vec<String> {
    let listed = read_on_disk(&f.file(), "comment.list", json!({ "page": page }));
    listed["threads"].as_array().unwrap().iter().map(|thread| thread["comments"][0]["body"].as_str().unwrap_or_default().to_owned()).collect()
}

/// `comment.edit` of the text of page `page`'s first thread in the file on disk.
fn edit_on(f: &Fixture, page: u64, body: &str) -> (&'static str, Value) {
    let id = read_on_disk(&f.file(), "comment.list", json!({ "page": page }))["threads"][0]["id"].clone();
    ("comment.edit", json!({ "id": id, "body": body }))
}

/// [`edit_on`] as the agent's step.
fn step_on(f: &Fixture, page: u64, body: &str) -> Value {
    let (command, params) = edit_on(f, page, body);
    step(command, params)
}

/// The agent writes, another program saves an unrelated edit, the agent observes again and
/// undoes its write: the reread keeps the agent's history, and the undo keeps the other edit.
#[tokio::test(flavor = "multi_thread")]
async fn reread_keeps_the_agents_undo_and_the_outside_edit() {
    let f = Fixture::new(3);
    f.ok("run", json!({ "steps": [step_on(&f, 1, "mine")] })).await;
    assert_eq!(comment_on(&f, 1), ["mine"]);
    f.colleague(&[edit_on(&f, 3, "theirs")]);

    let (_, basis) = f.inspect().await;
    let undone = f.ok("run", json!({ "basis": basis, "steps": [{ "command": "edit.undo", "params": {} }] })).await;
    assert!(undone.get("error").is_none(), "{undone}");
    assert_eq!(comment_on(&f, 1), ["note 1"], "the agent's own write is taken back");
    assert_eq!(comment_on(&f, 3), ["theirs"], "the other program's edit stays");

    // The redo brings the agent's write back over the other program's edit, which still stays.
    let (_, basis) = f.inspect().await;
    f.ok("run", json!({ "basis": basis, "steps": [{ "command": "edit.redo", "params": {} }] })).await;
    assert_eq!(comment_on(&f, 1), ["mine"]);
    assert_eq!(comment_on(&f, 3), ["theirs"]);
    f.shutdown().await;
}

/// Two outside saves in a row, each read again into the same session: the agent's two writes
/// undo one by one, newest first, and both outside edits stay.
#[tokio::test(flavor = "multi_thread")]
async fn rereads_in_a_row_keep_every_step() {
    let f = Fixture::new(3);
    f.ok("run", json!({ "steps": [step_on(&f, 1, "mine 1")] })).await;
    f.colleague(&[edit_on(&f, 3, "theirs 1")]);
    let (_, basis) = f.inspect().await;
    f.ok("run", json!({ "basis": basis, "steps": [step_on(&f, 2, "mine 2")] })).await;
    f.colleague(&[("form.fill", json!({ "values": { "F3": "theirs 2" } }))]);

    let (_, basis) = f.inspect().await;
    f.ok("run", json!({ "basis": basis, "steps": [{ "command": "edit.undo", "params": {} }] })).await;
    assert_eq!(comment_on(&f, 2), ["note 2"]);
    assert_eq!(comment_on(&f, 1), ["mine 1"]);
    let (_, basis) = f.inspect().await;
    f.ok("run", json!({ "basis": basis, "steps": [{ "command": "edit.undo", "params": {} }] })).await;
    assert_eq!(comment_on(&f, 1), ["note 1"]);
    assert_eq!(comment_on(&f, 3), ["theirs 1"]);
    let fields = read_on_disk(&f.file(), "form.listFields", json!({}));
    let f3 = fields["fields"].as_array().unwrap().iter().find(|field| field["name"] == "F3").unwrap().clone();
    assert_eq!(f3["value"], "theirs 2", "{f3}");
    f.shutdown().await;
}

/// Another program that writes the file anew (not appending to it) leaves nothing the session's
/// history can be stepped against: the next read answers the file as it is now and says it changed
/// outside the agent's calls (`changedOutside`, KHP A56), the old undo steps are gone, and nothing
/// is written over the other program's file until the agent writes.
#[tokio::test(flavor = "multi_thread")]
async fn a_rewrite_by_another_program_with_history_is_read_and_told() {
    let f = Fixture::new(2);
    f.ok("run", json!({ "steps": [step_on(&f, 1, "mine")] })).await;
    let at = std::fs::metadata(f.file()).unwrap().modified().unwrap();
    let mut doc = lopdf::Document::load_mem(&std::fs::read(f.file()).unwrap()).unwrap();
    doc.renumber_objects_with(100);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    std::fs::write(f.file(), &bytes).unwrap();
    std::fs::File::options().write(true).open(f.file()).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();

    let seen = f.ok("inspect", json!({})).await;
    assert!(seen["changedOutside"].is_object(), "{seen}");
    let (_, basis) = f.inspect().await;
    let undone = f.call("run", json!({ "basis": basis, "steps": [{ "command": "edit.undo", "params": {} }] })).await;
    assert_eq!(comment_on(&f, 1), ["mine"], "no step of the old file is taken back: {undone:?}");
    assert_eq!(std::fs::read(f.file()).unwrap(), bytes, "nothing was written");

    // The agent goes on with the new file, and its own step on it is undone as any other.
    let (_, basis) = f.inspect().await;
    let ran = f.ok("run", json!({ "basis": basis, "steps": [step_on(&f, 2, "after")] })).await;
    assert_eq!(comment_on(&f, 2), ["after"]);
    f.ok("run", json!({ "basis": revision(&ran), "steps": [{ "command": "edit.undo", "params": {} }] })).await;
    assert_eq!((comment_on(&f, 1), comment_on(&f, 2)), (vec!["mine".to_owned()], vec!["note 2".to_owned()]));
    f.shutdown().await;
}

/// A write that names no `basis` is refused once after another program's rewrite, telling the
/// agent the file changed (KHP A56); the same write then runs.
#[tokio::test(flavor = "multi_thread")]
async fn the_first_write_after_a_rewrite_is_refused_once() {
    let f = Fixture::new(2);
    f.ok("run", json!({ "steps": [step_on(&f, 1, "mine")] })).await;
    let at = std::fs::metadata(f.file()).unwrap().modified().unwrap();
    let mut doc = lopdf::Document::load_mem(&std::fs::read(f.file()).unwrap()).unwrap();
    doc.renumber_objects_with(100);
    let mut bytes = Vec::new();
    doc.save_to(&mut bytes).unwrap();
    std::fs::write(f.file(), &bytes).unwrap();
    std::fs::File::options().write(true).open(f.file()).unwrap().set_modified(at - std::time::Duration::from_secs(3600)).unwrap();

    f.inspect().await;
    let write = json!({ "steps": [step_on(&f, 2, "mine too")] });
    let refused = f.refused("run", write.clone()).await;
    assert!(refused["changedOutside"].is_object() || refused.to_string().contains("changed"), "{refused}");
    assert_eq!(std::fs::read(f.file()).unwrap(), bytes, "nothing was written");
    f.ok("run", write).await;
    assert_eq!((comment_on(&f, 1), comment_on(&f, 2)), (vec!["mine".to_owned()], vec!["mine too".to_owned()]));
    f.shutdown().await;
}
