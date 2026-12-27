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

/// How many entries the answer's list `key` holds.
fn count(answer: &Value, key: &str) -> usize {
    answer[key].as_array().map_or(0, Vec::len)
}

/// How many pixels of `area` (x, y, width, height) of a page's `pixels` are not white.
fn ink(page: &[u8], [x, y, w, h]: [u32; 4]) -> usize {
    let pixel = |x: u32, y: u32| &page[((y * W + x) * 4) as usize..][..4];
    (y..y + h).flat_map(|y| (x..x + w).map(move |x| (x, y))).filter(|(x, y)| pixel(*x, *y) != [0xFF; 4]).count()
}

/// The fields every link of the document's typed objects has: the highlight and the border's width
/// are in no command's answer.
fn link_fields(doc: &PdfDocument) -> Vec<Value> {
    doc.objects().pages.iter().flat_map(|page| &page.links).map(|link| Value::Object(link.fields.clone())).collect()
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
    for (key, value) in view.as_object().unwrap() {
        assert_eq!(&before["initialView"][key], value, "{key} as the document holds it: {before}");
    }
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
    let text = |doc: &mut PdfDocument| run(doc, "text.extract", json!({})).to_string();
    let (field, rectangle) = ([20, 70, 140, 20], [18, 118, 124, 44]);
    let before = pixels(&doc);
    assert!(ink(&before[0], field) > 0 && ink(&before[0], rectangle) > 0, "the field's value and the rectangle are drawn");
    run(&mut doc, "file.flatten", json!({}));
    assert_eq!(count(&run(&mut doc, "comment.list", json!({})), "threads"), 0, "the comments are page content now");
    assert_eq!(count(&run(&mut doc, "form.listFields", json!({})), "fields"), 0, "the fields are page content now");
    let mut reopened = reopen(&doc);
    for doc in [&mut doc, &mut reopened] {
        assert!(text(doc).contains("Ana"), "the field's value is still on the page: {}", text(doc));
        assert!(pixels(doc) == before, "the page looks as it did, with the value and the rectangle");
    }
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
    let fields = link_fields(&doc);
    let with = |key: &str| fields.iter().find(|link| link[key].is_string() && link["url"] != "https://kition.ai/docs").unwrap();
    assert_eq!(with("toPage")["highlight"], "outline", "{fields:?}");
    assert_eq!(with("url")["strokeWidth"].as_f64(), Some(2.0), "{fields:?}");
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "link.list", json!({})), links, "the links themselves survive");
    assert_eq!(link_fields(&reopened), fields, "the links' highlights and borders survive");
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
        json!({ "field": "first", "label": "Given name", "required": true, "maxLength": 20, "default": "Ana", "align": "center", "fontSize": 10 }),
    );
    run(&mut doc, "form.fill", json!({ "values": { "first": "Zoe", "second": "Kim", "agree": true } }));
    assert_eq!(run(&mut doc, "form.listFields", json!({}))["fields"][0]["value"], "Zoe", "filled before it is reset");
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
    assert_eq!(first["label"], "Given name", "{fields}");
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

#[test]
fn edited_images_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Images", "at": [20, 20], "fontSize": 12 }));
    // A flattened rectangle comment is drawn as Form artwork, which page.listImages lists and
    // image.edit turns, mirrors and moves as a whole.
    run(&mut doc, "comment.add", json!({ "page": 1, "kind": "rectangle", "frame": { "x": 20, "y": 60, "width": 80, "height": 40 } }));
    run(&mut doc, "file.flatten", json!({}));
    let images = |doc: &mut PdfDocument| run(doc, "page.listImages", json!({ "page": 1 }));
    let listed = images(&mut doc);
    assert_eq!(listed["count"], 1, "{listed}");
    assert_eq!(listed["images"][0]["kind"], "form", "{listed}");
    assert_eq!(listed["images"][0]["frame"], json!({ "x": 20.0, "y": 60.0, "width": 80.0, "height": 40.0 }), "{listed}");
    run(&mut doc, "image.edit", json!({ "page": 1, "image": 1, "rotation": 90 }));
    let turned = images(&mut doc);
    assert_eq!(turned["images"][0]["rotation"], 90, "{turned}");
    assert_eq!(turned["images"][0]["frame"], json!({ "x": 40.0, "y": 40.0, "width": 40.0, "height": 80.0 }), "turned about its centre: {turned}");
    run(&mut doc, "image.edit", json!({ "page": 1, "image": 1, "flipH": true }));
    run(&mut doc, "image.edit", json!({ "page": 1, "image": 1, "frame": { "x": 120, "y": 100, "width": 40, "height": 60 } }));
    let edited = images(&mut doc);
    let image = &edited["images"][0];
    assert_eq!((image["rotation"].clone(), image["flipH"].clone(), image["flipV"].clone()), (json!(90), json!(true), json!(false)), "{edited}");
    assert_eq!(image["frame"], json!({ "x": 120.0, "y": 100.0, "width": 40.0, "height": 60.0 }), "{edited}");
    let page = pixels(&doc).remove(0);
    assert!(ink(&page, [118, 98, 44, 64]) > 0 && ink(&page, [18, 58, 84, 44]) == 0, "the artwork is drawn where it was moved to");
    let mut reopened = reopen(&doc);
    assert_eq!(images(&mut reopened), edited, "the images after saving and reopening");
    assert_round_trip(&mut doc);
}

#[test]
fn content_edits_and_deletions_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "First item", "at": [20, 30], "fontSize": 12 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Second item", "at": [20, 80], "fontSize": 12 }));
    run(&mut doc, "page.addText", json!({ "page": 2, "text": "Other page", "at": [20, 30], "fontSize": 12 }));
    assert_eq!(run(&mut doc, "content.list", json!({}))["count"], 3);
    run(
        &mut doc,
        "content.set",
        json!({
            "page": 1, "index": 1, "text": "Updated item", "frame": { "x": 30, "y": 40, "width": 160, "height": 30 },
            "fontFamily": "times", "fontSize": 14, "bold": true, "italic": true, "color": { "rgb": "#C02020" }, "align": "center",
        }),
    );
    run(&mut doc, "content.delete", json!({ "page": 1, "index": 2 }));
    let content = run(&mut doc, "content.list", json!({}));
    assert_eq!(content["count"], 2, "{content}");
    let first = &content["items"][0];
    assert_eq!((first["page"].clone(), first["index"].clone(), first["text"].clone()), (json!(1), json!(1), json!("Updated item")), "{content}");
    assert_eq!(
        (first["fontFamily"].clone(), first["bold"].clone(), first["italic"].clone()),
        (json!("Times"), json!(true), json!(true)),
        "{content}"
    );
    assert_eq!(first["fontSize"].as_f64(), Some(14.0), "{content}");
    // The text box keeps the new place and width; its height follows the font size.
    for (key, value) in [("x", 30.0), ("y", 40.0), ("width", 160.0)] {
        assert_eq!(first["frame"][key].as_f64(), Some(value), "{key}: {content}");
    }
    assert_eq!((content["items"][1]["page"].clone(), content["items"][1]["text"].clone()), (json!(2), json!("Other page")), "{content}");
    let text = run(&mut doc, "text.extract", json!({})).to_string();
    assert!(text.contains("Updated item") && !text.contains("First item") && !text.contains("Second item"), "{text}");
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "content.list", json!({})), content, "the added content after saving and reopening");
    assert_round_trip(&mut doc);
}

#[test]
fn measurements_and_scale_survive_save_and_reopen() {
    let mut doc = new_doc();
    // The background is a page-sized rectangle: vector paths for measure.setSnap.
    run(&mut doc, "file.setBackground", json!({ "color": { "rgb": "#F0F0F0" } }));
    let scale = run(
        &mut doc,
        "measure.setScale",
        json!({ "page": 1, "points": [[20, 180], [92, 180]], "distance": 2.54, "unit": "cm", "name": "Plan" }),
    )["scale"]
        .clone();
    assert_eq!((scale["unit"].clone(), scale["areaUnit"].clone()), (json!("cm"), json!("cm²")), "{scale}");
    assert!(scale["x"].as_f64().is_some_and(|x| (x - 2.54 / 72.0).abs() < 1e-9), "72 points are 2.54 cm: {scale}");
    run(&mut doc, "measure.distance", json!({ "page": 1, "points": [[20, 40], [164, 40]], "label": "Width", "author": "Ana" }));
    run(&mut doc, "measure.perimeter", json!({ "page": 1, "points": [[20, 60], [92, 60], [92, 132], [20, 60]], "label": "Edge" }));
    let square = json!([[110, 60], [182, 60], [182, 132], [110, 132]]);
    run(&mut doc, "measure.area", json!({ "page": 1, "points": square.clone(), "label": "Bed" }));
    // The reads: the saved measurements, the scale at a point, a live reading and a snap.
    let reads = |doc: &mut PdfDocument| {
        json!({
            "list": run(doc, "measure.list", json!({})),
            "scale": run(doc, "measure.setScale", json!({ "page": 1, "at": [50, 50] })),
            "info": run(doc, "measure.getInfo", json!({ "page": 1, "kind": "area", "points": square })),
            "snap": run(doc, "measure.setSnap", json!({ "page": 1, "at": [3, 3] })),
        })
    };
    let before = reads(&mut doc);
    assert_eq!(before["list"]["count"], 3, "{before}");
    let measurement = |label: &str| {
        before["list"]["measurements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["label"] == label)
            .cloned()
            .unwrap_or_else(|| panic!("{label}: {before}"))
    };
    assert_eq!(measurement("Width")["reading"]["label"], "5.08 cm", "{before}");
    assert_eq!(measurement("Width")["author"], "Ana", "{before}");
    assert_eq!(measurement("Edge")["reading"]["label"], "8.67 cm", "{before}");
    assert_eq!(measurement("Bed")["reading"]["label"], "6.45 cm²", "{before}");
    for label in ["Width", "Edge", "Bed"] {
        assert_eq!(measurement(label)["scale"], scale, "{label} uses the scale: {before}");
    }
    assert_eq!(before["scale"]["scale"], scale, "{before}");
    assert_eq!(before["info"]["reading"], measurement("Bed")["reading"], "{before}");
    assert_eq!(before["snap"]["snap"]["kind"], "endpoint", "{before}");
    assert_eq!(before["snap"]["snap"]["point"], json!([0.0, 0.0]), "{before}");
    let mut reopened = reopen(&doc);
    assert_eq!(reads(&mut reopened), before, "the reads after saving and reopening");
    assert_round_trip(&mut doc);
}

#[test]
fn permissions_and_signature_fields_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Protected", "at": [20, 40], "fontSize": 14 }));
    run(
        &mut doc,
        "form.addField",
        json!({ "page": 1, "kind": "signature", "name": "Approval", "frame": { "x": 20, "y": 100, "width": 120, "height": 40 } }),
    );
    let signatures = run(&mut doc, "signature.list", json!({}));
    assert_eq!(signatures["count"], 1, "{signatures}");
    assert_eq!((signatures["signatures"][0]["field"].clone(), signatures["signatures"][0]["status"].clone()), (json!("Approval"), json!("unsigned")));
    let protect =
        json!({ "permissionsPassword": "owner-test", "printing": "low", "changes": "commentFillSign", "copy": false, "accessibility": true });
    let security = run(&mut doc, "file.protect", protect)["security"].clone();
    let restricted = json!({
        "protected": true, "method": "AES, 256-bit", "printing": "low", "modify": false, "assemble": false, "copy": false,
        "annotate": true, "fillForms": true, "accessibility": true,
    });
    for (key, value) in restricted.as_object().unwrap() {
        assert_eq!(&security[key], value, "{key}: {security}");
    }
    // The save writes the protection (a full rewrite): until then the session reports it pending. The
    // reopened file, opened without a password, keeps every restriction.
    assert_eq!(security["pending"], true, "{security}");
    let mut reopened = reopen(&doc);
    let security = run(&mut reopened, "file.inspect", json!({}))["security"].clone();
    for (key, value) in restricted.as_object().unwrap() {
        assert_eq!(&security[key], value, "{key} after saving and reopening: {security}");
    }
    assert_eq!((security["pending"].clone(), security["openedAsOwner"].clone()), (json!(false), json!(false)), "{security}");
    assert_eq!(run(&mut reopened, "signature.list", json!({})), signatures, "the signature field after saving and reopening");
    assert!(run(&mut reopened, "text.extract", json!({})).to_string().contains("Protected"));
    let refused = reopened.execute("file.unprotect", json!({})).unwrap_err();
    assert!(refused.contains("owner password"), "the security stays without the permissions password: {refused}");
    // Across the save the document differs only in that flag; the saved file is then compared whole
    // from its reopening.
    let (before, after) = (lasting(&mut doc), lasting(&mut reopened));
    let mut changed = Vec::new();
    differences("", &before, &after, &mut changed);
    assert_eq!(changed, ["/inspect/security/pending: true != false"], "the document after saving and reopening");
    assert!(pixels(&reopened) == pixels(&doc), "the pages' pixels after saving and reopening");
    assert_round_trip(&mut reopened);
}

#[test]
fn security_removals_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Open to all", "at": [20, 40], "fontSize": 14 }));
    run(&mut doc, "file.protect", json!({ "permissionsPassword": "owner-test", "copy": false }));
    assert_eq!(run(&mut doc, "file.unprotect", json!({}))["security"], json!({ "protected": false }));
    let saved = doc.save(None).unwrap();
    assert!(!saved.windows(8).any(|bytes| bytes == b"/Encrypt"), "the saved file is not encrypted");
    let mut reopened = reopen(&doc);
    let inspected = run(&mut reopened, "file.inspect", json!({}));
    assert_eq!(
        (inspected["security"].clone(), inspected["document"]["encrypted"].clone()),
        (json!({ "protected": false }), json!(false)),
        "{inspected}"
    );
    for doc in [&mut doc, &mut reopened] {
        let text = run(doc, "text.extract", json!({})).to_string();
        assert!(text.contains("Open to all"), "the page keeps its text without the protection: {text}");
    }
    assert_round_trip(&mut doc);
}

#[test]
fn headers_footers_watermarks_and_backgrounds_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Body one", "at": [20, 80], "fontSize": 12 }));
    run(
        &mut doc,
        "file.setHeaderFooter",
        json!({ "headerLeft": "Report <<1 of n>>", "footerRight": "<<Page 1 of n>>", "fontSize": 8, "margins": { "left": 20, "top": 12, "right": 20, "bottom": 12 } }),
    );
    run(
        &mut doc,
        "file.setWatermark",
        json!({ "pages": [2], "text": "CONFIDENTIAL", "opacity": 0.4, "rotation": -30, "color": { "rgb": "#C02020" } }),
    );
    run(&mut doc, "file.setBackground", json!({ "color": { "rgb": "#20C040" } }));
    // A pixel near each page's corner (RGBA).
    let corners = |doc: &PdfDocument| {
        let at = (5 * W as usize + 5) * 4;
        pixels(doc).iter().map(|page| page[at..at + 4].to_vec()).collect::<Vec<_>>()
    };
    assert_eq!(corners(&doc), [[0x20_u8, 0xC0, 0x40, 0xFF]; 2], "both pages have the background");
    run(&mut doc, "file.removeMarks", json!({ "kind": "background", "pages": [2] }));
    let page =
        |doc: &mut PdfDocument, number: u32| run(doc, "text.extract", json!({ "pages": [number] }))["pages"][0]["text"].as_str().unwrap().to_owned();
    assert_eq!(page(&mut doc, 1), "Report 1 of 2\nBody one\nPage 1 of 2");
    assert_eq!(page(&mut doc, 2), "Report 2 of 2\nCONFIDENTIAL\nPage 2 of 2");
    // Page 1 keeps its background, page 2 has none.
    assert_eq!(corners(&doc), [vec![0x20_u8, 0xC0, 0x40, 0xFF], vec![0xFF_u8, 0xFF, 0xFF, 0xFF]]);
    let mut reopened = reopen(&doc);
    assert_eq!(
        (page(&mut reopened, 1), page(&mut reopened, 2)),
        (page(&mut doc, 1), page(&mut doc, 2)),
        "the marks' text after saving and reopening"
    );
    assert_eq!(corners(&reopened), corners(&doc), "the background after saving and reopening");
    assert_round_trip(&mut doc);
}

#[test]
fn accessibility_fixes_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Accessible", "at": [20, 40], "fontSize": 14 }));
    // A page with an annotation needs a tab order.
    run(&mut doc, "comment.add", json!({ "page": 1, "kind": "note", "at": [30, 30], "body": "Read me" }));
    let status = |report: &Value, rule: &str| {
        report["results"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["rule"] == rule)
            .map(|row| row["status"].clone())
            .unwrap_or_else(|| panic!("{rule}: {report}"))
    };
    let rules = ["primaryLanguage", "title", "tabOrder"];
    let check = run(&mut doc, "accessibility.check", json!({}));
    for rule in rules {
        assert_eq!(status(&check, rule), "failed", "{rule} before the fix");
    }
    for params in [
        json!({ "rule": "primaryLanguage", "value": "en-US" }),
        json!({ "rule": "title", "value": "Accessible report" }),
        json!({ "rule": "tabOrder" }),
    ] {
        let fixed = run(&mut doc, "accessibility.fix", params.clone());
        assert_eq!(fixed, json!({ "rule": params["rule"], "status": "passed" }), "{params}");
    }
    let reads = |doc: &mut PdfDocument| {
        let view = run(doc, "file.setInitialView", json!({}))["initialView"].clone();
        json!({
            "check": run(doc, "accessibility.check", json!({})),
            "figures": run(doc, "accessibility.listFigures", json!({})),
            "title": run(doc, "file.properties", json!({}))["metadata"]["title"],
            "language": view["language"],
            "displayTitle": view["displayTitle"],
            "comments": run(doc, "comment.list", json!({})),
        })
    };
    let before = reads(&mut doc);
    for rule in rules {
        assert_eq!(status(&before["check"], rule), "passed", "{rule} after the fix");
    }
    assert_eq!(
        (before["title"].clone(), before["language"].clone(), before["displayTitle"].clone()),
        (json!("Accessible report"), json!("en-US"), json!(true))
    );
    assert_eq!(before["figures"]["count"], 0, "{before}");
    // The tab order was set for the note, not made needless by taking the note away.
    assert_eq!(before["comments"]["threads"][0]["comments"][0]["body"], "Read me", "{before}");
    let mut reopened = reopen(&doc);
    assert_eq!(reads(&mut reopened), before, "the reads after saving and reopening");
    assert_round_trip(&mut doc);
}

#[test]
fn pdfa_conversions_survive_save_and_reopen() {
    let mut doc = new_doc();
    run(&mut doc, "page.addText", json!({ "page": 1, "text": "Archive", "at": [20, 40], "fontSize": 14 }));
    run(&mut doc, "comment.add", json!({ "page": 1, "kind": "note", "at": [30, 30], "body": "Note" }));
    let content = |doc: &mut PdfDocument| json!({ "text": run(doc, "text.extract", json!({})), "comments": run(doc, "comment.list", json!({})) });
    let (written, drawn) = (content(&mut doc), pixels(&doc));
    assert!(written["text"].to_string().contains("Archive"), "{written}");
    assert_eq!(written["comments"]["threads"][0]["comments"][0]["body"], "Note", "{written}");
    let unconverted = run(&mut doc, "pdfa.verify", json!({}));
    assert_eq!(unconverted["compliant"], false, "{unconverted}");
    assert!(count(&unconverted, "issues") > 0, "{unconverted}");
    let converted = run(&mut doc, "pdfa.convert", json!({ "level": "2b" }));
    assert_eq!(converted["compliant"], true, "{converted}");
    assert_eq!(converted["declared"]["pdfa"], "PDF/A-2b", "{converted}");
    assert_eq!(converted["declared"]["outputIntents"], json!(["sRGB IEC61966-2.1"]), "{converted}");
    assert_eq!(content(&mut doc), written, "the text and the note after the conversion");
    assert!(pixels(&doc) == drawn, "the page looks as it did before the conversion");
    let reads = |doc: &mut PdfDocument| {
        json!({
            "2b": run(doc, "pdfa.verify", json!({})),
            "3b": run(doc, "pdfa.verify", json!({ "level": "3b" })),
        })
    };
    let before = reads(&mut doc);
    assert_eq!(before["2b"], converted, "{before}");
    assert_eq!(before["3b"]["declared"]["pdfa"], "PDF/A-2b", "the file declares the level it was converted to: {before}");
    let mut reopened = reopen(&doc);
    assert_eq!(reads(&mut reopened), before, "the reads after saving and reopening");
    assert_eq!(content(&mut reopened), written, "the text and the note after saving and reopening");
    assert_round_trip(&mut doc);
}

#[test]
fn fill_and_sign_marks_survive_save_and_reopen() {
    // A fixed clock, 2026-03-14 12:00 UTC, for the dates.
    let mut doc = new_doc().with_clock(|| 1_773_489_600);
    let format = run(&mut doc, "fillSign.setDateFormat", json!({ "format": "yyyy-mm-dd" }));
    assert_eq!((format["format"].clone(), format["today"].clone()), (json!("yyyy-mm-dd"), json!("2026-03-14")), "{format}");
    for mut params in [
        json!({ "kind": "text", "at": [20, 30], "text": "Ana Lopez", "author": "Ana" }),
        json!({ "kind": "date", "at": [20, 60] }),
        json!({ "kind": "date", "at": [20, 90], "format": "dd.mm.yyyy" }),
        json!({ "kind": "check", "at": [150, 30] }),
        json!({ "kind": "cross", "at": [170, 30] }),
        json!({ "kind": "dot", "at": [190, 30] }),
        json!({ "kind": "line", "at": [150, 60] }),
        json!({ "kind": "signature", "at": [20, 140], "text": "Ana Lopez" }),
        json!({ "kind": "initials", "at": [150, 140], "text": "AL" }),
    ] {
        params["page"] = json!(1);
        run(&mut doc, "fillSign.add", params);
    }
    let comments = run(&mut doc, "comment.list", json!({}));
    assert_eq!(comments["count"], 9, "{comments}");
    let bodies: Vec<&str> = comments["threads"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|thread| thread["comments"].as_array().unwrap())
        .filter_map(|comment| comment["body"].as_str())
        .collect();
    // The date takes the format set with fillSign.setDateFormat, unless the mark names its own.
    for body in ["Ana Lopez", "2026-03-14", "14.03.2026"] {
        assert!(bodies.contains(&body), "{body}: {comments}");
    }
    let mut reopened = reopen(&doc);
    assert_eq!(run(&mut reopened, "comment.list", json!({})), comments, "the marks after saving and reopening");
    assert_round_trip(&mut doc);
}
