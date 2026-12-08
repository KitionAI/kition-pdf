//! Regression (`regressions/issue-hand-undo-step`): the editor's Undo and Redo said only "Undo"
//! and "Redo", and undoing a change on another page left the view where it was. `history` names
//! the steps an undo and a redo would take (the engine's undo labels) and says which pages the
//! person's last undo or redo changed, so the editor names the step and shows that page.

use super::*;

/// Three blank pages.
fn document() -> PdfDocument {
    let mut doc = PdfDocument::create("History.pdf", 200, 150).unwrap();
    doc.execute("page.insertBlank", json!({ "at": 2 })).unwrap();
    doc.execute("page.insertBlank", json!({ "at": 3 })).unwrap();
    PdfDocument::open("History.pdf", &doc.save(None).unwrap()).unwrap()
}

fn history(doc: &PdfDocument) -> Value {
    serde_json::from_str(&doc.history()).unwrap()
}

#[test]
fn history_names_the_steps_and_the_pages_an_undo_changed() {
    let mut doc = document();
    assert_eq!(history(&doc), json!({ "undo": null, "redo": null, "last": null }));
    doc.execute("comment.add", json!({ "page": 3, "kind": "rectangle", "frame": { "x": 20, "y": 20, "width": 100, "height": 80 } })).unwrap();
    assert_eq!(history(&doc)["undo"], json!("Add rectangle"), "the step an undo takes back");

    doc.execute("edit.undo", json!({})).unwrap();
    let answer = history(&doc);
    assert_eq!(answer["last"], json!({ "serial": 1, "undo": true, "label": "Add rectangle", "pages": [2] }), "the undo changed page 3 only");
    assert_eq!(answer["undo"], json!(null));
    assert_eq!(answer["redo"], json!("Add rectangle"));

    doc.execute("edit.redo", json!({})).unwrap();
    assert_eq!(history(&doc)["last"], json!({ "serial": 2, "undo": false, "label": "Add rectangle", "pages": [2] }));

    // A step of the agent's history is not the person's.
    doc.execute("edit.undo", json!({ "scope": "agent" })).ok();
    assert_eq!(history(&doc)["last"]["serial"], json!(2));
}

#[test]
fn only_one_changed_page_is_pointed_at() {
    assert_eq!(changed_pages(&[1, 2, 3], &[1, 9, 3]), vec![1]);
    assert_eq!(changed_pages(&[1, 2, 3], &[4, 5, 6]), Vec::<usize>::new(), "a new epoch changes every stamp: nothing to point at");
    assert_eq!(changed_pages(&[1, 2, 3], &[2, 1, 3]), Vec::<usize>::new(), "reordered pages show in the thumbnails");
    assert_eq!(changed_pages(&[1, 3], &[1, 2, 3]), Vec::<usize>::new(), "an undone delete shows in the thumbnails");
    assert_eq!(changed_pages(&[7], &[8]), vec![0], "the one page of a one-page document");
}
