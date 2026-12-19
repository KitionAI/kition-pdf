//! Command-level round trips: a new PDF is edited only with engine commands, each edit is checked,
//! then the file is saved (incrementally, as Kition PDF saves; a redaction rewrites it in full),
//! reopened from the saved bytes alone, and compared whole: the inspected document (`file.inspect`:
//! pages, annotations, fields, links, outline, metadata), the comments, bookmarks and form fields
//! as their own commands list them, every page's text, and every page's pixels. A second save of
//! the reopened file must reopen the same.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

const W: u32 = 240;
const H: u32 = 200;

fn run(doc: &mut PdfDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn new_doc() -> PdfDocument {
    PdfDocument::create("Form.pdf", W, H).unwrap()
}

/// What the file keeps. The session's document number, unsaved flag, undo and redo, the file it
/// was opened from, and the file's size in bytes (an incremental save appends) are not content.
fn lasting(doc: &mut PdfDocument) -> Value {
    let mut inspected = run(doc, "file.inspect", json!({}));
    let object = inspected.as_object_mut().unwrap();
    object.remove("fileSize");
    for key in ["dirty", "doc", "path", "undo", "redo"] {
        object["document"].as_object_mut().unwrap().remove(key);
    }
    let mut summary = doc.inspect().unwrap();
    for key in ["canUndo", "canRedo"] {
        summary.as_object_mut().unwrap().remove(key);
    }
    json!({
        "inspect": inspected,
        "summary": summary,
        "comments": run(doc, "comment.list", json!({})),
        "bookmarks": run(doc, "bookmark.list", json!({})),
        "fields": run(doc, "form.listFields", json!({})),
        "links": run(doc, "link.list", json!({})),
        "text": run(doc, "text.extract", json!({})),
    })
}

fn pixels(doc: &PdfDocument) -> Vec<Vec<u8>> {
    let pages = doc.inspect().unwrap()["pages"].as_array().unwrap().clone();
    pages
        .iter()
        .map(|page| {
            let area = &page["area"];
            let (x, y) = (area["x"].as_f64().unwrap(), area["y"].as_f64().unwrap());
            let (w, h) = (area["width"].as_f64().unwrap() as u32, area["height"].as_f64().unwrap() as u32);
            doc.render(x, y, 1.0, w, h).unwrap()
        })
        .collect()
}

fn reopen(doc: &PdfDocument) -> PdfDocument {
    PdfDocument::open("Form.pdf", &doc.save(None).unwrap()).unwrap()
}

fn differences(path: &str, a: &Value, b: &Value, out: &mut Vec<String>) {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for key in x.keys().chain(y.keys().filter(|key| !x.contains_key(*key))) {
                differences(&format!("{path}/{key}"), x.get(key).unwrap_or(&Value::Null), y.get(key).unwrap_or(&Value::Null), out);
            }
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => {
            for (at, (x, y)) in x.iter().zip(y).enumerate() {
                differences(&format!("{path}/{at}"), x, y, out);
            }
        }
        _ if a != b => out.push(format!("{path}: {a} != {b}")),
        _ => {}
    }
}

fn assert_round_trip(doc: &mut PdfDocument) {
    let mut reopened = reopen(doc);
    let (before, after) = (lasting(doc), lasting(&mut reopened));
    let mut changed = Vec::new();
    differences("", &before, &after, &mut changed);
    assert!(changed.is_empty(), "the document after saving and reopening:\n{}", changed.join("\n"));
    assert!(pixels(&reopened) == pixels(doc), "the pages' pixels after saving and reopening");
    let mut again = reopen(&reopened);
    assert_eq!(lasting(&mut again), before, "a second save of the reopened file");
}

#[test]
fn pages_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "First", "at": [20, 40], "fontSize": 18 }));
    run(&mut doc, "page.insertBlank", json!({ "at": 2, "width": 300, "height": 200 }));
    run(&mut doc, "page.addText", json!({ "page": 2, "text": "Second", "at": [20, 40], "fontSize": 18 }));
    run(&mut doc, "page.duplicate", json!({ "pages": [1] }));
    run(&mut doc, "page.rotate", json!({ "pages": [2], "degrees": 90 }));
    run(&mut doc, "page.move", json!({ "pages": [3], "to": 1 }));
    run(&mut doc, "page.setBox", json!({ "pages": [1], "pageBox": "crop", "margins": { "left": 10, "top": 10, "right": 10, "bottom": 10 } }));
    run(&mut doc, "page.number", json!({ "from": 1, "to": 3, "style": "lowerRoman", "prefix": "p-" }));
    let pages = run(&mut doc, "file.inspect", json!({}))["pages"].clone();
    assert_eq!(pages.as_array().unwrap().len(), 3, "{pages}");
    assert_eq!(pages[0]["label"], "p-i", "{pages}");
    assert_round_trip(&mut doc);
}

#[test]
fn comments_and_replies_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Review this sentence", "at": [20, 40], "fontSize": 14 }));
    let note = run(
        &mut doc,
        "comment.add",
        json!({ "page": 1, "kind": "note", "at": [30, 30], "body": "Check 中文 ✓", "author": "Ana", "color": { "rgb": "#FFEF00" } }),
    )["comment"]["id"]
        .clone();
    run(&mut doc, "comment.add", json!({ "page": 1, "kind": "highlight", "find": "this sentence", "author": "Ana" }));
    run(&mut doc, "comment.reply", json!({ "id": note, "body": "Done", "author": "Ben" }));
    run(&mut doc, "comment.setReviewState", json!({ "id": note, "reviewState": "completed", "author": "Ben" }));
    let comments = run(&mut doc, "comment.list", json!({}));
    assert!(comments.to_string().contains("Check 中文 ✓"), "{comments}");
    assert_round_trip(&mut doc);
}

#[test]
fn bookmarks_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "bookmark.add", json!({ "title": "Intro 中文", "page": 1 }));
    run(&mut doc, "bookmark.add", json!({ "title": "Details", "page": 2, "parent": [1] }));
    run(&mut doc, "bookmark.add", json!({ "title": "Appendix ✓", "page": 2 }));
    let bookmarks = run(&mut doc, "bookmark.list", json!({}));
    assert!(bookmarks.to_string().contains("Details"), "{bookmarks}");
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "bookmark.list", json!({})), bookmarks, "the bookmarks themselves survive");
    assert_round_trip(&mut doc);
}

#[test]
fn form_fields_and_values_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "form.addField", json!({ "page": 1, "kind": "text", "name": "name", "frame": { "x": 20, "y": 20, "width": 140, "height": 20 } }));
    run(
        &mut doc,
        "form.addField",
        json!({ "page": 1, "kind": "checkbox", "name": "agree", "frame": { "x": 20, "y": 60, "width": 16, "height": 16 } }),
    );
    run(
        &mut doc,
        "form.addField",
        json!({ "page": 1, "kind": "comboBox", "name": "size", "frame": { "x": 20, "y": 90, "width": 100, "height": 20 }, "options": [{ "value": "S", "label": "S" }, { "value": "M", "label": "M" }, { "value": "L", "label": "L" }] }),
    );
    run(&mut doc, "form.fill", json!({ "values": { "name": "Ana 中文", "agree": true, "size": "M" } }));
    let fields = run(&mut doc, "form.listFields", json!({}));
    assert!(fields.to_string().contains("Ana 中文"), "{fields}");
    assert_round_trip(&mut doc);
}

#[test]
fn links_and_text_edits_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Kition PDF text", "at": [20, 40], "fontSize": 16 }));
    // A line's text is replaced keeping its look (formatting is a paragraph's; the line edit took
    // `bold` and `color` and drew without them, and now refuses them).
    run(&mut doc, "text.edit", json!({ "page": 1, "line": 1, "text": "Kition PDF edited" }));
    assert!(doc.execute("text.edit", json!({ "page": 1, "line": 1, "text": "x", "bold": true })).is_err());
    run(&mut doc, "link.add", json!({ "page": 1, "frame": { "x": 20, "y": 60, "width": 100, "height": 20 }, "url": "https://kition.ai" }));
    run(&mut doc, "link.add", json!({ "page": 1, "frame": { "x": 20, "y": 90, "width": 100, "height": 20 }, "toPage": 2 }));
    let text = run(&mut doc, "text.extract", json!({ "pages": [1] }));
    assert!(text.to_string().contains("Kition PDF edited"), "{text}");
    assert_eq!(run(&mut doc, "link.list", json!({}))["links"].as_array().map_or(0, Vec::len), 2);
    assert_round_trip(&mut doc);
}

#[test]
fn applied_redactions_survive_a_full_rewrite_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Public line", "at": [20, 40], "fontSize": 14 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Secret 4111", "at": [20, 80], "fontSize": 14 }));
    run(&mut doc, "redaction.mark", json!({ "find": "Secret 4111", "fill": { "rgb": "#000000" } }));
    run(&mut doc, "redaction.apply", json!({}));
    let text = run(&mut doc, "text.extract", json!({}));
    assert!(!text.to_string().contains("Secret"), "the redacted text is gone: {text}");
    assert!(text.to_string().contains("Public line"), "{text}");
    assert_round_trip(&mut doc);
    let saved = doc.save(None).unwrap();
    assert!(!saved.windows(6).any(|bytes| bytes == b"Secret"), "the saved file keeps no copy of the redacted text");
}
