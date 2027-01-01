//! End-to-end tests of the automation tools, on synthetic PDFs.

use std::path::{Path, PathBuf};

use kition_pdf_automation::{Automation, Content, ToolError, tools};
use serde_json::{Value, json};

/// A PDF with `n` 200×300 pt pages reading "Page 1", "Page 2", …
fn fixture(n: usize) -> Vec<u8> {
    let mut objs: Vec<Vec<u8>> = vec![b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()];
    let kids: Vec<String> = (0..n).map(|i| format!("{} 0 R", 4 + 2 * i)).collect();
    objs.push(format!("<< /Type /Pages /Kids [{}] /Count {n} /MediaBox [0 0 200 300] >>", kids.join(" ")).into_bytes());
    objs.push(b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_vec());
    for i in 0..n {
        objs.push(format!("<< /Type /Page /Parent 2 0 R /Contents {} 0 R /Resources << /Font << /F1 3 0 R >> >> >>", 5 + 2 * i).into_bytes());
        let body = format!("BT /F1 24 Tf 20 150 Td (Page {}) Tj ET", i + 1);
        objs.push(format!("<< /Length {} >>\nstream\n{body}\nendstream", body.len()).into_bytes());
    }
    pdf(&objs)
}

/// A PDF of the objects `objs`, numbered from 1, the catalog first.
fn pdf(objs: &[Vec<u8>]) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

/// A fresh directory with `a.pdf` (3 pages) and `b.pdf` (2 pages).
fn workdir(test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kition-pdf-automation-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("a.pdf"), fixture(3)).unwrap();
    std::fs::write(dir.join("b.pdf"), fixture(2)).unwrap();
    dir
}

fn auto(dir: &Path) -> Automation {
    Automation::new().with_root(dir).unwrap().with_clock(|| 1_700_000_000)
}

/// The id of the comment thread at `page` and `index` (from 1, as comment.list numbers them).
fn thread_id(a: &mut Automation, doc: u64, page: u64, index: u64) -> String {
    let list = ok(a, "comment.list", json!({ "doc": doc }));
    let thread = list["threads"].as_array().unwrap().iter().find(|t| t["page"] == page && t["index"] == index).cloned();
    thread.unwrap_or_else(|| panic!("no thread {index} on page {page}: {list}"))["id"].as_str().unwrap().to_owned()
}

/// A frame or area `{x, y, width, height}` as its corners `[x0, y0, x1, y1]`.
fn corners(v: &Value) -> Vec<f64> {
    let n = |key: &str| v[key].as_f64().unwrap_or_else(|| panic!("{key} in {v}"));
    vec![n("x"), n("y"), n("x") + n("width"), n("y") + n("height")]
}

fn ok(a: &mut Automation, tool: &str, args: Value) -> Value {
    match a.call(tool, &args) {
        Ok(mut c) => match c.remove(0) {
            Content::Json(v) => v,
            other => panic!("{tool}: expected JSON, got {other:?}"),
        },
        Err(e) => panic!("{tool} {args}: {e}"),
    }
}

fn page_text(a: &mut Automation, doc: u64) -> Vec<String> {
    ok(a, "text.extract", json!({ "doc": doc }))["pages"].as_array().unwrap().iter().map(|p| p["text"].as_str().unwrap().trim().to_string()).collect()
}

#[test]
fn tool_table_is_well_formed() {
    let all = tools();
    let mut names = std::collections::HashSet::new();
    for t in &all {
        assert!(names.insert(t.name), "duplicate tool {}", t.name);
        // A kit command's tool is named by the command id (`page.insertBlank`: letters and dots); the
        // tools only the headless executable offers keep lowercase words joined by `_`.
        let id = t.name.split('.').all(|part| part.starts_with(|c: char| c.is_ascii_lowercase()) && part.chars().all(|c| c.is_ascii_alphanumeric()));
        let words = t.name.chars().all(|c| c.is_ascii_lowercase() || c == '_');
        assert!(t.name.len() <= 64 && (words || (id && t.name.contains('.'))), "bad tool name {}", t.name);
        assert_eq!(t.input_schema["type"], "object", "{}", t.name);
        let props = t.input_schema["properties"].as_object().unwrap();
        for r in t.input_schema["required"].as_array().unwrap() {
            assert!(props.contains_key(r.as_str().unwrap()), "{}: required {r} is not a property", t.name);
        }
        assert!(!(t.read_only && t.destructive), "{} is both read-only and destructive", t.name);
        if let Some(c) = t.command {
            assert!(kition_pdf_engine::commands::command(c).is_some(), "{} names unregistered command {c}", t.name);
        }
    }
}

/// Each of these writes to its required `path` and replaces an existing file there, so the MCP
/// annotations must not tell clients the call is read-only or harmless.
#[test]
fn file_writing_tools_are_not_read_only() {
    for name in ["doc_export_data", "accessibility_report", "image_save"] {
        let t = tools().into_iter().find(|t| t.name == name).unwrap();
        assert!(!t.read_only, "{name} writes a file but advertises read-only");
        assert!(t.destructive, "{name} overwrites its path but advertises non-destructive");
    }
}

#[test]
fn find_matches_case_and_whole_words_when_asked() {
    let dir = workdir("find-options");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let count = |a: &mut Automation, args: Value| ok(a, "text.find", args)["count"].as_u64().unwrap();
    assert_eq!(count(&mut a, json!({ "doc": doc, "text": "page 2" })), 1, "case-insensitive by default");
    assert_eq!(count(&mut a, json!({ "doc": doc, "text": "page 2", "matchCase": true })), 0);
    assert_eq!(count(&mut a, json!({ "doc": doc, "text": "Page 2", "matchCase": true })), 1);
    assert_eq!(count(&mut a, json!({ "doc": doc, "text": "Pag" })), 3, "a part of a word matches by default");
    assert_eq!(count(&mut a, json!({ "doc": doc, "text": "Pag", "wholeWord": true })), 0);
    assert_eq!(count(&mut a, json!({ "doc": doc, "text": "Page", "wholeWord": true })), 3);
    assert!(a.call("text.find", &json!({ "doc": doc, "text": "Page", "wholeWord": "yes" })).is_err());
}

#[test]
fn open_inspect_render_and_find() {
    let dir = workdir("inspect");
    let mut a = auto(&dir);
    let opened = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }));
    assert_eq!(opened["pages"], 3);
    assert_eq!(opened["editable"], true);
    let doc = opened["doc"].as_u64().unwrap();

    let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
    assert_eq!(info["pages"].as_array().unwrap().len(), 3);
    assert_eq!(info["pages"][0]["width"], 200.0);
    assert_eq!(info["pages"][1]["label"], "2");

    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 2", "Page 3"]);

    let found = ok(&mut a, "text.find", json!({ "doc": doc, "text": "page  2" }));
    assert_eq!(found["count"], 1);
    assert_eq!(found["matches"][0]["page"], 2);
    let rect = corners(&found["matches"][0]["areas"][0]);
    assert!(rect[1] > 100.0 && rect[3] < 160.0, "the area is top-left based: {rect:?}");

    let png = a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 72 })).unwrap();
    let Content::Png { data, width, height } = &png[0] else { panic!("expected an image") };
    assert_eq!((*width, *height), (200, 300));
    assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
    let decoder = png::Decoder::new(std::io::Cursor::new(data.as_slice()));
    let info = decoder.read_info().unwrap().info().clone();
    assert_eq!((info.width, info.height), (200, 300));
}

/// file.properties answers facts for a person and the metadata a person may change, with every
/// detail it answered before; `set` changes the metadata as one undo step.
#[test]
fn file_properties_reads_facts_and_sets_metadata_in_one_step() {
    let dir = workdir("properties");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let props = ok(&mut a, "file.properties", json!({ "doc": doc }));
    let fact = |props: &Value, label: &str| {
        props["facts"].as_array().unwrap().iter().find(|f| f["label"] == label).map(|f| f["value"].as_str().unwrap().to_owned())
    };
    assert_eq!(fact(&props, "Pages").as_deref(), Some("3"), "{props}");
    assert_eq!(fact(&props, "Page size").as_deref(), Some("200 × 300 pt (70.6 × 105.8 mm)"));
    assert_eq!(fact(&props, "Tagged").as_deref(), Some("No"));
    assert!(fact(&props, "File size").unwrap().contains(" bytes"));
    assert_eq!(props["metadata"], json!({ "title": "", "author": "", "subject": "", "keywords": "" }));
    assert_eq!(props["pages"].as_array().unwrap().len(), 3, "the details it answered before stay");

    let set = ok(&mut a, "file.properties", json!({ "doc": doc, "set": { "title": "Report", "author": "Ada" } }));
    assert_eq!((set["metadata"]["title"].as_str(), set["metadata"]["author"].as_str()), (Some("Report"), Some("Ada")));
    assert_eq!(set["title"], "Report");
    assert_eq!(set["document"]["dirty"], true);
    ok(&mut a, "edit_undo", json!({ "doc": doc }));
    let undone = ok(&mut a, "file.properties", json!({ "doc": doc }));
    assert_eq!(undone["metadata"], json!({ "title": "", "author": "", "subject": "", "keywords": "" }), "one undo takes back both");
    assert!(undone["document"]["undo"].is_null(), "one undo step: {undone}");

    let refused = a.call("file.properties", &json!({ "doc": doc, "set": { "creator": "x" } })).unwrap_err();
    assert!(matches!(&refused, ToolError::InvalidArgs(m) if m.contains("creator")), "{refused:?}");
}

/// file.print answers the document's current bytes (every edit, not saved) as base64 PDF data, or
/// only the pages asked for.
#[test]
fn file_print_answers_the_pdf_to_print() {
    use base64::Engine as _;
    let dir = workdir("print");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "page.delete", json!({ "doc": doc, "pages": [3] }));
    let pages_of = |a: &mut Automation, answer: &Value, name: &str| {
        assert_eq!(answer["extension"], "pdf");
        let bytes = base64::engine::general_purpose::STANDARD.decode(answer["data"].as_str().unwrap()).unwrap();
        assert!(bytes.starts_with(b"%PDF-"));
        std::fs::write(dir.join(name), bytes).unwrap();
        ok(a, "doc_open", json!({ "path": name }))["pages"].as_u64().unwrap()
    };
    let all = ok(&mut a, "file.print", json!({ "doc": doc }));
    let n = ok(&mut a, "file.properties", json!({ "doc": doc }))["document"]["pages"].as_u64().unwrap();
    assert_eq!(pages_of(&mut a, &all, "all.pdf"), n);
    assert_eq!(n, 2, "the edit is in what prints");
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc }))["document"]["dirty"], true, "printing saves nothing");
    let some = ok(&mut a, "file.print", json!({ "doc": doc, "pages": [2] }));
    assert_eq!(pages_of(&mut a, &some, "some.pdf"), 1);
}

/// view.comments records whether the comments panel shows: a view setting, no edit.
#[test]
fn view_comments_toggles_the_panel_without_an_edit() {
    let dir = workdir("comments-panel");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "view.comments", json!({ "doc": doc })), json!({ "value": true }));
    assert_eq!(ok(&mut a, "view.comments", json!({ "doc": doc })), json!({ "value": false }));
    assert_eq!(ok(&mut a, "view.comments", json!({ "doc": doc, "value": true })), json!({ "value": true }));
    assert_eq!(ok(&mut a, "view.comments", json!({ "doc": doc, "value": true })), json!({ "value": true }));
    let props = ok(&mut a, "file.properties", json!({ "doc": doc }));
    assert_eq!((props["document"]["dirty"].as_bool(), props["document"]["undo"].is_null()), (Some(false), true));
}

/// edit.find: a new search shows the first match on or after `page`, the same call steps to the
/// next (backward: the previous) and wraps round; other options or an edit search again.
#[test]
fn edit_find_steps_through_matches_and_searches_again_after_a_change() {
    let dir = workdir("edit-find");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let full = |a: &mut Automation, mut args: Value| {
        args["doc"] = json!(doc);
        let found = ok(a, "edit.find", args);
        let page = found["match"]["page"].as_u64();
        (found["count"].as_u64().unwrap(), found["current"].as_u64().unwrap(), page, found)
    };
    // count, current and the shown match's page.
    let find = |a: &mut Automation, args: Value| {
        let (count, current, page, _) = full(a, args);
        (count, current, page)
    };
    // A new search from page 2.
    let (count, current, page, found) = full(&mut a, json!({ "text": "page", "page": 2 }));
    assert_eq!((count, current, page), (3, 2, Some(2)), "{found}");
    assert_eq!(found["matches"].as_array().unwrap().len(), 3);
    let reference = ok(&mut a, "text.find", json!({ "doc": doc, "text": "page" }));
    assert_eq!(found["match"]["areas"], reference["matches"][1]["areas"], "areas as text.find gives them");
    // Next, then wrap round to the first.
    assert_eq!(find(&mut a, json!({ "text": "page" })), (3, 3, Some(3)));
    assert_eq!(find(&mut a, json!({ "text": "page" })), (3, 1, Some(1)));
    // Previous wraps round to the last.
    assert_eq!(find(&mut a, json!({ "text": "page", "backward": true })), (3, 3, Some(3)));
    assert_eq!(find(&mut a, json!({ "text": "page", "backward": true })), (3, 2, Some(2)));
    // Other options search again: Match case finds nothing; then a new backward search from page 3.
    let (count, current, page, found) = full(&mut a, json!({ "text": "page", "matchCase": true }));
    assert_eq!((count, current, page), (0, 0, None), "{found}");
    assert!(found["match"].is_null());
    assert_eq!(find(&mut a, json!({ "text": "Page", "matchCase": true, "backward": true, "page": 3 })), (3, 2, Some(2)));
    assert_eq!(find(&mut a, json!({ "text": "Page", "matchCase": true, "wholeWord": true })), (3, 1, Some(1)));
    // An edit searches again, keeps the match shown where it was (page 1's place) and goes on from it.
    ok(&mut a, "page.delete", json!({ "doc": doc, "pages": [1] }));
    assert_eq!(find(&mut a, json!({ "text": "Page", "matchCase": true, "wholeWord": true })), (2, 2, Some(2)));
    // Empty text clears the search.
    assert_eq!(find(&mut a, json!({ "text": "" })), (0, 0, None));
    assert_eq!(find(&mut a, json!({ "text": "Page", "page": 2 })), (2, 2, Some(2)));
}

#[test]
fn edit_undo_redo_and_save_round_trip() {
    let dir = workdir("edit");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();

    let s = ok(&mut a, "page.delete", json!({ "doc": doc, "pages": [2] }));
    assert_eq!((s["pages"].as_u64(), s["dirty"].as_bool()), (Some(2), Some(true)));
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 3"]);

    ok(&mut a, "edit_undo", json!({ "doc": doc }));
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 2", "Page 3"]);
    ok(&mut a, "edit_redo", json!({ "doc": doc }));
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 3"]);

    ok(&mut a, "page_insert_file", json!({ "doc": doc, "path": "b.pdf", "pages": [2], "at": 1 }));
    ok(&mut a, "page.insertBlank", json!({ "doc": doc, "at": 4 }));
    ok(&mut a, "page.move", json!({ "doc": doc, "pages": [3], "to": 1 }));
    ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [1], "degrees": 90 }));
    ok(&mut a, "doc_set_info", json!({ "doc": doc, "key": "Title", "value": "Automated" }));
    assert_eq!(page_text(&mut a, doc), ["Page 3", "Page 2", "Page 1", ""]);

    let saved = ok(&mut a, "doc_save", json!({ "doc": doc, "path": "out/edited.pdf" }));
    assert_eq!(saved["incremental"], false);
    assert_eq!(saved["document"]["dirty"], false);

    let mut b = auto(&dir);
    let re = ok(&mut b, "doc_open", json!({ "path": "out/edited.pdf" }))["doc"].as_u64().unwrap();
    let info = ok(&mut b, "file.properties", json!({ "doc": re }));
    assert_eq!(info["title"], "Automated");
    assert_eq!(info["pages"][0]["rotation"], 90);
    assert_eq!(page_text(&mut b, re), ["Page 3", "Page 2", "Page 1", ""]);

    // Saving in place appends an incremental update.
    ok(&mut b, "doc_set_info", json!({ "doc": re, "key": "Author", "value": "Agent" }));
    let before = std::fs::metadata(dir.join("out/edited.pdf")).unwrap().len();
    let again = ok(&mut b, "doc_save", json!({ "doc": re }));
    assert_eq!(again["incremental"], true);
    let after = std::fs::read(dir.join("out/edited.pdf")).unwrap();
    assert!(after.len() as u64 > before);
    assert_eq!(after.windows(5).filter(|w| w == b"%%EOF").count(), 2);
}

#[test]
fn combine_extract_and_split() {
    let dir = workdir("organize");
    let mut a = auto(&dir);
    let combined = ok(&mut a, "doc_combine", json!({ "paths": ["a.pdf", "b.pdf"], "out": "ab.pdf", "open": true }));
    let doc = combined["document"]["doc"].as_u64().unwrap();
    assert_eq!(combined["document"]["pages"], 5);
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 2", "Page 3", "Page 1", "Page 2"]);
    // Chosen pages per file, in the order given.
    let some = ok(&mut a, "doc_combine", json!({ "paths": ["a.pdf", "b.pdf"], "pages": ["3, 1", null], "open": true }));
    assert_eq!(page_text(&mut a, some["document"]["doc"].as_u64().unwrap()), ["Page 3", "Page 1", "Page 1", "Page 2"]);
    assert!(matches!(a.call("doc_combine", &json!({ "paths": ["a.pdf", "b.pdf"], "pages": ["9", null] })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("doc_combine", &json!({ "paths": ["a.pdf", "b.pdf"], "pages": ["1"] })), Err(ToolError::InvalidArgs(_))));

    // A file split around another, as the Combine files grid makes it: copied once, one bookmark.
    let split = ok(
        &mut a,
        "doc_combine",
        json!({ "paths": ["a.pdf", "b.pdf", "a.pdf"], "pages": ["1", null, "3, 2"], "groups": [4, null, 4], "open": true }),
    );
    let split_doc = split["document"]["doc"].as_u64().unwrap();
    assert_eq!(page_text(&mut a, split_doc), ["Page 1", "Page 1", "Page 2", "Page 3", "Page 2"]);
    let marks = ok(&mut a, "bookmark.list", json!({ "doc": split_doc }))["bookmarks"].clone();
    let marks: Vec<_> = marks.as_array().unwrap().iter().map(|b| (b["title"].as_str().unwrap().to_string(), b["page"].as_u64().unwrap())).collect();
    assert_eq!(marks, [("a".to_string(), 1), ("b".to_string(), 2)]);
    // Without groups the same paths are separate files, each with its own bookmark.
    let apart = ok(&mut a, "doc_combine", json!({ "paths": ["a.pdf", "b.pdf", "a.pdf"], "pages": ["1", null, "3, 2"], "open": true }));
    let apart = ok(&mut a, "bookmark.list", json!({ "doc": apart["document"]["doc"].as_u64().unwrap() }))["bookmarks"].clone();
    assert_eq!(apart.as_array().unwrap().len(), 3);
    // A group names one file; groups must be in step with paths and whole numbers.
    let not_same = a.call("doc_combine", &json!({ "paths": ["a.pdf", "b.pdf"], "groups": [1, 1] }));
    assert!(matches!(not_same, Err(ToolError::InvalidArgs(e)) if e.contains("group 1")));
    for groups in [json!([1]), json!([1, -1]), json!([1, 1.5]), json!(["1", null]), json!(7)] {
        let bad = a.call("doc_combine", &json!({ "paths": ["a.pdf", "b.pdf"], "groups": groups }));
        assert!(matches!(bad, Err(ToolError::InvalidArgs(_))), "{groups}");
    }
    // The largest group number still leaves a key for a file of its own, or says why not.
    let max = ok(&mut a, "doc_combine", json!({ "paths": ["a.pdf", "b.pdf"], "groups": [u64::MAX - 1, null], "open": true }));
    assert_eq!(max["document"]["pages"], 5);
    let full = a.call("doc_combine", &json!({ "paths": ["a.pdf", "b.pdf"], "groups": [u64::MAX, null] }));
    assert!(matches!(full, Err(ToolError::InvalidArgs(_))));

    let ex = ok(&mut a, "page_extract", json!({ "doc": doc, "pages": [2, 4] }));
    let ex_doc = ex["document"]["doc"].as_u64().unwrap();
    assert_eq!(page_text(&mut a, ex_doc), ["Page 2", "Page 1"]);
    assert!(ex.get("path").is_none());

    let split = ok(&mut a, "doc_split", json!({ "doc": doc, "every": 2, "folder": "parts" }));
    let files = split["files"].as_array().unwrap();
    assert_eq!(files.len(), 3);
    assert_eq!((files[2]["first_page"].as_u64(), files[2]["last_page"].as_u64()), (Some(5), Some(5)));
    for f in files {
        assert!(Path::new(f["path"].as_str().unwrap()).starts_with(dir.canonicalize().unwrap()));
    }
}

#[test]
fn errors_are_specific_and_safe() {
    let dir = workdir("errors");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();

    let err = |a: &mut Automation, tool: &str, args: Value| a.call(tool, &args).unwrap_err();
    assert!(matches!(err(&mut a, "nope", json!({})), ToolError::UnknownTool(_)));
    assert!(matches!(err(&mut a, "page.delete", json!({ "doc": doc, "pages": [9] })), ToolError::InvalidArgs(m) if m.contains("3 pages")));
    assert!(matches!(err(&mut a, "page.delete", json!({ "doc": doc, "pages": [0] })), ToolError::InvalidArgs(_)));
    assert!(matches!(err(&mut a, "page.delete", json!({ "doc": doc, "page": [1] })), ToolError::InvalidArgs(m) if m.contains("unknown argument")));
    assert!(matches!(err(&mut a, "page.rotate", json!({ "doc": doc, "pages": [1], "degrees": 45 })), ToolError::InvalidArgs(_)));
    assert!(matches!(err(&mut a, "file.properties", json!({ "doc": 99 })), ToolError::Failed(_)));
    assert!(matches!(err(&mut a, "edit_undo", json!({ "doc": doc })), ToolError::Failed(_)));

    // Unsaved changes are never dropped silently.
    ok(&mut a, "page.delete", json!({ "doc": doc, "pages": [1] }));
    assert!(matches!(err(&mut a, "doc_close", json!({ "doc": doc })), ToolError::Failed(m) if m.contains("unsaved")));
    ok(&mut a, "doc_close", json!({ "doc": doc, "discardChanges": true }));
    assert_eq!(ok(&mut a, "doc_list", json!({}))["documents"], json!([]));

    // The root confines reads and writes.
    let outside = std::env::temp_dir().join("kition-pdf-automation-outside.pdf");
    std::fs::write(&outside, fixture(1)).unwrap();
    assert!(matches!(err(&mut a, "doc_open", json!({ "path": outside.to_str().unwrap() })), ToolError::Failed(m) if m.contains("outside")));
    assert!(
        matches!(err(&mut a, "doc_open", json!({ "path": "../kition-pdf-automation-outside.pdf" })), ToolError::Failed(m) if m.contains("outside"))
    );
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    assert!(a.call("doc_save", &json!({ "doc": doc, "path": "new/../../escape.pdf" })).is_err());
    assert!(a.call("doc_save", &json!({ "doc": doc, "path": outside.to_str().unwrap() })).is_err());
    let _ = std::fs::remove_file(outside);
}

/// `root/` (with `inside.pdf`) next to `outside/` (with the file `secret.pdf` and the folder
/// `sub`), all in a fresh temporary directory. Returns (base, canonical root).
fn sandbox(test: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("kition-pdf-automation-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(base.join("root")).unwrap();
    std::fs::create_dir_all(base.join("outside/sub")).unwrap();
    std::fs::write(base.join("root/inside.pdf"), fixture(1)).unwrap();
    std::fs::write(base.join("outside/secret.pdf"), fixture(1)).unwrap();
    let root = base.join("root").canonicalize().unwrap();
    (base, root)
}

/// A link `root/<name>` to the directory `target`: a symlink on Unix, a junction on Windows
/// (which needs no privilege).
fn link_dir(root: &Path, name: &str, target: &Path) {
    #[cfg(unix)]
    std::os::unix::fs::symlink(target, root.join(name)).unwrap();
    #[cfg(windows)]
    {
        // Rebuilt from components so every separator is `\` (cmd reads `/x` as a switch).
        let (link, target): (PathBuf, PathBuf) = (root.join(name).components().collect(), target.components().collect());
        let status = std::process::Command::new("cmd").arg("/C").arg("mklink").arg("/J").arg(link).arg(target).output().unwrap();
        assert!(status.status.success(), "mklink /J failed: {}", String::from_utf8_lossy(&status.stderr));
    }
}

#[test]
fn root_refusals_do_not_reveal_what_exists_outside() {
    // Regression test: every path outside the root gets the same refusal, whether it
    // exists, is a file or a folder, or passes through a missing folder.
    let (base, root) = sandbox("root-oracle");
    let mut a = auto(&root);
    let refusal = |p: &str| ToolError::Failed(format!("{p} is outside the allowed directory {}", root.display()));
    let abs = |rel: &str| base.join(rel).to_str().unwrap().to_owned();

    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut reads = vec![
        "../outside/secret.pdf".to_owned(),
        "../outside/nope.pdf".into(),
        "../outside/secret.pdf/x".into(),
        "../outside/sub".into(),
        "../outside/sub/x".into(),
        "../nowhere/at/all.pdf".into(),
        "missing/../../outside/secret.pdf".into(),
        "missing/../../outside/nope.pdf".into(),
        "../../../../../../../../../../../../../../../../../../../../../../../../x.pdf".into(),
        abs("outside/secret.pdf"),
        abs("outside/nope.pdf"),
        abs("outside/sub/x"),
        abs("nowhere/x.pdf"),
        abs("nowhere/../outside/nope.pdf"),
        abs("outside/../outside/secret.pdf"),
        abs("root/../outside/secret.pdf"),
    ];
    #[cfg(windows)]
    {
        reads.extend([
            r"..\outside\secret.pdf".to_owned(),
            r"..\outside/nope.pdf".into(),
            "../outside/secret.pdf.".into(),
            "../outside/secret.pdf ".into(),
            // Another network share or device namespace is refused by name, without contacting
            // it (`.invalid` never resolves, so a regression fails instead of reaching a host).
            r"\\kition-pdf-test.invalid\share\secret.pdf".into(),
            "//kition-pdf-test.invalid/share/secret.pdf".into(),
            r"\\?\UNC\kition-pdf-test.invalid\share\secret.pdf".into(),
            r"\\.\pipe\kition-pdf-test".into(),
            r"\\?\GLOBALROOT\Device\Null".into(),
        ]);
        let other = base.join("outside/secret.pdf").canonicalize().unwrap();
        reads.push(other.to_str().unwrap().to_owned()); // the verbatim \\?\C:\… form
        if let Some(drive) = (b'D'..=b'Z').rev().map(|d| format!("{}:\\", d as char)).find(|d| !Path::new(d).exists()) {
            reads.push(format!("{drive}secret.pdf")); // a drive that doesn't exist
        }
    }
    for p in &reads {
        assert_eq!(a.call("doc_open", &json!({ "path": p })).unwrap_err(), refusal(p), "reading {p}");
    }

    let writes = [
        "../outside/sub/../y.pdf".to_owned(),
        "../outside/nosub/../y.pdf".into(),
        "../outside/y.pdf".into(),
        "../outside/nosub/y.pdf".into(),
        "../outside/secret.pdf".into(),
        "../outside/secret.pdf/y.pdf".into(),
        "new/../../escape.pdf".into(),
        abs("outside/nosub/deeper/y.pdf"),
    ];
    let doc = ok(&mut a, "doc_open", json!({ "path": "inside.pdf" }))["doc"].as_u64().unwrap();
    for p in &writes {
        assert_eq!(a.call("doc_save", &json!({ "doc": doc, "path": p })).unwrap_err(), refusal(p), "writing {p}");
    }
    #[cfg(windows)]
    {
        // In a verbatim path `/` is not a separator, so `x/../..` can't climb out of it either.
        for tail in [r"\x/../../outside/v.pdf", r"\x/../../outside/secret.pdf"] {
            let p = format!("{}{tail}", root.display());
            if let Ok(c) = a.call("doc_save", &json!({ "doc": doc, "path": p })) {
                let Content::Json(v) = &c[0] else { panic!("{p}: expected JSON") };
                assert!(Path::new(v["path"].as_str().unwrap()).starts_with(&root), "{p} wrote {v}");
            }
            // (What lands outside the root, if anything, is checked below.)
        }
    }

    // A link inside the root that leads out of it is refused the same way, below it too.
    link_dir(&base.join("root"), "link", &base.join("outside"));
    for p in ["link/secret.pdf", "link/nope.pdf", "link/sub/x", "link"] {
        assert_eq!(a.call("doc_open", &json!({ "path": p })).unwrap_err(), refusal(p), "reading {p}");
    }
    for p in ["link/new.pdf", "link/nosub/new.pdf", "link/secret.pdf"] {
        assert_eq!(a.call("doc_save", &json!({ "doc": doc, "path": p })).unwrap_err(), refusal(p), "writing {p}");
    }
    // So is a link whose target is gone: whether a link's target exists stays hidden too.
    std::fs::create_dir_all(base.join("outside/gone")).unwrap();
    link_dir(&base.join("root"), "broken", &base.join("outside/gone"));
    std::fs::remove_dir(base.join("outside/gone")).unwrap();
    for p in ["broken", "broken/x.pdf", "broken/x/y.pdf"] {
        assert_eq!(a.call("doc_open", &json!({ "path": p })).unwrap_err(), refusal(p), "reading {p}");
        assert_eq!(a.call("doc_save", &json!({ "doc": doc, "path": p })).unwrap_err(), refusal(p), "writing {p}");
    }

    // Nothing was written outside the root, and the outside files are untouched.
    let mut left: Vec<String> =
        std::fs::read_dir(base.join("outside")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left, ["secret.pdf", "sub"]);
    assert_eq!(std::fs::read(base.join("outside/secret.pdf")).unwrap(), fixture(1));
    assert!(!base.join("escape.pdf").exists() && !base.join("y.pdf").exists());

    // Inside the root nothing changes: missing files say so, and existing ones open and save,
    // however the path is spelled.
    let missing = a.call("doc_open", &json!({ "path": "missing-inside.pdf" })).unwrap_err();
    assert!(matches!(&missing, ToolError::Failed(m) if m.starts_with("missing-inside.pdf: ") && !m.contains("outside")), "{missing:?}");
    let not_dir = a.call("doc_open", &json!({ "path": "inside.pdf/x" })).unwrap_err();
    assert!(matches!(&not_dir, ToolError::Failed(m) if !m.contains("outside")), "{not_dir:?}");
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut opens = vec![
        "inside.pdf".to_owned(),
        "./inside.pdf".into(),
        "sub/../inside.pdf".into(),
        "../root/inside.pdf".into(),
        "../outside/../root/inside.pdf".into(),
        "../nowhere/../root/inside.pdf".into(),
        abs("root/inside.pdf"),
        abs("outside/../root/inside.pdf"),
        abs("nowhere/../root/inside.pdf"),
        root.join("inside.pdf").to_str().unwrap().to_owned(),
    ];
    #[cfg(windows)]
    {
        let plain = abs("root/inside.pdf");
        opens.extend([plain.to_lowercase(), plain.to_uppercase(), r"..\root\inside.pdf".into()]);
    }
    for p in &opens {
        ok(&mut a, "doc_open", json!({ "path": p }));
    }
    for p in ["new.pdf", "fresh/dir/new.pdf", "fresh/../also-new.pdf"] {
        ok(&mut a, "doc_save", json!({ "doc": doc, "path": p }));
    }
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": abs("root/abs-new.pdf") }));
    for f in ["new.pdf", "fresh/dir/new.pdf", "also-new.pdf", "abs-new.pdf"] {
        assert!(root.join(f).is_file(), "{f} was written inside the root");
    }

    // Without a root, paths are used as given.
    let mut free = Automation::new();
    ok(&mut free, "doc_open", json!({ "path": abs("outside/secret.pdf") }));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn writing_to_a_folder_touches_nothing_beside_it() {
    // "." names the root itself. Saving there used to stage its temporary file next to the
    // root, outside it, overwriting and then deleting any file of that name. Staging names are
    // random now and a failed rename removes the staging file, so the "is a folder" refusal is
    // what this checks; the listings and the file at the old staging name are canaries.
    let (base, root) = sandbox("root-itself");
    let mut a = auto(&root);
    let beside = base.join(".root.kition-pdf-tmp");
    std::fs::write(&beside, "SENTINEL").unwrap();
    std::fs::create_dir_all(root.join("folder")).unwrap();
    let listing = |dir: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name()).collect();
        names.sort();
        names
    };
    let (base_before, folder_before) = (listing(&base), listing(&root.join("folder")));
    let doc = ok(&mut a, "doc_open", json!({ "path": "inside.pdf" }))["doc"].as_u64().unwrap();
    for p in [".", "", "folder", "folder/"] {
        let e = a.call("doc_save", &json!({ "doc": doc, "path": p })).unwrap_err();
        assert!(matches!(&e, ToolError::Failed(m) if m.contains("is a folder")), "{p:?}: {e:?}");
    }
    let png = vec![1, 2, 3];
    assert!(a.write_output(".", &png).is_err());
    assert_eq!(std::fs::read_to_string(&beside).unwrap(), "SENTINEL");
    assert_eq!(listing(&base), base_before, "nothing was left beside the root");
    assert_eq!(listing(&root.join("folder")), folder_before, "nothing was left in the folder");
    // `image_save` adds an extension when the path has none, which turned "." into `root.png`
    // beside the root.
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "src", "dpi": 18 }));
    let pic = ok(&mut a, "file.new", json!({ "from": "images", "paths": ["src/inside_page_1.png"] }))["doc"].as_u64().unwrap();
    for p in [".", "", "folder", "src/.."] {
        let e = a.call("image_save", &json!({ "doc": pic, "page": 1, "image": 1, "path": p })).unwrap_err();
        assert!(matches!(&e, ToolError::Failed(m) if m.contains("is a folder")), "{p:?}: {e:?}");
    }
    assert!(!base.join("root.png").exists() && !root.join("folder.png").exists());
    ok(&mut a, "image_save", json!({ "doc": pic, "page": 1, "image": 1, "path": "folder/picture" }));
    assert!(root.join("folder/picture.png").is_file());
    // Folder outputs may still name the root.
    ok(&mut a, "doc_split", json!({ "doc": doc, "every": 1, "folder": "." }));
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn file_names_from_documents_stay_in_the_output_folder() {
    // Folder outputs name their files after the document. A document name with separators,
    // `..` or (on Windows) a drive letter used to take those files out of the folder, and out
    // of the root.
    let (base, root) = sandbox("doc-names");
    let mut a = auto(&root);
    let names = ["../../escape", "../../escape.pdf", "x/../../../escape.pdf", "/tmp/escape.pdf", r"x\C:escape.pdf", "C:escape.pdf", "..", "."];
    for (i, name) in names.iter().enumerate() {
        let doc = ok(&mut a, "file.new", json!({ "from": "blank", "pages": 2, "name": name }))["doc"].as_u64().unwrap();
        let out = format!("out{i}");
        let mut files: Vec<String> = Vec::new();
        let r = ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": out, "dpi": 10 }));
        files.extend(r["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_owned()));
        let r = ok(&mut a, "page_extract", json!({ "doc": doc, "pages": [1], "separate": true, "folder": out }));
        files.extend(r["files"].as_array().unwrap().iter().map(|f| f.as_str().unwrap().to_owned()));
        let r = ok(&mut a, "doc_split", json!({ "doc": doc, "every": 1, "folder": out }));
        files.extend(r["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap().to_owned()));
        assert_eq!(files.len(), 5, "{name:?}: {files:?}");
        for f in &files {
            let f = Path::new(f);
            assert_eq!(f.parent(), Some(root.join(&out).as_path()), "{name:?} wrote {}", f.display());
            assert!(f.is_file(), "{name:?}: {} exists", f.display());
        }
    }
    // The same for the images a page uses, with a document that has one.
    let doc = ok(&mut a, "doc_open", json!({ "path": "inside.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "src", "dpi": 18 }));
    let pic =
        ok(&mut a, "file.new", json!({ "from": "images", "paths": ["src/inside_page_1.png"], "name": "../../escape" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "doc_export_all_images", json!({ "doc": pic, "folder": "all" }));
    let files = r["files"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{r}");
    for f in files {
        assert_eq!(Path::new(f["path"].as_str().unwrap()).parent(), Some(root.join("all").as_path()), "{r}");
    }
    let mut left: Vec<String> = std::fs::read_dir(&base).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    left.sort();
    assert_eq!(left, ["outside", "root"]);

    // The root itself must be a folder.
    assert!(Automation::new().with_root(root.join("inside.pdf")).is_err());
    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn command_list_reports_enablement_and_tools() {
    let dir = workdir("commands");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let list = ok(&mut a, "command_list", json!({ "doc": doc }));
    let find = |id: &str| list["commands"].as_array().unwrap().iter().find(|c| c["id"] == id).unwrap().clone();
    assert_eq!(find("page.rotate")["tool"], "page.rotate");
    assert_eq!(find("page.rotate")["enabled"], true);
    assert_eq!(find("edit.undo")["enabled"], false);
    ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [1], "degrees": 90 }));
    let list = ok(&mut a, "command_list", json!({ "doc": doc }));
    let undo = list["commands"].as_array().unwrap().iter().find(|c| c["id"] == "edit.undo").unwrap().clone();
    assert_eq!(undo["enabled"], true);
    assert_eq!(undo["label"], "Undo Rotate page");
}

#[test]
fn parallel_text_extraction_keeps_page_order_and_follows_edits() {
    let dir = workdir("parallel");
    std::fs::write(dir.join("long.pdf"), fixture(40)).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "long.pdf" }))["doc"].as_u64().unwrap();
    let expected: Vec<String> = (1..=40).map(|i| format!("Page {i}")).collect();
    assert_eq!(page_text(&mut a, doc), expected);
    assert_eq!(ok(&mut a, "text.find", json!({ "doc": doc, "text": "page 3" }))["count"], 11); // 3, 30–39
    ok(&mut a, "page.delete", json!({ "doc": doc, "pages": [3] }));
    assert_eq!(ok(&mut a, "text.find", json!({ "doc": doc, "text": "page 3" }))["count"], 10);
    assert_eq!(page_text(&mut a, doc)[2], "Page 4");
}

#[test]
fn bookmarks_through_tools() {
    let dir = workdir("bookmarks");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "bookmark.list", json!({ "doc": doc }))["bookmarks"], json!([]));
    ok(&mut a, "bookmark.add", json!({ "doc": doc, "title": "Intro", "page": 1 }));
    ok(&mut a, "bookmark.add", json!({ "doc": doc, "title": "Body", "page": 2 }));
    ok(&mut a, "bookmark.add", json!({ "doc": doc, "title": "Detail", "page": 3, "parent": [2] }));
    ok(&mut a, "bookmark.move", json!({ "doc": doc, "path": [1], "parent": [2], "position": 1 })); // Intro under Body
    ok(&mut a, "bookmark.rename", json!({ "doc": doc, "path": [1, 2], "title": "Details" }));
    ok(&mut a, "bookmark.setPage", json!({ "doc": doc, "path": [1, 1], "page": 3 }));
    let list = ok(&mut a, "bookmark.list", json!({ "doc": doc }))["bookmarks"].clone();
    assert_eq!(list[0]["title"], "Body");
    assert_eq!(list[0]["children"][0]["title"], "Intro");
    assert_eq!(list[0]["children"][0]["page"], 3);
    assert_eq!(list[0]["children"][0]["path"], json!([1, 1]));
    assert_eq!(list[0]["children"][1]["title"], "Details");
    assert!(matches!(a.call("bookmark.delete", &json!({ "doc": doc, "path": [9] })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("bookmark.delete", &json!({ "doc": doc, "path": [0] })), Err(ToolError::InvalidArgs(_))));
    ok(&mut a, "bookmark.delete", json!({ "doc": doc, "path": [1, 1] }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "marked.pdf" }));
    let mut b = auto(&dir);
    let re = ok(&mut b, "doc_open", json!({ "path": "marked.pdf" }))["doc"].as_u64().unwrap();
    let list = ok(&mut b, "bookmark.list", json!({ "doc": re }))["bookmarks"].clone();
    assert_eq!((list[0]["title"].as_str(), list[0]["children"][0]["title"].as_str()), (Some("Body"), Some("Details")));
}

/// A flat outline of `n` top-level bookmarks, `Item 0` to `Item n-1`, on one page.
fn flat_outline_pdf(n: usize) -> Vec<u8> {
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R /Outlines 3 0 R >>".into(),
        "<< /Type /Pages /Kids [4 0 R] /Count 1 /MediaBox [0 0 300 400] >>".into(),
        format!("<< /Type /Outlines /First 5 0 R /Last {} 0 R /Count {n} >>", 4 + n),
        "<< /Type /Page /Parent 2 0 R >>".into(),
    ];
    for k in 0..n {
        let prev = if k == 0 { String::new() } else { format!(" /Prev {} 0 R", 4 + k) };
        let next = if k + 1 == n { String::new() } else { format!(" /Next {} 0 R", 6 + k) };
        objs.push(format!("<< /Title (Item {k}) /Parent 3 0 R{prev}{next} /Dest [4 0 R /Fit] >>"));
    }
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, body) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{body}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

#[test]
fn bookmark_list_pages_reach_bookmarks_past_the_hundred_thousandth() {
    let dir = workdir("bookmarks-large");
    std::fs::write(dir.join("large.pdf"), flat_outline_pdf(100_005)).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "large.pdf" }))["doc"].as_u64().unwrap();
    // The default call is the first page of 100, with the offset of the next one.
    let first = ok(&mut a, "bookmark.list", json!({ "doc": doc }));
    assert_eq!((first["bookmarks"].as_array().unwrap().len(), first["next"].clone()), (100, json!(100)));
    assert_eq!((first["bookmarks"][0]["title"].clone(), first["bookmarks"][0]["path"].clone()), (json!("Item 0"), json!([1])));
    let late = ok(&mut a, "bookmark.list", json!({ "doc": doc, "offset": 100_000, "limit": 100 }));
    let titles: Vec<&str> = late["bookmarks"].as_array().unwrap().iter().filter_map(|b| b["title"].as_str()).collect();
    assert_eq!((titles.first().copied(), titles.last().copied(), late["next"].clone()), (Some("Item 100000"), Some("Item 100004"), json!(null)));
    assert!(matches!(a.call("bookmark.list", &json!({ "doc": doc, "limit": 1001 })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(a.call("bookmark.list", &json!({ "doc": doc, "offset": -1 })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn bookmarks_from_structure_through_tools() {
    let dir = workdir("bookmarks-structure");
    std::fs::write(
        dir.join("tagged.pdf"),
        b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R /StructTreeRoot 5 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 200] >> endobj
3 0 obj << /Type /Page /Parent 2 0 R >> endobj
4 0 obj << /Type /Page /Parent 2 0 R >> endobj
5 0 obj << /Type /StructTreeRoot /K 6 0 R /RoleMap << /Heading /H1 >> >> endobj
6 0 obj << /S /Document /K [7 0 R << /S /Sect /K 8 0 R >>] >> endobj
7 0 obj << /S /Heading /Pg 3 0 R /ActualText (Report) >> endobj
8 0 obj << /S /H2 /Pg 4 0 R /Alt (Findings) >> endobj
trailer << /Root 1 0 R >>
%%EOF"
            .as_slice(),
    )
    .unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "tagged.pdf" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "bookmark.addFromStructure", json!({ "doc": doc }));
    let top = &r["bookmarks"][0];
    assert_eq!(
        (top["title"].as_str(), top["children"][0]["title"].as_str(), top["children"][0]["page"].as_u64()),
        (Some("Untitled"), Some("Report"), Some(1))
    );
    assert_eq!(top["children"][0]["children"][0]["title"], "Findings");
    assert_eq!(top["children"][0]["children"][0]["path"], json!([1, 1, 1]));
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "New bookmarks from structure");
    // An untagged document: an error that says why.
    let plain = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    assert!(matches!(a.call("bookmark.addFromStructure", &json!({ "doc": plain })), Err(ToolError::Failed(m)) if m.contains("no tagged headings")));
}

#[test]
fn numbering_pages_through_tools() {
    let dir = workdir("labels");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "page.number", json!({ "doc": doc, "from": 1, "to": 1, "style": "upperRoman" }));
    assert_eq!(r["labels"], json!(["I", "2", "3"]));
    let r = ok(&mut a, "page.number", json!({ "doc": doc, "from": 2, "to": 3, "prefix": "B-", "start": 5 }));
    assert_eq!(r["labels"], json!(["I", "B-5", "B-6"]));
    assert!(matches!(a.call("page.number", &json!({ "doc": doc, "from": 2, "to": 4 })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(a.call("page.number", &json!({ "doc": doc, "from": 1, "to": 1, "style": "klingon" })), Err(ToolError::InvalidArgs(_))));
}

/// `regressions/issue-page-label-prefix-space`: the labels answered are the file's, the space that ends a prefix too.
#[test]
fn a_page_labels_prefix_keeps_its_space() {
    let dir = workdir("label-space");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "page.number", json!({ "doc": doc, "from": 1, "to": 2, "prefix": "App " }));
    assert_eq!(r["labels"], json!(["App 1", "App 2", "3"]));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "labelled.pdf" }));
    let file = kition_pdf_cos::Document::open(std::fs::read(dir.join("labelled.pdf")).unwrap().into()).unwrap();
    assert_eq!(json!(kition_pdf_organize::page_labels(&file).unwrap()), r["labels"], "the file's labels");
}

/// The `KitCommon` thread commands: a note thread by its anchor, replies, edits and deletes by
/// thread and comment id, resolve and reopen (the review state), moving, the list's filters, and
/// going from thread to thread.
#[test]
fn comment_threads_follow_kit_common() {
    let dir = workdir("comment-threads");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    // A plain note thread: the anchor names the page (a string) and the point.
    let made =
        ok(&mut a, "comment.add", json!({ "doc": doc, "anchor": { "page": "2", "point": { "x": 40, "y": 30 } }, "body": "First", "author": "Ada" }));
    let first = made["comment"]["id"].as_str().unwrap().to_owned();
    assert_eq!(made["comment"]["page"], 2);
    let second = ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "at": [20, 20], "body": "Second", "author": "Bob" }))["comment"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(matches!(a.call("comment.add", &json!({ "doc": doc, "body": "Nowhere" })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(
        a.call("comment.add", &json!({ "doc": doc, "page": 1, "anchor": { "page": "2", "point": { "x": 1, "y": 1 } }, "body": "Two pages" })),
        Err(ToolError::InvalidArgs(_))
    ));

    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 2, "{list}");
    let thread = list["threads"].as_array().unwrap().iter().find(|t| t["id"] == first.as_str()).unwrap().clone();
    assert_eq!((thread["kind"].as_str(), thread["page"].as_u64()), (Some("note"), Some(2)));
    assert_eq!((thread["anchor"]["page"].as_str(), thread["anchor"]["label"].as_str()), (Some("2"), Some("Page 2")));
    assert_eq!((thread["anchor"]["point"]["x"].as_f64(), thread["anchor"]["point"]["y"].as_f64()), (Some(40.0), Some(30.0)), "{thread}");
    assert_eq!((thread["resolved"].as_bool(), thread["reviewState"].as_str()), (Some(false), None));
    // The thread's first comment has an id of its own (`comment:` and the annotation's), never the
    // thread's: the comments part holds each id once.
    let only = &thread["comments"][0];
    assert_eq!(
        (only["id"].as_str(), only["author"].as_str(), only["name"].as_str(), only["body"].as_str()),
        (Some(format!("comment:{}", first.trim_start_matches("thread:")).as_str()), Some("Ada"), Some("Ada"), Some("First"))
    );
    // A comment's id names no thread, and a thread's id no comment.
    assert!(first.starts_with("thread:") && second.starts_with("thread:"), "comment.add answers the thread's id: {first} {second}");
    let bare = first.trim_start_matches("thread:");
    assert!(a.call("comment.resolve", &json!({ "doc": doc, "id": format!("comment:{bare}") })).is_err());
    assert!(a.call("comment.resolve", &json!({ "doc": doc, "id": bare })).is_err(), "a bare id names no thread");
    assert!(a.call("comment.edit", &json!({ "doc": doc, "id": first, "comment": first, "body": "Bare", "author": "Ada" })).is_err());
    assert!(only["created"].is_string(), "{only}");

    // A reply answers its id; it can be edited and deleted as one comment of the thread.
    let reply = ok(&mut a, "comment.reply", json!({ "doc": doc, "id": first, "body": "A reply", "author": "Bob" }))["comment"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": first, "comment": reply, "body": "An edited reply", "author": "Bob" }));
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": first, "body": "First, edited", "author": "Ada" }));
    let thread = ok(&mut a, "comment.goto", json!({ "doc": doc, "id": first }))["thread"].clone();
    let bodies: Vec<&str> = thread["comments"].as_array().unwrap().iter().filter_map(|c| c["body"].as_str()).collect();
    assert_eq!(bodies, ["First, edited", "An edited reply"]);
    assert_eq!(thread["comments"][1]["id"], reply.as_str());
    // A comment of another thread is not one of this thread's.
    assert!(a.call("comment.edit", &json!({ "doc": doc, "id": second, "comment": reply, "body": "Wrong thread", "author": "Bob" })).is_err());
    ok(&mut a, "comment.delete", json!({ "doc": doc, "id": first, "comment": reply }));
    let thread = ok(&mut a, "comment.goto", json!({ "doc": doc, "id": first }))["thread"].clone();
    assert_eq!(thread["comments"].as_array().unwrap().len(), 1, "the reply alone is gone: {thread}");

    // Resolve and reopen: the review state, read back by the list and its filter.
    ok(&mut a, "comment.resolve", json!({ "doc": doc, "id": first }));
    let thread = ok(&mut a, "comment.goto", json!({ "doc": doc, "id": first }))["thread"].clone();
    assert_eq!((thread["resolved"].as_bool(), thread["reviewState"].as_str()), (Some(true), Some("completed")));
    assert_eq!(thread["comments"].as_array().unwrap().len(), 1, "a state reply is not a comment: {thread}");
    let open = ok(&mut a, "comment.list", json!({ "doc": doc, "resolved": false }));
    assert_eq!((open["count"].as_u64(), open["threads"][0]["id"].as_str()), (Some(1), Some(second.as_str())));
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": doc, "resolved": true }))["threads"][0]["id"], first.as_str());
    ok(&mut a, "comment.resolve", json!({ "doc": doc, "id": first, "resolved": false }));
    let thread = ok(&mut a, "comment.goto", json!({ "doc": doc, "id": first }))["thread"].clone();
    assert_eq!((thread["resolved"].as_bool(), thread["reviewState"].as_str()), (Some(false), Some("none")));
    // Every review state but none resolves; resolving a resolved thread keeps its state.
    ok(&mut a, "comment.setReviewState", json!({ "doc": doc, "id": first, "reviewState": "rejected" }));
    ok(&mut a, "comment.resolve", json!({ "doc": doc, "id": first }));
    let thread = ok(&mut a, "comment.goto", json!({ "doc": doc, "id": first }))["thread"].clone();
    assert_eq!((thread["resolved"].as_bool(), thread["reviewState"].as_str()), (Some(true), Some("rejected")));
    assert!(matches!(a.call("comment.setReviewState", &json!({ "doc": doc, "id": first, "reviewState": "maybe" })), Err(ToolError::InvalidArgs(_))));

    // The author filter: threads with a comment by that author.
    let by_bob = ok(&mut a, "comment.list", json!({ "doc": doc, "author": "Bob" }));
    assert_eq!((by_bob["count"].as_u64(), by_bob["threads"][0]["id"].as_str()), (Some(1), Some(second.as_str())));

    // Moving puts the rectangle's top-left at the anchor's point, on its own page.
    ok(&mut a, "comment.move", json!({ "doc": doc, "id": second, "anchor": { "point": { "x": 50, "y": 60 } } }));
    let thread = ok(&mut a, "comment.goto", json!({ "doc": doc, "id": second }))["thread"].clone();
    assert_eq!((thread["frame"]["x"].as_f64(), thread["frame"]["y"].as_f64()), (Some(50.0), Some(60.0)), "{thread}");
    assert!(matches!(
        a.call("comment.move", &json!({ "doc": doc, "id": second, "anchor": { "page": "3", "point": { "x": 1, "y": 1 } } })),
        Err(ToolError::InvalidArgs(_))
    ));

    // Next and previous go round the threads in document order (page 1's, then page 2's).
    let next = |a: &mut Automation, tool: &str, id: Option<&str>| -> String {
        let args = match id {
            Some(id) => json!({ "doc": doc, "id": id }),
            None => json!({ "doc": doc }),
        };
        ok(a, tool, args)["thread"]["id"].as_str().unwrap().to_owned()
    };
    assert_eq!(next(&mut a, "comment.next", None), second);
    assert_eq!(next(&mut a, "comment.next", Some(&second)), first);
    assert_eq!(next(&mut a, "comment.next", Some(&first)), second);
    assert_eq!(next(&mut a, "comment.previous", None), first);
    assert_eq!(next(&mut a, "comment.previous", Some(&second)), first);
    assert!(matches!(a.call("comment.goto", &json!({ "doc": doc })), Err(ToolError::InvalidArgs(_))));
    assert!(a.call("comment.goto", &json!({ "doc": doc, "id": "no-such-thread" })).is_err());

    // Deleting without `comment` deletes the thread.
    ok(&mut a, "comment.delete", json!({ "doc": doc, "id": first }));
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": doc }))["count"], 1);
}

#[test]
fn comments_through_tools() {
    let dir = workdir("comments");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    // "Page 2" sits at y = 150 (user space) = 150 from the top of the 300 pt page.
    let hl = ok(&mut a, "comment.add", json!({ "doc": doc, "page": 2, "kind": "highlight", "find": "page 2", "body": "check", "author": "Ada" }));
    assert_eq!(hl["comment"]["lines"], 1);
    let id = hl["comment"]["id"].as_str().unwrap().to_string();
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 2, "kind": "note", "at": [150, 20], "body": "Sticky" }));
    ok(
        &mut a,
        "comment.add",
        json!({ "doc": doc, "page": 1, "kind": "rectangle", "frame": { "x": 10, "y": 10, "width": 50, "height": 30 }, "color": { "rgb": "#0078D6" }, "width": 3, "author": "Ada" }),
    );
    ok(
        &mut a,
        "comment.add",
        json!({ "doc": doc, "page": 1, "kind": "textbox", "frame": { "x": 10, "y": 200, "width": 180, "height": 40 }, "body": "Hello", "fontSize": 10, "author": "Ada" }),
    );
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "ink", "strokes": [[[10, 280], [50, 260], [90, 285]]] }));
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 3, "kind": "arrow", "from": [10, 10], "to": [100, 100] }));
    ok(&mut a, "comment.reply", json!({ "doc": doc, "id": id, "body": "Looks right", "author": "Bob" }));
    ok(&mut a, "comment.setReviewState", json!({ "doc": doc, "id": id, "reviewState": "accepted", "author": "Bob" }));

    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 6, "{list}");
    let c = list["threads"].as_array().unwrap().iter().find(|c| c["id"] == id.as_str()).unwrap().clone();
    assert_eq!(
        (c["kind"].as_str(), c["comments"][0]["author"].as_str(), c["comments"][0]["body"].as_str()),
        (Some("highlight"), Some("Ada"), Some("check"))
    );
    assert_eq!(c["reviewState"], "accepted");
    assert_eq!(c["comments"].as_array().unwrap()[1..].len(), 1);
    assert_eq!(c["comments"][1]["body"], "Looks right");
    // The highlight covers the found text, reported in top-left-origin points.
    let r: Vec<f64> = corners(&c["frame"]);
    assert!(r[0] >= 15.0 && r[0] <= 25.0 && r[1] > 120.0 && r[3] < 160.0, "{r:?}");
    let rect = list["threads"].as_array().unwrap().iter().find(|c| c["kind"] == "rectangle").unwrap().clone();
    assert_eq!(rect["color"], json!({ "rgb": "#0078D6" }));
    assert_eq!(rect["frame"], json!({ "x": 10.0, "y": 10.0, "width": 50.0, "height": 30.0 }));
    let note = list["threads"].as_array().unwrap().iter().find(|c| c["kind"] == "note").unwrap().clone();
    assert_eq!(note["frame"], json!({ "x": 150.0, "y": 20.0, "width": 20.0, "height": 20.0 }), "note icon hangs from its top-left point");

    // Edit by id; several changes are one undo step. A move is its own command (comment.move).
    let rect_id = rect["id"].as_str().unwrap().to_string();
    ok(&mut a, "comment.move", json!({ "doc": doc, "id": rect_id, "anchor": { "point": { "x": 15, "y": 15 } } }));
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": rect_id, "color": { "rgb": "#FF0000" }, "body": "moved", "author": "Ada" }));
    let list = ok(&mut a, "comment.list", json!({ "doc": doc, "page": 1 }));
    let rect = list["threads"].as_array().unwrap().iter().find(|c| c["kind"] == "rectangle").unwrap().clone();
    assert_eq!((rect["color"]["rgb"].as_str(), rect["comments"][0]["body"].as_str()), (Some("#FF0000"), Some("moved")));
    assert_eq!(rect["frame"], json!({ "x": 15.0, "y": 15.0, "width": 50.0, "height": 30.0 }));
    let undo = ok(&mut a, "edit_undo", json!({ "doc": doc }));
    assert_eq!(undo["undone"], "Edit comment");
    ok(&mut a, "edit_redo", json!({ "doc": doc }));
    // Rectangles, ovals and polygons take a fill; null removes it. Lines have none.
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": rect_id, "fill": { "rgb": "#FFEF00" } }));
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": rect_id, "fill": null }));
    assert!(matches!(a.call("comment.edit", &json!({ "doc": doc, "id": rect_id, "fill": { "rgb": "mauve" } })), Err(ToolError::InvalidArgs(_))));
    let arrow = ok(&mut a, "comment.list", json!({ "doc": doc, "page": 3 }))["threads"][0].clone();
    assert!(matches!(a.call("comment.edit", &json!({ "doc": doc, "id": arrow["id"], "fill": { "rgb": "#E32222" } })), Err(ToolError::Failed(_))));

    // Editing a text box re-fits its rectangle to the new text: the wrap width and top edge
    // stay, the height follows the wrapped lines.
    let tb = list["threads"].as_array().unwrap().iter().find(|c| c["kind"] == "textbox").unwrap().clone();
    let long = "the quick brown fox jumps over the lazy dog ".repeat(3);
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": tb["id"], "body": long.trim_end(), "author": "Ada" }));
    let list = ok(&mut a, "comment.list", json!({ "doc": doc, "page": 1 }));
    let tb = list["threads"].as_array().unwrap().iter().find(|c| c["kind"] == "textbox").unwrap().clone();
    let r: Vec<f64> = corners(&tb["frame"]);
    assert_eq!((r[0], r[1], r[2] - r[0]), (10.0, 200.0, 180.0), "width and top edge stay: {r:?}");
    assert!(r[3] - r[1] > 40.0, "the box grew to fit the wrapped lines: {r:?}");

    // The rendered page shows the rectangle's border.
    let png = a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 72 })).unwrap();
    assert!(matches!(png[0], Content::Png { .. }));

    ok(&mut a, "comment.delete", json!({ "doc": doc, "id": id }));
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": doc }))["count"], 5);
    assert!(matches!(a.call("comment.delete", &json!({ "doc": doc, "id": id })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("comment.add", &json!({ "doc": doc, "page": 1, "kind": "highlight", "find": "nowhere" })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("comment.add", &json!({ "doc": doc, "page": 1, "kind": "rectangle" })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(
        a.call("comment.add", &json!({ "doc": doc, "page": 1, "kind": "note", "at": [1, 1], "color": { "rgb": "mauve" } })),
        Err(ToolError::InvalidArgs(_))
    ));
    assert!(matches!(a.call("comment.edit", &json!({ "doc": doc, "id": rect_id })), Err(ToolError::InvalidArgs(_))));

    // Comments survive a save and reopen.
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "commented.pdf" }));
    let mut b = auto(&dir);
    let re = ok(&mut b, "doc_open", json!({ "path": "commented.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut b, "comment.list", json!({ "doc": re }))["count"], 5);
}

/// A reply to another reply stays in the listing, at any depth.
#[test]
fn nested_replies_stay_in_the_listing() {
    let dir = workdir("nested-replies");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let root = ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "note", "at": [40, 40], "body": "ROOT_NOTE", "author": "A" }));
    let root_id = root["comment"]["id"].as_str().unwrap().to_string();
    ok(&mut a, "comment.reply", json!({ "doc": doc, "id": root_id, "body": "DIRECT_REPLY", "author": "B" }));
    let listed = ok(&mut a, "comment.list", json!({ "doc": doc }));
    let root_comment = listed["threads"].as_array().unwrap().iter().find(|c| c["comments"][0]["body"] == "ROOT_NOTE").unwrap().clone();
    let direct_id =
        root_comment["comments"].as_array().unwrap()[1..].iter().find(|r| r["body"] == "DIRECT_REPLY").unwrap()["id"].as_str().unwrap().to_string();
    ok(&mut a, "comment.reply", json!({ "doc": doc, "id": root_id, "comment": direct_id, "body": "NESTED_REPLY", "author": "C" }));
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "note", "at": [120, 120], "body": "CONTROL_NOTE", "author": "D" }));

    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 2, "the two notes stay roots: {list}");
    let root = list["threads"].as_array().unwrap().iter().find(|c| c["comments"][0]["body"] == "ROOT_NOTE").unwrap().clone();
    let replies: Vec<&str> = root["comments"].as_array().unwrap()[1..].iter().filter_map(|r| r["body"].as_str()).collect();
    assert!(replies.contains(&"DIRECT_REPLY") && replies.contains(&"NESTED_REPLY"), "the nested reply is listed: {replies:?}");
}

#[test]
fn protecting_through_tools() {
    let dir = workdir("protect");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc }))["security"]["protected"], false);
    assert!(matches!(a.call("file.protect", &json!({ "doc": doc })), Err(ToolError::Failed(_))), "a password is required");
    let r = ok(
        &mut a,
        "file.protect",
        json!({ "doc": doc, "openPassword": "open", "permissionsPassword": "boss", "printing": "low", "changes": "commentFillSign" }),
    );
    assert_eq!(r["security"]["pending"], true);
    assert_eq!(
        (r["security"]["printing"].as_str(), r["security"]["annotate"].as_bool(), r["security"]["copy"].as_bool()),
        (Some("low"), Some(true), Some(false))
    );
    assert!(!r.to_string().contains("boss"), "passwords are never echoed");
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "locked.pdf" }));
    // Another session: the open password is required, and the restrictions hold.
    let mut b = auto(&dir);
    assert!(matches!(b.call("doc_open", &json!({ "path": "locked.pdf" })), Err(ToolError::Failed(_))));
    let re = ok(&mut b, "doc_open", json!({ "path": "locked.pdf", "password": "open" }))["doc"].as_u64().unwrap();
    assert!(matches!(b.call("page.delete", &json!({ "doc": re, "pages": [1] })), Err(ToolError::Failed(_))));
    assert!(matches!(b.call("file.unprotect", &json!({ "doc": re })), Err(ToolError::Failed(_))));
    ok(&mut b, "comment.add", json!({ "doc": re, "page": 1, "kind": "note", "at": [10, 10], "body": "allowed" }));
    // With the permissions password everything is possible, including removing security.
    let owner = ok(&mut b, "doc_open", json!({ "path": "locked.pdf", "password": "boss" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut b, "file.unprotect", json!({ "doc": owner }))["security"]["protected"], false);
    ok(&mut b, "doc_save", json!({ "doc": owner, "path": "open.pdf" }));
    let mut c = auto(&dir);
    ok(&mut c, "doc_open", json!({ "path": "open.pdf" }));
}

/// A form secured with "fillSign" changes and no open password (how secured forms are usually
/// distributed): its existing signature field can be signed without the permissions password,
/// the update keeps the encryption, and the signature validates after reopening. A new field
/// needs the permissions password.
#[test]
fn signing_an_encrypted_form_through_tools() {
    let dir = workdir("sign-encrypted");
    let mut a = auto(&dir);
    ok(&mut a, "sign_id_create", json!({ "name": "Ada Lovelace", "key": "p256", "password": "secret1", "path": "ada.p12" }));
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let field = ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 1, "kind": "signature", "frame": { "x": 20, "y": 200, "width": 160, "height": 50 } }),
    )["field"]
        .as_str()
        .unwrap()
        .to_owned();
    ok(&mut a, "file.protect", json!({ "doc": doc, "permissionsPassword": "boss", "changes": "fillSign" }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "form.pdf" }));
    let mut b = auto(&dir);
    let form = ok(&mut b, "doc_open", json!({ "path": "form.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut b, "file.properties", json!({ "doc": form }))["security"]["protected"], true);
    match b.call(
        "sign_document",
        &json!({ "doc": form, "id": "ada.p12", "password": "secret1", "page": 1, "frame": { "x": 200, "y": 200, "width": 180, "height": 50 }, "out": "new.pdf" }),
    ) {
        Err(ToolError::Failed(m)) => assert!(m.contains("adding new signature fields"), "{m}"),
        other => panic!("a new field needs the permissions password: {other:?}"),
    }
    let r = ok(&mut b, "sign_document", json!({ "doc": form, "id": "ada.p12", "password": "secret1", "field": field, "out": "signed.pdf" }));
    assert_eq!((r["signature"]["signer"].as_str(), r["signature"]["status"].as_str()), (Some("Ada Lovelace"), Some("unknown")));
    let original = std::fs::read(dir.join("form.pdf")).unwrap();
    let signed = std::fs::read(dir.join("signed.pdf")).unwrap();
    assert!(signed.starts_with(&original), "an incremental update");
    let mut c = auto(&dir);
    let re = ok(&mut c, "doc_open", json!({ "path": "signed.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut c, "file.properties", json!({ "doc": re }))["security"]["protected"], true, "still encrypted");
    ok(&mut c, "sign_trust", json!({ "paths": ["ada.p12"], "password": "secret1" }));
    let list = ok(&mut c, "signature.list", json!({ "doc": re }));
    assert_eq!((list["allValid"].as_bool(), list["signatures"][0]["status"].as_str()), (Some(true), Some("valid")), "{list}");
}

#[test]
fn combine_opens_protected_files_with_their_passwords() {
    let dir = workdir("combine-passwords");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    // Opens with "open"; only "boss" may assemble pages.
    ok(&mut a, "file.protect", json!({ "doc": doc, "openPassword": "open", "permissionsPassword": "boss", "changes": "none" }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "locked.pdf" }));
    let combine = |a: &mut Automation, passwords: Value| {
        a.call("doc_combine", &json!({ "paths": ["locked.pdf", "b.pdf"], "passwords": passwords, "open": true }))
    };
    let err = |r: Result<_, ToolError>| match r {
        Err(ToolError::Failed(m)) => m,
        Err(other) => panic!("expected a failure, got {other:?}"),
        Ok(_) => panic!("expected a failure"),
    };
    assert!(err(combine(&mut a, Value::Null)).contains("password-protected"));
    assert!(err(combine(&mut a, json!(["wrong", null]))).contains("password is wrong"));
    assert!(err(combine(&mut a, json!(["open", null]))).contains("don't allow copying pages"));
    assert!(matches!(combine(&mut a, json!(["boss"])), Err(ToolError::InvalidArgs(_))), "one per path");
    let done = ok(&mut a, "doc_combine", json!({ "paths": ["locked.pdf", "b.pdf"], "passwords": ["boss", null], "open": true }));
    assert!(!done.to_string().contains("boss"), "passwords are never echoed");
    let out = done["document"]["doc"].as_u64().unwrap();
    assert_eq!(page_text(&mut a, out), ["Page 1", "Page 2", "Page 3", "Page 1", "Page 2"]);
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": out }))["security"]["protected"], false, "the result is not encrypted");
}

/// Restrictions exist only behind a permissions password: openPassword alone encrypts and
/// restricts nothing, and asking for a restriction without one is refused rather than ignored.
#[test]
fn protecting_with_an_open_password_alone_restricts_nothing() {
    let dir = workdir("protect-open-only");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    for (key, value) in [("copy", json!(false)), ("changes", json!("none")), ("printing", json!("none")), ("accessibility", json!(false))] {
        match a.call("file.protect", &json!({ "doc": doc, "openPassword": "openme", key: value })) {
            Err(ToolError::InvalidArgs(m)) => assert!(m.contains(key) && m.contains("permissionsPassword"), "{key}: {m}"),
            other => panic!("{key} without permissionsPassword: {other:?}"),
        }
    }
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc }))["security"]["protected"], false, "a refused call changes nothing");
    let r = ok(&mut a, "file.protect", json!({ "doc": doc, "openPassword": "openme" }));
    assert_eq!(
        (r["security"]["protected"].as_bool(), r["security"]["copy"].as_bool(), r["security"]["modify"].as_bool()),
        (Some(true), Some(true), Some(true))
    );
    assert_eq!(r["security"]["printing"], "high");
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "open-only.pdf" }));
    let mut b = auto(&dir);
    let re = ok(&mut b, "doc_open", json!({ "path": "open-only.pdf", "password": "openme" }))["doc"].as_u64().unwrap();
    let s = ok(&mut b, "file.properties", json!({ "doc": re }))["security"].clone();
    assert_eq!(
        (s["protected"].as_bool(), s["copy"].as_bool(), s["modify"].as_bool(), s["printing"].as_str()),
        (Some(true), Some(true), Some(true), Some("high"))
    );
    ok(&mut b, "page.delete", json!({ "doc": re, "pages": [1] }));
    // The schema says so too.
    let def = tools().into_iter().find(|t| t.name == "file.protect").unwrap();
    assert!(def.description.contains("permissionsPassword"), "{}", def.description);
    for key in ["printing", "changes", "copy", "accessibility"] {
        let desc = def.input_schema["properties"][key]["description"].as_str().unwrap();
        assert!(desc.contains("permissionsPassword"), "{key}: {desc}");
    }
}

#[test]
fn forms_through_tools() {
    let dir = workdir("forms");
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist/demo/kition-pdf-showcase.pdf");
    if !src.exists() {
        eprintln!("skipped: run `cargo xtask demo-pdf` for the showcase form");
        return;
    }
    std::fs::copy(&src, dir.join("show.pdf")).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "show.pdf" }))["doc"].as_u64().unwrap();
    let list = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let fields = list["fields"].as_array().unwrap().clone();
    assert!(fields.len() >= 5, "{list}");
    let pick = |t: &str| fields.iter().find(|f| f["kind"] == t && f["readOnly"] == false).cloned();
    let text = pick("text").expect("a text field");
    let mut values = serde_json::Map::new();
    values.insert(text["name"].as_str().unwrap().into(), json!("Filled by an agent"));
    if let Some(cb) = pick("checkbox") {
        values.insert(cb["name"].as_str().unwrap().into(), json!(true));
    }
    if let Some(combo) = pick("comboBox") {
        values.insert(combo["name"].as_str().unwrap().into(), combo["options"][1]["value"].clone());
    }
    let r = ok(&mut a, "form.fill", json!({ "doc": doc, "values": values }));
    assert_eq!(r["undo"], "Fill in form");
    assert_eq!(r["entered"].as_array().unwrap().len(), values.len(), "{r}");
    let after = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let get = |name: &str| after["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap()["value"].clone();
    assert_eq!(get(text["name"].as_str().unwrap()), "Filled by an agent");
    // The page shows it.
    let page = text["page"].as_u64().unwrap();
    let found = ok(&mut a, "text.find", json!({ "doc": doc, "text": "Filled by an agent" }));
    assert_eq!(found["count"], 1, "rendered on page {page}");
    // A key that names no field is reported, and writes nothing.
    let none = ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "no such field": "x" } }));
    assert_eq!((&none["unmatched"], &none["entered"]), (&json!(["no such field"]), &json!([])), "{none}");
    ok(&mut a, "form.reset", json!({ "doc": doc }));
    let reset = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let v = reset["fields"].as_array().unwrap().iter().find(|f| f["name"] == text["name"]).unwrap()["value"].clone();
    assert_ne!(v, "Filled by an agent");
}

/// A form whose fields are only page widgets (the `/Fields` list is empty) still lists, fills and
/// resets through the tools, and the leniency shows up as a repair note.
#[test]
fn orphan_form_fields_through_tools() {
    /// One page with two text fields that appear only as page widgets: the AcroForm lists none.
    fn orphan_form() -> Vec<u8> {
        let objs: Vec<&str> = vec![
            "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",                                     // 1
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 300] >>",                     // 2
            "<< /Type /Page /Parent 2 0 R /Annots [5 0 R 6 0 R] >>",                                 // 3
            "<< /Fields [] /DA (/Helv 0 Tf 0 g) /DR << /Font << /Helv 7 0 R >> >> >>",               // 4
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (alpha) /Rect [10 200 90 220] /P 3 0 R >>", // 5
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (beta) /Rect [10 150 90 170] /P 3 0 R >>",  // 6
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",                                // 7
        ];
        let mut out = b"%PDF-1.7\n".to_vec();
        let mut offsets = Vec::new();
        for (i, o) in objs.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
        }
        let xref = out.len();
        out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
        for o in offsets {
            out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
        out
    }
    let dir = workdir("orphan-forms");
    std::fs::write(dir.join("orphan.pdf"), orphan_form()).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "orphan.pdf" }))["doc"].as_u64().unwrap();
    let list = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    assert_eq!(list["count"], 2, "{list}");
    let r = ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "alpha": "Filled by an agent" } }));
    assert_eq!(r["undo"], "Fill in alpha");
    let after = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let alpha = after["fields"].as_array().unwrap().iter().find(|f| f["name"] == "alpha").unwrap();
    assert_eq!(alpha["value"], "Filled by an agent");
    // The page shows it.
    assert_eq!(ok(&mut a, "text.find", json!({ "doc": doc, "text": "Filled by an agent" }))["count"], 1);
    // The leniency is not silent: the repair note names the adopted fields.
    let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
    assert!(info["repairs"].as_array().unwrap().iter().any(|r| r.as_str().unwrap_or("").contains("page annotations")), "{}", info["repairs"]);
    ok(&mut a, "form.reset", json!({ "doc": doc }));
    let reset = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let v = reset["fields"].as_array().unwrap().iter().find(|f| f["name"] == "alpha").unwrap()["value"].clone();
    assert_ne!(v, "Filled by an agent");
}

#[test]
fn duplicating_and_cropping_through_tools() {
    let dir = workdir("boxes");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "page.duplicate", json!({ "doc": doc, "pages": [2] }));
    assert_eq!(r["pages"], 4);
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 2", "Page 2", "Page 3"]);
    // Crop page 1 by margins, page 2 to a frame drawn from the top-left.
    let r = ok(&mut a, "page.setBox", json!({ "doc": doc, "pages": [1], "margins": { "left": 10, "top": 40, "right": 30, "bottom": 20 } }));
    assert_eq!(r["pageSizes"][0], json!([160.0, 240.0]));
    let r = ok(&mut a, "page.setBox", json!({ "doc": doc, "pages": [2], "frame": { "x": 0, "y": 0, "width": 100, "height": 150 } }));
    assert_eq!(r["pageSizes"][1], json!([100.0, 150.0]));
    assert_eq!(page_text(&mut a, doc)[1], "Page 2", "the text at y = 150 is still inside");
    // Reset and errors.
    let r = ok(&mut a, "page.setBox", json!({ "doc": doc, "pages": [1] }));
    assert_eq!(r["pageSizes"][0], json!([200.0, 300.0]));
    assert!(matches!(
        a.call("page.setBox", &json!({ "doc": doc, "margins": { "left": 150, "top": 0, "right": 150, "bottom": 0 } })),
        Err(ToolError::Failed(_))
    ));
    assert!(matches!(
        a.call("page.setBox", &json!({ "doc": doc, "frame": { "x": 0, "y": 0, "width": 10, "height": 10 } })),
        Err(ToolError::InvalidArgs(_))
    ));
}

#[test]
fn headers_watermarks_and_backgrounds_through_tools() {
    let dir = workdir("marks");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "file.setHeaderFooter", json!({ "doc": doc, "footerCenter": "<<Page 1 of n>>", "headerRight": "ACME" }));
    let texts = page_text(&mut a, doc);
    assert!(texts[2].contains("Page 3 of 3") && texts[0].contains("ACME"), "{texts:?}");
    ok(&mut a, "file.setWatermark", json!({ "doc": doc, "pages": [1], "text": "DRAFT", "opacity": 0.2 }));
    assert!(page_text(&mut a, doc)[0].contains("DRAFT"));
    ok(&mut a, "file.setBackground", json!({ "doc": doc, "color": { "rgb": "#FFEF00" } }));
    ok(&mut a, "file.removeMarks", json!({ "doc": doc, "kind": "watermark" }));
    assert!(!page_text(&mut a, doc)[0].contains("DRAFT"));
    assert!(matches!(a.call("file.removeMarks", &json!({ "doc": doc, "kind": "watermark" })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("file.setHeaderFooter", &json!({ "doc": doc })), Err(ToolError::Failed(_))), "no text");
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "marked.pdf" }));
}

#[test]
fn exporting_images_and_text_through_tools() {
    let dir = workdir("export");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "out", "dpi": 72, "pages": [1, 3] }));
    assert_eq!(r["count"], 2);
    assert!(dir.join("out/a_page_3.png").exists());
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "out", "dpi": 72, "pages": [2], "format": "jpeg", "quality": 70 }));
    assert!(std::fs::read(dir.join("out/a_page_2.jpg")).unwrap().starts_with(&[0xFF, 0xD8]));
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "out", "dpi": 72, "pages": [2], "format": "tiff" }));
    let tif = std::fs::read(dir.join("out/a_page_2.tif")).unwrap();
    assert!(tif.starts_with(b"II*\0") || tif.starts_with(b"MM\0*"));
    assert!(matches!(a.call("doc_export_images", &json!({ "doc": doc, "folder": "out", "format": "webp" })), Err(ToolError::InvalidArgs(_))));
    ok(&mut a, "doc_export_text", json!({ "doc": doc, "path": "a.txt" }));
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "Page 1\n\u{c}Page 2\n\u{c}Page 3\n");
    assert!(a.call("doc_export_text", &json!({ "doc": doc, "path": "/etc/x.txt" })).is_err(), "confined to the root");
}

#[test]
fn accessibility_check_report_and_fixes_through_tools() {
    let dir = workdir("a11y");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "accessibility.check", json!({ "doc": doc }));
    assert_eq!(r["results"].as_array().unwrap().len(), 32);
    let status =
        |r: &Value, id: &str| r["results"].as_array().unwrap().iter().find(|x| x["rule"] == id).unwrap()["status"].as_str().unwrap().to_owned();
    for id in ["tagged-pdf", "primaryLanguage", "title", "tagged-content"] {
        assert_eq!(status(&r, id), "failed", "{id}");
    }
    assert_eq!((status(&r, "color-contrast"), status(&r, "scripts")), ("skipped".into(), "manual".into()));
    assert_eq!(status(&ok(&mut a, "accessibility.check", json!({ "doc": doc, "all": true })), "color-contrast"), "manual");
    let docs = ok(&mut a, "accessibility.check", json!({ "doc": doc, "categories": ["document"] }));
    assert_eq!(docs["skipped"], 25, "24 other rules and colour contrast");
    // Fixes.
    assert!(matches!(a.call("accessibility.fix", &json!({ "doc": doc, "rule": "primaryLanguage" })), Err(ToolError::Failed(_))), "needs a language");
    assert_eq!(ok(&mut a, "accessibility.fix", json!({ "doc": doc, "rule": "primaryLanguage", "value": "en-GB" }))["status"], "passed");
    assert_eq!(ok(&mut a, "accessibility.fix", json!({ "doc": doc, "rule": "title" }))["status"], "passed");
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc }))["title"], "a");
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Set document title");
    assert!(matches!(a.call("accessibility.fix", &json!({ "doc": doc, "rule": "tagged-pdf" })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("accessibility.check", &json!({ "doc": doc, "rules": ["nope"] })), Err(ToolError::InvalidArgs(_))));
    // The report.
    let r = ok(&mut a, "accessibility_report", json!({ "doc": doc, "path": "report.html" }));
    assert_eq!(r["failed"].as_u64(), Some(3), "tagging, tagged content and (undone) title");
    let html = std::fs::read_to_string(dir.join("report.html")).unwrap();
    assert!(html.contains("Accessibility Report") && html.contains("a.pdf"));
    // Figures: list, describe, mark decorative.
    std::fs::write(
        dir.join("figures.pdf"),
        b"%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R /MarkInfo << /Marked true >> /StructTreeRoot 5 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /StructParents 0 >> endobj
4 0 obj << /Length 74 >> stream
/Figure << /MCID 0 >> BDC 10 150 40 20 re f EMC /Figure << /MCID 1 >> BDC 100 100 50 30 re f EMC
endstream endobj
5 0 obj << /Type /StructTreeRoot /K 6 0 R /ParentTree 9 0 R >> endobj
6 0 obj << /S /Document /P 5 0 R /K [7 0 R 8 0 R] >> endobj
7 0 obj << /S /Figure /P 6 0 R /Pg 3 0 R /K 0 >> endobj
8 0 obj << /S /Figure /P 6 0 R /Pg 3 0 R /K 1 >> endobj
9 0 obj << /Nums [0 [7 0 R 8 0 R]] >> endobj
trailer << /Root 1 0 R >>
%%EOF"
            .as_slice(),
    )
    .unwrap();
    let fd = ok(&mut a, "doc_open", json!({ "path": "figures.pdf" }))["doc"].as_u64().unwrap();
    let figs = ok(&mut a, "accessibility.listFigures", json!({ "doc": fd }));
    assert_eq!(figs["count"], 2);
    assert_eq!(figs["figures"][0]["area"], json!({ "x": 10.0, "y": 30.0, "width": 40.0, "height": 20.0 }), "top-left-origin points");
    let first = figs["figures"][0]["figure"].as_u64().unwrap();
    let second = figs["figures"][1]["figure"].as_u64().unwrap();
    let r = ok(&mut a, "accessibility.setAlt", json!({ "doc": fd, "figure": first, "alt": "A small bar" }));
    assert_eq!(r["figures"][0]["alt"], "A small bar");
    let r = ok(&mut a, "accessibility.setAlt", json!({ "doc": fd, "figure": second, "decorative": true }));
    assert_eq!(r["count"], 1);
    let check = ok(&mut a, "accessibility.check", json!({ "doc": fd, "rules": ["figures-alt-text", "tagged-content"] }));
    assert_eq!(check["failed"], 0, "{check}");
    assert!(matches!(a.call("accessibility.setAlt", &json!({ "doc": fd, "figure": 6, "alt": "x" })), Err(ToolError::Failed(_))));
}

#[test]
fn editing_existing_text_through_tools() {
    let dir = workdir("edit-text");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let lines = ok(&mut a, "text.listLines", json!({ "doc": doc, "page": 2 }));
    assert_eq!((lines["count"].as_u64(), lines["lines"][0]["text"].as_str()), (Some(1), Some("Page 2")));
    let r = ok(&mut a, "text.edit", json!({ "doc": doc, "page": 2, "line": 1, "text": "Section two" }));
    assert_eq!(r["line"]["text"], "Section two");
    assert_eq!(page_text(&mut a, doc)[1], "Section two");
    assert!(matches!(a.call("text.edit", &json!({ "doc": doc, "page": 2, "line": 9, "text": "x" })), Err(ToolError::InvalidArgs(_))));
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Edit text");
    let paras = ok(&mut a, "text.listParagraphs", json!({ "doc": doc, "page": 3 }));
    assert_eq!(paras["paragraphs"][0]["text"], "Page 3");
    let r = ok(&mut a, "text.edit", json!({ "doc": doc, "page": 3, "paragraph": 1, "text": "Part three" }));
    assert_eq!(r["paragraph"]["text"], "Part three");
    assert!(matches!(a.call("text.edit", &json!({ "doc": doc, "page": 3, "paragraph": 4, "text": "x" })), Err(ToolError::InvalidArgs(_))));
    // Formatting only: font, size, colour, alignment.
    ok(
        &mut a,
        "text.edit",
        json!({ "doc": doc, "page": 3, "paragraph": 1, "fontFamily": "times", "bold": true, "fontSize": 20, "color": { "rgb": "#cc0000" }, "align": "center" }),
    );
    let p = &ok(&mut a, "text.listParagraphs", json!({ "doc": doc, "page": 3 }))["paragraphs"][0];
    assert_eq!((p["text"].as_str(), p["baseFont"].as_str(), p["fontSize"].as_f64()), (Some("Part three"), Some("Times-Bold"), Some(20.0)));
    // Moved 15 pt right and 10 pt down by object.move, the one way to move page content (y down,
    // as the listing's area); text.edit has no offset of its own.
    let rect = |p: &serde_json::Value| -> Vec<f64> { corners(&p["area"]) };
    let before = rect(p);
    assert!(matches!(a.call("text.edit", &json!({ "doc": doc, "page": 3, "paragraph": 1, "dx": 15 })), Err(ToolError::InvalidArgs(_))));
    ok(&mut a, "object.move", json!({ "doc": doc, "page": 3, "objects": [{ "kind": "text", "index": 1 }], "offset": [15, 10] }));
    let p = ok(&mut a, "text.listParagraphs", json!({ "doc": doc, "page": 3 }))["paragraphs"][0].clone();
    let after = rect(&p);
    assert!((after[0] - before[0] - 15.0).abs() < 0.5 && (after[1] - before[1] - 10.0).abs() < 0.5, "{before:?} → {after:?}");
    assert_eq!(p["text"], "Part three");
    // A narrow width rewraps "Part three" onto two lines.
    ok(&mut a, "text.edit", json!({ "doc": doc, "page": 3, "paragraph": 1, "width": 50 }));
    let p = &ok(&mut a, "text.listParagraphs", json!({ "doc": doc, "page": 3 }))["paragraphs"][0];
    assert_eq!(p["lines"].as_array().map(Vec::len), Some(2), "{p}");
}

/// One page whose content is one stream in three pieces: a `TJ` array ends the middle
/// piece and its operator starts the last one.
fn split_streams_pdf() -> Vec<u8> {
    let piece = |s: &str| format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len());
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents [4 0 R 5 0 R 6 0 R] /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        piece("/P << /MCID 0"),
        piece(">> BDC BT /F1 12 Tf 72 700 Td (Target) Tj 0 -20 Td [(After) -20 (wards)]"),
        piece("TJ ET EMC"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

#[test]
fn a_line_split_across_content_streams_is_listed_and_edited() {
    let dir = workdir("split-streams");
    std::fs::write(dir.join("split.pdf"), split_streams_pdf()).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "split.pdf" }))["doc"].as_u64().unwrap();
    let lines = ok(&mut a, "text.listLines", json!({ "doc": doc, "page": 1 }));
    let texts: Vec<&str> = lines["lines"].as_array().unwrap().iter().filter_map(|l| l["text"].as_str()).collect();
    assert_eq!(texts, ["Target", "Afterwards"], "{lines}");
    let r = ok(&mut a, "text.edit", json!({ "doc": doc, "page": 1, "line": 2, "text": "Later" }));
    assert_eq!(r["line"]["text"], "Later");
    assert_eq!(page_text(&mut a, doc)[0].split_whitespace().collect::<Vec<_>>(), ["Target", "Later"]);
}

#[test]
fn paragraph_bold_without_font_keeps_the_source_family() {
    let dir = workdir("paragraph-bold");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "text.edit", json!({ "doc": doc, "page": 2, "paragraph": 1, "fontFamily": "times" }));
    let bold = ok(&mut a, "text.edit", json!({ "doc": doc, "page": 2, "paragraph": 1, "bold": true }));
    assert_eq!(bold["paragraph"]["baseFont"], "Times-Bold");
    let regular = ok(&mut a, "text.edit", json!({ "doc": doc, "page": 2, "paragraph": 1, "bold": false }));
    assert_eq!(regular["paragraph"]["baseFont"], "Times-Roman");
    assert_eq!(regular["paragraph"]["text"], "Page 2");
    assert!(matches!(a.call("text.edit", &json!({ "doc": doc, "page": 2, "paragraph": 1, "bold": "yes" })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn editing_page_images_through_tools() {
    let dir = workdir("page-images");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "src", "dpi": 18, "pages": [1, 2] }));
    let made = ok(&mut a, "file.new", json!({ "from": "images", "paths": ["src/a_page_1.png"] }))["doc"].as_u64().unwrap();
    let list = ok(&mut a, "page.listImages", json!({ "doc": made, "page": 1 }));
    assert_eq!(list["count"], 1);
    let r = ok(&mut a, "image.edit", json!({ "doc": made, "page": 1, "image": 1, "frame": { "x": 5, "y": 5, "width": 20, "height": 30 } }));
    assert_eq!(r["undo"], "Edit image");
    let moved = ok(&mut a, "page.listImages", json!({ "doc": made, "page": 1 }))["images"][0]["frame"].clone();
    assert_eq!(moved, json!({ "x": 5.0, "y": 5.0, "width": 20.0, "height": 30.0 }));
    // Turned and mirrored as page.listImages reads it back, the frame kept where it was.
    let read = |a: &mut Automation| ok(a, "page.listImages", json!({ "doc": made, "page": 1 }))["images"][0].clone();
    assert_eq!(
        (read(&mut a)["rotation"].clone(), read(&mut a)["flipH"].clone(), read(&mut a)["flipV"].clone()),
        (json!(0), json!(false), json!(false))
    );
    ok(&mut a, "image.edit", json!({ "doc": made, "page": 1, "image": 1, "rotation": 90 }));
    assert_eq!(read(&mut a)["rotation"], 90);
    ok(&mut a, "image.edit", json!({ "doc": made, "page": 1, "image": 1, "flipH": true }));
    let turned = read(&mut a);
    assert_eq!((turned["rotation"].clone(), turned["flipH"].clone()), (json!(90), json!(true)), "{turned}");
    // Mirrored both ways is turned half round: written so, it reads back so.
    ok(&mut a, "image.edit", json!({ "doc": made, "page": 1, "image": 1, "rotation": 0, "flipH": true, "flipV": true }));
    let both = read(&mut a);
    assert_eq!((both["rotation"].clone(), both["flipH"].clone(), both["flipV"].clone()), (json!(180), json!(false), json!(false)), "{both}");
    ok(&mut a, "image.edit", json!({ "doc": made, "page": 1, "image": 1, "rotation": both["rotation"].clone(), "flipH": false, "flipV": false }));
    assert_eq!(read(&mut a)["frame"], both["frame"], "a value read goes back unchanged");
    assert!(matches!(a.call("image.edit", &json!({ "doc": made, "page": 1, "image": 1, "rotation": 45 })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(a.call("image.edit", &json!({ "doc": made, "page": 1, "image": 1, "action": "rotate" })), Err(ToolError::InvalidArgs(_))));
    let saved = ok(&mut a, "image_save", json!({ "doc": made, "page": 1, "image": 1, "path": "out/picture" }));
    assert_eq!(saved["format"], "png");
    assert!(std::fs::read(dir.join("out/picture.png")).unwrap().starts_with(b"\x89PNG"));
    ok(&mut a, "image.edit", json!({ "doc": made, "page": 1, "image": 1, "path": "src/a_page_2.png" }));
    assert_eq!(ok(&mut a, "page.listImages", json!({ "doc": made, "page": 1 }))["count"], 1);
    ok(&mut a, "image.delete", json!({ "doc": made, "page": 1, "image": 1 }));
    assert_eq!(ok(&mut a, "page.listImages", json!({ "doc": made, "page": 1 }))["count"], 0);
    assert!(matches!(a.call("image.delete", &json!({ "doc": made, "page": 1, "image": 1 })), Err(ToolError::InvalidArgs(_))));
}

/// Pages the kit's own writer makes from pictures: `object.list` numbers a page's images as
/// `page.listImages` does, with the same frames, before and after `image.edit` turns one, and
/// `page.listImages` reads the orientation back in the one spelling it writes.
#[test]
fn object_list_numbers_images_as_page_list_images_does() {
    let dir = workdir("image-numbers");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "src", "dpi": 18, "pages": [1, 2] }));
    let made = ok(&mut a, "file.new", json!({ "from": "images", "paths": ["src/a_page_1.png", "src/a_page_2.png"] }))["doc"].as_u64().unwrap();
    // Two pages, one picture each.
    for page in [1, 2] {
        let images = ok(&mut a, "page.listImages", json!({ "doc": made, "page": page }));
        let objects = ok(&mut a, "object.list", json!({ "doc": made, "page": page }));
        let listed: Vec<(u64, Value)> =
            images["images"].as_array().unwrap().iter().map(|i| (i["image"].as_u64().unwrap(), i["frame"].clone())).collect();
        let found: Vec<(u64, Value)> = objects["objects"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|o| o["kind"] == "image")
            .map(|o| (o["index"].as_u64().unwrap(), o["area"].clone()))
            .collect();
        assert_eq!(listed.len(), 1, "{images}");
        assert_eq!(found, listed, "page {page}: object.list's images are page.listImages' numbers and frames");
    }
    ok(&mut a, "image.edit", json!({ "doc": made, "page": 2, "image": 1, "rotation": 270, "flipV": true }));
    let turned = ok(&mut a, "page.listImages", json!({ "doc": made, "page": 2 }))["images"][0].clone();
    // Turned 270 and mirrored top to bottom is turned 90 and mirrored left to right.
    assert_eq!((turned["rotation"].clone(), turned["flipH"].clone(), turned["flipV"].clone()), (json!(90), json!(true), json!(false)), "{turned}");
    let objects = ok(&mut a, "object.list", json!({ "doc": made, "page": 2 }));
    let image = objects["objects"].as_array().unwrap().iter().find(|o| o["kind"] == "image").unwrap().clone();
    assert_eq!(image["area"], turned["frame"], "{objects}");
}

#[test]
fn editing_form_artwork_through_tools() {
    use kition_pdf_cos::{Dict, Document, Object, SaveOptions, Stream, write_incremental};
    let dir = workdir("form-artwork");
    let mut cos = Document::open(std::sync::Arc::new(fixture(1))).unwrap();
    let page = kition_pdf_model::pages(&cos)[0].clone();
    let mut form = Dict::new();
    form.set(b"Subtype".to_vec(), Object::name("Form"));
    form.set(b"BBox".to_vec(), Object::Array([0, 0, 80, 40].map(Object::Int).to_vec()));
    let artwork = cos.add(Object::Stream(Stream::flate(form, b"0.2 0.5 0.9 rg 0 0 80 40 re f")));
    let contents = cos.add(Object::Stream(Stream::flate(Dict::new(), b"q 1 0 0 1 20 240 cm /Figure Do Q")));
    cos.update_dict(page.obj, |d| {
        d.set(b"Contents".to_vec(), Object::Ref(contents));
        let mut xo = Dict::new();
        xo.set(b"Figure".to_vec(), Object::Ref(artwork));
        let mut resources = Dict::new();
        resources.set(b"XObject".to_vec(), Object::Dict(xo));
        d.set(b"Resources".to_vec(), Object::Dict(resources));
    })
    .unwrap();
    std::fs::write(dir.join("figure.pdf"), write_incremental(&cos, &SaveOptions::default()).unwrap()).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({"path": "figure.pdf"}))["doc"].as_u64().unwrap();
    let before = ok(&mut a, "page.listImages", json!({"doc": doc, "page": 1}))["images"][0].clone();
    assert_eq!(before["kind"], "form");
    assert_eq!((&before["pixelWidth"], &before["pixelHeight"]), (&json!(0), &json!(0)));
    assert_eq!(before["frame"], json!({ "x": 20.0, "y": 20.0, "width": 80.0, "height": 40.0 }));
    let rendered_before = a.call("page.render", &json!({"doc": doc, "page": 1, "dpi": 72})).unwrap();
    assert!(a.call("image_save", &json!({"doc": doc, "page": 1, "image": 1, "path": "out/figure"})).is_err());
    ok(&mut a, "image.edit", json!({"doc": doc, "page": 1, "image": 1, "frame": { "x": 40, "y": 50, "width": 80, "height": 40 }}));
    assert_eq!(
        ok(&mut a, "page.listImages", json!({"doc": doc, "page": 1}))["images"][0]["frame"],
        json!({ "x": 40.0, "y": 50.0, "width": 80.0, "height": 40.0 })
    );
    let rendered_moved = a.call("page.render", &json!({"doc": doc, "page": 1, "dpi": 72})).unwrap();
    assert_ne!(rendered_before, rendered_moved, "the rendered artwork actually moves");
    ok(&mut a, "doc_save", json!({"doc": doc, "path": "out/moved.pdf"}));
    let re = ok(&mut a, "doc_open", json!({"path": "out/moved.pdf"}))["doc"].as_u64().unwrap();
    assert_eq!(
        ok(&mut a, "page.listImages", json!({"doc": re, "page": 1}))["images"][0]["frame"],
        json!({ "x": 40.0, "y": 50.0, "width": 80.0, "height": 40.0 })
    );
    ok(&mut a, "image.delete", json!({"doc": re, "page": 1, "image": 1}));
    assert_eq!(ok(&mut a, "page.listImages", json!({"doc": re, "page": 1}))["count"], 0);
    ok(&mut a, "edit_undo", json!({"doc": re}));
    assert_eq!(ok(&mut a, "page.listImages", json!({"doc": re, "page": 1}))["count"], 1);
    ok(&mut a, "edit_undo", json!({"doc": doc}));
    assert_eq!(ok(&mut a, "page.listImages", json!({"doc": doc, "page": 1}))["images"][0], before);
    assert_eq!(a.call("page.render", &json!({"doc": doc, "page": 1, "dpi": 72})).unwrap(), rendered_before);
}

#[test]
fn auditing_space_through_tools() {
    let dir = workdir("audit");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "file.auditSpace", json!({ "doc": doc }));
    let rows = r["categories"].as_array().unwrap();
    let total: f64 = rows.iter().map(|x| x["share"].as_f64().unwrap()).sum();
    assert!((total - 1.0).abs() < 0.001, "{r}");
    let content = rows.iter().find(|x| x["category"] == "Content Streams").unwrap();
    assert!(content["bytes"].as_u64().unwrap() > 0, "{r}");
}

#[test]
fn exporting_all_images_through_tools() {
    let dir = workdir("export-all-images");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "doc_export_all_images", json!({ "doc": doc, "folder": "none" }))["count"], 0, "text only");
    // A PDF made from two page renders (PNG, JPEG) holds two images.
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "src", "dpi": 36, "pages": [1] }));
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "src", "dpi": 36, "pages": [2], "format": "jpeg" }));
    let made = ok(&mut a, "file.new", json!({ "from": "images", "paths": ["src/a_page_1.png", "src/a_page_2.jpg"] }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "doc_export_all_images", json!({ "doc": made, "folder": "imgs" }));
    assert_eq!(r["count"], 2, "{r}");
    let files: Vec<&str> = r["files"].as_array().unwrap().iter().map(|f| f["path"].as_str().unwrap()).collect();
    assert!(files[0].ends_with("_Page_1_Image_0001.png") && files[1].ends_with("_Page_2_Image_0002.jpg"), "{files:?}");
    assert_eq!(std::fs::read(files[1]).unwrap(), std::fs::read(dir.join("src/a_page_2.jpg")).unwrap(), "JPEG unchanged");
    assert!(std::fs::read(files[0]).unwrap().starts_with(b"\x89PNG"));
    assert_eq!(ok(&mut a, "doc_export_all_images", json!({ "doc": made, "folder": "imgs2", "pages": [2] }))["count"], 1);
    assert_eq!(ok(&mut a, "doc_export_all_images", json!({ "doc": made, "folder": "imgs3", "minSize": 10000 }))["count"], 0);
}

#[test]
fn fill_and_sign_through_tools() {
    let dir = workdir("fill");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "text", "at": [20, 40], "text": "Ada Lovelace" }));
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "check", "at": [20, 80] }));
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "date", "at": [20, 100] }));
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "signature", "at": [20, 150], "text": "Ada Lovelace" }));
    assert!(matches!(
        a.call("fillSign.add", &json!({ "doc": doc, "page": 1, "kind": "initials", "at": [20, 190], "text": "   " })),
        Err(ToolError::InvalidArgs(_))
    ));
    let texts = page_text(&mut a, doc);
    assert!(texts[0].contains("Ada Lovelace") && texts[0].contains("11/14/2023"), "{texts:?}");
    // Preferences ▸ Date format, and a one-off pattern.
    let f = ok(&mut a, "fillSign.setDateFormat", json!({}));
    assert_eq!((f["format"].as_str(), f["today"].as_str()), (Some("m/d/yyyy"), Some("11/14/2023")), "{f}");
    assert_eq!(ok(&mut a, "fillSign.setDateFormat", json!({ "format": "yyyy.mm.dd." }))["today"], "2023.11.14.");
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "date", "at": [20, 220] }));
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "date", "at": [20, 240], "format": "d \\de mmmm" }));
    let texts = page_text(&mut a, doc);
    assert!(texts[0].contains("2023.11.14.") && texts[0].contains("14 de November"), "{texts:?}");
    assert!(matches!(a.call("fillSign.setDateFormat", &json!({ "format": "HH:MM" })), Err(ToolError::InvalidArgs(_))));
    assert_eq!(ok(&mut a, "fillSign.setDateFormat", json!({}))["format"], "yyyy.mm.dd.", "a rejected format keeps the previous one");
    // Month and weekday names in a chosen language, for the preference or one date.
    let f = ok(&mut a, "fillSign.setDateFormat", json!({ "format": "d. mmmm yyyy", "language": "cs" }));
    assert_eq!((f["language"].as_str(), f["today"].as_str()), (Some("cs"), Some("14. listopadu 2023")), "{f}");
    assert_eq!(f["languages"].as_array().unwrap().len(), kition_pdf_engine::dates::DATE_LANGUAGES.len(), "every date language");
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "date", "at": [20, 280], "format": "d \\de mmmm", "language": "es" }));
    assert!(page_text(&mut a, doc)[0].contains("14 de noviembre"));
    assert!(matches!(a.call("fillSign.setDateFormat", &json!({ "format": "yyy" })), Err(ToolError::InvalidArgs(_))));
    // A date the PDF's text font can't hold is refused, not saved as "?".
    match a.call("fillSign.add", &json!({ "doc": doc, "page": 1, "kind": "date", "at": [20, 300], "format": "dddd", "language": "ja" })) {
        Err(ToolError::InvalidArgs(e)) => assert!(e.contains("火曜日") && e.contains("can't be written into the PDF yet"), "{e}"),
        other => panic!("expected a refusal, got {other:?}"),
    }
    let f = ok(&mut a, "fillSign.setDateFormat", json!({ "format": "dddd", "language": "ja" }));
    assert_eq!((f["today"].as_str(), f["unwritable"].as_str()), (Some("火曜日"), Some("火曜日")));
    ok(&mut a, "fillSign.setDateFormat", json!({ "format": "d. mmmm yyyy", "language": "cs" }));
    assert!(matches!(a.call("fillSign.setDateFormat", &json!({ "format": "dd", "language": "xx" })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(
        a.call("fillSign.add", &json!({ "doc": doc, "page": 1, "kind": "date", "at": [20, 300], "language": "xx" })),
        Err(ToolError::InvalidArgs(_))
    ));
    let f = ok(&mut a, "fillSign.setDateFormat", json!({ "language": "auto" }));
    assert_eq!((f["format"].as_str(), f["language"].as_str(), f["today"].as_str()), (Some("d. mmmm yyyy"), Some("auto"), Some("14. November 2023")));
    assert!(matches!(
        a.call("fillSign.add", &json!({ "doc": doc, "page": 1, "kind": "date", "at": [20, 260], "format": "Year" })),
        Err(ToolError::InvalidArgs(_))
    ));
    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 7);
    assert!(matches!(a.call("fillSign.add", &json!({ "doc": doc, "page": 1, "kind": "text", "at": [1, 1] })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn image_signatures_through_tools_preserve_transparency_and_survive_save() {
    let dir = workdir("image-signatures");
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 120, 40);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let rgba: Vec<u8> = (0..40)
            .flat_map(|y| (0..120).flat_map(move |x| if (40..80).contains(&x) && (10..30).contains(&y) { [0, 0, 0, 255] } else { [0, 0, 0, 0] }))
            .collect();
        encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
    std::fs::write(dir.join("signature.png"), png).unwrap();
    std::fs::write(dir.join("broken.png"), b"broken").unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 200, "height": 300 }))["doc"].as_u64().unwrap();
    for (kind, y) in [("signature", 60), ("initials", 120)] {
        ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": kind, "at": [20, y], "path": "signature.png" }));
    }
    let render = |a: &mut Automation, doc| {
        let output = a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 72 })).unwrap();
        let Content::Png { data, .. } = &output[0] else { panic!() };
        image::load_from_memory(data).unwrap().to_rgba8()
    };
    let before = render(&mut a, doc);
    assert_eq!(before.get_pixel(25, 60).0, [255, 255, 255, 255], "transparent margin exposes the page");
    assert_eq!(before.get_pixel(65, 60).0, [0, 0, 0, 255], "signature ink is embedded");
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Add initials");
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": doc }))["count"], 1);
    ok(&mut a, "edit_redo", json!({ "doc": doc }));
    // The same resize edit the selection handles use must keep the imported appearance.
    let first = thread_id(&mut a, doc, 1, 1);
    for frame in [json!({ "x": 20, "y": 40, "width": 0, "height": 48 }), json!({ "x": 20, "y": 40, "width": 99999980, "height": 48 })] {
        assert!(a.call("comment.edit", &json!({ "doc": doc, "id": first, "frame": frame })).is_err());
    }
    ok(&mut a, "comment.lock", json!({ "doc": doc, "id": first }));
    assert!(a.call("comment.edit", &json!({ "doc": doc, "id": first, "frame": { "x": 20, "y": 40, "width": 144, "height": 48 } })).is_err());
    ok(&mut a, "comment.lock", json!({ "doc": doc, "id": first, "locked": false }));
    assert_eq!(render(&mut a, doc), before, "invalid and locked resizes leave the image intact");
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": first, "frame": { "x": 20, "y": 40, "width": 144, "height": 48 } }));
    let resized = render(&mut a, doc);
    assert_eq!(resized.get_pixel(110, 64).0, [0, 0, 0, 255], "resizing scales the original ink");
    assert_eq!(resized.get_pixel(25, 64).0, [255, 255, 255, 255], "resizing retains alpha");
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Resize comment");
    assert_eq!(render(&mut a, doc), before);
    ok(&mut a, "edit_redo", json!({ "doc": doc }));
    assert_eq!(render(&mut a, doc), resized);
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "signed.pdf" }));
    let reopened = ok(&mut a, "doc_open", json!({ "path": "signed.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": reopened }))["count"], 2);
    assert_eq!(render(&mut a, reopened), resized, "resized appearances retain alpha and geometry after save");
    for args in [
        json!({ "kind": "signature", "path": "broken.png" }),
        json!({ "kind": "signature", "path": "signature.png", "text": "Ada" }),
        json!({ "kind": "check", "path": "signature.png" }),
        json!({ "kind": "signature", "path": "../outside.png" }),
    ] {
        let mut args = args;
        args["doc"] = json!(doc);
        args["page"] = json!(1);
        args["at"] = json!([20, 80]);
        assert!(a.call("fillSign.add", &args).is_err(), "{args}");
    }
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": doc }))["count"], 2, "errors leave the PDF intact");
}

#[test]
fn image_signature_preview_layers_are_read_only_and_survive_encrypted_save() {
    let dir = workdir("signature-preview");
    let mut png = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut png, 120, 40);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let rgba: Vec<u8> = (0..40)
            .flat_map(|y| (0..120).flat_map(move |x| if (40..80).contains(&x) && (10..30).contains(&y) { [20, 40, 60, 128] } else { [0, 0, 0, 0] }))
            .collect();
        encoder.write_header().unwrap().write_image_data(&rgba).unwrap();
    }
    std::fs::write(dir.join("signature.png"), png).unwrap();
    std::fs::write(dir.join("form.pdf"), fixture(1)).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "form.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [1], "degrees": 90 }));
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "initials", "at": [20, 40], "path": "signature.png" }));
    let background = a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 72 })).unwrap();
    let Content::Png { data: expected, .. } = &background[0] else { panic!() };
    let expected = image::load_from_memory(expected).unwrap().to_rgba8();
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "signature", "at": [120, 100], "path": "signature.png" }));
    let second = thread_id(&mut a, doc, 1, 2);
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": second, "opacity": 0.5 }));
    ok(&mut a, "file.protect", json!({ "doc": doc, "openPassword": "preview-test" }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "signed.pdf" }));
    let reopened = ok(&mut a, "doc_open", json!({ "path": "signed.pdf", "password": "preview-test" }))["doc"].as_u64().unwrap();
    for doc in [doc, reopened] {
        let second = thread_id(&mut a, doc, 1, 2);
        let before = ok(&mut a, "file.properties", json!({ "doc": doc }));
        let d = a.session().docs().iter().find(|d| d.id.0 == doc).unwrap();
        let generation = d.edit_generation();
        let bytes = d.bytes.clone();
        let output = a.call("comment.previewImage", &json!({ "doc": doc, "id": second, "dpi": 72 })).unwrap();
        let [Content::Json(meta), Content::Png { data: background, .. }] = output.as_slice() else { panic!("labeled background layer") };
        let image = a.call("comment.previewImage", &json!({ "doc": doc, "id": second, "layer": "image" })).unwrap();
        let [Content::Json(image_meta), Content::Png { data: signature, width, height }] = image.as_slice() else { panic!("labeled image layer") };
        assert_eq!(meta["layer"], "background");
        assert_eq!(image_meta["layer"], "image");
        assert_eq!(meta["rotation"], 90);
        assert_eq!(meta["imageRotation"], 0, "placed upright as displayed on the turned page");
        assert_eq!(meta["opacity"], 0.5);
        assert_eq!((*width, *height), (120, 40));
        assert_eq!(image::load_from_memory(background).unwrap().to_rgba8(), expected, "page text and the other signature remain");
        let signature = image::load_from_memory(signature).unwrap().to_rgba8();
        assert_eq!(signature.get_pixel(5, 20).0[3], 0);
        assert_eq!(signature.get_pixel(60, 20).0, [20, 40, 60, 128], "embedded alpha and colour survive reopen");
        assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc })), before);
        let d = a.session().docs().iter().find(|d| d.id.0 == doc).unwrap();
        assert_eq!(d.edit_generation(), generation);
        assert!(std::sync::Arc::ptr_eq(&bytes, &d.bytes));
        assert!(d.image_signature_preview(0, 1).unwrap().unwrap().render_background(f32::NAN).is_err());
        assert!(d.image_signature_preview(0, 999).is_err());
    }
    assert!(tools().iter().find(|t| t.name == "comment.previewImage").unwrap().read_only);
    let second = thread_id(&mut a, reopened, 1, 2);
    for dpi in [0, 601] {
        assert!(matches!(a.call("comment.previewImage", &json!({ "doc": reopened, "id": second, "dpi": dpi })), Err(ToolError::InvalidArgs(_))));
    }
    ok(&mut a, "fillSign.add", json!({ "doc": reopened, "page": 1, "kind": "check", "at": [10, 10] }));
    let third = thread_id(&mut a, reopened, 1, 3);
    assert!(a.call("comment.previewImage", &json!({ "doc": reopened, "id": third })).is_err());
}

#[test]
fn creating_and_reducing_through_tools() {
    let dir = workdir("create");
    std::fs::write(dir.join("notes.txt"), "Meeting notes\nAction items").unwrap();
    let mut a = auto(&dir);
    let blank = ok(&mut a, "file.new", json!({ "from": "blank", "pages": 2 }));
    assert_eq!((blank["pages"].as_u64(), blank["dirty"].as_bool()), (Some(2), Some(true)));
    let t = ok(&mut a, "file.new", json!({ "from": "text", "path": "notes.txt" }))["doc"].as_u64().unwrap();
    assert_eq!(page_text(&mut a, t), ["Meeting notes\nAction items"]);
    ok(&mut a, "doc_save", json!({ "doc": t, "path": "notes.pdf" }));
    // A new text PDF is already compact: Reduce writes nothing rather than a copy no smaller.
    let r = ok(&mut a, "doc_reduce", json!({ "doc": t, "path": "notes-small.pdf" }));
    assert!(r["sizeAfter"].as_u64().unwrap() >= r["sizeBefore"].as_u64().unwrap(), "{r}");
    assert_eq!(r["written"], false);
    assert!(!dir.join("notes-small.pdf").exists());
    assert!(matches!(a.call("file.new", &json!({ "from": "images", "paths": ["notes.txt"] })), Err(ToolError::Failed(_))));
}

#[test]
fn creating_from_multiple_files_through_tools() {
    let dir = workdir("create-multiple");
    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, 4, 2);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&[100; 4 * 2 * 3]).unwrap();
    }
    std::fs::write(dir.join("scan.png"), png).unwrap();
    std::fs::write(dir.join("notes.txt"), "hello").unwrap();
    std::fs::write(dir.join("report.docx"), b"PK\x03\x04").unwrap();
    let mut a = auto(&dir);

    // Combine: every file converted, in the order given, with a bookmark per file.
    let made = ok(
        &mut a,
        "doc_create_multiple",
        json!({ "paths": ["notes.txt", "a.pdf", "scan.png"], "pages": [null, "3", null], "out": "all.pdf", "open": true }),
    );
    let doc = made["document"]["doc"].as_u64().unwrap();
    assert_eq!(page_text(&mut a, doc), ["hello", "Page 3", ""]);
    let titles: Vec<String> = ok(&mut a, "bookmark.list", json!({ "doc": doc }))["bookmarks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["title"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(titles, ["notes", "a", "scan"]);
    assert!(dir.join("all.pdf").is_file());
    // A file that can't be converted fails the whole combine, naming it.
    let err = a.call("doc_create_multiple", &json!({ "paths": ["a.pdf", "report.docx"] })).unwrap_err();
    assert!(matches!(&err, ToolError::Failed(m) if m.contains("report.docx") && m.contains("can't be converted")), "{err}");
    assert!(matches!(a.call("doc_create_multiple", &json!({ "paths": [] })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(a.call("doc_create_multiple", &json!({ "paths": ["a.pdf"], "mode": "zip" })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(a.call("doc_create_multiple", &json!({ "paths": ["a.pdf"], "mode": "separate" })), Err(ToolError::InvalidArgs(_))));

    // Separate: one PDF per file; PDFs are skipped, a bad file doesn't stop the rest, and an
    // existing file is never overwritten.
    std::fs::create_dir_all(dir.join("out")).unwrap();
    std::fs::write(dir.join("out/notes.pdf"), b"mine").unwrap();
    let args = json!({ "paths": ["notes.txt", "report.docx", "a.pdf", "scan.png", "missing.txt"], "mode": "separate", "folder": "out" });
    let made = ok(&mut a, "doc_create_multiple", args);
    let files = made["files"].as_array().unwrap();
    assert!(files[0]["output"].as_str().unwrap().ends_with("notes (2).pdf"), "{files:?}");
    assert!(files[1]["error"].as_str().unwrap().contains("can't be converted"));
    assert_eq!(files[2]["skipped"], "already a PDF");
    assert!(files[3]["output"].as_str().unwrap().ends_with("scan.pdf"));
    assert!(files[4]["error"].is_string());
    assert_eq!(std::fs::read(dir.join("out/notes.pdf")).unwrap(), b"mine");
    let reopened = ok(&mut a, "doc_open", json!({ "path": "out/notes (2).pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(page_text(&mut a, reopened), ["hello"]);
    assert!(!dir.join("out/a.pdf").exists());
}

#[test]
fn creating_images_with_dpi_through_tools() {
    let dir = workdir("image-dpi");
    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, 300, 150);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.set_pixel_dims(Some(png::PixelDimensions { xppu: 11811, yppu: 5906, unit: png::Unit::Meter }));
        enc.write_header().unwrap().write_image_data(&vec![100; 300 * 150 * 3]).unwrap();
    }
    std::fs::write(dir.join("scan.png"), png).unwrap();
    let mut a = auto(&dir);
    for (dpi, width, height) in [(None, 72.0, 72.0), (Some(72.0), 300.0, 150.0), (Some(300.0), 72.0, 36.0)] {
        let mut args = json!({ "from": "images", "paths": ["scan.png"] });
        if let Some(dpi) = dpi {
            args["dpi"] = json!(dpi);
        }
        let doc = ok(&mut a, "file.new", args)["doc"].as_u64().unwrap();
        let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
        assert!((info["pages"][0]["width"].as_f64().unwrap() - width).abs() < 0.02);
        assert!((info["pages"][0]["height"].as_f64().unwrap() - height).abs() < 0.02);
        ok(&mut a, "doc_save", json!({ "doc": doc, "path": "made.pdf" }));
        let reopened = ok(&mut a, "doc_open", json!({ "path": "made.pdf" }))["doc"].as_u64().unwrap();
        let render = a.call("page.render", &json!({ "doc": reopened, "page": 1, "dpi": 72 })).unwrap();
        let Content::Png { width: w, height: h, .. } = &render[0] else { panic!("expected PNG") };
        assert!((*w as f64 - width).abs() <= 1.0 && (*h as f64 - height).abs() <= 1.0);
    }
    for dpi in [0.0, -72.0, 1201.0] {
        assert!(a.call("file.new", &json!({ "from": "images", "paths": ["scan.png"], "dpi": dpi })).is_err());
    }
}

#[test]
fn saving_with_flatten_fill_sign_bakes_marks_and_leaves_other_comments() {
    let dir = workdir("fill-sign-flatten");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "text", "at": [40.0, 80.0], "text": "Hello" }));
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "highlight", "find": "Page", "body": "keep" }));
    ok(&mut a, "form.addField", json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20.0, "y": 120.0, "width": 160.0, "height": 22.0 } }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "kept.pdf" }));
    let kept = ok(&mut a, "doc_open", json!({ "path": "kept.pdf" }))["doc"].as_u64().unwrap();
    let kept_comments = ok(&mut a, "comment.list", json!({ "doc": kept }))["threads"].as_array().unwrap().clone();
    assert!(kept_comments.iter().any(|c| c["comments"][0]["body"] == "Hello"), "without the flag the typewriter stays: {kept_comments:?}");

    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "flat.pdf", "flattenFillSign": true }));
    let flat = ok(&mut a, "doc_open", json!({ "path": "flat.pdf" }))["doc"].as_u64().unwrap();
    let comments = ok(&mut a, "comment.list", json!({ "doc": flat }))["threads"].as_array().unwrap().clone();
    assert!(comments.iter().all(|c| c["comments"][0]["body"] != "Hello"), "the typewriter was baked in: {comments:?}");
    assert!(comments.iter().any(|c| c["comments"][0]["body"] == "keep"), "the highlight stays: {comments:?}");
    let fields = ok(&mut a, "form.listFields", json!({ "doc": flat }))["fields"].as_array().unwrap().clone();
    assert_eq!(fields.len(), 1, "the form field stays");
}

#[test]
fn flattening_through_tools() {
    let dir = workdir("flatten");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(
        &mut a,
        "comment.add",
        json!({ "doc": doc, "page": 1, "kind": "textbox", "frame": { "x": 10, "y": 200, "width": 180, "height": 40 }, "body": "Approved" }),
    );
    ok(&mut a, "file.flatten", json!({ "doc": doc }));
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": doc }))["count"], 0);
    assert!(page_text(&mut a, doc)[0].contains("Approved"), "the text box is now page text");
    assert!(matches!(a.call("file.flatten", &json!({ "doc": doc, "comments": "keep", "fields": "keep" })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn replacing_pages_through_tools() {
    let dir = workdir("replace");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "page_replace", json!({ "doc": doc, "pages": [2, 3], "path": "b.pdf", "fromPages": [2, 1] }));
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 2", "Page 1"]);
    assert!(
        matches!(a.call("page_replace", &json!({ "doc": doc, "pages": [1, 2, 3], "path": "b.pdf" })), Err(ToolError::Failed(_))),
        "b.pdf has only 2 pages"
    );
}

#[test]
fn preparing_a_form_through_tools() {
    let dir = workdir("prepare");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let add = |a: &mut Automation, args: Value| ok(a, "form.addField", args)["field"].as_str().unwrap().to_owned();
    assert_eq!(add(&mut a, json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": 20, "width": 160, "height": 22 } })), "Text1");
    assert_eq!(
        add(
            &mut a,
            json!({ "doc": doc, "page": 1, "kind": "comboBox", "frame": { "x": 20, "y": 60, "width": 160, "height": 22 }, "options": [{ "value": "Red", "label": "Red" }, { "value": "Green", "label": "Green" }] })
        ),
        "Dropdown1"
    );
    assert_eq!(
        add(
            &mut a,
            json!({ "doc": doc, "page": 1, "kind": "radio", "frame": { "x": 20, "y": 100, "width": 14, "height": 14 }, "group": "size", "export": "S" })
        ),
        "size"
    );
    assert_eq!(
        add(
            &mut a,
            json!({ "doc": doc, "page": 1, "kind": "radio", "frame": { "x": 40, "y": 100, "width": 14, "height": 14 }, "group": "size", "export": "L" })
        ),
        "size"
    );
    let r = ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "Text1", "name": "full name", "required": true, "label": "Your name" }));
    assert_eq!(r["field"], "full name");
    ok(&mut a, "form.deleteField", json!({ "doc": doc, "field": "Dropdown1" }));
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "full name", "frame": { "x": 30, "y": 20, "width": 160, "height": 22 } }));
    let fields = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let f = fields["fields"].as_array().unwrap();
    assert_eq!(f.iter().map(|f| f["name"].as_str().unwrap()).collect::<Vec<_>>(), ["full name", "size"]);
    assert_eq!((f[0]["required"].as_bool(), f[0]["label"].as_str()), (Some(true), Some("Your name")));
    assert_eq!(f[0]["frame"], json!({ "x": 30.0, "y": 20.0, "width": 160.0, "height": 22.0 }), "moved; the frame round-trips in view coordinates");
    assert_eq!(f[1]["options"], json!([{ "value": "S", "label": "S" }, { "value": "L", "label": "L" }]));
    // The mark a check box or radio button shows.
    assert_eq!(f[1]["checkStyle"], "circle", "radio buttons default to a circle");
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "size", "checkStyle": "star" }));
    assert_eq!(ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"][1]["checkStyle"], "star");
    assert!(matches!(a.call("form.setProps", &json!({ "doc": doc, "field": "size", "checkStyle": "heart" })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(a.call("form.setProps", &json!({ "doc": doc, "field": "full name", "checkStyle": "star" })), Err(ToolError::Failed(_))));
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "full name": "Ada", "size": "L" } }));
    assert!(page_text(&mut a, doc)[0].contains("Ada"));
    // Options tab: alignment, default, flags (comb needs a limit).
    assert!(matches!(a.call("form.setProps", &json!({ "doc": doc, "field": "full name", "flags": { "comb": true } })), Err(ToolError::Failed(_))));
    ok(
        &mut a,
        "form.setProps",
        json!({ "doc": doc, "field": "full name", "align": "center", "default": "Anon", "maxLength": 8, "flags": { "comb": true, "spellCheck": false } }),
    );
    assert!(matches!(
        a.call("form.setProps", &json!({ "doc": doc, "field": "full name", "flags": { "sparkles": true } })),
        Err(ToolError::InvalidArgs(_))
    ));
    assert!(matches!(
        a.call("form.addField", &json!({ "doc": doc, "page": 1, "kind": "slider", "frame": { "x": 0, "y": 0, "width": 9, "height": 9 } })),
        Err(ToolError::InvalidArgs(_))
    ));
    assert!(matches!(a.call("form.deleteField", &json!({ "doc": doc, "field": "nope" })), Err(ToolError::Failed(_))));
    // An image field shows the picture it is given.
    assert_eq!(add(&mut a, json!({ "doc": doc, "page": 2, "kind": "image", "frame": { "x": 20, "y": 20, "width": 100, "height": 100 } })), "Image1");
    let png = |a: &mut Automation| match a.call("page.render", &json!({ "doc": doc, "page": 2, "dpi": 36 })).unwrap().remove(0) {
        Content::Png { data, .. } => data,
        other => panic!("{other:?}"),
    };
    let before = png(&mut a);
    ok(&mut a, "doc_export_images", json!({ "doc": doc, "folder": "pics", "dpi": 18, "pages": [1] }));
    ok(&mut a, "form_set_image", json!({ "doc": doc, "field": "Image1", "path": "pics/a_page_1.png" }));
    let after = png(&mut a);
    assert_ne!(before, after, "the picture is drawn");
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Set the image of Image1");
    assert!(matches!(a.call("form_set_image", &json!({ "doc": doc, "field": "size", "path": "pics/a_page_1.png" })), Err(ToolError::Failed(_))));
}

#[test]
fn rotating_a_field_through_tools() {
    let dir = workdir("rotate-field");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": 20, "width": 160, "height": 22 }, "name": "City" }),
    );
    let rect_of = |a: &mut Automation| {
        let f = &ok(a, "form.listFields", json!({ "doc": doc }))["fields"][0];
        (f["rotation"].as_i64().unwrap(), corners(&f["frame"]))
    };
    let (rot, before) = rect_of(&mut a);
    assert_eq!(rot, 0);
    assert!(matches!(a.call("form.setProps", &json!({ "doc": doc, "field": "City", "rotation": 45 })), Err(ToolError::InvalidArgs(_))));
    assert_eq!(rect_of(&mut a).1, before, "a rejected rotation changes nothing");
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "City", "rotation": 90 }));
    let (rot, turned) = rect_of(&mut a);
    assert_eq!(rot, 90);
    let (bw, bh) = (before[2] - before[0], before[3] - before[1]);
    let (tw, th) = (turned[2] - turned[0], turned[3] - turned[1]);
    assert!((tw - bh).abs() < 0.2 && (th - bw).abs() < 0.2, "swapped {before:?} -> {turned:?}");
    let center = |r: &[f64]| ((r[0] + r[2]) / 2.0, (r[1] + r[3]) / 2.0);
    let (bc, tc) = (center(&before), center(&turned));
    assert!((bc.0 - tc.0).abs() < 0.2 && (bc.1 - tc.1).abs() < 0.2, "center moved {bc:?} -> {tc:?}");
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Change field properties");
    let (rot, back) = rect_of(&mut a);
    assert_eq!((rot, back), (0, before));
}

#[test]
fn redacting_through_tools() {
    let dir = workdir("redact");
    std::fs::write(dir.join("memo.txt"), "Call 555-123-4567 today\nSSN 123-45-6789 is private\nPublic line").unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "text", "path": "memo.txt" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "redaction.mark", json!({ "doc": doc, "pattern": "phone" }));
    assert_eq!((r["marked"].as_u64(), r["marksPending"].as_u64()), (Some(1), Some(1)));
    ok(&mut a, "redaction.mark", json!({ "doc": doc, "pattern": "ssn", "overlay": "SSN" }));
    ok(&mut a, "redaction.mark", json!({ "doc": doc, "find": "private" }));
    assert_eq!(page_text(&mut a, doc)[0].matches("555-123-4567").count(), 1, "marks alone remove nothing");
    let r = ok(&mut a, "redaction.apply", json!({ "doc": doc }));
    assert_eq!((r["applied"].as_u64(), r["marksPending"].as_u64()), (Some(3), Some(0)));
    let text = page_text(&mut a, doc)[0].clone();
    assert!(!text.contains("555") && !text.contains("6789") && !text.contains("private"), "{text}");
    assert!(text.contains("Call") && text.contains("today") && text.contains("Public line"), "{text}");
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "memo.pdf" }));
    let bytes = std::fs::read(dir.join("memo.pdf")).unwrap();
    assert!(!bytes.windows(4).any(|w| w == b"4567"), "the saved file has no trace of the number");
    assert!(matches!(a.call("redaction.apply", &json!({ "doc": doc })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("redaction.mark", &json!({ "doc": doc, "find": "nowhere to be found" })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("redaction.mark", &json!({ "doc": doc })), Err(ToolError::InvalidArgs(_))));
}

/// Two fields of one name: a value goes into both when both take it, and the receipt says when one is
/// locked and keeps its own.
#[test]
fn a_value_for_fields_of_one_name_goes_where_it_may() {
    let dir = workdir("one-name");
    let mut a = auto(&dir);
    let mut fill = |second: &str| {
        let widget = |more: &str| format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (account) /Rect [20 100 120 120] {more} >>").into_bytes();
        let form = pdf(&[
            b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R] /DA (/Helv 0 Tf 0 g) >> >>".to_vec(),
            b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 300] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /Annots [5 0 R] >>".to_vec(),
            b"<< /Type /Page /Parent 2 0 R /Annots [6 0 R] >>".to_vec(),
            widget("/P 3 0 R"),
            widget(&format!("/P 4 0 R {second}")),
        ]);
        let path = format!("form-{}.pdf", second.len());
        std::fs::write(dir.join(&path), form).unwrap();
        let doc = ok(&mut a, "doc_open", json!({ "path": path }))["doc"].clone();
        let r = ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "account": "ADA-1" } }));
        (r["entered"].clone(), r["rejected"].clone())
    };
    assert_eq!(fill(""), (json!(["account"]), json!([])));
    assert_eq!(fill("/Ff 1 /V (own)"), (json!(["account"]), json!([{ "name": "account", "reason": "locked" }])));
    assert_eq!(fill("/MaxLen 3"), (json!([]), json!([{ "name": "account", "reason": "tooLong" }])), "all of them or none");
}

/// An XFA form keeps its XFA data until a mark lies on the form, and the answer says when it goes.
#[test]
fn redacting_an_xfa_form_says_when_its_data_goes() {
    let dir = workdir("redact-xfa");
    let form = "<form1><page1><name>Ada</name><agree>1</agree></page1></form1>";
    std::fs::write(dir.join("form.pdf"), kition_pdf_xfa::fixtures::static_shell(form)).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "form.pdf" }))["doc"].as_u64().unwrap();
    let mut redact = |frame: Value| {
        ok(&mut a, "redaction.mark", json!({ "doc": doc, "page": 1, "frame": frame }));
        let answer = ok(&mut a, "redaction.apply", json!({ "doc": doc }));
        (answer["warnings"].clone(), ok(&mut a, "file.inspect", json!({ "doc": doc }))["xfa"].clone())
    };
    assert_eq!(redact(json!({ "x": 400, "y": 500, "width": 50, "height": 50 })), (Value::Null, json!("static")), "nothing of the form");
    // The field for the name: 72-300 across, 72-92 down.
    let (warnings, xfa) = redact(json!({ "x": 70, "y": 70, "width": 240, "height": 30 }));
    assert!(warnings[0].as_str().is_some_and(|w| w.contains("XFA data was removed")), "{warnings}");
    assert_eq!(xfa, Value::Null);
}

#[test]
fn redacting_selected_text_through_quads() {
    let dir = workdir("redact-quads");
    std::fs::write(dir.join("memo.txt"), "Call Ada today\nAda is private\nPublic line").unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "text", "path": "memo.txt" }))["doc"].as_u64().unwrap();
    // What a person selected, as text.find (and text.select) answer it: page-local rectangles.
    let found = ok(&mut a, "text.find", json!({ "doc": doc, "text": "private" }));
    let rect: Vec<f64> = corners(&found["matches"][0]["areas"][0]);
    let quad = json!([rect[0], rect[1], rect[2], rect[1], rect[0], rect[3], rect[2], rect[3]]);
    let r = ok(&mut a, "redaction.mark", json!({ "doc": doc, "page": 1, "quads": [quad] }));
    assert_eq!((r["marked"].as_u64(), r["marksPending"].as_u64()), (Some(1), Some(1)), "{r}");
    // The mark is listed where the text was (comment.list answers the same page-local space).
    let marks: Vec<Value> = ok(&mut a, "comment.list", json!({ "doc": doc }))["threads"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["kind"] == "redaction")
        .cloned()
        .collect();
    assert_eq!(marks.len(), 1);
    let at: Vec<f64> = corners(&marks[0]["frame"]);
    assert!(at.iter().zip(&rect).all(|(x, y)| (x - y).abs() < 1.5), "{at:?} vs {rect:?}");
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Add redaction mark", "one undo step");
    ok(&mut a, "edit_redo", json!({ "doc": doc }));
    ok(&mut a, "redaction.apply", json!({ "doc": doc }));
    let text = page_text(&mut a, doc)[0].clone();
    assert!(!text.contains("private") && text.contains("Ada is") && text.contains("Public line"), "{text}");
    let bad = |a: &mut Automation, args: Value| matches!(a.call("redaction.mark", &args), Err(ToolError::InvalidArgs(_)));
    for quads in [json!([]), json!([[1, 2, 3]]), json!("x"), json!([[0, 0, 1, 0, 0, 1, 1, "y"]])] {
        assert!(bad(&mut a, json!({ "doc": doc, "page": 1, "quads": quads })), "{quads}");
    }
    assert!(bad(&mut a, json!({ "doc": doc, "quads": [quad] })), "quads needs a page");
    assert!(bad(&mut a, json!({ "doc": doc, "page": 1, "quads": [quad], "find": "Ada" })), "one way at a time");
}

#[test]
fn redacting_with_codes_through_tools() {
    let dir = workdir("redact-codes");
    std::fs::write(dir.join("memo.txt"), "Informant Jane Roe met the agent\nPublic line").unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "text", "path": "memo.txt" }))["doc"].as_u64().unwrap();
    let bad = |a: &mut Automation, args: Value| matches!(a.call("redaction.mark", &args), Err(ToolError::InvalidArgs(_)));
    assert!(bad(&mut a, json!({ "doc": doc, "find": "Jane Roe", "codeSet": "gdpr", "codes": ["(b)(6)"] })));
    assert!(bad(&mut a, json!({ "doc": doc, "find": "Jane Roe", "codeSet": "foia", "codes": ["(k)(1)"] })));
    assert!(bad(&mut a, json!({ "doc": doc, "find": "Jane Roe", "codeSet": "foia", "codes": [] })));
    assert!(bad(&mut a, json!({ "doc": doc, "find": "Jane Roe", "codes": ["(b)(6)"] })));
    assert!(bad(&mut a, json!({ "doc": doc, "find": "Jane Roe", "overlay": "X", "codeSet": "foia", "codes": ["(b)(6)"] })));
    let Err(ToolError::InvalidArgs(msg)) =
        a.call("redaction.mark", &json!({ "doc": doc, "find": "Jane Roe", "codeSet": "foia", "codes": ["(b)(10)"] }))
    else {
        panic!("an unknown code is rejected")
    };
    assert!(msg.contains("(b)(7)(C)"), "the error lists the allowed codes: {msg}");
    assert_eq!(
        ok(&mut a, "redaction.mark", json!({ "doc": doc, "find": "Jane Roe", "codeSet": "foia", "codes": ["(b)(7)(C)", "(b)(6)"] }))["marked"],
        1
    );
    ok(&mut a, "redaction.apply", json!({ "doc": doc }));
    let text = page_text(&mut a, doc)[0].clone();
    assert!(!text.contains("Jane") && text.contains("(b)(6), (b)(7)(C)"), "{text}");
}

#[test]
fn redacting_word_lists_through_tools() {
    let dir = workdir("redact-words");
    std::fs::write(dir.join("memo.txt"), "Call Ada today\nAda is private\nPublic line").unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "text", "path": "memo.txt" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "redaction.mark", json!({ "doc": doc, "words": ["Ada", " private ", "absent", "Ada"] }));
    assert_eq!(r["marked"].as_u64(), Some(3), "{r}");
    assert_eq!(r["matchedWords"], json!([{ "word": "Ada", "marked": 2 }, { "word": "private", "marked": 1 }, { "word": "absent", "marked": 0 }]));
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Mark for redaction");
    assert_eq!(ok(&mut a, "redaction.mark", json!({ "doc": doc, "words": ["Ada", "private"] }))["marksPending"].as_u64(), Some(3));
    ok(&mut a, "redaction.apply", json!({ "doc": doc }));
    let text = page_text(&mut a, doc)[0].clone();
    assert!(!text.contains("Ada") && !text.contains("private"), "{text}");
    assert!(text.contains("Call") && text.contains("Public line"), "{text}");
    for bad in [json!({ "doc": doc, "words": [] }), json!({ "doc": doc, "words": ["  "] }), json!({ "doc": doc, "words": ["x"], "find": "x" })] {
        assert!(matches!(a.call("redaction.mark", &bad), Err(ToolError::InvalidArgs(_))), "{bad}");
    }
    assert!(matches!(a.call("redaction.mark", &json!({ "doc": doc, "words": ["absent", "nowhere"] })), Err(ToolError::Failed(_))));
}

/// A sign that was left because the file writes it in another character would still be read. The
/// commands say that they take both.
#[test]
fn redacting_a_sign_takes_the_one_that_looks_the_same() {
    let dir = workdir("redact-signs");
    std::fs::write(dir.join("dose.txt"), "Dose 5 \u{B5}g\nPublic line").unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "text", "path": "dose.txt" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "redaction.mark", json!({ "doc": doc, "find": "5 \u{3BC}g" }))["marked"], 1);
    ok(&mut a, "redaction.apply", json!({ "doc": doc }));
    let text = page_text(&mut a, doc)[0].clone();
    assert!(!text.contains('\u{B5}') && text.contains("Public line"), "{text}");
    for name in ["redaction.mark", "text.find"] {
        let said = tools().into_iter().find(|t| t.name == name).unwrap().description;
        assert!(["\u{B5}", "\u{3BC}", "\u{2206}", "\u{394}", "\u{2126}", "\u{3A9}"].iter().all(|sign| said.contains(sign)), "{name}: {said}");
    }
}

#[test]
fn removing_hidden_information_through_tools() {
    let dir = workdir("hidden");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "note", "at": [20, 20], "body": "internal note" }));
    ok(&mut a, "doc_set_info", json!({ "doc": doc, "key": "Title", "value": "Secret plan" }));
    let info = ok(&mut a, "file.getHiddenInfo", json!({ "doc": doc }));
    let count = |v: &Value, c: &str| v["categories"].as_array().unwrap().iter().find(|x| x["category"] == c).unwrap()["count"].as_u64().unwrap();
    assert!(count(&info, "comments") >= 1 && count(&info, "metadata") >= 1, "{info}");
    let r = ok(&mut a, "file.removeHidden", json!({ "doc": doc, "categories": ["comments"] }));
    assert_eq!(r["undo"], "Remove hidden information");
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": doc }))["count"], 0);
    assert!(count(&ok(&mut a, "file.getHiddenInfo", json!({ "doc": doc })), "metadata") >= 1, "only comments went");
    let r = ok(&mut a, "file.removeHidden", json!({ "doc": doc }));
    assert_eq!(r["undo"], "Sanitize document");
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "clean.pdf" }));
    let bytes = std::fs::read(dir.join("clean.pdf")).unwrap();
    assert!(!bytes.windows(11).any(|w| w == b"Secret plan"), "the old revision is gone");
    assert!(matches!(a.call("file.removeHidden", &json!({ "doc": doc, "categories": ["nonsense"] })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn printing_through_tools() {
    let dir = workdir("print");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    assert!(ok(&mut a, "printers", json!({}))["printers"].is_array());
    let none = ok(&mut a, "printer_options", json!({ "printer": "No_Such_Queue_KitionPdf" }));
    assert_eq!((none["count"].as_u64(), none["options"].as_array().map(Vec::len)), (Some(0), Some(0)));
    assert!(matches!(a.call("printer_options", &json!({})), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(
        a.call("doc_print", &json!({ "doc": doc, "printer": "default", "options": ["InputSlot"] })),
        Err(ToolError::InvalidArgs(m)) if m.contains("printer_options")
    ));
    assert!(matches!(
        a.call("doc_print", &json!({ "doc": doc, "printer": "default", "options": { "InputSlot": 2 } })),
        Err(ToolError::InvalidArgs(m)) if m.contains("options.InputSlot")
    ));
    let n = ok(&mut a, "file.properties", json!({ "doc": doc }))["document"]["pages"].as_u64().unwrap();
    let r = ok(&mut a, "doc_print", json!({ "doc": doc, "layout": "multiple", "perSheet": 4, "path": "sheets.pdf" }));
    assert_eq!(r["sheets"].as_u64(), Some(n.div_ceil(4)));
    let printed = ok(&mut a, "doc_open", json!({ "path": "sheets.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": printed }))["document"]["pages"].as_u64(), Some(n.div_ceil(4)));
    let r = ok(&mut a, "doc_print", json!({ "doc": doc, "pages": "1", "layout": "poster", "scale": 400, "path": "poster.pdf" }));
    assert!(r["sheets"].as_u64().unwrap() > 1);
    assert!(matches!(a.call("doc_print", &json!({ "doc": doc })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(a.call("doc_print", &json!({ "doc": doc, "pages": "99", "path": "x.pdf" })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn adding_content_through_tools() {
    let dir = workdir("content");
    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, 40, 20);
        enc.set_color(png::ColorType::Rgb);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[200u8; 2400]).unwrap();
    }
    std::fs::write(dir.join("logo.png"), png).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(
        &mut a,
        "page.addText",
        json!({ "doc": doc, "page": 1, "text": "CONFIDENTIAL", "at": [20, 20], "fontSize": 18, "bold": true, "color": { "rgb": "#E32222" } }),
    );
    let r = ok(
        &mut a,
        "page_add_image",
        json!({ "doc": doc, "page": 1, "path": "logo.png", "frame": { "x": 100, "y": 200, "width": 80, "height": 40 } }),
    );
    assert_eq!(r["frame"], json!({ "x": 100.0, "y": 200.0, "width": 80.0, "height": 40.0 }));
    assert!(page_text(&mut a, doc)[0].contains("CONFIDENTIAL"));
    let list = ok(&mut a, "content.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 2);
    assert_eq!((list["items"][0]["kind"].as_str(), list["items"][0]["bold"].as_bool()), (Some("text"), Some(true)));
    ok(&mut a, "content.set", json!({ "doc": doc, "page": 1, "index": 1, "text": "DRAFT", "fontFamily": "times" }));
    let text = page_text(&mut a, doc)[0].clone();
    assert!(text.contains("DRAFT") && !text.contains("CONFIDENTIAL"), "{text}");
    // Image tools: rotate, flip, crop, replace.
    ok(
        &mut a,
        "content.set",
        json!({ "doc": doc, "page": 1, "index": 2, "rotation": 270, "flipH": true, "crop": { "left": 0.1, "top": 0, "right": 0.1, "bottom": 0 } }),
    );
    ok(&mut a, "content.set", json!({ "doc": doc, "page": 1, "index": 2, "image": "logo.png" }));
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc }))["document"]["dirty"], true);
    assert!(matches!(a.call("content.set", &json!({ "doc": doc, "page": 1, "index": 2, "rotation": 45 })), Err(ToolError::InvalidArgs(_))));
    assert!(
        matches!(a.call("content.set", &json!({ "doc": doc, "page": 1, "index": 1, "rotation": 90 })), Err(ToolError::InvalidArgs(_))),
        "text doesn't rotate"
    );
    ok(&mut a, "content.delete", json!({ "doc": doc, "page": 1, "index": 2 }));
    assert_eq!(ok(&mut a, "content.list", json!({ "doc": doc }))["count"], 1);
    assert!(matches!(a.call("content.delete", &json!({ "doc": doc, "page": 1, "index": 5 })), Err(ToolError::Failed(_))));
}

#[test]
fn form_formats_and_calculations_through_tools() {
    let dir = workdir("formcalc");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    for (name, y) in [("Price", 20), ("Qty", 60), ("Total", 100)] {
        ok(
            &mut a,
            "form.addField",
            json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": y, "width": 160, "height": 22 }, "name": name }),
        );
    }
    ok(
        &mut a,
        "form.setProps",
        json!({ "doc": doc, "field": "Price", "format": { "kind": "number", "decimals": 2, "currency": "$" }, "validate": { "min": 0 } }),
    );
    ok(
        &mut a,
        "form.setProps",
        json!({ "doc": doc, "field": "Total", "format": { "kind": "number", "decimals": 2, "currency": "$" }, "calculate": { "notation": "Price * Qty" } }),
    );
    // A number field takes a JSON number (its value kind); Qty, with no format, a text.
    let r = ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "Price": 19.99, "Qty": "3" } }));
    assert_eq!(r["entered"], json!(["Price", "Qty"]), "{r}");
    let f = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let total = f["fields"].as_array().unwrap().iter().find(|x| x["name"] == "Total").unwrap().clone();
    assert_eq!(
        (total["valueKind"].as_str(), total["value"].as_f64(), total["display"].as_str()),
        (Some("number"), Some(59.97), Some("$59.97")),
        "{total}"
    );
    assert_eq!(total["calculate"]["notation"], "Price * Qty");
    assert!(page_text(&mut a, doc)[0].contains("$59.97"));
    // Below the field's range, or a text where a number goes: refused, and nothing changes.
    let r = ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "Price": -5 } }));
    assert_eq!(r["rejected"], json!([{ "name": "Price", "reason": "wrongKind" }]), "{r}");
    let r = ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "Price": "19.99" } }));
    assert_eq!(r["rejected"], json!([{ "name": "Price", "reason": "wrongKind" }]), "{r}");
    let price =
        ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"].as_array().unwrap().iter().find(|x| x["name"] == "Price").unwrap()["value"]
            .clone();
    assert_eq!(price, json!(19.99));
    assert!(matches!(a.call("form.setProps", &json!({ "doc": doc, "field": "Qty", "format": { "kind": "roman" } })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn tab_order_and_field_appearance_through_tools() {
    let dir = workdir("taborder");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    // Added out of reading order: B (top right), A (top left), C (below).
    for (name, x, y) in [("B", 110, 20), ("A", 10, 20), ("C", 10, 60)] {
        ok(
            &mut a,
            "form.addField",
            json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": x, "y": y, "width": 80, "height": 20 }, "name": name }),
        );
    }
    let r = ok(&mut a, "form.setTabOrder", json!({ "doc": doc, "order": "row" }));
    assert_eq!(r["tabOrder"], json!(["A", "B", "C"]));
    let r = ok(&mut a, "form.setTabOrder", json!({ "doc": doc, "order": "column" }));
    assert_eq!(r["tabOrder"], json!(["A", "C", "B"]));
    let r = ok(&mut a, "form.setTabOrder", json!({ "doc": doc, "field": "B", "move": "earlier" }));
    assert_eq!(r["tabOrder"], json!(["A", "B", "C"]), "ordered manually");
    let r = ok(&mut a, "form.setTabOrder", json!({ "doc": doc, "order": "column" }));
    assert_eq!(r["tabOrder"], json!(["A", "C", "B"]));
    ok(
        &mut a,
        "form.setProps",
        json!({ "doc": doc, "field": "A", "appearance": { "border": { "rgb": "#E32222" }, "fill": null, "style": "underline", "font": "courier" } }),
    );
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "A": "typed" } }));
    assert!(page_text(&mut a, doc)[0].contains("typed"));
    assert!(matches!(
        a.call("form.setProps", &json!({ "doc": doc, "field": "A", "appearance": { "style": "wavy" } })),
        Err(ToolError::InvalidArgs(_))
    ));
}

/// `regressions/issue-field-date-month-as-minute`: in a form field's date format `m` is the month and `M` the minute.
/// Given `MM/dd/yyyy` the field took it, and filled with 18 December it showed and kept 00/18/2026.
#[test]
fn a_fields_date_format_takes_no_minute_for_the_month() {
    let dir = workdir("date-letters");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 1, "kind": "text", "name": "When", "frame": { "x": 20, "y": 20, "width": 160, "height": 22 } }),
    );
    let set = |kind: &str, pattern: &str| json!({ "doc": doc, "field": "When", "format": { "kind": kind, "pattern": pattern } });
    for (kind, given, right) in [
        ("date", "MM/dd/yyyy", "mm/dd/yyyy"),
        ("date", "d MMMM yyyy", "d mmmm yyyy"),
        ("date", "yyyy-MM-dd HH:mm", "yyyy-mm-dd HH:MM"),
        ("date", "M/d/yy h:mm tt", "m/d/yy h:MM tt"),
        // The time first, and only the minute in the month's letter.
        ("date", "HH:mm dd/MM/yyyy", "HH:MM dd/mm/yyyy"),
        ("date", "yyyy-mm-dd HH:mm:ss", "yyyy-mm-dd HH:MM:ss"),
        ("time", "HH:mm", "HH:MM"),
        ("time", "h:mm:ss tt", "h:MM:ss tt"),
    ] {
        match a.call("form.setProps", &set(kind, given)) {
            Err(ToolError::InvalidArgs(message)) => assert!(message.ends_with(&format!("write {right:?}")), "{message}"),
            other => panic!("{given}: {other:?}"),
        }
        ok(&mut a, "form.setProps", set(kind, right));
    }
    // An hour with a date around it, and no second month or minute to tell them apart by: as written.
    for pattern in ["HH mm/dd/yyyy", "dd HH:MM"] {
        ok(&mut a, "form.setProps", set("date", pattern));
    }
    ok(&mut a, "form.setProps", set("time", "HH:MM"));
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "When": "14:30" } }));
    assert_eq!(ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"][0]["display"], "14:30");
    ok(&mut a, "form.setProps", set("date", "mm/dd/yyyy"));
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "When": "2026-12-18" } }));
    let field = ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"][0].clone();
    assert_eq!((&field["value"], &field["display"]), (&json!("2026-12-18"), &json!("12/18/2026")), "{field}");
}

/// `regressions/issue-radio-group-and-name`: a radio button is called what its group is. Given a `name` of another kind
/// it took the one and dropped the other without a word.
#[test]
fn a_radio_button_is_named_by_its_group() {
    let dir = workdir("radio-names");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let mut x = 0;
    let mut button = |names: Value| {
        x += 20;
        let mut args =
            json!({ "doc": doc, "page": 1, "kind": "radio", "export": format!("E{x}"), "frame": { "x": x, "y": 40, "width": 14, "height": 14 } });
        args.as_object_mut().unwrap().extend(names.as_object().unwrap().clone());
        args
    };
    let both = json!({ "group": "Color", "name": "Red" });
    let refused = |a: &mut Automation, args: Value| match a.call("form.addField", &args) {
        Err(ToolError::InvalidArgs(message)) => message,
        other => panic!("{other:?}"),
    };
    // Neither a new group nor an existing one drops a name given.
    let message = refused(&mut a, button(both.clone()));
    assert!(message.contains("give `group` (\"Color\") without `name` (\"Red\")"), "{message}");
    assert_eq!(ok(&mut a, "form.listFields", json!({ "doc": doc }))["count"], 0);
    assert_eq!(ok(&mut a, "form.addField", button(json!({ "group": "Color" })))["field"], "Color");
    refused(&mut a, button(both));
    assert_eq!(ok(&mut a, "form.addField", button(json!({ "group": "Color" })))["field"], "Color");
    // The group's name given twice says one thing.
    assert_eq!(ok(&mut a, "form.addField", button(json!({ "group": "Color", "name": "Color" })))["field"], "Color");
    let fields = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    assert_eq!((&fields["count"], fields["fields"][0]["widgets"].as_array().unwrap().len()), (&json!(1), 3), "{fields}");
}

/// `regressions/issue-hand-radio-widgets`: form.listFields gave only a field's first widget, so
/// the editor could not put a radio group's other buttons on the page. Now every widget comes with
/// its page, frame, place in the tab order, whether it has an appearance and, for a radio button or
/// a check box, its export value and whether it is on.
#[test]
fn listing_fields_gives_every_widget() {
    let dir = workdir("widgets");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    for (export, x) in [("S", 20), ("M", 60), ("L", 100)] {
        ok(
            &mut a,
            "form.addField",
            json!({ "doc": doc, "page": 1, "kind": "radio", "group": "size", "export": export, "frame": { "x": x, "y": 40, "width": 14, "height": 14 } }),
        );
    }
    ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 2, "kind": "text", "frame": { "x": 20, "y": 80, "width": 160, "height": 22 }, "name": "city" }),
    );
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "size": "M" } }));
    let list = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let fields = list["fields"].as_array().unwrap();
    let size = fields.iter().find(|f| f["name"] == "size").unwrap();
    let widgets = size["widgets"].as_array().unwrap();
    assert_eq!(widgets.len(), 3, "{size}");
    for (w, (export, x)) in widgets.iter().zip([("S", 20.0), ("M", 60.0), ("L", 100.0)]) {
        assert_eq!(w["page"], 1);
        assert_eq!(w["export"], export);
        assert_eq!(w["on"], export == "M", "{w}");
        assert_eq!(w["appearance"], true);
        let rect: Vec<f64> = corners(&w["frame"]);
        assert_eq!(rect, [x, 40.0, x + 14.0, 54.0], "{w}");
    }
    let tabs: Vec<u64> = widgets.iter().map(|w| w["tab"].as_u64().unwrap()).collect();
    assert!(tabs.windows(2).all(|t| t[0] < t[1]), "left to right in the tab order: {tabs:?}");
    // The first widget still answers for the field, as before.
    assert_eq!(size["frame"], widgets[0]["frame"]);
    let city = fields.iter().find(|f| f["name"] == "city").unwrap();
    let w = &city["widgets"][0];
    assert_eq!(w["page"], 2);
    assert!(w["tab"].as_u64().unwrap() > tabs[2], "page 2 after page 1");
    assert!(w.get("export").is_none() && w.get("on").is_none(), "{w}");
    assert!(city["fontSize"].as_f64().is_some(), "{city}");
}

#[test]
fn comments_and_form_data_travel_as_xfdf_fdf_and_text() {
    let dir = workdir("xfdf");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let note = ok(&mut a, "comment.add", json!({ "doc": doc, "page": 2, "kind": "note", "at": [30, 30], "body": "Please review", "author": "Ada" }));
    ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": 20, "width": 160, "height": 22 }, "name": "City" }),
    );
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "City": "Paris" } }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "reviewed.pdf" }));
    ok(&mut a, "doc_export_data", json!({ "doc": doc, "path": "all.xfdf" }));
    ok(&mut a, "doc_export_data", json!({ "doc": doc, "path": "data.txt", "what": "fields" }));
    assert_eq!(std::fs::read_to_string(dir.join("data.txt")).unwrap(), "City\nParis\n");
    assert!(matches!(a.call("doc_export_data", &json!({ "doc": doc, "path": "c.csv", "what": "comments" })), Err(ToolError::InvalidArgs(_))));
    // A copy without the comment and with the field empty takes both back.
    ok(&mut a, "comment.delete", json!({ "doc": doc, "id": note["comment"]["id"] }));
    ok(&mut a, "form.reset", json!({ "doc": doc }));
    let r = ok(&mut a, "doc_import_data", json!({ "doc": doc, "path": "all.xfdf" }));
    assert_eq!(r["filledFields"], 1);
    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!(list["threads"][0]["comments"][0]["body"], "Please review", "{list}");
    assert_eq!(r["undo"], "Import all.xfdf");
}

#[test]
fn natural_image_stamps_through_tools_on_rotated_pages() {
    for degrees in [0, 90, 180, 270] {
        let dir = workdir(&format!("natural-stamps-{degrees}"));
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 80, 40);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            let pixels: Vec<u8> = (0..40)
                .flat_map(|y| {
                    (0..80).flat_map(move |x| {
                        [[240, 20, 20], [20, 180, 20], [20, 20, 240], [230, 180, 20]][usize::from(y >= 20) * 2 + usize::from(x >= 40)]
                    })
                })
                .collect();
            encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
        }
        std::fs::write(dir.join("quadrants.png"), bytes).unwrap();
        let mut a = auto(&dir);
        let doc = ok(&mut a, "doc_open", json!({"path":"a.pdf"}))["doc"].as_u64().unwrap();
        ok(&mut a, "page.rotate", json!({"doc":doc,"pages":[1],"degrees":degrees}));
        ok(&mut a, "stamp_custom", json!({"doc":doc,"page":1,"path":"quadrants.png","at":[100,100]}));
        let rendered = a.call("page.render", &json!({"doc":doc,"page":1,"dpi":72})).unwrap();
        let Content::Png { data, .. } = &rendered[0] else { panic!("expected PNG") };
        let mut reader = png::Decoder::new(std::io::Cursor::new(data)).read_info().unwrap();
        let mut pixels = vec![0; reader.output_buffer_size().unwrap()];
        let info = reader.next_frame(&mut pixels).unwrap();
        assert_eq!(info.color_type, png::ColorType::Rgba);
        for ((x, y), colour) in [(80, 90), (120, 90), (80, 110), (120, 110)].into_iter().zip([
            [240, 20, 20, 255],
            [20, 180, 20, 255],
            [20, 20, 240, 255],
            [230, 180, 20, 255],
        ]) {
            let offset = ((y * info.width + x) * 4) as usize;
            assert_eq!(&pixels[offset..offset + 4], &colour, "page rotation {degrees}");
        }
    }
}

#[test]
fn stamps_through_tools() {
    let dir = workdir("stamps");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "stamp", "stamp": "approved", "at": [100, 100] }));
    ok(
        &mut a,
        "comment.add",
        json!({ "doc": doc, "page": 1, "kind": "stamp", "stamp": "reviewed", "dynamic": true, "at": [100, 200], "author": "Ada" }),
    );
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "stamp", "stamp": "signHere", "at": [100, 250] }));
    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 3, "{list}");
    let text = page_text(&mut a, doc)[0].clone();
    assert!(text.contains("APPROVED") && text.contains("REVIEWED") && text.contains("By Ada at") && text.contains("SIGN HERE"), "{text}");
    assert!(matches!(
        a.call("comment.add", &json!({ "doc": doc, "page": 1, "kind": "stamp", "stamp": "nonsense", "at": [1, 1] })),
        Err(ToolError::InvalidArgs(_))
    ));
    // A custom stamp from another PDF's page.
    ok(&mut a, "stamp_custom", json!({ "doc": doc, "page": 2, "path": "b.pdf", "filePage": 2, "at": [100, 150], "name": "Logo" }));
    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 4, "{list}");
    // Its "Page 2" is drawn over the page's own.
    assert_eq!(page_text(&mut a, doc)[1].matches('2').count(), 2);
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Add stamp");
    assert!(matches!(a.call("stamp_custom", &json!({ "doc": doc, "page": 1, "path": "nope.png", "at": [1, 1] })), Err(ToolError::Failed(_))));
}

/// XFDF and FDF name a stamp. One made of a picture or a page has no name that says how it looks: taken over
/// from such a file, it was there and showed nothing.
#[test]
fn stamps_of_ones_own_travel_with_their_pictures() {
    let dir = workdir("stamps-in-data");
    let mut picture = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut picture, 80, 40);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // Half of it is seen through.
        let pixels: Vec<u8> = (0..40).flat_map(|y| (0..80).flat_map(move |x| [240, 20 + y * 5, 20, if x < 40 { 255 } else { 128 }])).collect();
        encoder.write_header().unwrap().write_image_data(&pixels).unwrap();
    }
    std::fs::write(dir.join("picture.png"), picture).unwrap();
    let card = "0.1 0.4 0.9 rg 0 0 100 60 re f 1 g BT /F1 24 Tf 10 20 Td (Card) Tj ET";
    let card = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 60] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{card}\nendstream", card.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    std::fs::write(dir.join("card.pdf"), pdf(&card.map(String::into_bytes))).unwrap();
    let mut a = auto(&dir);
    let seen = |a: &mut Automation, doc: u64| -> Vec<Vec<u8>> {
        let page = |a: &mut Automation, page: usize| match a.call("page.render", &json!({ "doc": doc, "page": page, "dpi": 72 })).unwrap().remove(0) {
            Content::Png { data, .. } => data,
            other => panic!("expected PNG: {other:?}"),
        };
        (1..=3).map(|at| page(a, at)).collect()
    };
    for degrees in [0, 90] {
        let open = |a: &mut Automation| {
            let doc = ok(a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
            ok(a, "page.rotate", json!({ "doc": doc, "degrees": degrees }));
            doc
        };
        let doc = open(&mut a);
        let bare = seen(&mut a, doc);
        // A picture, a page, and a picture that is a signature.
        for (page, path, name) in [(1, "picture.png", "Logo"), (2, "card.pdf", "Card"), (3, "picture.png", "Signature")] {
            ok(&mut a, "stamp_custom", json!({ "doc": doc, "page": page, "path": path, "name": name, "at": [100, 100] }));
        }
        let stamped = seen(&mut a, doc);
        assert!(bare.iter().zip(&stamped).all(|(bare, stamped)| bare != stamped));
        for file in ["stamps.xfdf", "stamps.fdf"] {
            ok(&mut a, "doc_export_data", json!({ "doc": doc, "path": file, "what": "comments" }));
            let to = open(&mut a);
            ok(&mut a, "doc_import_data", json!({ "doc": to, "path": file }));
            assert!(seen(&mut a, to) == stamped, "{file}, turned by {degrees}");
            // Taken over once more, the same stamps are in their places.
            ok(&mut a, "doc_import_data", json!({ "doc": to, "path": file }));
            assert!(seen(&mut a, to) == stamped, "{file} again, turned by {degrees}");
        }
    }
}

#[test]
fn bookmark_split_with_equal_titles_keeps_every_part() {
    let dir = workdir("organize_dup_titles");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "bookmark.add", json!({ "doc": doc, "title": "Same", "page": 1 }));
    ok(&mut a, "bookmark.add", json!({ "doc": doc, "title": "Same", "page": 2 }));
    ok(&mut a, "bookmark.add", json!({ "doc": doc, "title": "same", "page": 3 }));
    let s = ok(&mut a, "doc_split", json!({ "doc": doc, "bookmarks": true, "folder": "parts" }));
    let files: Vec<String> = s["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| std::path::Path::new(f["path"].as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files, ["a-Same.pdf", "a-Same-2.pdf", "a-same-3.pdf"]);
    for f in &files {
        assert!(dir.join("parts").join(f).exists(), "{f} missing");
    }
}

#[test]
fn only_local_bookmarks_split_the_document() {
    let dir = workdir("local-bookmarks");
    let bytes = pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R /Outlines 6 0 R /Names << /Dests << /Names [(end) [5 0 R /Fit]] >> >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 200 300] /Resources << >> >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R >>".to_vec(),
        b"<< /Type /Outlines /First 7 0 R /Last 10 0 R /Count 4 >>".to_vec(),
        b"<< /Parent 6 0 R /Title (Start) /A << /S 11 0 R /D [3 0 R /Fit] >> /Next 8 0 R >>".to_vec(),
        b"<< /Parent 6 0 R /Title (Appendix) /A << /S /GoToR /F (other.pdf) /D [1 /Fit] >> /Prev 7 0 R /Next 9 0 R >>".to_vec(),
        b"<< /Parent 6 0 R /Title (Other end) /A << /S /GoToR /F (other.pdf) /D (end) >> /Prev 8 0 R /Next 10 0 R >>".to_vec(),
        b"<< /Parent 6 0 R /Title (End) /Dest (end) /Prev 9 0 R >>".to_vec(),
        b"/GoTo".to_vec(),
    ]);
    std::fs::write(dir.join("book.pdf"), bytes).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "book.pdf" }))["doc"].as_u64().unwrap();
    let listing = ok(&mut a, "bookmark.list", json!({ "doc": doc }));
    let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
    let parts = ok(&mut a, "doc_split", json!({ "doc": doc, "bookmarks": true, "folder": "parts" }));
    for rows in [&listing["bookmarks"], &info["outline"]] {
        let targets: Vec<_> = rows.as_array().unwrap().iter().map(|r| (r["title"].as_str().unwrap(), r["page"].as_u64())).collect();
        assert_eq!(targets, [("Start", Some(1)), ("Appendix", None), ("Other end", None), ("End", Some(3))]);
    }
    let files = parts["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    assert!(files[0]["path"].as_str().unwrap().ends_with("book-Start.pdf"));
    assert_eq!(files[0]["first_page"], 1);
    assert_eq!(files[0]["last_page"], 2);
    assert!(files[1]["path"].as_str().unwrap().ends_with("book-End.pdf"));
    assert_eq!(files[1]["first_page"], 3);
    assert_eq!(files[1]["last_page"], 3);
}

#[test]
fn organizing_with_filters_bookmark_splits_and_extract_options() {
    let dir = workdir("organize2");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    // Rotate the even page numbers only (a.pdf has 3 pages: page 2 is the only even one).
    let r = ok(&mut a, "page.rotate", json!({ "doc": doc, "degrees": 90, "subset": "even" }));
    assert_eq!(r["rotated"], 1);
    let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
    assert_eq!(info["pages"][1]["rotation"], 90);
    assert_eq!(info["pages"][0]["rotation"], 0);
    // Split at top-level bookmarks: parts named after them.
    ok(&mut a, "bookmark.add", json!({ "doc": doc, "title": "Start", "page": 1 }));
    ok(&mut a, "bookmark.add", json!({ "doc": doc, "title": "End/Part", "page": 3 }));
    let s = ok(&mut a, "doc_split", json!({ "doc": doc, "bookmarks": true, "folder": "parts" }));
    let files: Vec<String> = s["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| std::path::Path::new(f["path"].as_str().unwrap()).file_name().unwrap().to_string_lossy().into_owned())
        .collect();
    assert_eq!(files, ["a-Start.pdf", "a-End_Part.pdf"]);
    let s = ok(&mut a, "doc_split", json!({ "doc": doc, "maxSize": 104, "folder": "sized" }));
    assert_eq!(s["files"].as_array().unwrap().len(), 3, "tiny limit: a page per file");
    // Extract as separate files and delete them from the original.
    let e = ok(&mut a, "page_extract", json!({ "doc": doc, "pages": [1, 2], "separate": true, "folder": "pages", "delete": true }));
    assert_eq!(e["files"].as_array().unwrap().len(), 2);
    assert_eq!(e["original"]["pages"], 1);
    assert!(matches!(a.call("page_extract", &json!({ "doc": doc, "pages": [1], "separate": true })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn links_through_tools() {
    let dir = workdir("links");
    std::fs::write(dir.join("notes.txt"), "Docs at https://example.org/docs and www.rust-lang.org").unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "text", "path": "notes.txt" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "link.addFromUrls", json!({ "doc": doc }));
    assert_eq!(r["created"], json!(["https://example.org/docs", "http://www.rust-lang.org"]));
    ok(
        &mut a,
        "link.add",
        json!({ "doc": doc, "page": 1, "frame": { "x": 72, "y": 300, "width": 128, "height": 20 }, "toPage": 1, "border": true, "color": { "rgb": "#E32222" } }),
    );
    let list = ok(&mut a, "link.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 3);
    let added = list["links"].as_array().unwrap().iter().find(|l| l["toPage"] == 1).unwrap().clone();
    assert_eq!(added["frame"], json!({ "x": 72.0, "y": 300.0, "width": 128.0, "height": 20.0 }));
    ok(&mut a, "link.edit", json!({ "doc": doc, "page": 1, "index": added["index"], "url": "https://kition-pdf.dev" }));
    let list = ok(&mut a, "link.list", json!({ "doc": doc }));
    assert!(list["links"].as_array().unwrap().iter().any(|l| l["url"] == "https://kition-pdf.dev"));
    ok(&mut a, "link.delete", json!({ "doc": doc, "page": 1, "index": added["index"] }));
    let r = ok(&mut a, "link.removeAll", json!({ "doc": doc }));
    assert_eq!(r["removed"], 2);
    assert_eq!(ok(&mut a, "link.list", json!({ "doc": doc }))["count"], 0);
    assert!(matches!(
        a.call("link.add", &json!({ "doc": doc, "page": 1, "frame": { "x": 0, "y": 0, "width": 50, "height": 20 } })),
        Err(ToolError::InvalidArgs(_))
    ));
}

/// file.properties reports annotation and link rectangles in the tools' displayed-page convention,
/// the same values comment.list and link.list give, so they can be fed back to link.edit.
#[test]
fn doc_info_rects_are_displayed_page_coordinates() {
    let dir = workdir("info-rects");
    let mut a = auto(&dir);
    // Page 2 is rotated so an unrotated-only y flip cannot pass.
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 612, "height": 792, "pages": 2 }))["doc"].as_u64().unwrap();
    ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [2], "degrees": 90 }));
    for page in 1..=2 {
        ok(&mut a, "comment.add", json!({ "doc": doc, "page": page, "kind": "note", "at": [72, 72], "author": "Example", "body": "Fixture note" }));
        ok(
            &mut a,
            "link.add",
            json!({ "doc": doc, "page": page, "frame": { "x": 72, "y": 100, "width": 128, "height": 20 }, "url": "https://example.com" }),
        );
    }
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "fixture.pdf" }));
    let re = ok(&mut a, "doc_open", json!({ "path": "fixture.pdf" }))["doc"].as_u64().unwrap();
    let info = ok(&mut a, "file.properties", json!({ "doc": re }));
    let comments = ok(&mut a, "comment.list", json!({ "doc": re }));
    let links = ok(&mut a, "link.list", json!({ "doc": re }));
    let close = |a: &Value, b: &Value| {
        let (a, b) = (corners(a), corners(b));
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 0.01)
    };
    for page in 1..=2 {
        let page = json!(page);
        let find = |items: &Value| items.as_array().unwrap().iter().find(|x| x["page"] == page).unwrap()["frame"].clone();
        let (info_note, note) = (find(&info["annotations"]), find(&comments["threads"]));
        assert!(close(&info_note, &note), "page {page}: file.properties note {info_note} vs comment.list {note}");
        if page == 1 {
            assert!(close(&note, &json!({ "x": 72.0, "y": 72.0, "width": 20.0, "height": 20.0 })), "note {note}");
        }
        let (info_link, link) = (find(&info["links"]), find(&links["links"]));
        assert!(close(&info_link, &link), "page {page}: file.properties link {info_link} vs link.list {link}");
        assert!(close(&link, &json!({ "x": 72.0, "y": 100.0, "width": 128.0, "height": 20.0 })), "page {page}: link {link}");
    }
    // Reusing the file.properties rectangle in a geometry-taking edit leaves the link where it is.
    let rotated = links["links"].as_array().unwrap().iter().find(|l| l["page"] == 2).unwrap().clone();
    let from_info = info["links"].as_array().unwrap().iter().find(|l| l["page"] == 2).unwrap()["frame"].clone();
    ok(&mut a, "link.edit", json!({ "doc": re, "page": 2, "index": rotated["index"], "frame": from_info }));
    let after = ok(&mut a, "link.list", json!({ "doc": re }));
    let moved = after["links"].as_array().unwrap().iter().find(|l| l["page"] == 2).unwrap()["frame"].clone();
    assert!(close(&moved, &rotated["frame"]), "link moved: {moved} vs {}", rotated["frame"]);
}

/// `comment.add` places a note's or an attachment's icon with its displayed top-left corner at
/// `at`, on rotated pages too. The engine anchors the icon at the user-space top-left of its
/// `/Rect`, which after `/Rotate` is another corner of the square as displayed; converting the
/// point alone put the icon one icon-width off.
#[test]
fn note_icons_anchor_at_the_requested_corner_on_rotated_pages() {
    let dir = workdir("note-anchor");
    std::fs::write(dir.join("note.txt"), b"attached").unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 612, "height": 792, "pages": 4 }))["doc"].as_u64().unwrap();
    for (page, degrees) in [(2, 90), (3, 180), (4, 270)] {
        ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [page], "degrees": degrees }));
    }
    for page in 1..=4 {
        ok(&mut a, "comment.add", json!({ "doc": doc, "page": page, "kind": "note", "at": [72, 72], "body": "Fixture note" }));
        ok(&mut a, "comment.add", json!({ "doc": doc, "page": page, "kind": "attachment", "at": [200, 300], "path": "note.txt" }));
    }
    let comments = ok(&mut a, "comment.list", json!({ "doc": doc }));
    let comments = comments["threads"].as_array().unwrap();
    assert_eq!(comments.len(), 8);
    for c in comments {
        let want = if c["kind"] == "note" { [72.0, 72.0, 92.0, 92.0] } else { [200.0, 300.0, 220.0, 320.0] };
        let rect: Vec<f64> = corners(&c["frame"]);
        assert!(rect.iter().zip(want).all(|(x, y)| (x - y).abs() < 0.01), "page {} {}: rect {rect:?}, want {want:?}", c["page"], c["kind"]);
    }
}

/// An image signature is drawn upright as displayed, and anchored at the displayed point asked
/// for, on every `/Rotate`: its picture is placed in user space, which the page turns, so the
/// appearance is counter-rotated and its box is found in user space.
#[test]
fn image_signatures_stay_upright_on_rotated_pages() {
    let dir = workdir("image-upright");
    // 80 x 40 px, one colour per quadrant: red and green above, blue and yellow below.
    let quadrants = image::RgbaImage::from_fn(80, 40, |x, y| match (x < 40, y < 20) {
        (true, true) => image::Rgba([255, 0, 0, 255]),
        (false, true) => image::Rgba([0, 255, 0, 255]),
        (true, false) => image::Rgba([0, 0, 255, 255]),
        (false, false) => image::Rgba([255, 255, 0, 255]),
    });
    quadrants.save(dir.join("quadrants.png")).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 200, "height": 300, "pages": 4 }))["doc"].as_u64().unwrap();
    for (page, degrees) in [(2, 90), (3, 180), (4, 270)] {
        ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [page], "degrees": degrees }));
    }
    for page in 1..=4 {
        // 64 x 32 pt from x = 60 as displayed, centred on y = 140.
        ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": page, "kind": "signature", "at": [60, 140], "path": "quadrants.png" }));
    }
    let (white, red, green, blue, yellow) = ([255, 255, 255], [255, 0, 0], [0, 255, 0], [0, 0, 255], [255, 255, 0]);
    let check = |a: &mut Automation, doc: u64| {
        for page in 1..=4 {
            let output = a.call("page.render", &json!({ "doc": doc, "page": page, "dpi": 72 })).unwrap();
            let Content::Png { data, .. } = &output[0] else { panic!() };
            let pixels = image::load_from_memory(data).unwrap().to_rgba8();
            for (x, y, want, what) in [
                (76, 132, red, "signature top-left"),
                (108, 132, green, "signature top-right"),
                (76, 148, blue, "signature bottom-left"),
                (108, 148, yellow, "signature bottom-right"),
                (56, 140, white, "left of the signature"),
                (128, 140, white, "right of the signature"),
                (92, 120, white, "above the signature"),
                (92, 160, white, "below the signature"),
            ] {
                let got = pixels.get_pixel(x, y).0;
                assert!(got[..3].iter().zip(want).all(|(g, w)| g.abs_diff(w) < 12), "page {page}, {what} at ({x}, {y}): {got:?}, want {want:?}");
            }
        }
    };
    check(&mut a, doc);
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "placed.pdf" }));
    let reopened = ok(&mut a, "doc_open", json!({ "path": "placed.pdf" }))["doc"].as_u64().unwrap();
    check(&mut a, reopened);
}

/// A typed signature and initials read across, as displayed, on every `/Rotate`,
/// anchored at the displayed point, and look the same as on an unturned page.
#[test]
fn typed_signatures_stay_upright_on_rotated_pages() {
    let dir = workdir("typed-upright");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 200, "height": 300, "pages": 4 }))["doc"].as_u64().unwrap();
    for (page, degrees) in [(2, 90), (3, 180), (4, 270)] {
        ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [page], "degrees": degrees }));
    }
    for page in 1..=4 {
        ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": page, "kind": "signature", "at": [30, 60], "text": "Ada Lovelace" }));
        ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": page, "kind": "initials", "at": [30, 140], "text": "AL" }));
    }
    let check = |a: &mut Automation, doc: u64| {
        let mut upright = Vec::new();
        for page in 1..=4 {
            let output = a.call("page.render", &json!({ "doc": doc, "page": page, "dpi": 72 })).unwrap();
            let Content::Png { data, .. } = &output[0] else { panic!() };
            let pixels = image::load_from_memory(data).unwrap().to_rgba8();
            assert_eq!(pixels.dimensions(), if page % 2 == 1 { (200, 300) } else { (300, 200) }, "page {page}");
            let dark: Vec<bool> = pixels.pixels().map(|p| p.0[..3].iter().all(|v| *v < 128)).collect();
            for y in [60, 140] {
                let mut b = [u32::MAX, u32::MAX, 0, 0];
                for (x, py, p) in pixels.enumerate_pixels() {
                    if py.abs_diff(y) < 40 && p.0[..3].iter().all(|v| *v < 128) {
                        b = [b[0].min(x), b[1].min(py), b[2].max(x), b[3].max(py)];
                    }
                }
                assert!(b[0] <= b[2], "page {page}: no ink near y = {y}");
                assert!(b[2] - b[0] > b[3] - b[1], "page {page}: the name reads across: {b:?}");
                assert!(b[0].abs_diff(30) <= 2 && b[1] < y && b[3] > y, "page {page}: anchored at (30, {y}): {b:?}");
            }
            if page == 1 {
                upright = dark;
                continue;
            }
            // Same pixels as the unturned page where both pages are (pages 2 and 4 are wider).
            let width = pixels.width();
            let (mut differ, mut ink) = (0, 0);
            for y in 0..200 {
                for x in 0..200 {
                    let (want, got) = (upright[(y * 200 + x) as usize], dark[(y * width + x) as usize]);
                    ink += usize::from(want);
                    differ += usize::from(want != got);
                }
            }
            assert!(differ * 10 < ink, "page {page}: {differ} of {ink} ink pixels differ from the unturned page");
        }
    };
    check(&mut a, doc);
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "placed.pdf" }));
    let reopened = ok(&mut a, "doc_open", json!({ "path": "placed.pdf" }))["doc"].as_u64().unwrap();
    check(&mut a, reopened);
}

/// What is written on a page (Fill & Sign text, date and marks, a text box, a stamp and a callout)
/// reads across, as displayed, on every `/Rotate`: it looks the same, at the same displayed place,
/// as on an unturned page, also after its text is changed and after the file is saved.
#[test]
fn what_is_written_stays_upright_on_rotated_pages() {
    let dir = workdir("written-upright");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 200, "height": 300, "pages": 4 }))["doc"].as_u64().unwrap();
    for (page, degrees) in [(2, 90), (3, 180), (4, 270)] {
        ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [page], "degrees": degrees }));
    }
    let mut boxes = Vec::new();
    for page in 1..=4 {
        ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": page, "kind": "text", "at": [10, 10], "text": "Filled in" }));
        ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": page, "kind": "date", "at": [100, 10] }));
        for (kind, x) in [("check", 20), ("cross", 60), ("dot", 100), ("line", 150)] {
            ok(&mut a, "fillSign.add", json!({ "doc": doc, "page": page, "kind": kind, "at": [x, 45] }));
        }
        ok(&mut a, "comment.add", json!({ "doc": doc, "page": page, "kind": "stamp", "stamp": "approved", "at": [100, 80] }));
        let frame = json!({ "x": 10, "y": 110, "width": 90, "height": 20 });
        let made = ok(
            &mut a,
            "comment.add",
            json!({ "doc": doc, "page": page, "kind": "textbox", "frame": frame, "body": "Boxed", "fontSize": 10, "author": "Ada" }),
        );
        boxes.push(made["comment"]["id"].as_str().unwrap().to_string());
        let frame = json!({ "x": 120, "y": 110, "width": 70, "height": 20 });
        let to = [130, 160];
        ok(
            &mut a,
            "comment.add",
            json!({ "doc": doc, "page": page, "kind": "callout", "frame": frame, "to": to, "body": "Pointed", "fontSize": 10 }),
        );
    }
    let check = |a: &mut Automation, doc: u64, boxed: [u32; 4]| {
        let mut upright = Vec::new();
        for page in 1..=4 {
            let output = a.call("page.render", &json!({ "doc": doc, "page": page, "dpi": 144 })).unwrap();
            let Content::Png { data, .. } = &output[0] else { panic!() };
            let pixels = image::load_from_memory(data).unwrap().to_rgba8();
            let drawn = |x: u32, y: u32| pixels.get_pixel(x, y).0[..3].iter().any(|v| *v < 160);
            for (nth, (what, [x0, y0, x1, y1])) in [
                ("the text", [8, 8, 90, 30]),
                ("the date", [98, 8, 198, 30]),
                ("the check mark", [10, 35, 30, 55]),
                ("the cross", [50, 35, 70, 55]),
                ("the dot", [90, 35, 110, 55]),
                ("the line", [125, 35, 175, 55]),
                ("the stamp", [20, 60, 180, 100]),
                ("the text box", boxed),
                ("the callout", [115, 105, 195, 165]),
            ]
            .into_iter()
            .enumerate()
            {
                let area: Vec<bool> = (y0 * 2..y1 * 2).flat_map(|y| (x0 * 2..x1 * 2).map(move |x| (x, y))).map(|(x, y)| drawn(x, y)).collect();
                let ink = area.iter().filter(|on| **on).count();
                assert!(ink > 0, "page {page}: {what} is not drawn");
                if page == 1 {
                    upright.push(area);
                    continue;
                }
                let differ = area.iter().zip(&upright[nth]).filter(|(got, want)| got != want).count();
                assert!(differ * 8 < ink, "page {page}: {what} is not as on the unturned page: {differ} of {ink} pixels differ");
            }
        }
    };
    check(&mut a, doc, [8, 108, 105, 135]);
    // New text wraps in the width the box is displayed with, and the box grows downwards.
    for id in &boxes {
        ok(&mut a, "comment.edit", json!({ "doc": doc, "id": id, "body": "A longer text that takes a few lines", "author": "Ada" }));
    }
    check(&mut a, doc, [8, 108, 105, 180]);
    let frames: Vec<Vec<f64>> = ok(&mut a, "comment.list", json!({ "doc": doc }))["threads"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|thread| boxes.iter().any(|id| thread["id"] == *id))
        .map(|thread| corners(&thread["frame"]))
        .collect();
    assert_eq!(frames.len(), 4);
    for frame in &frames {
        assert!(frame.iter().zip(&frames[0]).all(|(x, y)| (x - y).abs() < 0.02), "{frames:?}");
        assert!(
            (frame[0] - 10.0).abs() < 0.02 && (frame[1] - 110.0).abs() < 0.02 && (frame[2] - 100.0).abs() < 0.02 && frame[3] > 135.0,
            "{frame:?}"
        );
    }
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "written.pdf" }));
    let reopened = ok(&mut a, "doc_open", json!({ "path": "written.pdf" }))["doc"].as_u64().unwrap();
    check(&mut a, reopened, [8, 108, 105, 180]);
}

/// A duplicated page is a page of its own: what is added to one of the two changes there alone, and undo
/// brings it back.
#[test]
fn added_content_changes_on_one_of_two_duplicated_pages() {
    let dir = workdir("duplicated");
    std::fs::write(dir.join("logo.png"), two_dots()).unwrap();
    let picture = |a: &mut Automation, doc: u64, page: u64| {
        let output = a.call("page.render", &json!({ "doc": doc, "page": page, "dpi": 72 })).unwrap();
        let Content::Png { data, .. } = &output[0] else { panic!() };
        data.clone()
    };
    for page in [1, 2] {
        let mut a = auto(&dir);
        let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
        ok(&mut a, "page.addText", json!({ "doc": doc, "page": 1, "text": "first", "at": [20, 200], "width": 150 }));
        ok(&mut a, "page_add_image", json!({ "doc": doc, "page": 1, "path": "logo.png", "frame": { "x": 20, "y": 20, "width": 80, "height": 40 } }));
        ok(&mut a, "page.duplicate", json!({ "doc": doc, "pages": [1] }));
        // The pages as they are, also after the file was saved and opened.
        let path = format!("copies-{page}.pdf");
        ok(&mut a, "doc_save", json!({ "doc": doc, "path": path }));
        let saved = ok(&mut a, "doc_open", json!({ "path": path }))["doc"].as_u64().unwrap();
        for doc in [doc, saved] {
            let before = page_text(&mut a, doc);
            assert!(before[0].contains("first") && before[0] == before[1] && before.len() == 4, "{before:?}");
            let looks: Vec<_> = (1..=4).map(|page| picture(&mut a, doc, page)).collect();
            ok(&mut a, "content.set", json!({ "doc": doc, "page": page, "index": 1, "text": "changed" }));
            let mut after = before.clone();
            after[page - 1] = after[page - 1].replace("first", "changed");
            assert_eq!(page_text(&mut a, doc), after);
            ok(&mut a, "edit_undo", json!({ "doc": doc }));
            assert_eq!(page_text(&mut a, doc), before);
            ok(&mut a, "content.set", json!({ "doc": doc, "page": page, "index": 2, "rotation": 90 }));
            for (at, look) in (1..=4).zip(&looks) {
                assert_eq!(picture(&mut a, doc, at) == *look, at as usize != page, "a picture turned on page {page}: page {at}");
            }
            ok(&mut a, "edit_undo", json!({ "doc": doc }));
            assert!((1..=4).zip(&looks).all(|(at, look)| picture(&mut a, doc, at) == *look));
            ok(&mut a, "content.set", json!({ "doc": doc, "page": page, "index": 1, "text": "changed" }));
            let path = format!("changed-{page}-{doc}.pdf");
            ok(&mut a, "doc_save", json!({ "doc": doc, "path": path }));
            let reopened = ok(&mut a, "doc_open", json!({ "path": path }))["doc"].as_u64().unwrap();
            assert_eq!(page_text(&mut a, reopened), after);
        }
    }
}

/// Text and a picture added to a page stay where they are seen when the page is turned afterwards
/// (regression `issue-added-content-on-a-page-turned-later`): `content.list` reads their place on the
/// page as it is shown, and `content.set` changes the words or the look and leaves the place.
#[test]
fn added_content_stays_in_place_on_a_page_turned_later() {
    let dir = workdir("turned-later");
    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, 40, 20);
        enc.set_color(png::ColorType::Rgb);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[60u8; 2400]).unwrap();
    }
    std::fs::write(dir.join("logo.png"), png).unwrap();
    // The boxes of what is drawn, in points from the top-left of the page as it is shown: `what`
    // tells the picture's gray from the text's black.
    let drawn = |a: &mut Automation, doc: u64, picture: bool| {
        let output = a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 72 })).unwrap();
        let Content::Png { data, .. } = &output[0] else { panic!() };
        let pixels = image::load_from_memory(data).unwrap().to_rgba8();
        let mut found = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
        for (x, y, pixel) in pixels.enumerate_pixels() {
            let gray = pixel.0[..3].iter().all(|v| *v == 60);
            if if picture { gray } else { pixel.0[0] < 40 } {
                let (x, y) = (f64::from(x), f64::from(y));
                found = [found[0].min(x), found[1].min(y), found[2].max(x + 1.0), found[3].max(y + 1.0)];
            }
        }
        assert!(found[0] < found[2] && found[1] < found[3], "nothing is drawn (the picture: {picture})");
        (found, [f64::from(pixels.width()), f64::from(pixels.height())])
    };
    let within = |inner: [f64; 4], outer: &[f64]| {
        inner[0] >= outer[0] - 1.0 && inner[1] >= outer[1] - 1.0 && inner[2] <= outer[2] + 1.0 && inner[3] <= outer[3] + 1.0
    };
    for turns in [&[90][..], &[180], &[270], &[90, 90, 270, 180]] {
        let mut a = auto(&dir);
        let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 612, "height": 792 }))["doc"].as_u64().unwrap();
        ok(&mut a, "page.addText", json!({ "doc": doc, "page": 1, "text": "ABC TEST 123", "at": [72, 70], "width": 480 }));
        ok(
            &mut a,
            "page_add_image",
            json!({ "doc": doc, "page": 1, "path": "logo.png", "frame": { "x": 100, "y": 300, "width": 80, "height": 40 } }),
        );
        for degrees in turns {
            ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [1], "degrees": degrees }));
        }
        let items = |a: &mut Automation, doc: u64| ok(a, "content.list", json!({ "doc": doc }))["items"].as_array().unwrap().clone();
        let listed = items(&mut a, doc);
        let (text, page) = drawn(&mut a, doc, false);
        let (picture, _) = drawn(&mut a, doc, true);
        assert!(within(text, &corners(&listed[0]["frame"])), "{turns:?}: drawn at {text:?}, read as {}", listed[0]);
        assert!(
            corners(&listed[1]["frame"]).iter().zip(picture).all(|(read, drawn)| (read - drawn).abs() < 1.0),
            "{turns:?}: {picture:?}, {}",
            listed[1]
        );
        // Saved and opened again, the words and the look change and the place stays.
        ok(&mut a, "doc_save", json!({ "doc": doc, "path": "turned.pdf" }));
        let doc = ok(&mut a, "doc_open", json!({ "path": "turned.pdf" }))["doc"].as_u64().unwrap();
        for change in [json!({ "text": "EDITED ABC" }), json!({ "fontFamily": "times", "bold": true }), json!({ "color": { "rgb": "#100000" } })] {
            let mut args = json!({ "doc": doc, "page": 1, "index": 1 });
            args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
            ok(&mut a, "content.set", args);
            let (now, _) = drawn(&mut a, doc, false);
            assert!(within(now, &[0.0, 0.0, page[0], page[1]]) && within(now, &corners(&listed[0]["frame"])), "{turns:?} {change}: {now:?}");
            assert_eq!(items(&mut a, doc)[0]["frame"], listed[0]["frame"], "{turns:?} {change}");
        }
        // What was read goes back unchanged, the picture's too.
        for item in &listed {
            let mut args = json!({ "doc": doc, "page": 1, "index": item["index"], "frame": item["frame"] });
            if item["kind"] == "image" {
                args["rotation"] = item["rotation"].clone();
            }
            ok(&mut a, "content.set", args);
        }
        assert_eq!(items(&mut a, doc)[1], listed[1], "{turns:?}");
        assert_eq!(drawn(&mut a, doc, true).0, picture, "{turns:?}");
    }
}

/// The file `from` with a stream of `content` (or one that the file does not have) drawn before the rest of
/// its first page, as another program may leave it.
fn draw_first(dir: &std::path::Path, from: &str, content: Option<&str>, to: &str) {
    use kition_pdf_cos::{Dict, Document, ObjRef, Object, Stream};
    let mut file = Document::open(std::sync::Arc::new(std::fs::read(dir.join(from)).unwrap())).unwrap();
    let page = kition_pdf_model::pages(&file)[0].clone();
    let mut contents = file.resolve(page.dict.get(b"Contents").unwrap()).as_array().unwrap().clone();
    let first = content.map(|bytes| file.add(Object::Stream(Stream::flate(Dict::new(), bytes.as_bytes()))));
    contents.insert(0, Object::Ref(first.unwrap_or(ObjRef::new(9_999, 0))));
    file.update_dict(page.obj, |d| d.set(b"Contents".to_vec(), Object::Array(contents))).unwrap();
    std::fs::write(dir.join(to), kition_pdf_cos::write_full(&file, &Default::default()).unwrap()).unwrap();
}

/// The box around an item that is drawn aslant says where the item is: given back it changes nothing, and
/// a box of that size moves the item. Another size, and any change of an item that is drawn with no area,
/// is refused and leaves the item as it is.
#[test]
fn a_frame_of_an_added_item_moves_it_or_is_refused() {
    let dir = workdir("frames-aslant");
    std::fs::write(dir.join("logo.png"), two_dots()).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 300, "height": 300 }))["doc"].as_u64().unwrap();
    ok(&mut a, "page_add_image", json!({ "doc": doc, "page": 1, "path": "logo.png", "frame": { "x": 20, "y": 200, "width": 100, "height": 40 } }));
    ok(&mut a, "page.addText", json!({ "doc": doc, "page": 1, "text": "Added", "at": [20, 250], "width": 100 }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "straight.pdf" }));
    let frame = |v: &Value, by: [f64; 4]| {
        let [x, y, right, bottom]: [f64; 4] = corners(v).try_into().unwrap();
        json!({ "x": x + by[0], "y": y + by[1], "width": right - x + by[2], "height": bottom - y + by[3] })
    };
    draw_first(&dir, "straight.pdf", Some("1 0 0.5 1 0 0 cm"), "aslant.pdf");
    let doc = ok(&mut a, "doc_open", json!({ "path": "aslant.pdf" }))["doc"].as_u64().unwrap();
    let items = |a: &mut Automation, doc: u64| ok(a, "content.list", json!({ "doc": doc }))["items"].clone();
    let seen = |a: &mut Automation, doc: u64| match &a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 72 })).unwrap()[0] {
        Content::Png { data, .. } => data.clone(),
        _ => panic!(),
    };
    let (listed, drawn) = (items(&mut a, doc), seen(&mut a, doc));
    assert_eq!(listed[0]["frame"]["width"], 120.0);
    for index in [0, 1] {
        ok(&mut a, "content.set", json!({ "doc": doc, "page": 1, "index": index + 1, "frame": listed[index]["frame"] }));
    }
    assert_eq!(items(&mut a, doc), listed);
    assert!(seen(&mut a, doc) == drawn, "what was read is given back: nothing changes");
    for index in [0, 1] {
        let to = frame(&listed[index]["frame"], [10.5, -20.0, 0.0, 0.0]);
        ok(&mut a, "content.set", json!({ "doc": doc, "page": 1, "index": index + 1, "frame": to }));
        let now = corners(&items(&mut a, doc)[index]["frame"]);
        assert!(now.iter().zip(corners(&to)).all(|(now, to)| (now - to).abs() < 0.02), "{now:?} is not {to}");
        let larger = json!({ "doc": doc, "page": 1, "index": index + 1, "frame": frame(&to, [0.0, 0.0, 40.0, 0.0]) });
        let refused = a.call("content.set", &larger).unwrap_err().to_string();
        assert!(refused.contains("aslant") && refused.contains("page 1") && refused.contains("width"), "{refused}");
        assert_eq!(corners(&items(&mut a, doc)[index]["frame"]), now, "a refused change changes nothing");
    }

    draw_first(&dir, "straight.pdf", Some("0 0 0 0 30 40 cm"), "nowhere.pdf");
    let doc = ok(&mut a, "doc_open", json!({ "path": "nowhere.pdf" }))["doc"].as_u64().unwrap();
    let listed = items(&mut a, doc);
    for change in [
        json!({ "index": 1, "frame": { "x": 20, "y": 20, "width": 100, "height": 40 } }),
        json!({ "index": 1, "rotation": 90 }),
        json!({ "index": 2, "text": "Changed" }),
    ] {
        let mut args = json!({ "doc": doc, "page": 1 });
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let refused = a.call("content.set", &args).unwrap_err().to_string();
        assert!(refused.contains("no area on page 1") && refused.contains("left as it is"), "{change}: {refused}");
    }
    assert_eq!(items(&mut a, doc), listed);
    ok(&mut a, "content.delete", json!({ "doc": doc, "page": 1, "index": 1 }));
}

/// On a page of a very large unit an item may be written with three digits, and so with no size at all.
/// Nobody sees it, and there is no telling where it was meant to be: every change but its removal is refused.
#[test]
fn an_added_item_written_with_no_size_is_refused() {
    use kition_pdf_cos::{Document, Object, Stream};
    let dir = workdir("no-size");
    std::fs::write(dir.join("logo.png"), two_dots()).unwrap();
    let change = |from: &str, to: &str, change: &dyn Fn(&mut Document, kition_pdf_model::Page)| {
        let mut file = Document::open(std::sync::Arc::new(std::fs::read(dir.join(from)).unwrap())).unwrap();
        let page = kition_pdf_model::pages(&file)[0].clone();
        change(&mut file, page);
        std::fs::write(dir.join(to), kition_pdf_cos::write_full(&file, &Default::default()).unwrap()).unwrap();
    };
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 300, "height": 300 }))["doc"].as_u64().unwrap();
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "blank.pdf" }));
    change("blank.pdf", "large.pdf", &|file, page| file.update_dict(page.obj, |d| d.set(b"UserUnit".to_vec(), Object::Int(3000))).unwrap());
    let doc = ok(&mut a, "doc_open", json!({ "path": "large.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "page_add_image", json!({ "doc": doc, "page": 1, "path": "logo.png", "frame": { "x": 20, "y": 200, "width": 100, "height": 40 } }));
    ok(&mut a, "page.addText", json!({ "doc": doc, "page": 1, "text": "Added", "at": [20, 250] }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "exact.pdf" }));
    change("exact.pdf", "no-size.pdf", &|file, page| {
        let mut items = 0;
        for item in file.resolve(page.dict.get(b"Contents").unwrap()).as_array().unwrap().clone() {
            let Object::Stream(stream) = (*file.resolve(&item)).clone() else { panic!() };
            if stream.dict.get(b"PCAdded").is_none() {
                continue;
            }
            let content = String::from_utf8(stream.decoded().unwrap()).unwrap();
            let (placed, rest) = content.split_once(" cm").unwrap();
            let digits = |word: &str| word.parse().map_or(word.to_string(), |v: f64| format!("{v:.3}"));
            let placed: Vec<String> = placed.split(' ').map(digits).collect();
            assert_eq!(placed[1..5], ["0.000"; 4]);
            let rounded = Stream::flate(stream.dict.clone(), format!("{} cm{rest}", placed.join(" ")).as_bytes());
            file.set(item.as_ref().unwrap(), Object::Stream(rounded));
            items += 1;
        }
        assert_eq!(items, 2);
    });
    let doc = ok(&mut a, "doc_open", json!({ "path": "no-size.pdf" }))["doc"].as_u64().unwrap();
    let listed = ok(&mut a, "content.list", json!({ "doc": doc }))["items"].clone();
    for change in [
        json!({ "index": 1, "frame": { "x": 20, "y": 20, "width": 100, "height": 40 } }),
        json!({ "index": 1, "rotation": 90 }),
        json!({ "index": 2, "frame": { "x": 20, "y": 20, "width": 100, "height": 40 } }),
        json!({ "index": 2, "text": "Changed" }),
    ] {
        let mut args = json!({ "doc": doc, "page": 1 });
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let answer = a.call("content.set", &args);
        let refused = answer.expect_err(&change.to_string()).to_string();
        assert!(refused.contains("no area on page 1") && refused.contains("left as it is"), "{change}: {refused}");
    }
    assert_eq!(ok(&mut a, "content.list", json!({ "doc": doc }))["items"], listed);
    ok(&mut a, "content.delete", json!({ "doc": doc, "page": 1, "index": 1 }));
}

/// Where an item is on a page whose content can't all be read is not told, and the item is left as it is
/// by every change but its removal.
#[test]
fn added_content_on_a_page_that_cannot_all_be_read_is_listed_without_its_place() {
    let dir = workdir("place-unknown");
    std::fs::write(dir.join("logo.png"), two_dots()).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 300, "height": 300 }))["doc"].as_u64().unwrap();
    ok(&mut a, "page.addText", json!({ "doc": doc, "page": 1, "text": "Added", "at": [20, 200] }));
    ok(&mut a, "page_add_image", json!({ "doc": doc, "page": 1, "path": "logo.png", "frame": { "x": 20, "y": 20, "width": 80, "height": 40 } }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "whole.pdf" }));
    // Before the items the page now draws a stream that the file does not have.
    draw_first(&dir, "whole.pdf", None, "part.pdf");
    let doc = ok(&mut a, "doc_open", json!({ "path": "part.pdf" }))["doc"].as_u64().unwrap();
    let items = ok(&mut a, "content.list", json!({ "doc": doc }))["items"].clone();
    assert_eq!((items[0]["text"].as_str(), items[1]["kind"].as_str()), (Some("Added"), Some("image")));
    for item in items.as_array().unwrap() {
        assert!(["frame", "rotation", "flipH", "flipV"].iter().all(|name| item.get(name).is_none()), "{item}");
    }
    for change in [
        json!({ "index": 1, "text": "Changed" }),
        json!({ "index": 1, "frame": { "x": 0, "y": 0, "width": 100, "height": 20 } }),
        json!({ "index": 2, "rotation": 90 }),
        json!({ "index": 2, "image": "logo.png" }),
    ] {
        let mut args = json!({ "doc": doc, "page": 1 });
        args.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let refused = a.call("content.set", &args).unwrap_err().to_string();
        assert!(refused.contains("page 1") && refused.contains("left as it is"), "{change}: {refused}");
    }
    assert_eq!(ok(&mut a, "content.list", json!({ "doc": doc }))["items"], items);
    ok(&mut a, "content.delete", json!({ "doc": doc, "page": 1, "index": 1 }));
    assert_eq!(ok(&mut a, "content.list", json!({ "doc": doc }))["count"], 1);
}

/// A picture of two dots, dark and light.
fn two_dots() -> Vec<u8> {
    let mut png = Vec::new();
    let mut enc = png::Encoder::new(&mut png, 2, 1);
    enc.set_color(png::ColorType::Rgb);
    enc.write_header().unwrap().write_image_data(&[60, 60, 60, 200, 200, 200]).unwrap();
    png
}

/// A picture takes what a picture has: a text's look is refused by name, and a crop is what was asked for
/// or refused with its range.
#[test]
fn an_added_picture_refuses_what_it_does_not_have() {
    let dir = workdir("picture-members");
    std::fs::write(dir.join("logo.png"), two_dots()).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "blank", "width": 300, "height": 300 }))["doc"].as_u64().unwrap();
    ok(&mut a, "page_add_image", json!({ "doc": doc, "page": 1, "path": "logo.png", "frame": { "x": 100, "y": 100, "width": 100, "height": 100 } }));
    for (name, value) in [
        ("text", json!("Words")),
        ("fontFamily", json!("times")),
        ("fontSize", json!(20)),
        ("bold", json!(true)),
        ("italic", json!(false)),
        ("color", json!({ "rgb": "#E32222" })),
        ("align", json!("center")),
    ] {
        let mut args = json!({ "doc": doc, "page": 1, "index": 1, "rotation": 90 });
        args[name] = value;
        let refused = a.call("content.set", &args).unwrap_err().to_string();
        assert!(refused.contains(name) && refused.contains("image"), "{name}: {refused}");
    }
    assert_eq!(ok(&mut a, "content.list", json!({ "doc": doc }))["items"][0]["rotation"], 0, "nothing of a refused change is done");
    let crop = |left: f64| json!({ "doc": doc, "page": 1, "index": 1, "crop": { "left": left, "top": 0, "right": 0, "bottom": 0 } });
    for left in [0.5, 0.46, -0.1] {
        let refused = a.call("content.set", &crop(left)).unwrap_err().to_string();
        assert!(refused.contains("crop") && refused.contains("0.45"), "{left}: {refused}");
    }
    // The dark half ends at 0.5 of the picture: 0.05 of it are left, of 0.55.
    ok(&mut a, "content.set", crop(0.45));
    let output = a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 576 })).unwrap();
    let Content::Png { data, .. } = &output[0] else { panic!() };
    let pixels = image::load_from_memory(data).unwrap().to_rgba8();
    let dark = (800..1600).filter(|x| pixels.get_pixel(*x, 1200).0[0] < 130).count();
    assert!((65..=81).contains(&dark), "{dark} dark pixels of 800");
}

#[test]
fn comment_checkmarks_locks_hiding_and_summaries_through_tools() {
    let dir = workdir("comment-polish");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let c = ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "note", "at": [20, 20], "body": "Sticky", "author": "Ada" }));
    let id = c["comment"]["id"].as_str().unwrap().to_string();
    ok(&mut a, "comment.setReviewState", json!({ "doc": doc, "id": id, "reviewState": "accepted" }));
    ok(&mut a, "comment.mark", json!({ "doc": doc, "id": id }));
    ok(&mut a, "comment.lock", json!({ "doc": doc, "id": id }));
    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!(list["count"], 1, "{list}");
    let c = &list["threads"][0];
    assert_eq!((c["reviewState"].as_str(), c["marked"].as_bool(), c["locked"].as_bool()), (Some("accepted"), Some(true), Some(true)));
    assert!(matches!(a.call("comment.delete", &json!({ "doc": doc, "id": id })), Err(ToolError::Failed(_))), "locked");
    ok(&mut a, "comment.mark", json!({ "doc": doc, "id": id, "marked": false }));
    ok(&mut a, "comment.lock", json!({ "doc": doc, "id": id, "locked": false }));
    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    assert_eq!((list["threads"][0]["marked"].as_bool(), list["threads"][0]["locked"].as_bool()), (Some(false), Some(false)));

    assert_eq!(ok(&mut a, "comment.hide", json!({ "doc": doc }))["hidden"], true);
    ok(&mut a, "comment.hide", json!({ "doc": doc, "hidden": false }));

    let r = ok(&mut a, "comments_summarize", json!({ "doc": doc, "sort": "author", "out": "summary.pdf" }));
    assert!(r["bytes"].as_u64().unwrap() > 500);
    let text = ok(&mut a, "doc_open", json!({ "path": "summary.pdf" }))["doc"].as_u64().unwrap();
    let found = ok(&mut a, "text.find", json!({ "doc": text, "text": "Sticky" }));
    assert!(found["count"].as_u64().unwrap() >= 1, "{found}");
    assert!(matches!(a.call("comments_summarize", &json!({ "doc": doc, "sort": "colour" })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn line_endings_through_the_tool() {
    let dir = workdir("endings");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "line", "from": [20, 40], "to": [120, 80], "endings": ["none", "diamond"] }));
    ok(
        &mut a,
        "comment.add",
        json!({ "doc": doc, "page": 1, "kind": "polyline", "points": [[20, 120], [60, 100], [100, 140]], "endings": ["circle", "slash"] }),
    );
    ok(
        &mut a,
        "comment.add",
        json!({ "doc": doc, "page": 1, "kind": "callout", "frame": { "x": 110, "y": 200, "width": 80, "height": 40 }, "to": [40, 160], "body": "Look", "endings": ["square"] }),
    );
    assert!(matches!(
        a.call("comment.add", &json!({ "doc": doc, "page": 1, "kind": "line", "from": [20, 40], "to": [120, 80], "endings": ["Sparkle", "none"] })),
        Err(ToolError::InvalidArgs(_))
    ));
    assert!(matches!(
        a.call(
            "comment.add",
            &json!({ "doc": doc, "page": 1, "kind": "callout", "frame": { "x": 10, "y": 10, "width": 70, "height": 30 }, "to": [90, 80], "endings": ["none", "none"] })
        ),
        Err(ToolError::InvalidArgs(_))
    ));
    assert!(matches!(
        a.call(
            "comment.add",
            &json!({ "doc": doc, "page": 1, "kind": "rectangle", "frame": { "x": 10, "y": 10, "width": 30, "height": 30 }, "endings": ["circle"] })
        ),
        Err(ToolError::InvalidArgs(_))
    ));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "ended.pdf" }));
    let saved = kition_pdf_cos::Document::open(std::sync::Arc::new(std::fs::read(dir.join("ended.pdf")).unwrap())).unwrap();
    for name in [b"Diamond".as_slice(), b"Circle", b"Slash", b"Square"] {
        assert!(
            saved.object_numbers().iter().any(|n| saved.try_get(*n).ok().is_some_and(|o| object_has_name(&o, name))),
            "missing /{}",
            String::from_utf8_lossy(name)
        );
    }
    let drawn: Vec<String> = saved
        .object_numbers()
        .into_iter()
        .filter_map(|n| {
            let obj = saved.try_get(n).ok()?;
            let kition_pdf_cos::Object::Stream(s) = &*obj else { return None };
            if s.dict.name(b"Subtype") != Some(b"Form") {
                return None;
            }
            s.decoded().ok().map(|b| String::from_utf8_lossy(&b).into_owned())
        })
        .collect();
    assert!(drawn.iter().any(|s| s.contains("h B")), "a filled ending was drawn: {drawn:?}");
    assert!(drawn.iter().any(|s| s.contains(" l S")), "an open ending was drawn: {drawn:?}");
}

fn object_has_name(obj: &kition_pdf_cos::Object, name: &[u8]) -> bool {
    match obj {
        kition_pdf_cos::Object::Name(n) => n.as_slice() == name,
        kition_pdf_cos::Object::Array(items) => items.iter().any(|o| object_has_name(o, name)),
        kition_pdf_cos::Object::Dict(d) => d.iter().any(|(_, o)| object_has_name(o, name)),
        kition_pdf_cos::Object::Stream(s) => s.dict.iter().any(|(_, o)| object_has_name(o, name)),
        _ => false,
    }
}

#[test]
fn drawing_comments_through_tools() {
    let dir = workdir("drawing");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    for (ty, extra) in [
        ("polygon", json!({ "points": [[20, 20], [80, 20], [50, 70]] })),
        ("cloud", json!({ "points": [[100, 20], [180, 20], [180, 80], [100, 80]], "color": { "rgb": "#E32222" } })),
        ("polyline", json!({ "points": [[20, 120], [60, 100], [100, 120]] })),
        ("callout", json!({ "frame": { "x": 110, "y": 200, "width": 80, "height": 40 }, "to": [40, 160], "body": "Look" })),
        ("caret", json!({ "at": [60, 150], "body": "insert this" })),
    ] {
        let mut args = json!({ "doc": doc, "page": 1, "kind": ty });
        args.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        ok(&mut a, "comment.add", args);
    }
    let list = ok(&mut a, "comment.list", json!({ "doc": doc }));
    let kinds: Vec<&str> = list["threads"].as_array().unwrap().iter().map(|c| c["kind"].as_str().unwrap()).collect();
    for t in ["polygon", "cloud", "polyline", "callout", "caret"] {
        assert!(kinds.contains(&t), "{kinds:?}");
    }
    assert_eq!(kinds.iter().filter(|t| matches!(**t, "polygon" | "cloud")).count(), 2);
    let callout = list["threads"].as_array().unwrap().iter().find(|c| c["kind"] == "callout").unwrap();
    let r: Vec<f64> = corners(&callout["frame"]);
    assert!(r[0] < 40.0 && r[3] > 159.0, "the frame holds the leader line: {r:?}");
    assert!(matches!(
        a.call("comment.add", &json!({ "doc": doc, "page": 1, "kind": "polygon", "points": [[1, 1]] })),
        Err(ToolError::Failed(_) | ToolError::InvalidArgs(_))
    ));
    // Replace Text: a strikeout over the found text and a grouped caret.
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 2, "kind": "replace", "find": "page 2", "body": "second page" }));
    let list = ok(&mut a, "comment.list", json!({ "doc": doc, "page": 2 }));
    let strike = list["threads"].as_array().unwrap().iter().find(|c| c["kind"] == "replace").unwrap().clone();
    assert_eq!(strike["comments"][1]["body"], "second page", "the caret threads under the strikeout");
    assert!(matches!(a.call("comment.add", &json!({ "doc": doc, "page": 2, "kind": "replace", "find": "page 2" })), Err(ToolError::InvalidArgs(_))));
    // A file attached as a comment.
    std::fs::write(dir.join("notes.txt"), b"remember").unwrap();
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "attachment", "path": "notes.txt", "at": [250, 20], "icon": "paperclip" }));
    let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
    assert!(info.to_string().contains("notes.txt"), "{info}");
    let png = a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 72 })).unwrap();
    assert!(matches!(png[0], Content::Png { .. }));
}

#[test]
fn digital_ids_signing_and_validation_through_tools() {
    let dir = workdir("signing");
    let mut a = auto(&dir);
    let id = ok(
        &mut a,
        "sign_id_create",
        json!({ "name": "Ada Lovelace", "organization": "Analytical Engines", "email": "ada@example.com", "country": "GB", "key": "p256", "password": "secret1", "path": "ada.p12" }),
    );
    assert_eq!(id["certificate"]["subject"], "C=GB, O=Analytical Engines, CN=Ada Lovelace, E=ada@example.com");
    assert_eq!(id["certificate"]["selfSigned"], true);
    assert!(matches!(a.call("sign_id_create", &json!({ "name": "X", "password": "short", "path": "x.p12" })), Err(ToolError::InvalidArgs(_))));

    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "signature.list", json!({ "doc": doc }))["count"], 0);
    // A Keychain identity that doesn't exist (macOS) or Keychains at all (elsewhere).
    assert!(matches!(a.call("sign_document", &json!({ "doc": doc, "id": "keychain:No Such Signer", "out": "k.pdf" })), Err(ToolError::Failed(_))));
    assert!(matches!(a.call("sign_document", &json!({ "doc": doc, "id": "windows:No Such Signer", "out": "w.pdf" })), Err(ToolError::Failed(_))));
    let store = ok(&mut a, "sign_windows_ids", json!({}));
    let ids = store["ids"].as_array().unwrap();
    assert_eq!(store["count"].as_u64().unwrap(), ids.len() as u64);
    assert!(ids.iter().all(|id| id["id"].as_str().unwrap().starts_with("windows:")));
    // Store certificates that can't sign are explained, not dropped.
    let unusable = store["unusable"].as_array().unwrap();
    assert!(unusable.iter().all(|u| u["subject"].is_string() && !u["reason"].as_str().unwrap().is_empty() && u["no_private_key"].is_boolean()));
    #[cfg(not(windows))]
    assert!(ids.is_empty() && unusable.is_empty());
    assert!(matches!(
        a.call("sign_document", &json!({ "doc": doc, "id": "ada.p12", "password": "wrong!", "out": "signed.pdf" })),
        Err(ToolError::InvalidArgs(_))
    ));
    let r = ok(
        &mut a,
        "sign_document",
        json!({ "doc": doc, "id": "ada.p12", "password": "secret1", "page": 2, "frame": { "x": 20, "y": 200, "width": 160, "height": 50 }, "reason": "Approved", "location": "London", "out": "signed.pdf" }),
    );
    assert_eq!(r["signature"]["status"], "unknown");
    assert_eq!(r["signature"]["signer"], "Ada Lovelace");
    assert_eq!(r["signature"]["page"], 2);
    let rect: Vec<f64> = corners(&r["signature"]["area"]);
    assert!((rect[0] - 20.0).abs() < 0.5 && (rect[3] - 250.0).abs() < 0.5, "{rect:?}");
    assert!(dir.join("signed.pdf").exists());

    // Trust the ID: valid; comment afterwards: still valid, change allowed.
    let t = ok(&mut a, "sign_trust", json!({ "paths": ["ada.p12"], "password": "secret1" }));
    assert_eq!(t["trusted"].as_array().unwrap().len(), 1);
    let list = ok(&mut a, "signature.list", json!({ "doc": doc }));
    assert_eq!((list["allValid"].as_bool(), list["signatures"][0]["status"].as_str()), (Some(true), Some("valid")));
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "note", "at": [20, 20], "body": "ok" }));
    let s = &ok(&mut a, "signature.list", json!({ "doc": doc }))["signatures"][0];
    assert_eq!((s["status"].as_str(), s["modification"].as_str()), (Some("valid"), Some("allowed")));
    // A full rewrite is refused for a signed document.
    assert!(matches!(a.call("doc_save", &json!({ "doc": doc, "path": "copy.pdf", "full": true })), Err(ToolError::Failed(_))));
    ok(&mut a, "doc_save", json!({ "doc": doc }));
    // Three revisions: the original, the signature, the comment; the middle one is signed.
    let revs = ok(&mut a, "file.listRevisions", json!({ "doc": doc }))["revisions"].as_array().cloned().unwrap();
    assert_eq!(revs.len(), 3, "{revs:?}");
    assert!(revs[0]["signedBy"].as_array().unwrap().is_empty() && revs[1]["signedBy"].as_array().unwrap().len() == 1, "{revs:?}");
    let old = ok(&mut a, "doc_open_revision", json!({ "doc": doc, "revision": 2 }))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": old }))["threads"].as_array().map(Vec::len), Some(0), "before the comment");
    assert_eq!(ok(&mut a, "signature.list", json!({ "doc": old }))["count"], 1);
    assert!(matches!(a.call("doc_open_revision", &json!({ "doc": doc, "revision": 4 })), Err(ToolError::Failed(_))));
    assert_eq!(ok(&mut a, "sign_trust", json!({ "clear": true }))["trusted"].as_array().unwrap().len(), 0);
    assert_eq!(ok(&mut a, "signature.list", json!({ "doc": doc }))["signatures"][0]["status"], "unknown");
}

#[test]
fn optimizing_through_tools() {
    let dir = workdir("optimize");
    // A 2400 × 1600 photo-like JPEG at 600 dpi: a 4 × 2.67 inch page.
    let (w, h) = (2400u32, 1600u32);
    let px: Vec<u8> = (0..w * h)
        .flat_map(|i| {
            let (x, y) = (i % w, i / w);
            [(x * 255 / w) as u8 ^ ((x * y) & 15) as u8, (y * 255 / h) as u8, ((x + y) & 255) as u8]
        })
        .collect();
    let mut jpeg = Vec::new();
    let mut enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 95);
    enc.set_pixel_density(image::codecs::jpeg::PixelDensity::dpi(600));
    enc.encode(&px, w, h, image::ExtendedColorType::Rgb8).unwrap();
    std::fs::write(dir.join("photo.jpg"), &jpeg).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "images", "paths": ["photo.jpg"] }))["doc"].as_u64().unwrap();
    let r = ok(
        &mut a,
        "doc_optimize",
        json!({ "doc": doc, "path": "small.pdf", "color": { "resolution": 100, "resampleAbove": 150, "compression": "jpeg", "quality": 45 }, "discard": ["metadata"] }),
    );
    assert_eq!((r["images"].as_u64(), r["imagesResampled"].as_u64()), (Some(1), Some(1)), "{r}");
    assert!(r["sizeAfter"].as_u64().unwrap() * 5 < r["sizeBefore"].as_u64().unwrap(), "{r}");
    assert_eq!(r["discarded"][0]["category"], "metadata");
    // The result opens and shows one page of the same size.
    let small = ok(&mut a, "doc_open", json!({ "path": "small.pdf" }));
    assert_eq!(small["pages"], 1);
    let reduced = ok(&mut a, "doc_reduce", json!({ "doc": doc, "path": "reduced.pdf" }));
    assert!(reduced["sizeAfter"].as_u64().unwrap() < reduced["sizeBefore"].as_u64().unwrap());
    assert_eq!(reduced["written"], true);
    assert_eq!(std::fs::metadata(dir.join("reduced.pdf")).unwrap().len(), reduced["sizeAfter"].as_u64().unwrap());
    assert!(matches!(
        a.call("doc_optimize", &json!({ "doc": doc, "path": "x.pdf", "color": { "compression": "gif" } })),
        Err(ToolError::InvalidArgs(_))
    ));
    assert!(matches!(a.call("doc_optimize", &json!({ "doc": doc, "path": "x.pdf", "discard": ["everything"] })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn initial_view_through_tools() {
    let dir = workdir("initial-view");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "file.setInitialView", json!({ "doc": doc }));
    assert_eq!((r["initialView"]["layout"].as_str(), r["initialView"]["page"].as_u64()), (Some("default"), Some(1)));
    let r = ok(
        &mut a,
        "file.setInitialView",
        json!({ "doc": doc, "navigation": "pages", "layout": "twoUp", "magnification": 150, "page": 2, "language": "en-GB", "binding": "right", "displayTitle": true }),
    );
    let v = &r["initialView"];
    assert_eq!((v["navigation"].as_str(), v["magnification"].as_f64(), v["page"].as_u64()), (Some("pages"), Some(150.0), Some(2)));
    assert_eq!((v["language"].as_str(), v["binding"].as_str()), (Some("en-GB"), Some("right")));
    assert_eq!(ok(&mut a, "edit_undo", json!({ "doc": doc }))["undone"], "Change initial view");
    assert!(matches!(a.call("file.setInitialView", &json!({ "doc": doc, "layout": "spiral" })), Err(ToolError::InvalidArgs(_))));
    assert!(matches!(a.call("file.setInitialView", &json!({ "doc": doc, "page": 9 })), Err(ToolError::Failed(_))));
}

#[test]
fn ocr_tools_make_a_scan_searchable() {
    let dir = workdir("ocr");
    let mut a = auto(&dir);
    let status = ok(&mut a, "ocr.status", json!({}));
    assert_eq!(status["languages"][0]["code"], "en");
    if status["available"] != true {
        eprintln!("skipped: OCR models not installed");
        return;
    }
    let text = ok(&mut a, "file.new", json!({ "from": "text", "text": "Searchable scans with recognised words" }))["doc"].as_u64().unwrap();
    ok(&mut a, "doc_export_images", json!({ "doc": text, "folder": "scan", "dpi": 150, "pages": [1] }));
    let png = std::fs::read_dir(dir.join("scan")).unwrap().next().unwrap().unwrap().path();
    let scan = ok(&mut a, "file.new", json!({ "from": "images", "paths": [png.to_string_lossy()] }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "ocr.recognize", json!({ "doc": scan }));
    assert!(r["pages"][0]["text"].as_str().unwrap().to_lowercase().contains("searchable"), "{r}");
    assert!(r["words"].as_u64().unwrap() >= 4);
    let again = ok(&mut a, "ocr.recognize", json!({ "doc": scan, "pages": [1] }));
    assert!(again["pages"][0]["skipped"].is_string(), "{again}");
    assert!(matches!(a.call("ocr.recognize", &json!({ "doc": scan, "language": "xx" })), Err(ToolError::InvalidArgs(_))));
}

#[test]
fn ocr_recognize_files_refuses_paths_outside_the_root() {
    let dir = workdir("ocr-files-root");
    let mut a = auto(&dir);
    // Refused before anything else, with or without the OCR models installed.
    for path in ["../outside.pdf", "sub/../../outside.pdf", "/outside.pdf"] {
        let r = a.call("ocr_recognize_files", &json!({ "paths": ["a.pdf", path], "folder": "out" }));
        assert!(matches!(&r, Err(e) if e.to_string().contains("outside the allowed directory")), "{path}: {r:?}");
    }
    assert!(!dir.join("out").exists(), "nothing was started");
}

#[test]
fn ocr_recognize_files_writes_searchable_copies() {
    let dir = workdir("ocr-files");
    let mut a = auto(&dir);
    if ok(&mut a, "ocr.status", json!({}))["available"] != true {
        eprintln!("skipped: OCR models not installed");
        return;
    }
    let text = ok(&mut a, "file.new", json!({ "from": "text", "text": "Batch recognition works" }))["doc"].as_u64().unwrap();
    ok(&mut a, "doc_export_images", json!({ "doc": text, "folder": "scan", "dpi": 150, "pages": [1] }));
    let png = std::fs::read_dir(dir.join("scan")).unwrap().next().unwrap().unwrap().path();
    let scan = ok(&mut a, "file.new", json!({ "from": "images", "paths": [png.to_string_lossy()] }))["doc"].as_u64().unwrap();
    ok(&mut a, "doc_save", json!({ "doc": scan, "path": "in/scan.pdf" }));
    let r = ok(&mut a, "ocr_recognize_files", json!({ "paths": ["in/scan.pdf", "missing.pdf"], "folder": "out" }));
    assert!(r["files"][0]["words"].as_u64().unwrap() >= 3, "{r}");
    assert!(r["files"][1]["error"].is_string(), "{r}");
    let out = ok(&mut a, "doc_open", json!({ "path": "out/scan.pdf" }))["doc"].as_u64().unwrap();
    let found = ok(&mut a, "text.find", json!({ "doc": out, "text": "recognition" }));
    assert!(found.to_string().contains("\"page\""), "{found}");
}

#[test]
fn merging_form_data_into_a_spreadsheet() {
    let dir = workdir("merge-data");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": 20, "width": 160, "height": 22 }, "name": "City" }),
    );
    for (city, file) in [("Paris", "one.xfdf"), ("Oslo", "two.fdf")] {
        ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "City": city } }));
        ok(&mut a, "doc_export_data", json!({ "doc": doc, "path": file, "what": "fields" }));
    }
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "filled.pdf" }));
    let r = ok(&mut a, "form_merge_data", json!({ "paths": ["one.xfdf", "two.fdf", "filled.pdf"], "path": "report.csv" }));
    assert_eq!(r["rows"], 3);
    assert_eq!(std::fs::read_to_string(dir.join("report.csv")).unwrap(), "City\nParis\nOslo\nOslo\n");
}

#[test]
fn field_actions_through_tools() {
    let dir = workdir("field-actions");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 1, "kind": "button", "frame": { "x": 20, "y": 20, "width": 100, "height": 22 }, "name": "Go" }),
    );
    let r = ok(
        &mut a,
        "form.setActions",
        json!({ "doc": doc, "field": "Go", "actions": [
            { "trigger": "mouseEnter", "hide": ["Go"] },
            { "trigger": "onFocus", "page": 3 }
        ] }),
    );
    assert_eq!(r["actions"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["actions"][0], json!({ "trigger": "mouseEnter", "hide": ["Go"] }));
    assert_eq!(r["actions"][1], json!({ "trigger": "onFocus", "page": 3 }));
    assert!(a.call("form.setActions", &json!({ "doc": doc, "field": "Go", "actions": [{ "trigger": "wave" }] })).is_err());
    // Kition writes no script: one given is refused in one sentence, and the actions stay.
    let refused = a
        .call("form.setActions", &json!({ "doc": doc, "field": "Go", "actions": [{ "trigger": "mouseUp", "javascript": "this.pageNum = 2;" }] }))
        .unwrap_err()
        .to_string();
    assert!(refused.contains("Kition does not write scripts"), "{refused}");
    assert_eq!(ok(&mut a, "form.listActions", json!({ "doc": doc, "field": "Go" }))["actions"], r["actions"]);
}

/// An action in a form the command does not read is refused, naming where it is, what came and
/// what to send, before anything changes: `reset: "Go"` (a name, not a list) once cleared every
/// field, and an item with two actions kept the first one only.
#[test]
fn field_actions_in_a_wrong_form_are_refused() {
    let dir = workdir("field-actions-strict");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    for (name, y) in [("Go", 20), ("Name", 60)] {
        ok(
            &mut a,
            "form.addField",
            json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": y, "width": 100, "height": 22 }, "name": name }),
        );
    }
    let before = ok(&mut a, "form.setActions", json!({ "doc": doc, "field": "Go", "actions": [{ "trigger": "mouseUp", "reset": ["Name"] }] }));
    for (action, says) in [
        (json!({ "trigger": "mouseUp", "reset": "Name" }), "actions[0].reset"),
        (json!({ "trigger": "mouseUp", "reset": [5] }), "actions[0].reset[0]"),
        (json!({ "trigger": "mouseUp", "hide": "Name" }), "actions[0].hide"),
        (json!({ "trigger": "mouseUp", "show": ["Nobody"] }), "actions[0].show[0]"),
        (json!({ "trigger": "mouseUp", "url": "https://x.test", "hide": ["Name"] }), "actions[0]"),
        (json!({ "trigger": "mouseUp", "url": "https://x.test", "newWindow": true }), "actions[0].newWindow"),
        (json!({ "trigger": "mouseUp", "url": 5 }), "actions[0].url"),
        (json!({ "trigger": "mouseUp", "page": 0 }), "actions[0].page"),
        (json!({ "trigger": "mouseUp", "page": "2" }), "actions[0].page"),
        (json!({ "trigger": 1, "page": 1 }), "actions[0].trigger"),
        (json!("mouseUp"), "actions[0]"),
    ] {
        let err = a.call("form.setActions", &json!({ "doc": doc, "field": "Go", "actions": [action] })).unwrap_err().to_string();
        assert!(err.contains(says), "{action}: {err}");
        assert_eq!(ok(&mut a, "form.listActions", json!({ "doc": doc, "field": "Go" }))["actions"], before["actions"], "{action} changed nothing");
    }
    let twice = json!([{ "trigger": "mouseUp", "page": 1 }, { "trigger": "mouseUp", "url": "https://x.test" }]);
    let err = a.call("form.setActions", &json!({ "doc": doc, "field": "Go", "actions": twice })).unwrap_err().to_string();
    assert!(err.contains("actions[1].trigger"), "{err}");
    // An empty list still resets every field, as the description says.
    let all = ok(&mut a, "form.setActions", json!({ "doc": doc, "field": "Go", "actions": [{ "trigger": "mouseUp", "reset": [] }] }));
    assert_eq!(all["actions"], json!([{ "trigger": "mouseUp", "reset": [] }]));
}

/// Format, validate and calculate refuse a member they do not read, and a member's value in a
/// form they do not read, instead of leaving it out or taking a default.
#[test]
fn field_rules_in_a_wrong_form_are_refused() {
    let dir = workdir("field-rules-strict");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    for (name, y) in [("Price", 20), ("Qty", 60), ("Total", 100)] {
        ok(
            &mut a,
            "form.addField",
            json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": y, "width": 160, "height": 22 }, "name": name }),
        );
    }
    let total = |a: &mut Automation| {
        let f = ok(a, "form.listFields", json!({ "doc": doc }));
        f["fields"].as_array().unwrap().iter().find(|x| x["name"] == "Total").unwrap().clone()
    };
    let untouched = total(&mut a);
    for (props, says) in [
        (json!({ "format": { "kind": "number", "decimal": 0 } }), "format.decimal"),
        (json!({ "format": { "kind": "number", "decimals": "2" } }), "format.decimals"),
        (json!({ "format": { "kind": "number", "separator": 9 } }), "format.separator"),
        (json!({ "format": { "kind": "number", "negative": -1 } }), "format.negative"),
        (json!({ "format": { "kind": "number", "currencyAfter": "yes" } }), "format.currencyAfter"),
        (json!({ "format": { "kind": "date", "patern": "yyyy-mm-dd" } }), "format.patern"),
        (json!({ "format": { "kind": "percent", "currency": "$" } }), "format.currency"),
        (json!({ "format": { "decimals": 2 } }), "format.kind"),
        (json!({ "format": "number" }), "format"),
        (json!({ "validate": { "min": 0, "maximum": 10 } }), "validate.maximum"),
        (json!({ "validate": { "min": "0" } }), "validate.min"),
        (json!({ "calculate": { "operation": "sum", "fields": ["Price", 5] } }), "calculate.fields[1]"),
        (json!({ "calculate": { "operation": "sum", "fields": ["Nobody"] } }), "calculate.fields[0]"),
        (json!({ "calculate": { "operation": "sum", "fields": "Price" } }), "calculate.fields"),
        (json!({ "calculate": { "operation": "sum", "fields": ["Price"], "notation": "Price" } }), "calculate"),
        (json!({ "calculate": { "notation": 5 } }), "calculate.notation"),
        (json!({ "calculate": { "operation": "sum", "fields": ["Price"], "round": 2 } }), "calculate.round"),
    ] {
        let mut args = props.clone();
        args["doc"] = json!(doc);
        args["field"] = json!("Total");
        let err = a.call("form.setProps", &args).unwrap_err();
        assert!(matches!(err, ToolError::InvalidArgs(_)), "{props}: {err}");
        assert!(err.to_string().contains(says), "{props}: {err}");
        assert_eq!(total(&mut a), untouched, "{props} changed nothing");
    }
    // What form.listFields reads is taken back as it is.
    ok(
        &mut a,
        "form.setProps",
        json!({ "doc": doc, "field": "Total", "format": { "kind": "number", "decimals": 2, "currency": "$" }, "validate": { "min": 0, "max": null },
                "calculate": { "operation": "sum", "fields": ["Price", "Qty"] } }),
    );
    let read = total(&mut a);
    let again = json!({ "doc": doc, "field": "Total", "format": read["format"], "validate": read["validate"], "calculate": read["calculate"] });
    ok(&mut a, "form.setProps", again);
    assert_eq!(total(&mut a)["calculate"], read["calculate"]);
}

/// Optimizer image settings, the initial view's page and an action's steps refuse a value in a
/// form they do not read instead of dropping it, clamping it or taking a default.
#[test]
fn settings_in_a_wrong_form_are_refused() {
    let dir = workdir("settings-strict");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    for (color, says) in [
        (json!({ "downsample": "yes" }), "color.downsample"),
        (json!({ "resolution": "150" }), "color.resolution"),
        (json!({ "resolution": 5000 }), "color.resolution"),
        (json!({ "quality": 0 }), "color.quality"),
        (json!({ "compression": "zip", "quality": 50 }), "color.quality"),
        (json!({ "dpi": 150 }), "color.dpi"),
        (json!([150]), "color"),
    ] {
        let err = a.call("doc_optimize", &json!({ "doc": doc, "path": "x.pdf", "color": color })).unwrap_err().to_string();
        assert!(err.contains(says), "{color}: {err}");
    }
    assert!(!dir.join("x.pdf").exists(), "nothing was written");
    let view = ok(&mut a, "file.setInitialView", json!({ "doc": doc }));
    let err = a.call("file.setInitialView", &json!({ "doc": doc, "page": 0 })).unwrap_err().to_string();
    assert!(err.contains("page"), "{err}");
    assert_eq!(ok(&mut a, "file.setInitialView", json!({ "doc": doc })), view, "nothing changed");
    for (step, says) in [
        (json!({ "step": "set_title", "arg": 5 }), "steps[0].arg"),
        (json!({ "step": "set_title", "argument": "Hello" }), "steps[0].argument"),
        (json!({ "arg": "Hello" }), "steps[0].step"),
    ] {
        let err = a.call("action_run", &json!({ "steps": [step], "paths": ["a.pdf"], "folder": "out3" })).unwrap_err().to_string();
        assert!(err.contains(says), "{step}: {err}");
    }
}

#[test]
fn detecting_form_fields_through_tools() {
    let dir = workdir("detect-fields");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "text", "text": "Name: ____________________\n\nCity: ____________________" }))["doc"]
        .as_u64()
        .unwrap();
    let r = ok(&mut a, "form.detectFields", json!({ "doc": doc, "add": false }));
    assert_eq!(r["fields"].as_array().unwrap().len(), 2, "{r}");
    assert_eq!(r["fields"][1]["name"], "City");
    assert_eq!(ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"].as_array().unwrap().len(), 0);
    ok(&mut a, "form.detectFields", json!({ "doc": doc }));
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "City": "Lisbon" } }));
    let f = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    assert_eq!(f["fields"][1]["value"], "Lisbon", "{f}");
}

#[test]
fn comparing_documents_through_tools() {
    let dir = workdir("compare");
    let mut a = auto(&dir);
    let v1 = ok(&mut a, "file.new", json!({ "from": "text", "text": "Rent is 900 per month. Pets are not allowed." }))["doc"].as_u64().unwrap();
    let v2 = ok(&mut a, "file.new", json!({ "from": "text", "text": "Rent is 950 per month. Pets are allowed. Parking included." }))["doc"]
        .as_u64()
        .unwrap();
    let r = ok(&mut a, "file.compare", json!({ "doc": v2, "other": v1, "visual": true }));
    assert!(!r["visual"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!((r["replaced"].as_u64(), r["inserted"].as_u64(), r["deleted"].as_u64()), (Some(1), Some(1), Some(1)), "{r}");
    assert_eq!(r["changes"][0]["old"]["text"], "900");
    assert_eq!(r["changes"][0]["new"]["text"], "950");
    assert_eq!(r["changes"][0]["new"]["page"], 1);
    ok(&mut a, "doc_compare_report", json!({ "doc": v2, "other": v1, "path": "report.pdf" }));
    assert!(std::fs::read(dir.join("report.pdf")).unwrap().starts_with(b"%PDF"));
    assert_eq!(ok(&mut a, "file.compareMark", json!({ "doc": v2, "other": v1 }))["comments"], 3);
    assert!(a.call("file.compare", &json!({ "doc": v2, "other": 999 })).is_err());
}

/// The older version may be a file that is not open: it is read for the comparison alone. A
/// document is not compared with itself, which would answer that nothing changed.
#[test]
fn comparing_with_a_file_that_is_not_open() {
    let dir = workdir("compare-file");
    let mut a = auto(&dir);
    let v1 = ok(&mut a, "file.new", json!({ "from": "text", "text": "The box holds 900 beads. Lids are not included." }))["doc"].as_u64().unwrap();
    ok(&mut a, "doc_save", json!({ "doc": v1, "path": "v1.pdf" }));
    ok(&mut a, "doc_close", json!({ "doc": v1 }));
    let v2 = ok(&mut a, "file.new", json!({ "from": "text", "text": "The box holds 950 beads. Lids are included. Colours vary." }))["doc"]
        .as_u64()
        .unwrap();
    let r = ok(&mut a, "file.compare", json!({ "doc": v2, "path": "v1.pdf", "visual": true }));
    assert!(!r["visual"].as_array().unwrap().is_empty(), "{r}");
    assert_eq!((r["replaced"].as_u64(), r["inserted"].as_u64(), r["deleted"].as_u64()), (Some(1), Some(1), Some(1)), "{r}");
    assert_eq!(ok(&mut a, "file.compareMark", json!({ "doc": v2, "path": "v1.pdf" }))["comments"], 3);
    assert_eq!(ok(&mut a, "doc_list", json!({}))["documents"].as_array().unwrap().len(), 1, "the older file is not left open");
    std::fs::write(dir.join("notes.txt"), "no PDF").unwrap();
    for refused in [
        json!({ "doc": v2, "other": v2 }),
        json!({ "doc": v2, "other": v2, "path": "v1.pdf" }),
        json!({ "doc": v2 }),
        json!({ "doc": v2, "path": "absent.pdf" }),
        json!({ "doc": v2, "path": "notes.txt" }),
    ] {
        assert!(a.call("file.compare", &refused).is_err(), "{refused}");
        assert!(a.call("file.compareMark", &refused).is_err(), "{refused}");
    }
    assert_eq!(ok(&mut a, "doc_list", json!({}))["documents"].as_array().unwrap().len(), 1);
}

#[test]
fn actions_through_tools() {
    let dir = workdir("actions");
    let mut a = auto(&dir);
    let list = ok(&mut a, "action.list", json!({}));
    assert!(list["actions"].as_array().unwrap().iter().any(|x| x["name"] == "Prepare for Distribution"));
    assert!(list["steps"].as_array().unwrap().iter().any(|x| x["step"] == "add_watermark" && x["takesArg"] == true));
    let r = ok(&mut a, "action_run", json!({ "action": "add page numbers", "paths": ["a.pdf", "b.pdf", "missing.pdf"], "folder": "out" }));
    assert_eq!(r["files"][0]["log"][0], "Add footer");
    assert!(r["files"][2]["error"].is_string());
    let doc = ok(&mut a, "doc_open", json!({ "path": "out/b.pdf" }))["doc"].as_u64().unwrap();
    assert!(page_text(&mut a, doc)[1].contains("Page 2 of 2"), "{:?}", page_text(&mut a, doc));
    let r = ok(&mut a, "action_run", json!({ "steps": [{ "step": "set_title", "arg": "Hello" }], "paths": ["a.pdf"], "folder": "out2" }));
    assert_eq!(r["files"][0]["log"][0], "Set document title");
    assert!(a.call("action_run", &json!({ "steps": [{ "step": "fly" }], "paths": ["a.pdf"], "folder": "x" })).is_err());
}

#[test]
fn action_run_keeps_outputs_with_duplicate_input_basenames() {
    let dir = workdir("action-duplicate-basenames");
    std::fs::create_dir_all(dir.join("left")).unwrap();
    std::fs::create_dir_all(dir.join("right")).unwrap();
    std::fs::write(dir.join("left/report.pdf"), fixture(1)).unwrap();
    std::fs::write(dir.join("right/report.pdf"), fixture(2)).unwrap();
    let mut a = auto(&dir);
    let args = json!({
        "steps": [{ "step": "set_title", "arg": "Processed" }],
        "paths": ["left/report.pdf", "right/report.pdf"],
        "folder": "results"
    });
    let result = ok(&mut a, "action_run", args.clone());
    let files = result["files"].as_array().unwrap();
    assert_eq!(files.len(), 2);
    let first_path = files[0]["output"].as_str().unwrap();
    let second_path = files[1]["output"].as_str().unwrap();
    assert!(first_path.ends_with("report.pdf"), "{first_path}");
    assert!(second_path.ends_with("report (2).pdf"), "{second_path}");
    let first_bytes = std::fs::read(first_path).unwrap();
    assert_eq!(ok(&mut a, "doc_open", json!({ "path": first_path }))["pages"], 1);
    assert_eq!(ok(&mut a, "doc_open", json!({ "path": second_path }))["pages"], 2);

    let repeated = ok(&mut a, "action_run", args);
    assert!(repeated["files"][0]["output"].as_str().unwrap().ends_with("report (3).pdf"));
    assert!(repeated["files"][1]["output"].as_str().unwrap().ends_with("report (4).pdf"));
    assert_eq!(std::fs::read(first_path).unwrap(), first_bytes, "an earlier output must not be replaced");
}

#[test]
fn pdfa_through_tools() {
    let dir = workdir("pdfa");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "text", "text": "Archive me" }))["doc"].as_u64().unwrap();
    let r = ok(&mut a, "pdfa.verify", json!({ "doc": doc }));
    assert_eq!(r["compliant"], false);
    assert!(r["issues"].as_array().unwrap().iter().any(|i| i["clause"] == "6.6.2.1"), "{r}");
    let r = ok(&mut a, "pdfa.convert", json!({ "doc": doc, "level": "3b" }));
    assert_eq!(r["declared"]["pdfa"], "PDF/A-3b", "{r}");
    assert!(r["issues"].as_array().unwrap().iter().all(|i| i["fixable"] == false), "{r}");
    assert!(a.call("pdfa.verify", &json!({ "doc": doc, "level": "9z" })).is_err());
}

#[test]
fn exporting_to_word_html_and_rtf() {
    let dir = workdir("office");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    for ext in ["docx", "html", "rtf"] {
        let r = ok(&mut a, "doc_export_office", json!({ "doc": doc, "path": format!("a.{ext}") }));
        assert_eq!(r["format"], ext);
    }
    let html = std::fs::read_to_string(dir.join("a.html")).unwrap();
    assert!(html.contains("Page 1") && html.contains("Page 3") && html.matches("<hr>").count() == 2, "{html}");
    assert!(std::fs::read(dir.join("a.docx")).unwrap().starts_with(b"PK"));
    assert!(std::fs::read_to_string(dir.join("a.rtf")).unwrap().contains("Page 2"));
    assert!(a.call("doc_export_office", &json!({ "doc": doc, "path": "a.xyz" })).is_err());
}

#[test]
fn dynamic_xfa_forms_open_render_fill_and_save_through_tools() {
    let dir = workdir("xfa");
    std::fs::write(dir.join("xfa.pdf"), kition_pdf_xfa::fixtures::shell(&kition_pdf_xfa::fixtures::template(2))).unwrap();
    let mut a = auto(&dir);
    let opened = ok(&mut a, "doc_open", json!({ "path": "xfa.pdf" }));
    assert_eq!(opened["pages"], 2, "laid out from the template, not the placeholder page");
    let doc = opened["doc"].as_u64().unwrap();
    let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
    assert_eq!(info["xfa"], "dynamic");
    assert_eq!(info["xfaLayout"]["pages"], 2);
    assert_eq!(info["xfaLayout"]["fields"], 11);
    let fields = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let family = fields["fields"].as_array().unwrap().iter().find(|f| f["name"] == "familyName").expect("familyName");
    assert_eq!((family["kind"].as_str(), family["label"].as_str(), family["page"].as_u64()), (Some("text"), Some("Your family name"), Some(1)));
    let answer = fields["fields"].as_array().unwrap().iter().find(|f| f["name"] == "answer").expect("radio group");
    assert_eq!(answer["options"], json!([{ "value": "Y", "label": "Y" }, { "value": "N", "label": "N" }]));
    // The page renders with the widgets' own appearances: the check box's border is drawn.
    let png = a.call("page.render", &json!({ "doc": doc, "page": 1, "dpi": 36 })).unwrap();
    let Content::Png { data, .. } = &png[0] else { panic!("expected an image") };
    let decoder = png::Decoder::new(std::io::Cursor::new(data.as_slice()));
    let mut reader = decoder.read_info().unwrap();
    let mut buf = vec![0; reader.output_buffer_size().unwrap()];
    reader.next_frame(&mut buf).unwrap();
    assert!(buf.iter().filter(|b| **b < 128).count() > 200, "the page is not blank");
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "familyName": "Singh", "agree": true, "answer": "N", "born": "2001-02-03" } }));
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "out.pdf" }));
    ok(&mut a, "doc_close", json!({ "doc": doc }));
    let reopened = ok(&mut a, "doc_open", json!({ "path": "out.pdf" }));
    assert_eq!(reopened["pages"], 2, "not laid out twice");
    let doc2 = reopened["doc"].as_u64().unwrap();
    let fields = ok(&mut a, "form.listFields", json!({ "doc": doc2 }));
    let by = |n: &str| fields["fields"].as_array().unwrap().iter().find(|f| f["name"] == n).unwrap()["value"].clone();
    assert_eq!((by("familyName"), by("agree"), by("answer"), by("born")), (json!("Singh"), json!(true), json!("N"), json!("2001-02-03")));
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc2 }))["xfaLayout"]["pages"], 2);
}

#[test]
fn cut_stack_printing_through_tools() {
    let dir = workdir("cutStack");
    std::fs::write(dir.join("numbered.pdf"), fixture(10)).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({"path": "numbered.pdf"}))["doc"].as_u64().unwrap();
    let before = page_text(&mut a, doc);
    for reverse in [false, true] {
        let r = ok(
            &mut a,
            "doc_print",
            json!({
                "doc": doc, "layout": "multiple", "order": "cutStack", "perSheet": 4,
                "orientation": "portrait", "autoRotate": false, "reverse": reverse, "path": "cut.pdf"
            }),
        );
        assert_eq!(r["sheets"], 3);
        let printed = ok(&mut a, "doc_open", json!({"path": "cut.pdf"}))["doc"].as_u64().unwrap();
        let expected =
            if reverse { vec![vec![10, 7, 4, 1], vec![9, 6, 3], vec![8, 5, 2]] } else { vec![vec![1, 4, 7, 10], vec![2, 5, 8], vec![3, 6, 9]] };
        for (text, expected) in page_text(&mut a, printed).iter().zip(&expected) {
            let actual: Vec<usize> = text.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            assert_eq!(&actual, expected, "saved PDF must contain the imposed order: {text}");
        }
        ok(&mut a, "doc_close", json!({"doc": printed}));
    }
    let r = ok(
        &mut a,
        "doc_print",
        json!({
            "doc": doc, "pages": "2-10", "subset": "odd", "reverse": true,
            "layout": "multiple", "order": "cutStack", "perSheet": 2, "autoRotate": false,
            "orientation": "landscape", "path": "range.pdf"
        }),
    );
    assert_eq!(r["pages"], 5);
    let printed = ok(&mut a, "doc_open", json!({"path": "range.pdf"}))["doc"].as_u64().unwrap();
    assert_eq!(page_text(&mut a, printed), ["Page 10\nPage 4", "Page 8\nPage 2", "Page 6"]);
    assert_eq!(page_text(&mut a, doc), before);
    assert_eq!(ok(&mut a, "file.properties", json!({"doc": doc}))["document"]["dirty"], false);
    for duplex in ["longEdge", "shortEdge"] {
        assert!(matches!(
            a.call(
                "doc_print",
                &json!({
                    "doc": doc, "layout": "multiple", "order": "cutStack", "duplex": duplex, "path": "refused.pdf"
                })
            ),
            Err(ToolError::InvalidArgs(_))
        ));
    }
    assert!(matches!(a.call("doc_print", &json!({"doc": doc, "order": "cutStack", "path": "refused.pdf"})), Err(ToolError::InvalidArgs(_))));
    assert!(!dir.join("refused.pdf").exists());
    assert!(a.call("doc_print", &json!({"doc": doc, "layout": "multiple", "order": "cutStack", "path": "../escaped.pdf"})).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn measurements_calibrate_draw_save_reopen_and_export() {
    let dir = workdir("measurements");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({"path":"a.pdf"}))["doc"].as_u64().unwrap();
    let scale = ok(&mut a, "measure.setScale", json!({"doc":doc,"page":1,"points":[[10,10],[70,10]],"distance":6,"unit":"m","precision":3}));
    assert!((scale["scale"]["x"].as_f64().unwrap() - 0.1).abs() < 1e-12);
    for (tool, points) in [
        ("measure.distance", json!([[10, 20], [70, 100]])),
        ("measure.perimeter", json!([[10, 20], [70, 20], [70, 100]])),
        ("measure.area", json!([[10, 20], [70, 20], [70, 100], [10, 100]])),
    ] {
        ok(&mut a, tool, json!({"doc":doc,"page":1,"points":points,"label":"Room, \"A\"","author":"Tester"}));
    }
    let all = ok(&mut a, "measure.list", json!({"doc":doc}));
    assert_eq!(all["count"], 3);
    assert_eq!(all["unsupported"], json!([]));
    assert_eq!(all["truncated"], false);
    for (m, value) in all["measurements"].as_array().unwrap().iter().zip([10.0, 14.0, 48.0]) {
        assert!((m["reading"]["value"].as_f64().unwrap() - value).abs() < 1e-6);
        assert_eq!(m["page"], 1);
        assert_eq!(m["label"], "Room, \"A\"");
    }
    let preview = ok(&mut a, "measure.getInfo", json!({"doc":doc,"page":1,"kind":"area","points":[[10,20],[70,20],[70,100],[10,100]]}));
    assert!((preview["reading"]["value"].as_f64().unwrap() - 48.0).abs() < 1e-6);
    let rendered = a.call("page.render", &json!({"doc":doc,"page":1,"dpi":72})).unwrap();
    assert!(matches!(rendered.first(), Some(Content::Png { .. })));
    ok(&mut a, "edit_undo", json!({"doc":doc}));
    assert_eq!(ok(&mut a, "measure.list", json!({"doc":doc}))["count"], 2);
    ok(&mut a, "edit_redo", json!({"doc":doc}));
    ok(&mut a, "doc_save", json!({"doc":doc,"path":"measured.pdf"}));
    let reopened = ok(&mut a, "doc_open", json!({"path":"measured.pdf"}))["doc"].as_u64().unwrap();
    let after = ok(&mut a, "measure.list", json!({"doc":reopened}));
    assert_eq!(after["measurements"], all["measurements"]);
    let exported = ok(&mut a, "measure_export", json!({"doc":reopened,"out":"measurements.csv"}));
    assert_eq!((exported["count"].as_u64(), exported["unsupported"].as_u64()), (Some(3), Some(0)));
    let csv = std::fs::read_to_string(dir.join("measurements.csv")).unwrap();
    assert!(csv.contains("area,48,\"m²\",\"Room, \"\"A\"\"\""), "{csv}");
    assert!(a.call("measure_export", &json!({"doc":doc,"out":"../outside.csv"})).is_err());
    // A new viewport changes future readings, without recalibrating saved measurements.
    ok(&mut a, "measure.setScale", json!({"doc":doc,"page":1,"unitsPerPoint":1,"frame": { "x": 0, "y": 0, "width": 50, "height": 50 },"unit":"cm"}));
    assert_eq!(ok(&mut a, "measure.setScale", json!({"doc":doc,"page":1,"at":[20,20]}))["scale"]["unit"], "cm");
    assert_eq!(ok(&mut a, "measure.setScale", json!({"doc":doc,"page":1,"at":[80,80]}))["scale"]["unit"], "m");
    assert_eq!(ok(&mut a, "measure.list", json!({"doc":doc}))["measurements"], all["measurements"]);
    // Rotate the page, then measure in its displayed coordinates.
    ok(&mut a, "page.rotate", json!({"doc":doc,"pages":[1],"degrees":90}));
    ok(&mut a, "measure.distance", json!({"doc":doc,"page":1,"points":[[100,100],[180,160]]}));
    let all = ok(&mut a, "measure.list", json!({"doc":doc}));
    let last = all["measurements"].as_array().unwrap().last().unwrap();
    assert!((last["reading"]["value"].as_f64().unwrap() - 10.0).abs() < 1e-6);
    assert_eq!(last["points"], json!([[100.0, 100.0], [180.0, 160.0]]));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn measurements_bad_arguments_leave_document_and_history_unchanged() {
    let dir = workdir("measurement-errors");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({"path":"a.pdf"}))["doc"].as_u64().unwrap();
    let before = ok(&mut a, "doc_list", json!({}));
    for (tool, args) in [
        ("measure.distance", json!({"doc":doc,"page":1,"points":[[0,0]]})),
        ("measure.distance", json!({"doc":doc,"page":1,"points":[[0,0],[0,0]]})),
        ("measure.area", json!({"doc":doc,"page":1,"points":[[0,0],[20,20],[0,20],[20,0]]})),
        ("measure.setScale", json!({"doc":doc,"page":1,"points":[[0,0],[0,0]],"distance":10})),
        ("measure.setSnap", json!({"doc":doc,"page":1,"at":[1e100,0]})),
        ("measure.setScale", json!({"doc":doc,"page":1,"unitsPerPoint":1,"precision":8})),
    ] {
        assert!(a.call(tool, &args).is_err(), "{tool} {args}");
        assert_eq!(ok(&mut a, "doc_list", json!({})), before);
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn measurement_snap_tool_covers_all_targets() {
    let dir = workdir("measurement-snap");
    let mut a = auto(&dir);
    let source = String::from_utf8(fixture(1)).unwrap();
    let old = "BT /F1 24 Tf 20 150 Td (Page 1) Tj ET";
    let drawing = "10 20 m 110 20 l S 60 0 m 60 80 l S";
    assert!(drawing.len() <= old.len());
    let source = source.replace(old, &format!("{drawing:<width$}", width = old.len()));
    std::fs::write(dir.join("drawing.pdf"), source).unwrap();
    let doc = ok(&mut a, "doc_open", json!({"path":"drawing.pdf"}))["doc"].as_u64().unwrap();
    for (at, kind, point, midpoints) in [
        ([11, 280], "endpoint", [10, 280], true),
        ([60, 259], "midpoint", [60, 260], true),
        ([59, 279], "intersection", [60, 280], false),
        ([32, 278], "path", [32, 280], true),
    ] {
        let snap = ok(&mut a, "measure.setSnap", json!({"doc":doc,"page":1,"at":at,"tolerance":3,"midpoints":midpoints}));
        assert_eq!(snap["snap"]["kind"], kind);
        assert_eq!(snap["snap"]["point"], json!(point.map(f64::from)));
        assert_eq!(snap["truncated"], false);
    }
    assert!(ok(&mut a, "measure.setSnap", json!({"doc":doc,"page":1,"at":[180,180]}))["snap"].is_null());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn xfa_scripts_are_not_run_through_tools() {
    let dir = workdir("xfa-scripts");
    std::fs::write(dir.join("scripted.pdf"), kition_pdf_xfa::fixtures::shell(&kition_pdf_xfa::fixtures::scripted_template())).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "scripted.pdf" }))["doc"].as_u64().unwrap();
    let field = |a: &mut Automation, n: &str| {
        let f = ok(a, "form.listFields", json!({ "doc": doc }));
        f["fields"].as_array().unwrap().iter().find(|f| f["name"] == n).cloned()
    };
    let empty = |v: &Value| v.is_null() || v == "";
    // Opening runs no initialize or calculate script.
    assert!(empty(&field(&mut a, "qty").unwrap()["value"]));
    assert!(empty(&field(&mut a, "total").unwrap()["value"]));
    // Filling runs no calculate script.
    ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "qty": "4", "price": "5" } }));
    assert_eq!(field(&mut a, "qty").unwrap()["value"], "4");
    assert!(empty(&field(&mut a, "total").unwrap()["value"]));
}

/// file.properties describes a link's set-layer-visibility action by layer name.
#[test]
fn doc_info_describes_set_layer_links() {
    let dir = workdir("layer-links");
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [4 0 R 5 0 R] /D << >> >> >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Annots [6 0 R] >>",
        "<< /Type /OCG /Name (Red) >>",
        "<< /Type /OCG /Name (Green) >>",
        "<< /Type /Annot /Subtype /Link /Rect [10 10 90 30] /A << /S /SetOCGState /State [/Toggle 5 0 R /OFF 4 0 R 9 0 R] /PreserveRB false >> >>",
    ];
    let mut pdf = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        pdf.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    std::fs::write(dir.join("layers.pdf"), pdf).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "layers.pdf" }))["doc"].as_u64().unwrap();
    let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
    // A group that isn't a layer has no name.
    assert_eq!(
        info["links"][0]["target"],
        json!({
            "layers": [{ "layer": "Green", "state": "toggle" }, { "layer": "Red", "state": "off" }, { "layer": null, "state": "off" }],
            "preserveRadioButtons": false,
        })
    );
}

mod close_argument_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    // Create exclusively and remove only this test's directory, never a pre-existing one.
    struct CloseDir(PathBuf);

    impl CloseDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let parent = std::env::temp_dir();
            for _ in 0..128 {
                let serial = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = parent.join(format!("kition-pdf-close-{}-{serial}", std::process::id()));
                match std::fs::create_dir(&path) {
                    Ok(()) => {
                        let dir = Self(path);
                        std::fs::write(dir.0.join("a.pdf"), fixture(3)).unwrap();
                        std::fs::write(dir.0.join("b.pdf"), fixture(2)).unwrap();
                        return dir;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("creating close test directory: {error}"),
                }
            }
            panic!("no unused close test directory after 128 attempts");
        }
    }

    impl Drop for CloseDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn close_rejects_invalid_discard_types_without_changing_clean_or_dirty_documents() {
        let dir = CloseDir::new();
        let source = std::fs::read(dir.0.join("a.pdf")).unwrap();
        let other_source = std::fs::read(dir.0.join("b.pdf")).unwrap();
        let mut a = auto(&dir.0);
        let other = ok(&mut a, "doc_open", json!({ "path": "b.pdf" }))["doc"].as_u64().unwrap();
        for dirty in [false, true] {
            let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
            if dirty {
                ok(&mut a, "doc_set_info", json!({ "doc": doc, "key": "Title", "value": "Unsaved title" }));
            }
            let list = ok(&mut a, "doc_list", json!({}));
            let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
            let text = ok(&mut a, "text.extract", json!({ "doc": doc }));
            let bytes = a.session().get(kition_pdf_engine::DocId(doc)).unwrap().bytes.clone();
            for invalid in [json!("false"), json!(0), json!([]), json!({})] {
                let error = a.call("doc_close", &json!({ "doc": doc, "discardChanges": invalid })).unwrap_err();
                assert!(matches!(error, ToolError::InvalidArgs(ref message) if message == "discardChanges must be true or false"));
                assert_eq!(ok(&mut a, "doc_list", json!({})), list, "all document identities, order, paths and history stay unchanged");
                assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc })), info);
                assert_eq!(ok(&mut a, "text.extract", json!({ "doc": doc })), text);
                let current = a.session().get(kition_pdf_engine::DocId(doc)).unwrap();
                assert_eq!(current.bytes, bytes);
                assert_eq!(current.dirty, dirty);
                assert_eq!(std::fs::read(dir.0.join("a.pdf")).unwrap(), source);
                assert_eq!(std::fs::read(dir.0.join("b.pdf")).unwrap(), other_source);
            }
            assert_eq!(ok(&mut a, "doc_close", json!({ "doc": doc, "discardChanges": true }))["closed"], doc);
            assert!(a.session().get(kition_pdf_engine::DocId(doc)).is_none());
            assert!(a.session().get(kition_pdf_engine::DocId(other)).is_some());
        }
    }

    #[test]
    fn close_keeps_default_and_boolean_discard_controls() {
        let dir = CloseDir::new();
        let source = std::fs::read(dir.0.join("a.pdf")).unwrap();
        let mut a = auto(&dir.0);
        let other = ok(&mut a, "doc_open", json!({ "path": "b.pdf" }))["doc"].as_u64().unwrap();
        for discard in [None, Some(Value::Null), Some(json!(false)), Some(json!(true))] {
            let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
            let mut args = json!({ "doc": doc });
            if let Some(discard) = discard {
                args["discardChanges"] = discard;
            }
            assert_eq!(ok(&mut a, "doc_close", args)["closed"], doc);
            assert!(a.session().get(kition_pdf_engine::DocId(doc)).is_none());
            assert!(a.session().get(kition_pdf_engine::DocId(other)).is_some());
        }
        let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
        ok(&mut a, "doc_set_info", json!({ "doc": doc, "key": "Title", "value": "Unsaved title" }));
        let before = ok(&mut a, "doc_list", json!({}));
        let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
        let bytes = a.session().get(kition_pdf_engine::DocId(doc)).unwrap().bytes.clone();
        for args in [json!({ "doc": doc }), json!({ "doc": doc, "discardChanges": null }), json!({ "doc": doc, "discardChanges": false })] {
            let error = a.call("doc_close", &args).unwrap_err();
            assert!(matches!(error, ToolError::Failed(ref message) if message.contains("unsaved changes")));
            assert_eq!(ok(&mut a, "doc_list", json!({})), before);
            assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc })), info);
            assert_eq!(a.session().get(kition_pdf_engine::DocId(doc)).unwrap().bytes, bytes);
        }
        assert_eq!(ok(&mut a, "doc_close", json!({ "doc": doc, "discardChanges": true }))["closed"], doc);
        assert!(a.session().get(kition_pdf_engine::DocId(doc)).is_none());
        assert!(a.session().get(kition_pdf_engine::DocId(other)).is_some());
        assert_eq!(std::fs::read(dir.0.join("a.pdf")).unwrap(), source);
    }
}

mod combine_argument_tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    // Own only a newly created directory; the bounded runner provides project-local TMPDIR.
    struct CombineDir(PathBuf);

    impl CombineDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let parent = std::env::temp_dir();
            for _ in 0..128 {
                let serial = NEXT.fetch_add(1, Ordering::Relaxed);
                let path = parent.join(format!("kition-pdf-combine-{}-{serial}", std::process::id()));
                match std::fs::create_dir(&path) {
                    Ok(()) => {
                        let dir = Self(path);
                        std::fs::write(dir.0.join("a.pdf"), fixture(3)).unwrap();
                        std::fs::write(dir.0.join("b.pdf"), fixture(2)).unwrap();
                        return dir;
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                    Err(error) => panic!("creating combine test directory: {error}"),
                }
            }
            panic!("no unused combine test directory after 128 attempts");
        }
    }

    impl Drop for CombineDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn invalid_combine_selectors_preserve_outputs_inputs_and_open_documents() {
        let dir = CombineDir::new();
        let first = std::fs::read(dir.0.join("a.pdf")).unwrap();
        let second = std::fs::read(dir.0.join("b.pdf")).unwrap();
        let sentinel = b"existing destination";
        std::fs::write(dir.0.join("combined.pdf"), sentinel).unwrap();
        let mut a = auto(&dir.0);
        let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
        ok(&mut a, "doc_set_info", json!({ "doc": doc, "key": "Title", "value": "Unsaved title" }));
        ok(&mut a, "doc_open", json!({ "path": "b.pdf" }));
        let list = ok(&mut a, "doc_list", json!({}));
        let info = ok(&mut a, "file.properties", json!({ "doc": doc }));
        let text = page_text(&mut a, doc);
        let bytes = a.session().get(kition_pdf_engine::DocId(doc)).unwrap().bytes.clone();
        for invalid in [json!(1), json!(true), json!({ "page": 1 }), json!(["1"])] {
            for (index, pages) in [json!([invalid, null]), json!([null, invalid])].into_iter().enumerate() {
                for out in ["combined.pdf", "not-created.pdf"] {
                    let error = a.call("doc_combine", &json!({ "paths": ["a.pdf", "b.pdf"], "pages": pages, "out": out, "open": true })).unwrap_err();
                    assert!(
                        matches!(error, ToolError::InvalidArgs(ref message) if message == &format!("pages[{index}] must be a range string or null"))
                    );
                    assert_eq!(std::fs::read(dir.0.join("combined.pdf")).unwrap(), sentinel);
                    assert!(!dir.0.join("not-created.pdf").exists());
                    assert_eq!(ok(&mut a, "doc_list", json!({})), list);
                    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc })), info);
                    assert_eq!(page_text(&mut a, doc), text);
                    assert_eq!(a.session().get(kition_pdf_engine::DocId(doc)).unwrap().bytes, bytes);
                    assert_eq!(std::fs::read(dir.0.join("a.pdf")).unwrap(), first);
                    assert_eq!(std::fs::read(dir.0.join("b.pdf")).unwrap(), second);
                }
            }
        }
        let error = a
            .call("doc_combine", &json!({ "paths": ["missing-a.pdf", "missing-b.pdf"], "pages": [null, false], "out": "not-created.pdf" }))
            .unwrap_err();
        assert!(matches!(error, ToolError::InvalidArgs(ref message) if message == "pages[1] must be a range string or null"));
        assert_eq!(ok(&mut a, "doc_list", json!({})), list);
        assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 3, "no output or staging files are created");
    }

    #[test]
    fn valid_combine_selectors_keep_all_pages_and_selected_order_after_reopen() {
        let dir = CombineDir::new();
        let first = std::fs::read(dir.0.join("a.pdf")).unwrap();
        let second = std::fs::read(dir.0.join("b.pdf")).unwrap();
        let mut a = auto(&dir.0);
        let all = vec!["Page 1", "Page 2", "Page 3", "Page 1", "Page 2"];
        for (pages, expected) in [
            (None, all.clone()),
            (Some(Value::Null), all.clone()),
            (Some(json!([null, null])), all.clone()),
            (Some(json!(["", null])), all),
            (Some(json!(["3, 1", null])), vec!["Page 3", "Page 1", "Page 1", "Page 2"]),
            (Some(json!([null, "2"])), vec!["Page 1", "Page 2", "Page 3", "Page 2"]),
        ] {
            let mut args = json!({ "paths": ["a.pdf", "b.pdf"], "out": "combined.pdf", "open": false });
            if let Some(pages) = pages {
                args["pages"] = pages;
            }
            let result = ok(&mut a, "doc_combine", args);
            assert!(result["bytes"].as_u64().unwrap() > 0);
            assert!(result.get("document").is_none());
            assert!(a.session().docs().is_empty());
            let mut fresh = auto(&dir.0);
            let opened = ok(&mut fresh, "doc_open", json!({ "path": "combined.pdf" }));
            assert_eq!(opened["pages"].as_u64().unwrap(), expected.len() as u64);
            assert_eq!(page_text(&mut fresh, opened["doc"].as_u64().unwrap()), expected);
            assert_eq!(std::fs::read(dir.0.join("a.pdf")).unwrap(), first);
            assert_eq!(std::fs::read(dir.0.join("b.pdf")).unwrap(), second);
        }
    }
}

#[test]
fn command_batch_refuses_more_than_a_thousand_steps() {
    let dir = workdir("batch-cap");
    let mut a = auto(&dir);
    let steps: Vec<Value> = (0..1001).map(|_| json!({"id":"no.such.command"})).collect();
    let err = a.call("command_batch", &json!({"steps": steps})).unwrap_err();
    assert!(err.to_string().contains("at most 1000 steps"), "{err}");
}

#[test]
fn mixed_objects_move_through_tools_with_generation_and_one_undo() {
    let dir = workdir("mixed-object-move");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({"path":"a.pdf"}))["doc"].as_u64().unwrap();
    ok(&mut a, "page.addText", json!({"doc":doc,"page":1,"text":"Added label","frame": { "x": 20, "y": 20, "width": 110, "height": 25 }}));
    ok(&mut a, "doc_save", json!({"doc":doc,"path":"before.pdf"}));
    let inventory = ok(&mut a, "object.list", json!({"doc":doc,"page":1}));
    assert_eq!(inventory["count"], 2);
    let objects: Vec<_> = inventory["objects"].as_array().unwrap().iter().map(|o| json!({"kind":o["kind"],"index":o["index"]})).collect();
    let moved = ok(&mut a, "object.move", json!({"doc":doc,"page":1,"generation":inventory["generation"],"objects":objects,"offset":[18,27]}));
    assert_eq!(moved["moved"], 2);
    let after = ok(&mut a, "object.list", json!({"doc":doc,"page":1}));
    for (old, new) in inventory["objects"].as_array().unwrap().iter().zip(after["objects"].as_array().unwrap()) {
        let (old_corners, new_corners) = (corners(&old["area"]), corners(&new["area"]));
        for i in 0..4 {
            assert!((new_corners[i] - old_corners[i] - if i % 2 == 0 { 18.0 } else { 27.0 }).abs() < 0.02);
        }
        assert_eq!(old["text"], new["text"]);
    }
    assert!(a.call("object.move", &json!({"doc":doc,"page":1,"generation":inventory["generation"],"objects":objects,"offset":[1,1]})).is_err());
    let stable = ok(&mut a, "object.list", json!({"doc":doc,"page":1}));
    assert_eq!(stable, after, "a stale generation cannot edit");
    ok(&mut a, "edit_undo", json!({"doc":doc}));
    assert_eq!(ok(&mut a, "object.list", json!({"doc":doc,"page":1}))["objects"], inventory["objects"]);
    ok(&mut a, "edit_redo", json!({"doc":doc}));
    ok(&mut a, "doc_save", json!({"doc":doc,"path":"moved.pdf"}));
    let reopened = ok(&mut a, "doc_open", json!({"path":"moved.pdf"}))["doc"].as_u64().unwrap();
    assert_eq!(ok(&mut a, "object.list", json!({"doc":reopened,"page":1}))["objects"], after["objects"]);
    assert!(page_text(&mut a, reopened)[0].contains("Added label"));
}

#[test]
fn object_move_rejects_invalid_nested_references_without_any_change() {
    let dir = workdir("object-move-refusals");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({"path":"a.pdf"}))["doc"].as_u64().unwrap();
    let before = ok(&mut a, "object.list", json!({"doc":doc,"page":1}));
    for objects in [
        json!([]),
        json!([{"kind":"text","index":0}]),
        json!([{"kind":"path","index":1}]),
        json!([{"kind":"text","index":1,"extra":true}]),
        json!([{"kind":"text","index":1.5}]),
        json!([{"kind":"text","index":1},{"kind":"text","index":1}]),
        json!([{"kind":"text","index":1},{"kind":"image","index":99}]),
        json!(vec![json!({"kind":"text","index":1}); 1001]),
    ] {
        assert!(a.call("object.move", &json!({"doc":doc,"page":1,"objects":objects,"offset":[10,20]})).is_err());
        assert_eq!(ok(&mut a, "object.list", json!({"doc":doc,"page":1})), before);
    }
    for offset in [json!([0, 0]), json!([1]), json!([1, 2, 3]), json!(["1", 2]), json!([1e30, 1])] {
        assert!(a.call("object.move", &json!({"doc":doc,"page":1,"objects":[{"kind":"text","index":1}],"offset":offset})).is_err());
        assert_eq!(ok(&mut a, "object.list", json!({"doc":doc,"page":1})), before);
    }
}

#[test]
fn a_deleted_image_is_not_kept_by_reduce_or_optimize() {
    let dir = workdir("deleted-image");
    let (w, h) = (600u32, 400u32);
    let px: Vec<u8> = (0..w * h).flat_map(|i| [(i % w * 255 / w) as u8 ^ (i & 7) as u8, (i / w * 255 / h) as u8, 128]).collect();
    let mut photo = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut photo, w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&px).unwrap();
    }
    std::fs::write(dir.join("photo.png"), photo).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "file.new", json!({ "from": "images", "paths": ["photo.png"] }))["doc"].as_u64().unwrap();
    ok(&mut a, "image.delete", json!({ "doc": doc, "page": 1, "image": 1 }));
    assert_eq!(ok(&mut a, "page.listImages", json!({ "doc": doc, "page": 1 }))["count"], 0);
    // The page is blank, so the copies are tiny: the picture's data is not carried along.
    let r = ok(&mut a, "doc_optimize", json!({ "doc": doc, "path": "optimized.pdf" }));
    assert_eq!(r["unusedXObjects"], 1, "{r}");
    assert!(r["sizeAfter"].as_u64().unwrap() < 4_000, "{r}");
    let r = ok(&mut a, "doc_reduce", json!({ "doc": doc, "path": "reduced.pdf" }));
    assert!(r["sizeAfter"].as_u64().unwrap() < 4_000, "{r}");
    let reopened = ok(&mut a, "doc_open", json!({ "path": "reduced.pdf" }));
    assert_eq!(reopened["pages"], 1);
}

/// A two-page PDF with the same three-row table ("Name Qty / Apple 12 / Pear 7"); the second
/// page is turned with /Rotate 90.
fn table_pdf() -> Vec<u8> {
    let body = "BT /F1 12 Tf 20 250 Td (Name) Tj 130 0 Td (Qty) Tj -130 -20 Td (Apple) Tj 130 0 Td (12) Tj -130 -20 Td (Pear) Tj 130 0 Td (7) Tj ET";
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [4 0 R 5 0 R] /Count 2 /MediaBox [0 0 300 300] >>".to_string(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Contents 6 0 R /Resources << /Font << /F1 3 0 R >> >> >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /Rotate 90 /Contents 6 0 R /Resources << /Font << /F1 3 0 R >> >> >>".to_string(),
        format!("<< /Length {} >>\nstream\n{body}\nendstream", body.len()),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

/// `text.extract` with `area` takes what Column select takes, in the displayed-page
/// coordinates `text.find` reports, on upright and turned pages alike.
#[test]
fn text_extract_with_a_rect_takes_one_column() {
    let dir = workdir("column");
    std::fs::write(dir.join("table.pdf"), table_pdf()).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "table.pdf" }))["doc"].as_u64().unwrap();
    let reading = ok(&mut a, "text.extract", json!({ "doc": doc, "pages": [1] }));
    assert_eq!(reading["pages"][0]["text"], "Name\nApple\nPear\nQty\n12\n7", "reading order is column by column");

    for page in [1u64, 2] {
        // The box around "Qty" and "7", as text.find reports them on this page.
        let rect_of = |a: &mut Automation, q: &str| -> [f64; 4] {
            let found = ok(a, "text.find", json!({ "doc": doc, "text": q }));
            let m = found["matches"].as_array().unwrap().iter().find(|m| m["page"] == page).unwrap().clone();
            let r: Vec<f64> = corners(&m["areas"][0]);
            [r[0], r[1], r[2], r[3]]
        };
        let (qty, seven) = (rect_of(&mut a, "Qty"), rect_of(&mut a, "7"));
        let rect = [qty[0].min(seven[0]) - 2.0, qty[1].min(seven[1]) - 2.0, qty[2].max(seven[2]) + 2.0, qty[3].max(seven[3]) + 2.0];
        let area = json!({ "x": rect[0], "y": rect[1], "width": rect[2] - rect[0], "height": rect[3] - rect[1] });
        let column = ok(&mut a, "text.extract", json!({ "doc": doc, "pages": [page], "area": area }));
        assert_eq!(column["pages"][0]["text"], "Qty\n12\n7", "page {page}, area {area}");
    }

    // The whole table, row by row with tab-separated cells (upright page).
    let all = ok(&mut a, "text.extract", json!({ "doc": doc, "pages": [1], "area": { "x": 0, "y": 0, "width": 300, "height": 300 } }));
    assert_eq!(all["pages"][0]["text"], "Name\tQty\nApple\t12\nPear\t7");
    // Nothing inside: empty text, not an error.
    let none = ok(&mut a, "text.extract", json!({ "doc": doc, "pages": [1], "area": { "x": 0, "y": 0, "width": 5, "height": 5 } }));
    assert_eq!(none["pages"][0]["text"], "");
    // An area that is not {x, y, width, height} of numbers is refused.
    for bad in [json!({ "x": 1, "y": 2, "width": 3 }), json!("0 0 1 1"), json!({ "x": 0, "y": 0, "width": "a", "height": 1 }), json!([0, 0, 1, 1])] {
        let e = a.call("text.extract", &json!({ "doc": doc, "area": bad })).unwrap_err();
        assert!(matches!(e, ToolError::InvalidArgs(_)), "{bad}: {e}");
    }
}

/// The JSON a tool answered (its first content).
fn json_of(content: Vec<Content>) -> Value {
    match content.into_iter().next() {
        Some(Content::Json(v)) => v,
        other => panic!("expected JSON, got {other:?}"),
    }
}

#[test]
fn file_tools_run_on_lent_bytes_and_give_back_what_they_write() {
    // No root and no folder: every file of this test is lent or given back, none is on a disk.
    let mut a = Automation::new().with_clock(|| 1_700_000_000);
    let (opened, written) = a.call_with_files("doc_open", &json!({ "path": "in/a.pdf" }), vec![("in/a.pdf".into(), fixture(3))]).unwrap();
    assert!(written.is_empty());
    let doc = json_of(opened)["doc"].as_u64().unwrap();
    // Pages from another file, lent under its name.
    let (_, written) =
        a.call_with_files("page_insert_file", &json!({ "doc": doc, "path": "b.pdf", "at": 4 }), vec![("b.pdf".into(), fixture(2))]).unwrap();
    assert!(written.is_empty());
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 2", "Page 3", "Page 1", "Page 2"]);
    // An extract is a file given back, not another document of the session.
    let (answer, written) = a.call_with_files("page_extract", &json!({ "doc": doc, "pages": [2, 4] }), Vec::new()).unwrap();
    let answer = json_of(answer);
    assert!(answer.get("document").is_none(), "{answer}");
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].0, "a.pdf (extract).pdf");
    assert!(written[0].1.starts_with(b"%PDF-"));
    assert_eq!(ok(&mut a, "doc_list", json!({}))["documents"].as_array().unwrap().len(), 1);
    // Separate files in a folder, each given back under its name there.
    let (_, written) = a.call_with_files("doc_split", &json!({ "doc": doc, "every": 2, "folder": "parts" }), Vec::new()).unwrap();
    let names: Vec<&str> = written.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names.iter().all(|name| name.starts_with("parts/") && name.ends_with(".pdf")), "{names:?}");
    assert!(!Path::new("parts").exists(), "nothing was written to the disk");
    // A name that climbs out, an absolute one, or one nothing was lent under: refused, nothing changed.
    for path in ["../b.pdf", "/etc/hosts", "missing.pdf"] {
        let refused = a.call_with_files("page_insert_file", &json!({ "doc": doc, "path": path, "at": 1 }), Vec::new());
        assert!(refused.is_err(), "{path}");
    }
    assert!(a.call_with_files("doc_open", &json!({ "path": "x.pdf" }), vec![("x.pdf".into(), vec![]), ("./x.pdf".into(), vec![])]).is_err());
    assert_eq!(page_text(&mut a, doc).len(), 5);
}

/// A batch longer than the undo history is still one step, and still all or nothing.
#[test]
fn a_long_batch_is_one_undo_step_and_all_or_nothing() {
    let dir = workdir("long-batch");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let rotation = |a: &mut Automation| ok(a, "file.properties", json!({ "doc": doc }))["pages"][0]["rotation"].clone();
    let turn = json!({ "command": "page.rotate", "params": { "pages": [1], "degrees": 90 } });
    let mut steps = vec![turn.clone(); 121];
    steps.push(json!({ "command": "page.delete", "params": { "pages": [99] } }));
    let refused = a.call("edit.batch", &json!({ "doc": doc, "steps": steps }));
    assert!(matches!(&refused, Err(ToolError::Failed(e)) if e.contains("step 122")), "{refused:?}");
    assert_eq!(rotation(&mut a), 0, "nothing changed");
    assert_eq!(a.session().get(kition_pdf_engine::DocId(doc)).unwrap().can_undo(), None);
    let done = ok(&mut a, "edit.batch", json!({ "doc": doc, "steps": vec![turn.clone(); 121], "label": "Turn" }));
    assert_eq!(done["document"]["undo"], "Turn");
    assert_eq!(rotation(&mut a), 90);
    ok(&mut a, "edit_undo", json!({ "doc": doc }));
    assert_eq!(rotation(&mut a), 0);
    assert_eq!(a.session().get(kition_pdf_engine::DocId(doc)).unwrap().can_undo(), None, "one step");
    // The history goes on being as long as it was: the oldest of many single edits go.
    for _ in 0..105 {
        ok(&mut a, "page.rotate", json!({ "doc": doc, "pages": [1], "degrees": 90 }));
    }
    ok(&mut a, "edit.batch", json!({ "doc": doc, "steps": vec![turn; 3] }));
    let mut undone = 0;
    while a.call("edit_undo", &json!({ "doc": doc })).is_ok() {
        undone += 1;
    }
    assert_eq!(undone, 100);
}

/// A step that is several edits itself, as an image turned and moved, ends inside the batch: the
/// batch stays all or nothing however many steps follow it.
#[test]
fn a_long_batch_that_edits_an_image_is_all_or_nothing() {
    let dir = workdir("long-image-batch");
    let drawing = "q 50 0 0 50 10 100 cm /Im0 Do Q";
    let picture = pdf(&[
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /XObject << /Im0 5 0 R >> >> >>".to_vec(),
        format!("<< /Length {} >>\nstream\n{drawing}\nendstream", drawing.len()).into_bytes(),
        b"<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceGray /Filter /ASCIIHexDecode /Length 3 >>\nstream\n80>\nendstream".to_vec(),
    ]);
    std::fs::write(dir.join("picture.pdf"), picture).unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "picture.pdf" }))["doc"].as_u64().unwrap();
    let state = |a: &mut Automation| {
        let rotation = ok(a, "file.properties", json!({ "doc": doc }))["pages"][0]["rotation"].clone();
        (rotation, ok(a, "page.listImages", json!({ "doc": doc, "page": 1 }))["images"].clone())
    };
    let before = state(&mut a);
    let image = json!({ "page": 1, "image": 1, "rotation": 90, "frame": { "x": 100, "y": 20, "width": 40, "height": 40 } });
    let mut steps = vec![json!({ "command": "image.edit", "params": image })];
    steps.extend(vec![json!({ "command": "page.rotate", "params": { "pages": [1], "degrees": 90 } }); 101]);
    let refused = steps.iter().cloned().chain([json!({ "command": "page.delete", "params": { "pages": [99] } })]).collect::<Vec<_>>();
    let refused = a.call("edit.batch", &json!({ "doc": doc, "steps": refused }));
    assert!(matches!(&refused, Err(ToolError::Failed(e)) if e.contains("step 103")), "{refused:?}");
    assert_eq!(state(&mut a), before, "nothing changed");
    ok(&mut a, "edit.batch", json!({ "doc": doc, "steps": steps }));
    assert_ne!(state(&mut a), before);
    ok(&mut a, "edit_undo", json!({ "doc": doc }));
    assert_eq!(state(&mut a), before, "one step");
    assert_eq!(a.session().get(kition_pdf_engine::DocId(doc)).unwrap().can_undo(), None);
}

#[test]
fn a_batch_is_one_undo_step_and_all_or_nothing() {
    let dir = workdir("batch");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let steps = json!([
        { "command": "page.rotate", "params": { "pages": [1], "degrees": 90 } },
        { "command": "comment.add", "params": { "page": 2, "kind": "note", "at": [20, 20], "body": "Batched" } },
        { "command": "page.delete", "params": { "pages": [3] } },
    ]);
    let done = ok(&mut a, "edit.batch", json!({ "doc": doc, "steps": steps, "label": "Tidy up" }));
    assert_eq!(done["steps"].as_array().unwrap().len(), 3);
    assert_eq!(done["document"]["pages"], 2);
    assert_eq!(done["document"]["undo"], "Tidy up");
    // One undo takes the three back.
    let undone = ok(&mut a, "edit_undo", json!({ "doc": doc }));
    assert_eq!(undone["undone"], "Tidy up");
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 2", "Page 3"]);
    assert!(ok(&mut a, "comment.list", json!({ "doc": doc }))["threads"].as_array().unwrap().is_empty());
    assert!(a.session().get(kition_pdf_engine::DocId(doc)).unwrap().can_undo().is_none());
    // And one redo brings them all.
    ok(&mut a, "edit_redo", json!({ "doc": doc }));
    assert_eq!(page_text(&mut a, doc), ["Page 1", "Page 2"]);
    ok(&mut a, "edit_undo", json!({ "doc": doc }));

    // A step that fails takes back the ones before it and leaves no step.
    let failing = json!([
        { "command": "page.rotate", "params": { "pages": [1], "degrees": 90 } },
        { "command": "page.delete", "params": { "pages": [99] } },
    ]);
    let refused = a.call("edit.batch", &json!({ "doc": doc, "steps": failing }));
    assert!(matches!(&refused, Err(ToolError::Failed(e)) if e.contains("step 2")), "{refused:?}");
    let state = a.session().get(kition_pdf_engine::DocId(doc)).unwrap();
    assert_eq!(state.can_undo(), None, "the failed batch left no step");
    assert_eq!(state.can_redo(), Some("Tidy up"), "the redo step from before is kept");
    assert_eq!(ok(&mut a, "file.properties", json!({ "doc": doc }))["pages"][0]["rotation"], 0);

    // Steps that are not edits of this document are refused before anything runs.
    for step in [
        json!({ "command": "edit.undo" }),
        json!({ "command": "doc_save" }),
        json!({ "command": "edit.batch", "params": { "steps": [] } }),
        json!({ "command": "page.rotate", "params": { "doc": doc + 1, "degrees": 90 } }),
        json!({ "command": "no.such" }),
    ] {
        assert!(matches!(a.call("edit.batch", &json!({ "doc": doc, "steps": [step.clone()] })), Err(ToolError::InvalidArgs(_))), "{step}");
    }
    assert!(a.call("edit.batch", &json!({ "doc": doc, "steps": [] })).is_err());
}

#[test]
fn find_gives_the_text_around_each_match_when_asked() {
    let dir = workdir("find-context");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let found = ok(&mut a, "text.find", json!({ "doc": doc, "text": "2", "context": 3 }));
    let one = &found["matches"][0];
    assert_eq!((one["page"].as_u64(), one["before"].as_str(), one["after"].as_str()), (Some(2), Some("ge "), Some("")), "{found}");
    let plain = ok(&mut a, "text.find", json!({ "doc": doc, "text": "2" }));
    assert!(plain["matches"][0].get("before").is_none(), "no context unless asked");
    // More than 80 characters asked for are 80 at most.
    let wide = ok(&mut a, "text.find", json!({ "doc": doc, "text": "2", "context": 500 }));
    assert!(wide["matches"][0]["before"].as_str().unwrap().chars().count() <= 80, "{wide}");
}

/// A comment's and a form field's frame, as comment.list and form.listFields read it, goes back
/// unchanged to the command that sets it and reads back the same.
#[test]
fn frames_read_back_go_back_unchanged() {
    let dir = workdir("frame-round-trip");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let frame = json!({ "x": 12.5, "y": 30.25, "width": 61.75, "height": 40 });
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "rectangle", "frame": frame }));
    ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": 120, "width": 160.5, "height": 22 }, "name": "City" }),
    );

    let thread = ok(&mut a, "comment.list", json!({ "doc": doc }))["threads"][0].clone();
    assert_eq!(corners(&thread["frame"]), corners(&frame), "{thread}");
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": thread["id"], "frame": thread["frame"] }));
    assert_eq!(ok(&mut a, "comment.list", json!({ "doc": doc }))["threads"][0]["frame"], thread["frame"]);

    let field = ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"][0].clone();
    assert_eq!(field["frame"], json!({ "x": 20.0, "y": 120.0, "width": 160.5, "height": 22.0 }), "{field}");
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "City", "frame": field["frame"] }));
    let again = ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"][0].clone();
    assert_eq!((&again["frame"], &again["widgets"][0]["frame"]), (&field["frame"], &field["frame"]));

    // The old corner array is refused with how to write the frame.
    let e = a.call("comment.edit", &json!({ "doc": doc, "id": thread["id"], "frame": [10, 10, 60, 40] })).unwrap_err();
    assert!(matches!(&e, ToolError::InvalidArgs(m) if m.contains("width")), "{e}");
}

/// What the kit writes as an arrow reads back as an arrow, whatever its line endings, also after a
/// save; a line with an open arrow at its end stays a line.
#[test]
fn arrows_read_back_as_arrows_whatever_their_endings() {
    let dir = workdir("arrow-kind");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let line = |a: &mut Automation, kind: &str, y: f64, endings: Option<Value>| {
        let mut args = json!({ "doc": doc, "page": 1, "kind": kind, "from": [20, y], "to": [150, y] });
        if let Some(endings) = endings {
            args["endings"] = endings;
        }
        ok(a, "comment.add", args);
    };
    line(&mut a, "arrow", 20.0, None);
    line(&mut a, "arrow", 50.0, Some(json!(["circle", "closedArrow"])));
    line(&mut a, "line", 80.0, Some(json!(["none", "openArrow"])));
    let kinds = |a: &mut Automation| -> Vec<String> {
        ok(a, "comment.list", json!({ "doc": doc }))["threads"].as_array().unwrap().iter().map(|t| t["kind"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(kinds(&mut a), ["arrow", "arrow", "line"]);
    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "arrows.pdf" }));
    let re = ok(&mut a, "doc_open", json!({ "path": "arrows.pdf" }))["doc"].as_u64().unwrap();
    let listed = ok(&mut a, "comment.list", json!({ "doc": re }))["threads"].clone();
    let kinds: Vec<&str> = listed.as_array().unwrap().iter().map(|t| t["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, ["arrow", "arrow", "line"], "{listed}");
}

/// A one-page 200×300 pt PDF whose annotations are `annots` (each an annotation dictionary).
fn fixture_with_annotations(annots: &[&str]) -> Vec<u8> {
    let first = 6;
    let refs: Vec<String> = (0..annots.len()).map(|i| format!("{} 0 R", first + i)).collect();
    let mut objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [4 0 R] /Count 1 /MediaBox [0 0 200 300] >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /Contents 5 0 R /Resources << /Font << /F1 3 0 R >> >> /Annots [{}] >>", refs.join(" ")),
        "<< /Length 0 >>\nstream\n\nendstream".into(),
    ];
    objs.extend(annots.iter().map(|a| a.to_string()));
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    out
}

/// A grey and a CMYK annotation colour read back as they are written: comment.list reads them in
/// the shared colour type, comment.edit takes them back unchanged, and the saved file keeps their
/// colour space.
#[test]
fn grey_and_cmyk_colours_read_back_as_written() {
    let dir = workdir("colour-round-trip");
    std::fs::write(
        dir.join("colours.pdf"),
        fixture_with_annotations(&[
            "<< /Type /Annot /Subtype /Square /Rect [20 200 120 260] /P 4 0 R /C [0.5] /IC [0 0.25 0.5 0.1] /BS << /W 2 >> >>",
            "<< /Type /Annot /Subtype /Line /Rect [10 90 190 110] /P 4 0 R /L [20 100 180 100] /C [0 0.5 1 0] /BS << /W 2 >> >>",
        ]),
    )
    .unwrap();
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "colours.pdf" }))["doc"].as_u64().unwrap();
    let colours = |a: &mut Automation, doc: u64| -> Vec<(Value, Value)> {
        ok(a, "comment.list", json!({ "doc": doc }))["threads"].as_array().unwrap().iter().map(|t| (t["color"].clone(), t["fill"].clone())).collect()
    };
    let read = colours(&mut a, doc);
    assert_eq!(
        read,
        [(json!({ "gray": 0.5 }), json!({ "cmyk": [0, 0.25, 0.5, 0.1] })), (json!({ "cmyk": [0, 0.5, 1, 0] }), Value::Null)],
        "the colours in the colour space the file writes them in"
    );
    let threads = ok(&mut a, "comment.list", json!({ "doc": doc }))["threads"].clone();
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": threads[0]["id"], "color": threads[0]["color"], "fill": threads[0]["fill"] }));
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": threads[1]["id"], "color": threads[1]["color"] }));
    assert_eq!(colours(&mut a, doc), read, "written back unchanged");

    // A colour written in another colour space reads back in that one.
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": threads[1]["id"], "color": { "gray": 0.25 } }));
    assert_eq!(colours(&mut a, doc)[1].0, json!({ "gray": 0.25 }));
    ok(&mut a, "comment.edit", json!({ "doc": doc, "id": threads[1]["id"], "color": threads[1]["color"] }));

    ok(&mut a, "doc_save", json!({ "doc": doc, "path": "colours-saved.pdf" }));
    let saved = ok(&mut a, "doc_open", json!({ "path": "colours-saved.pdf" }))["doc"].as_u64().unwrap();
    assert_eq!(colours(&mut a, saved), read, "the saved file keeps each colour's colour space");
}

/// A link's frame and colour read by link.list go back unchanged to link.edit, a form field's
/// alignment read by form.listFields goes back to form.setProps, a comment's review state read by
/// comment.list goes back to comment.setReviewState, and an item content.list reads goes back to
/// content.set: the document reads the same afterwards.
#[test]
fn values_read_back_go_back_unchanged() {
    let dir = workdir("value-round-trip");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();

    // A link: frame and colour (a grey one keeps its colour space).
    ok(
        &mut a,
        "link.add",
        json!({ "doc": doc, "page": 1, "frame": { "x": 20, "y": 40.5, "width": 80, "height": 18.25 }, "url": "https://example.org", "border": true, "color": { "gray": 0.4 } }),
    );
    let link = ok(&mut a, "link.list", json!({ "doc": doc }))["links"][0].clone();
    assert_eq!(
        (&link["frame"], &link["color"]),
        (&json!({ "x": 20.0, "y": 40.5, "width": 80.0, "height": 18.25 }), &json!({ "gray": 0.4 })),
        "{link}"
    );
    ok(&mut a, "link.edit", json!({ "doc": doc, "page": 1, "index": link["index"], "frame": link["frame"], "color": link["color"] }));
    assert_eq!(ok(&mut a, "link.list", json!({ "doc": doc }))["links"][0], link);

    // A form field's alignment.
    ok(
        &mut a,
        "form.addField",
        json!({ "doc": doc, "page": 1, "kind": "text", "frame": { "x": 20, "y": 120, "width": 160, "height": 22 }, "name": "City" }),
    );
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "City", "align": "center" }));
    let field = ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"][0].clone();
    assert_eq!(field["align"], json!("center"), "{field}");
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "City", "align": field["align"] }));
    assert_eq!(ok(&mut a, "form.listFields", json!({ "doc": doc }))["fields"][0], field);

    // A comment's review state.
    ok(&mut a, "comment.add", json!({ "doc": doc, "page": 2, "kind": "note", "at": [30, 30], "body": "Check" }));
    let id = thread_id(&mut a, doc, 2, 1);
    ok(&mut a, "comment.setReviewState", json!({ "doc": doc, "id": id, "reviewState": "accepted" }));
    let thread = |a: &mut Automation| {
        ok(a, "comment.list", json!({ "doc": doc }))["threads"].as_array().unwrap().iter().find(|t| t["page"] == 2).cloned().unwrap()
    };
    let before = thread(&mut a);
    assert_eq!(before["reviewState"], json!("accepted"), "{before}");
    ok(&mut a, "comment.setReviewState", json!({ "doc": doc, "id": id, "reviewState": before["reviewState"] }));
    assert_eq!(thread(&mut a)["reviewState"], before["reviewState"]);

    // Added content: an item's frame, and an image's rotation and flips, written back change
    // nothing.
    let mut png = Vec::new();
    {
        let mut enc = png::Encoder::new(&mut png, 40, 20);
        enc.set_color(png::ColorType::Rgb);
        let mut w = enc.write_header().unwrap();
        w.write_image_data(&[200u8; 2400]).unwrap();
    }
    std::fs::write(dir.join("logo.png"), png).unwrap();
    ok(&mut a, "page.addText", json!({ "doc": doc, "page": 3, "at": [20, 40], "text": "Hello", "fontSize": 14 }));
    ok(&mut a, "page_add_image", json!({ "doc": doc, "page": 3, "path": "logo.png", "frame": { "x": 60, "y": 120, "width": 80, "height": 40 } }));
    let items = |a: &mut Automation| -> Vec<Value> {
        ok(a, "content.list", json!({ "doc": doc }))["items"].as_array().unwrap().iter().filter(|i| i["page"] == 3).cloned().collect()
    };
    let image_index = items(&mut a).iter().find(|i| i["kind"] == "image").map(|i| i["index"].clone()).unwrap();
    ok(&mut a, "content.set", json!({ "doc": doc, "page": 3, "index": image_index, "rotation": 90, "flipH": true }));
    let listed = items(&mut a);
    let text = listed.iter().find(|i| i["kind"] == "text").cloned().unwrap_or_else(|| panic!("{listed:?}"));
    let image = listed.iter().find(|i| i["kind"] == "image").cloned().unwrap_or_else(|| panic!("{listed:?}"));
    assert_eq!((&image["rotation"], &image["flipH"], &image["flipV"]), (&json!(90), &json!(true), &json!(false)), "{image}");
    ok(&mut a, "content.set", json!({ "doc": doc, "page": 3, "index": text["index"], "frame": text["frame"] }));
    assert_eq!(items(&mut a), listed, "a text item's frame written back");
    ok(
        &mut a,
        "content.set",
        json!({ "doc": doc, "page": 3, "index": image["index"], "frame": image["frame"], "rotation": image["rotation"], "flipH": image["flipH"], "flipV": image["flipV"] }),
    );
    assert_eq!(items(&mut a), listed, "an image's frame, rotation and flips written back");
}

/// `form.fill` follows the fields protocol: each value is of its field's value kind (one JSON
/// form each), keys are field names matched exactly, and the answer is the receipt: what was
/// written, the keys that name no field, the fields given nothing, the required fields still
/// empty, and each refused value with its reason. A refused value leaves the others to be written.
#[test]
fn filling_a_form_answers_the_receipt() {
    let dir = workdir("receipt");
    let mut a = auto(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "a.pdf" }))["doc"].as_u64().unwrap();
    let frame = |y: i64| json!({ "x": 20, "y": y, "width": 160, "height": 20 });
    let options = |values: &[&str]| values.iter().map(|v| json!({ "value": v, "label": v.to_uppercase() })).collect::<Vec<_>>();
    for (i, (kind, name, more)) in [
        ("text", "name", json!({})),
        ("text", "notes", json!({})),
        ("text", "amount", json!({})),
        ("text", "locked", json!({})),
        ("date", "Date1", json!({})),
        ("checkbox", "agree", json!({})),
        ("comboBox", "colour", json!({ "options": options(&["r", "g"]) })),
        ("listBox", "tags", json!({ "options": options(&["a", "b", "c"]), "multiSelect": true })),
        ("button", "Button1", json!({ "caption": "Go" })),
        ("signature", "Signature1", json!({})),
        ("image", "Image1", json!({})),
    ]
    .into_iter()
    .enumerate()
    {
        let mut args = json!({ "doc": doc, "page": 1, "kind": kind, "name": name, "frame": frame(20 + 30 * i as i64) });
        args.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        ok(&mut a, "form.addField", args);
    }
    for export in ["S", "L"] {
        ok(
            &mut a,
            "form.addField",
            json!({ "doc": doc, "page": 1, "kind": "radio", "group": "size", "export": export, "frame": { "x": if export == "S" { 200 } else { 230 }, "y": 20, "width": 14, "height": 14 } }),
        );
    }
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "name", "required": true, "maxLength": 5, "label": "Your name" }));
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "amount", "format": { "kind": "number", "decimals": 2, "currency": "" } }));
    ok(&mut a, "form.setProps", json!({ "doc": doc, "field": "locked", "readOnly": true }));

    // What each field is and takes.
    let listed = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    let field = |listed: &Value, name: &str| {
        listed["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap_or_else(|| panic!("{name}: {listed}")).clone()
    };
    for (name, kind, value_kind) in [
        ("name", "text", json!("text")),
        ("amount", "text", json!("number")),
        ("Date1", "date", json!("date")),
        ("agree", "checkbox", json!("boolean")),
        ("size", "radio", json!("choice")),
        ("colour", "comboBox", json!("choice")),
        ("tags", "listBox", json!("choices")),
        ("Image1", "image", json!("image")),
        ("Button1", "button", Value::Null),
        ("Signature1", "signature", Value::Null),
    ] {
        let f = field(&listed, name);
        assert_eq!((f["kind"].as_str(), &f["valueKind"]), (Some(kind), &value_kind), "{f}");
    }
    assert_eq!(field(&listed, "name")["label"], "Your name");
    assert_eq!(field(&listed, "size")["options"], json!([{ "value": "S", "label": "S" }, { "value": "L", "label": "L" }]));
    assert_eq!(field(&listed, "colour")["options"], json!([{ "value": "r", "label": "R" }, { "value": "g", "label": "G" }]));
    assert!(field(&listed, "Button1").get("value").is_none(), "a button takes no value");

    let missing = format!("kition-asset:{}", "0".repeat(64));
    let r = ok(
        &mut a,
        "form.fill",
        json!({ "doc": doc, "values": {
            "name": "Ada Lovelace",
            "amount": 12.5,
            "locked": "x",
            "Date1": "2026-12-18",
            "agree": true,
            "size": "L",
            "colour": "Blue",
            "tags": ["a", "c"],
            "Button1": "x",
            "Signature1": "x",
            "Image1": { "asset": missing, "mime": "image/png" },
            "nope": "x",
        } }),
    );
    let sorted = |v: &Value| {
        let mut list: Vec<String> = v.as_array().unwrap_or_else(|| panic!("{r}")).iter().map(|x| x.as_str().unwrap().to_owned()).collect();
        list.sort();
        list
    };
    assert_eq!(sorted(&r["entered"]), ["Date1", "agree", "amount", "size", "tags"], "{r}");
    assert_eq!(sorted(&r["unmatched"]), ["nope"], "{r}");
    assert_eq!(sorted(&r["omitted"]), ["notes"], "{r}");
    assert_eq!(sorted(&r["requiredEmpty"]), ["name"], "{r}");
    let mut rejected: Vec<(String, String)> = r["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (x["name"].as_str().unwrap().to_owned(), x["reason"].as_str().unwrap().to_owned()))
        .collect();
    rejected.sort();
    let want = [
        ("Button1", "noValue"),
        ("Image1", "missingAsset"),
        ("Signature1", "noValue"),
        ("colour", "notAnOption"),
        ("locked", "locked"),
        ("name", "tooLong"),
    ];
    assert_eq!(rejected, want.map(|(n, w)| (n.to_owned(), w.to_owned())), "{r}");
    assert_eq!(r["undo"], "Fill in form", "what was taken is one undo step");

    // The values read back in their kinds.
    let listed = ok(&mut a, "form.listFields", json!({ "doc": doc }));
    for (name, value) in
        [("Date1", json!("2026-12-18")), ("amount", json!(12.5)), ("agree", json!(true)), ("size", json!("L")), ("tags", json!(["a", "c"]))]
    {
        assert_eq!(field(&listed, name)["value"], value, "{name}");
    }
    assert_eq!(field(&listed, "Date1")["display"], "12/18/2026", "shown in the field's own format");

    // One JSON form per kind: anything else is wrongKind (a label is not an option's value).
    let r = ok(
        &mut a,
        "form.fill",
        json!({ "doc": doc, "values": { "agree": "yes", "amount": "12.5", "Date1": "12/18/2026", "size": ["L"], "tags": "a", "Image1": "photo.png", "colour": "R", "name": "Ada" } }),
    );
    let mut rejected: Vec<(String, String)> = r["rejected"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| (x["name"].as_str().unwrap().to_owned(), x["reason"].as_str().unwrap().to_owned()))
        .collect();
    rejected.sort();
    let want = [
        ("Date1", "wrongKind"),
        ("Image1", "wrongKind"),
        ("agree", "wrongKind"),
        ("amount", "wrongKind"),
        ("colour", "notAnOption"),
        ("size", "wrongKind"),
        ("tags", "wrongKind"),
    ];
    assert_eq!(rejected, want.map(|(n, w)| (n.to_owned(), w.to_owned())), "{r}");
    assert_eq!((sorted(&r["entered"]), sorted(&r["requiredEmpty"])), (vec!["name".to_owned()], Vec::<String>::new()), "{r}");
    // Nothing taken: nothing written, and still a receipt.
    let r = ok(&mut a, "form.fill", json!({ "doc": doc, "values": { "nope": 1 } }));
    assert_eq!((&r["entered"], &r["unmatched"]), (&json!([]), &json!(["nope"])), "{r}");
}
