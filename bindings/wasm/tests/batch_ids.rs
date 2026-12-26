//! An agent's ids mean what they meant when it read them, through every step of a batch: a page
//! deleted by one step does not turn the next step's page into the one after it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

fn four_pages() -> PdfDocument {
    let mut doc = PdfDocument::create("Pages.pdf", 240, 200).unwrap();
    for at in 2..=4 {
        doc.execute("page.insertBlank", json!({ "at": at })).unwrap();
    }
    doc
}

fn pages(doc: &PdfDocument) -> Vec<String> {
    doc.objects().pages.iter().map(|page| format!("page:{}", page.id)).collect()
}

/// The ids and the `key`s of the items an agent's list answers.
fn listed(doc: &mut PdfDocument, command: &str, list: &str, key: &str) -> Vec<(String, String)> {
    let answer = doc.execute_for_agent(command, json!({})).unwrap();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    answer[list].as_array().unwrap().iter().map(|item| (text(&item["id"]), text(&item[key]))).collect()
}

fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

#[test]
fn a_batch_deletes_the_pages_it_names() {
    let mut doc = four_pages();
    let before = pages(&doc);
    let steps = json!([step("page.delete", json!({ "pages": [before[0]] })), step("page.delete", json!({ "pages": [before[1]] }))]);
    doc.execute_for_agent("edit.batch", json!({ "steps": steps })).unwrap();
    assert_eq!(pages(&doc), before[2..]);
    // The page a step before deleted is no page any more: the batch is refused and changes nothing.
    let steps = json!([step("page.delete", json!({ "pages": [before[2]] })), step("page.rotate", json!({ "pages": [before[2]], "degrees": 90 }))]);
    let refused = doc.execute_for_agent("edit.batch", json!({ "steps": steps })).unwrap_err();
    assert!(refused.contains("step 2") && refused.contains(&before[2]), "{refused}");
    assert_eq!(pages(&doc), before[2..]);
}

#[test]
fn several_links_deleted_at_once_are_the_ones_named() {
    let mut doc = four_pages();
    for (at, url) in ["https://one.example/", "https://two.example/", "https://three.example/"].iter().enumerate() {
        let frame = json!({ "x": 10, "y": 20 + 40 * at, "width": 60, "height": 20 });
        doc.execute("link.add", json!({ "page": 1, "frame": frame, "url": url })).unwrap();
    }
    let links = listed(&mut doc, "link.list", "links", "url");
    assert_eq!(links.len(), 3);
    doc.execute_for_agent("link.delete", json!({ "ids": [links[0].0, links[1].0] })).unwrap();
    assert_eq!(listed(&mut doc, "link.list", "links", "url"), links[2..]);
}

#[test]
fn added_text_is_told_by_its_place_when_the_batch_began() {
    let mut doc = four_pages();
    for (at, text) in ["First", "Second", "Third", "Fourth"].iter().enumerate() {
        doc.execute("page.addText", json!({ "page": 1, "text": text, "at": [20, 20 + 40 * at] })).unwrap();
    }
    let texts = |doc: &mut PdfDocument| listed(doc, "content.list", "items", "text").into_iter().map(|(_, text)| text).collect::<Vec<_>>();
    let items = listed(&mut doc, "content.list", "items", "text");
    assert_eq!(texts(&mut doc), ["First", "Second", "Third", "Fourth"]);
    doc.execute_for_agent("content.delete", json!({ "ids": [items[0].0, items[1].0] })).unwrap();
    assert_eq!(texts(&mut doc), ["Third", "Fourth"]);
    assert!(doc.undo().unwrap().0);
    // One gone, the next changed: the change is the second's, not the third's.
    let steps = json!([
        step("content.delete", json!({ "id": items[0].0 })),
        step("content.set", json!({ "id": items[1].0, "text": "Changed" })),
        step("content.set", json!({ "id": items[3].0, "text": "Last" })),
    ]);
    doc.execute_for_agent("edit.batch", json!({ "steps": steps })).unwrap();
    assert_eq!(texts(&mut doc), ["Changed", "Third", "Last"]);
}
