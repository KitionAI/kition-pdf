//! The editor renames and deletes bookmarks in place, so
//! the web engine offers the bookmark tools: their `path` is a bookmark's place in the outline,
//! not a file, and was taken for one (the tools were left out). It still refuses a file argument
//! where one is a file.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

fn titles(doc: &mut PdfDocument) -> Vec<String> {
    let list = doc.execute("bookmark.list", json!({})).unwrap();
    let mut out = Vec::new();
    fn walk(list: &Value, depth: usize, out: &mut Vec<String>) {
        for item in list.as_array().into_iter().flatten() {
            out.push(format!("{}{}@{}", "-".repeat(depth), item["title"].as_str().unwrap_or_default(), item["page"]));
            walk(&item["children"], depth + 1, out);
        }
    }
    walk(&list["bookmarks"], 0, &mut out);
    out
}

#[test]
fn the_web_engine_renames_deletes_moves_and_repoints_bookmarks() {
    let mut doc = PdfDocument::create("Outline.pdf", 240, 200).unwrap();
    doc.execute("page.insertBlank", json!({ "at": 2 })).unwrap();
    for id in ["bookmark.rename", "bookmark.delete", "bookmark.move", "bookmark.setPage"] {
        let command = doc.commands().into_iter().find(|command| command.id == id).unwrap_or_else(|| panic!("{id} is not offered"));
        let schema = command.schema.unwrap();
        assert!(schema.get("path").is_some(), "{id}: its path is a parameter: {schema}");
        assert!(command.mutates, "{id}");
    }
    doc.execute("bookmark.add", json!({ "title": "One", "page": 1 })).unwrap();
    doc.execute("bookmark.add", json!({ "title": "Two", "page": 2 })).unwrap();
    doc.execute("bookmark.add", json!({ "title": "Inner", "page": 1, "parent": [1] })).unwrap();
    doc.execute("bookmark.rename", json!({ "path": [1, 1], "title": "Methods" })).unwrap();
    assert_eq!(titles(&mut doc), ["One@1", "-Methods@1", "Two@2"]);
    doc.execute("bookmark.setPage", json!({ "path": [1, 1], "page": 2 })).unwrap();
    doc.execute("bookmark.move", json!({ "path": [2], "position": 1 })).unwrap();
    assert_eq!(titles(&mut doc), ["Two@2", "One@1", "-Methods@2"]);
    doc.execute("bookmark.delete", json!({ "path": [2] })).unwrap();
    assert_eq!(titles(&mut doc), ["Two@2"]);
    assert!(doc.undo().unwrap().0);
    assert_eq!(titles(&mut doc), ["Two@2", "One@1", "-Methods@2"]);
    // Another tool's `path` is still a file, and refused.
    assert!(doc.commands().iter().all(|command| command.id != "page_insert_file"));
}

/// The titles on the way to the bookmark `id`, as an agent lists it, and how many bookmarks have it.
fn place(doc: &mut PdfDocument, id: &Value) -> (Vec<String>, usize) {
    fn walk(list: &Value, above: &[String], id: &Value, found: &mut Vec<Vec<String>>) {
        for (nth, item) in list.as_array().into_iter().flatten().enumerate() {
            let mut way = above.to_vec();
            way.push(format!("{}.{}", nth + 1, item["title"].as_str().unwrap()));
            if item["id"] == *id {
                found.push(way.clone());
            }
            walk(&item["children"], &way, id, found);
        }
    }
    let list = doc.execute_as("bookmark.list", json!({}), &Origin::agent("a1")).unwrap();
    let mut found = Vec::new();
    walk(&list["bookmarks"], &[], id, &mut found);
    (found.first().cloned().unwrap_or_default(), found.len())
}

/// A bookmark's id is made of its titles, so adding, renaming or moving one changes the ids of
/// others too (those under it, and those of its title after it). The answer names the bookmark the
/// command was about, and no other.
#[test]
fn an_agent_is_answered_the_bookmark_it_added_renamed_or_moved() {
    let mut doc = PdfDocument::create("Outline.pdf", 240, 200).unwrap();
    let page = doc.execute_as("bookmark.list", json!({}), &Origin::agent("a1")).map(|_| doc.objects().pages[0].id.clone()).unwrap();
    let page = json!(format!("page:{page}"));
    let run = |doc: &mut PdfDocument, command: &str, params: Value, way: &[&str]| -> Value {
        let answer = doc.execute_as(command, params.clone(), &Origin::agent("a1")).unwrap();
        assert!(answer.get("ids").is_none(), "{command} {params}: {answer}");
        assert_eq!(place(doc, &answer["id"]), (way.iter().map(|title| (*title).to_owned()).collect(), 1), "{command} {params}: {answer}");
        answer["id"].clone()
    };
    let one = run(&mut doc, "bookmark.add", json!({ "title": "One", "page": page }), &["1.One"]);
    run(&mut doc, "bookmark.add", json!({ "title": "Part", "page": page, "parent": one }), &["1.One", "1.Part"]);
    run(&mut doc, "bookmark.add", json!({ "title": "Part", "page": page, "parent": one, "position": 1 }), &["1.One", "1.Part"]);
    let two = run(&mut doc, "bookmark.add", json!({ "title": "Two", "page": page, "position": 9 }), &["2.Two"]);
    // The title of one before it: the one after changes its id.
    let first = run(&mut doc, "bookmark.add", json!({ "title": "Two", "page": page, "position": 1 }), &["1.Two"]);
    assert_eq!(first, two, "the first of a title has the title's own id");
    // Renamed with bookmarks under it, whose ids change with its title.
    let named = run(&mut doc, "bookmark.rename", json!({ "id": one, "title": "Chapter" }), &["2.Chapter"]);
    run(&mut doc, "bookmark.rename", json!({ "id": named, "title": "Chapter" }), &["2.Chapter"]);
    run(&mut doc, "bookmark.rename", json!({ "id": first, "title": "Chapter" }), &["1.Chapter"]);
    // Two, Chapter, Chapter: moved under a later one, whose place moves up; to the end; to the start.
    let list = doc.execute_as("bookmark.list", json!({}), &Origin::agent("a1")).unwrap();
    let id = |nth: usize| list["bookmarks"][nth]["id"].clone();
    let under = run(&mut doc, "bookmark.move", json!({ "id": id(0), "parent": id(1) }), &["1.Chapter", "3.Chapter"]);
    let last = run(&mut doc, "bookmark.move", json!({ "id": under }), &["3.Chapter"]);
    let first = run(&mut doc, "bookmark.move", json!({ "id": last, "position": 1 }), &["1.Chapter"]);
    // A place before the first is the first.
    run(&mut doc, "bookmark.add", json!({ "title": "Preface", "page": page, "position": -1 }), &["1.Preface"]);
    run(&mut doc, "bookmark.move", json!({ "id": first, "position": -3 }), &["1.Chapter"]);
}

/// The steps of a batch answer as their commands do, each with the id its bookmark has when the
/// batch is done.
#[test]
fn the_steps_of_a_batch_answer_the_bookmarks_they_were_about() {
    let agent = Origin::agent("a1");
    let mut doc = PdfDocument::create("Outline.pdf", 240, 200).unwrap();
    let page = json!(format!("page:{}", doc.objects().pages[0].id));
    let add = |title: &str, position: i64| json!({ "command": "bookmark.add", "params": { "title": title, "page": page, "position": position } });
    let answer = doc.execute_as("edit.batch", json!({ "steps": [add("Two", 1), add("One", 1), add("Two", 1)] }), &agent).unwrap();
    // The first step's bookmark gave its id to the last one's, which stands before it now.
    let places = |doc: &mut PdfDocument, answer: &Value| -> Vec<Vec<String>> {
        answer["steps"].as_array().unwrap().iter().map(|step| place(doc, &step["id"]).0).collect()
    };
    assert_eq!(places(&mut doc, &answer), [["3.Two"], ["2.One"], ["1.Two"]], "{answer}");
    let id = |nth: usize| answer["steps"][nth]["id"].clone();
    let steps = json!([
        { "command": "bookmark.rename", "params": { "id": id(1), "title": "Chapter" } },
        { "command": "bookmark.move", "params": { "id": id(2), "position": 2 } },
        { "command": "bookmark.delete", "params": { "id": id(0) } },
    ]);
    let answer = doc.execute_as("edit.batch", json!({ "steps": steps }), &agent).unwrap();
    assert_eq!(places(&mut doc, &answer)[..2], [["1.Chapter"], ["2.Two"]], "{answer}");
    assert_eq!(answer["steps"][2].get("id"), None, "{answer}");
}

/// A step that writes the whole file anew, as a password does, or a conversion to PDF/A when the file
/// has no comment of binary bytes at its start, numbers the bookmarks' objects anew: the steps
/// before it answer their bookmarks all the same.
#[test]
fn the_bookmarks_of_a_batch_are_answered_across_a_file_written_anew() {
    let agent = Origin::agent("a1");
    let protect = json!({ "command": "file.protect", "params": { "permissionsPassword": "Tr0ub4dor" } });
    let convert = json!({ "command": "pdfa.convert", "params": {} });
    let sparse = b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 20 0 R >> endobj
20 0 obj << /Type /Pages /Kids [31 0 R] /Count 1 /MediaBox [0 0 200 200] >> endobj
31 0 obj << /Type /Page /Parent 20 0 R /Resources << >> >> endobj
trailer << /Root 1 0 R >>
%%EOF";
    for (anew, last) in [(&protect, false), (&protect, true), (&convert, false), (&convert, true)] {
        let mut doc = PdfDocument::open("Outline.pdf", sparse).unwrap();
        let page = json!(format!("page:{}", doc.objects().pages[0].id));
        let add = |title: &str, position: i64| json!({ "command": "bookmark.add", "params": { "title": title, "page": page, "position": position } });
        let steps = if last { json!([add("Two", 1), add("One", 1), anew]) } else { json!([add("Two", 1), add("One", 1), anew, add("Two", 1)]) };
        let answer = doc.execute_as("edit.batch", json!({ "steps": steps }), &agent).unwrap();
        let place = |doc: &mut PdfDocument, step: usize| place(doc, &answer["steps"][step]["id"]).0;
        if last {
            assert_eq!([place(&mut doc, 0), place(&mut doc, 1)], [["2.Two"], ["1.One"]], "{answer}");
        } else {
            assert_eq!([place(&mut doc, 0), place(&mut doc, 1), place(&mut doc, 3)], [["3.Two"], ["2.One"], ["1.Two"]], "{answer}");
        }
    }
}

/// Bookmarks made from the headings answer their own ids alone, not that of an older bookmark
/// whose title they brought in again.
#[test]
fn bookmarks_from_the_structure_answer_only_themselves() {
    let agent = Origin::agent("a1");
    let tagged = b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R /StructTreeRoot 4 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >> endobj
3 0 obj << /Type /Page /Parent 2 0 R >> endobj
4 0 obj << /Type /StructTreeRoot /K 5 0 R >> endobj
5 0 obj << /S /Document /K [6 0 R 7 0 R] >> endobj
6 0 obj << /S /H1 /Pg 3 0 R /ActualText (Report) >> endobj
7 0 obj << /S /H2 /Pg 3 0 R /ActualText (Findings) >> endobj
trailer << /Root 1 0 R >>
%%EOF";
    let mut doc = PdfDocument::open("Tagged.pdf", tagged).unwrap();
    for titles in [["1.Untitled"], ["2.Untitled"]] {
        let answer = doc.execute_as("bookmark.addFromStructure", json!({}), &agent).unwrap();
        let ids = answer["ids"].as_array().unwrap().clone();
        let ways: Vec<Vec<String>> = ids.iter().map(|id| place(&mut doc, id).0).collect();
        let want = [vec!["1.Untitled"], vec!["1.Untitled", "1.Report"], vec!["1.Untitled", "1.Report", "1.Findings"]];
        assert_eq!(ways, want, "{answer}");
        let last = json!(format!("bookmark:{}", doc.objects().bookmarks.last().unwrap().id));
        assert_eq!(place(&mut doc, &last).0, titles);
    }
    // In a batch too, with the ids they have at its end: a later step brings the title in again.
    let mut doc = PdfDocument::open("Tagged.pdf", tagged).unwrap();
    let page = json!(format!("page:{}", doc.objects().pages[0].id));
    let steps = json!([
        { "command": "bookmark.addFromStructure", "params": {} },
        { "command": "bookmark.add", "params": { "title": "Untitled", "page": page, "position": 1 } },
    ]);
    let answer = doc.execute_as("edit.batch", json!({ "steps": steps }), &agent).unwrap();
    let ways: Vec<Vec<String>> = answer["steps"][0]["ids"].as_array().unwrap().iter().map(|id| place(&mut doc, id).0).collect();
    assert_eq!(ways, [vec!["2.Untitled"], vec!["2.Untitled", "1.Report"], vec!["2.Untitled", "1.Report", "1.Findings"]], "{answer}");
    assert_eq!(place(&mut doc, &answer["steps"][1]["id"]).0, ["1.Untitled"], "{answer}");
}
