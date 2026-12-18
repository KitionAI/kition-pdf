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
        json!({ "page": 1, "kind": "combo", "name": "size", "frame": { "x": 20, "y": 90, "width": 100, "height": 20 }, "options": ["S", "M", "L"] }),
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

/// How many entries the answer's list `key` holds.
fn count(answer: &Value, key: &str) -> usize {
    answer[key].as_array().map_or(0, Vec::len)
}

#[test]
fn document_properties_and_initial_view_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Properties", "at": [20, 40], "fontSize": 16 }));
    let set = json!({ "title": "Report 中文", "author": "Ana", "subject": "Round trip ✓", "keywords": "pdf, test" });
    let properties = run(&mut doc, "file.properties", json!({ "set": set }));
    assert_eq!(properties["metadata"], set, "{properties}");
    let view = json!({
        "navigation": "bookmarks",
        "layout": "twoUpContinuous",
        "magnification": 150.0,
        "page": 2,
        "fitWindow": true,
        "centerWindow": true,
        "displayTitle": true,
        "hideToolbar": true,
        "language": "en-US",
        "binding": "right",
    });
    let initial = run(&mut doc, "file.setInitialView", view.clone())["initialView"].clone();
    for (key, value) in view.as_object().unwrap() {
        assert_eq!(&initial[key], value, "{key}: {initial}");
    }
    // The reads: what each answers before the save is what it answers after the reopen. The audit's
    // document overhead and every share measure the file, which the incremental save appends to, so
    // the audit is compared by each other category's bytes; the revision list gains the saved
    // revision and keeps every earlier one.
    let categories = |audit: &Value| {
        audit["categories"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|row| row["category"] != "Document Overhead")
            .map(|row| (row["category"].clone(), row["bytes"].clone()))
            .collect::<Vec<_>>()
    };
    let reads = |doc: &mut PdfDocument| {
        json!({
            "metadata": run(doc, "file.properties", json!({}))["metadata"],
            "initialView": run(doc, "file.setInitialView", json!({}))["initialView"],
            "hidden": run(doc, "file.getHiddenInfo", json!({})),
            "space": json!(categories(&run(doc, "file.auditSpace", json!({})))),
            "actions": run(doc, "action.list", json!({})),
        })
    };
    let before = reads(&mut doc);
    assert_eq!(before["metadata"], set, "{before}");
    assert!(count(&before["actions"], "actions") > 0, "{before}");
    let revisions = run(&mut doc, "file.listRevisions", json!({}));
    let mut reopened = reopen(&doc);
    assert_eq!(reads(&mut reopened), before, "the reads after saving and reopening");
    let saved = run(&mut reopened, "file.listRevisions", json!({}));
    let (old, new) = (revisions["revisions"].as_array().unwrap(), saved["revisions"].as_array().unwrap());
    assert!(new.len() > old.len() && new[..old.len()] == old[..], "the earlier revisions are kept: {revisions} then {saved}");
    assert_eq!(saved["unsavedChanges"], false, "{saved}");
    assert_round_trip(&mut doc);
}

#[test]
fn flattened_comments_and_fields_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Flatten", "at": [20, 40], "fontSize": 16 }));
    run(&mut doc, "comment.add", json!({ "page": 1, "kind": "rectangle", "frame": { "x": 20, "y": 120, "width": 120, "height": 40 } }));
    run(&mut doc, "form.addField", json!({ "page": 1, "kind": "text", "name": "name", "frame": { "x": 20, "y": 70, "width": 140, "height": 20 } }));
    run(&mut doc, "form.fill", json!({ "values": { "name": "Ana" } }));
    run(&mut doc, "file.flatten", json!({}));
    assert_eq!(count(&run(&mut doc, "comment.list", json!({})), "threads"), 0, "the comments are page content now");
    assert_eq!(count(&run(&mut doc, "form.listFields", json!({})), "fields"), 0, "the fields are page content now");
    assert_round_trip(&mut doc);
}

#[test]
fn removed_marks_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "file.setWatermark", json!({ "text": "DRAFT" }));
    run(&mut doc, "file.setHeaderFooter", json!({ "headerLeft": "Header text", "fontSize": 8 }));
    let page = |doc: &mut PdfDocument, number: u32| run(doc, "text.extract", json!({ "pages": [number] })).to_string();
    assert!(page(&mut doc, 1).contains("Header text") && page(&mut doc, 1).contains("DRAFT"), "{}", page(&mut doc, 1));
    run(&mut doc, "file.removeMarks", json!({ "kind": "headerFooter" }));
    run(&mut doc, "file.removeMarks", json!({ "kind": "watermark", "pages": [1] }));
    let (first, second) = (page(&mut doc, 1), page(&mut doc, 2));
    assert!(!first.contains("Header text") && !first.contains("DRAFT"), "page 1 keeps no mark: {first}");
    assert!(!second.contains("Header text") && second.contains("DRAFT"), "page 2 keeps its watermark: {second}");
    assert_round_trip(&mut doc);
}

#[test]
fn hidden_information_removals_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Sanitize", "at": [20, 40], "fontSize": 16 }));
    run(&mut doc, "file.properties", json!({ "set": { "title": "Hidden title", "author": "Ana" } }));
    run(&mut doc, "comment.add", json!({ "page": 1, "kind": "note", "at": [30, 30], "body": "Remove me" }));
    run(&mut doc, "bookmark.add", json!({ "title": "Keep me", "page": 1 }));
    let counts = |doc: &mut PdfDocument| {
        let hidden = run(doc, "file.getHiddenInfo", json!({}));
        let of = |category: &str| {
            hidden["categories"].as_array().unwrap().iter().find(|row| row["category"] == category).map_or(0, |row| row["count"].as_u64().unwrap())
        };
        (of("metadata"), of("comments"), of("bookmarks"))
    };
    let (metadata, comments, bookmarks) = counts(&mut doc);
    assert!(metadata > 1 && comments > 0 && bookmarks > 0, "{:?}", counts(&mut doc));
    run(&mut doc, "file.removeHidden", json!({ "categories": ["metadata", "comments"] }));
    // The title and author go; file.getHiddenInfo still counts one metadata entry afterwards.
    let (left, comments, kept) = counts(&mut doc);
    assert!(left < metadata && comments == 0 && kept == bookmarks, "the listed categories are removed, the others stay: {:?}", counts(&mut doc));
    let properties = run(&mut doc, "file.properties", json!({}))["metadata"].clone();
    assert_eq!(properties, json!({ "title": "", "author": "", "subject": "", "keywords": "" }));
    assert_eq!(count(&run(&mut doc, "comment.list", json!({})), "threads"), 0);
    assert_eq!(count(&run(&mut doc, "bookmark.list", json!({})), "bookmarks"), 1);
    let hidden = run(&mut doc, "file.getHiddenInfo", json!({}));
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "file.getHiddenInfo", json!({})), hidden, "what is left to remove after saving and reopening");
    assert_round_trip(&mut doc);
}

#[test]
fn page_deletions_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "page.insertBlank", json!({ "at": 3, "width": 300, "height": 200 }));
    for (page, text) in [(1, "Page one"), (2, "Page two"), (3, "Page three")] {
        run(&mut doc, "page.addText", json!({ "page": page, "text": text, "at": [20, 40], "fontSize": 16 }));
    }
    run(&mut doc, "page.delete", json!({ "pages": [2] }));
    let pages = run(&mut doc, "file.inspect", json!({}))["pages"].clone();
    assert_eq!(pages.as_array().unwrap().len(), 2, "{pages}");
    assert_eq!(pages[1]["width"], 300.0, "{pages}");
    let text = run(&mut doc, "text.extract", json!({})).to_string();
    assert!(text.contains("Page one") && text.contains("Page three") && !text.contains("Page two"), "{text}");
    assert_round_trip(&mut doc);
}

#[test]
fn text_reads_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Kition PDF text", "at": [20, 40], "fontSize": 16 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Second line of text", "at": [20, 70], "fontSize": 12 }));
    run(&mut doc, "page.addText", json!({ "page": 2, "text": "Another page", "at": [20, 40], "fontSize": 12 }));
    let reads = |doc: &mut PdfDocument| {
        json!({
            "find": run(doc, "text.find", json!({ "text": "text", "context": 10 })),
            "select": run(doc, "text.select", json!({ "page": 1, "endPage": 2, "anchor": [0, 0], "focus": [240, 200] })),
            "lines": run(doc, "text.listLines", json!({ "page": 1 })),
            "paragraphs": run(doc, "text.listParagraphs", json!({ "page": 1 })),
        })
    };
    let before = reads(&mut doc);
    assert_eq!(before["find"]["count"], 2, "{before}");
    assert!(before["select"]["text"].as_str().unwrap().contains("Kition PDF text"), "{before}");
    assert!(before["select"]["text"].as_str().unwrap().contains("Another page"), "{before}");
    assert_eq!(count(&before["lines"], "lines"), 2, "{before}");
    assert!(count(&before["paragraphs"], "paragraphs") > 0, "{before}");
    let mut reopened = reopen(&doc);
    assert_eq!(reads(&mut reopened), before, "the reads after saving and reopening");
    assert_round_trip(&mut doc);
}

#[test]
fn edited_and_detected_links_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Read https://kition.ai/docs today", "at": [10, 150], "fontSize": 10 }));
    run(&mut doc, "link.add", json!({ "page": 1, "frame": { "x": 20, "y": 20, "width": 80, "height": 20 }, "url": "https://example.com" }));
    run(&mut doc, "link.add", json!({ "page": 1, "frame": { "x": 20, "y": 50, "width": 80, "height": 20 }, "toPage": 2 }));
    run(&mut doc, "link.add", json!({ "page": 1, "frame": { "x": 130, "y": 20, "width": 80, "height": 20 }, "url": "https://example.org" }));
    run(
        &mut doc,
        "link.edit",
        json!({ "page": 1, "index": 1, "url": "https://kition.ai/edited", "frame": { "x": 24, "y": 24, "width": 90, "height": 16 }, "border": true, "color": { "rgb": "#E32222" }, "width": 2 }),
    );
    run(&mut doc, "link.edit", json!({ "page": 1, "index": 2, "highlight": "outline" }));
    run(&mut doc, "link.delete", json!({ "page": 1, "index": 3 }));
    let created = run(&mut doc, "link.addFromUrls", json!({}));
    assert!(created["created"].to_string().contains("https://kition.ai/docs"), "{created}");
    let links = run(&mut doc, "link.list", json!({}));
    assert_eq!(links["count"], 3, "{links}");
    let list = links["links"].as_array().unwrap();
    let edited = list.iter().find(|link| link["url"] == "https://kition.ai/edited").unwrap_or_else(|| panic!("{links}"));
    assert_eq!((edited["border"].clone(), edited["color"].clone()), (json!(true), json!({ "rgb": "#E32222" })), "{links}");
    assert!(edited["frame"]["width"].as_f64().is_some_and(|width| (width - 90.0).abs() < 0.01), "{links}");
    assert!(list.iter().any(|link| link["toPage"] == 2), "{links}");
    assert!(list.iter().any(|link| link["url"].as_str().is_some_and(|url| url.contains("kition.ai/docs"))), "{links}");
    assert!(!links.to_string().contains("example.org"), "the deleted link is gone: {links}");
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "link.list", json!({})), links, "the links themselves survive");
    assert_round_trip(&mut doc);
}

#[test]
fn removed_links_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "link.add", json!({ "page": 1, "frame": { "x": 20, "y": 20, "width": 80, "height": 20 }, "url": "https://kition.ai" }));
    run(&mut doc, "link.add", json!({ "page": 2, "frame": { "x": 20, "y": 50, "width": 80, "height": 20 }, "toPage": 1 }));
    assert_eq!(run(&mut doc, "link.removeAll", json!({}))["removed"], 2);
    assert_eq!(run(&mut doc, "link.list", json!({}))["count"], 0);
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "link.list", json!({}))["count"], 0, "no link comes back");
    assert_round_trip(&mut doc);
}

#[test]
fn form_properties_actions_and_tab_order_survive_save_and_reopen() {
    let mut doc = new_doc();
    for (kind, name, x, y, width, height) in [
        ("text", "first", 20, 20, 90, 20),
        ("text", "second", 130, 20, 90, 20),
        ("checkbox", "agree", 20, 60, 16, 16),
        ("text", "third", 20, 100, 90, 20),
    ] {
        run(
            &mut doc,
            "form.addField",
            json!({ "page": 1, "kind": kind, "name": name, "frame": { "x": x, "y": y, "width": width, "height": height } }),
        );
    }
    run(
        &mut doc,
        "form.setProps",
        json!({ "field": "first", "tooltip": "Given name", "required": true, "maxLength": 20, "default": "Ana", "align": "center", "fontSize": 10 }),
    );
    run(&mut doc, "form.fill", json!({ "values": { "first": "Zoe", "second": "Kim", "agree": true } }));
    run(&mut doc, "form.reset", json!({ "fields": ["first"] }));
    run(&mut doc, "form.deleteField", json!({ "field": "third" }));
    let actions = json!([
        { "trigger": "mouseUp", "url": "https://kition.ai" },
        { "trigger": "onFocus", "reset": ["first"] },
        { "trigger": "mouseEnter", "hide": ["agree"] },
    ]);
    run(&mut doc, "form.setActions", json!({ "field": "second", "actions": actions }));
    let order = run(&mut doc, "form.setTabOrder", json!({ "order": "column" }))["tabOrder"].clone();
    assert_eq!(order, json!(["first", "agree", "second"]));

    let fields = run(&mut doc, "form.listFields", json!({}));
    let field = |name: &str| fields["fields"].as_array().unwrap().iter().find(|field| field["name"] == name).cloned();
    assert!(field("third").is_none(), "the deleted field is gone: {fields}");
    let first = field("first").unwrap();
    assert_eq!(first["value"], "Ana", "reset to its default: {fields}");
    assert_eq!(
        (first["required"].clone(), first["align"].clone(), first["maxLength"].clone()),
        (json!(true), json!("center"), json!(20)),
        "{fields}"
    );
    assert_eq!(first["tooltip"], "Given name", "{fields}");
    assert_eq!(first["fontSize"].as_f64(), Some(10.0), "{fields}");
    assert_eq!(field("second").unwrap()["value"], "Kim", "{fields}");
    let tabs = |fields: &Value| {
        let mut list: Vec<(u64, String)> = fields["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| (field["widgets"][0]["tab"].as_u64().unwrap(), field["name"].as_str().unwrap().to_owned()))
            .collect();
        list.sort();
        list.into_iter().map(|(_, name)| name).collect::<Vec<_>>()
    };
    assert_eq!(tabs(&fields), ["first", "agree", "second"], "{fields}");
    let listed = run(&mut doc, "form.listActions", json!({ "field": "second" }));
    assert_eq!(count(&listed, "actions"), 3, "{listed}");
    for action in actions.as_array().unwrap() {
        assert!(listed["actions"].as_array().unwrap().contains(action), "{action} in {listed}");
    }
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "form.listActions", json!({ "field": "second" })), listed, "the actions survive");
    assert_eq!(tabs(&run(&mut reopened, "form.listFields", json!({}))), ["first", "agree", "second"], "the tab order survives");
    assert_round_trip(&mut doc);
}

#[test]
fn detected_form_fields_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Name: ____________", "at": [10, 60], "fontSize": 10 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "City: ____________", "at": [10, 120], "fontSize": 10 }));
    let detected = run(&mut doc, "form.detectFields", json!({}));
    let found = detected["fields"].as_array().unwrap();
    assert!(found.len() >= 2, "{detected}");
    let fields = run(&mut doc, "form.listFields", json!({}));
    for field in found {
        assert!(fields["fields"].as_array().unwrap().iter().any(|listed| listed["name"] == field["name"]), "{field} added: {fields}");
    }
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "form.listFields", json!({})), fields, "the detected fields survive");
    assert_round_trip(&mut doc);
}

#[test]
fn cleared_redaction_marks_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Keep 4111", "at": [20, 40], "fontSize": 14 }));
    let annotations = |doc: &mut PdfDocument| count(&run(doc, "file.inspect", json!({})), "annotations");
    run(&mut doc, "redaction.mark", json!({ "find": "4111" }));
    let marked = run(&mut doc, "redaction.mark", json!({ "page": 1, "frame": { "x": 20, "y": 120, "width": 60, "height": 20 } }));
    assert_eq!(marked["marksPending"], 2, "{marked}");
    assert_eq!(annotations(&mut doc), 2);
    run(&mut doc, "redaction.clear", json!({}));
    assert_eq!(annotations(&mut doc), 0, "the marks are gone");
    assert!(doc.execute("redaction.clear", json!({})).is_err(), "no mark is left to clear");
    assert!(run(&mut doc, "text.extract", json!({})).to_string().contains("Keep 4111"), "the marked text was not removed");
    let mut reopened = reopen(&doc);
    assert!(reopened.execute("redaction.clear", json!({})).is_err(), "no mark comes back after reopening");
    assert_round_trip(&mut doc);
}
