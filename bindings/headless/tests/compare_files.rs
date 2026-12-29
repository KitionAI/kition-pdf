//! `file.compare` and `file.compareMark` through the agent's tools: the older version is another file
//! of the workspace, named by its path, which the host reads and lends the kit. They took the number
//! of another open document, which an agent has none of: the file was compared with itself and
//! answered as identical.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::*;
use kition_kit::KitDocument;
use kition_kits::tools::CallOptions;
use kition_pdf_kit::PdfDocument;
use serde_json::json;

/// Two pages, the second with `text`.
fn two_pages(text: &str) -> Vec<u8> {
    let mut doc = PdfDocument::create(FILE, 612, 792).unwrap();
    doc.execute("page.insertBlank", json!({ "at": 2 })).unwrap();
    doc.execute("page.addText", json!({ "page": 2, "at": [72, 60], "text": text })).unwrap();
    doc.save(None).unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_is_compared_with_an_older_version_in_the_workspace() {
    let f = Fixture::from_bytes(&two_pages("The box holds 950 beads. Lids are included."), CallOptions::default());
    let older = two_pages("The box holds 900 beads. Lids are not included.");
    std::fs::create_dir_all(f.workspace.join("old")).unwrap();
    std::fs::write(f.workspace.join("old/older.pdf"), &older).unwrap();
    std::fs::write(f.workspace.join("notes.txt"), "no PDF").unwrap();
    let (seen, _) = f.inspect().await;
    let page = seen["pages"][1]["id"].clone();

    let answer = f.ok("run", json!({ "steps": [step("file.compare", json!({ "path": "old/older.pdf" }))] })).await;
    let result = &answer["completed"][0]["result"];
    assert_eq!(result["identical"], false, "{answer}");
    assert_eq!((result["replaced"].as_u64(), result["deleted"].as_u64()), (Some(1), Some(1)), "{answer}");
    let change = &result["changes"][0];
    assert_eq!((&change["old"]["text"], &change["new"]["text"]), (&json!("900"), &json!("950")), "{answer}");
    // Where: this file's page by its id, the older file's by its place there.
    assert_eq!((&change["new"]["page"], &change["old"]["pageNumber"], change["old"].get("page")), (&page, &json!(2), None), "{answer}");

    let before = std::fs::read(f.file()).unwrap();
    for params in [
        json!({ "other": 1 }),
        json!({}),
        json!({ "path": "absent.pdf" }),
        json!({ "path": "notes.txt" }),
        json!({ "path": "../older.pdf" }),
        json!({ "path": "/etc/hosts" }),
    ] {
        for command in ["file.compare", "file.compareMark"] {
            f.refused("run", json!({ "steps": [step(command, params.clone())] })).await;
        }
    }
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "a refused comparison changes nothing");

    let marked = f.ok("run", json!({ "steps": [step("file.compareMark", json!({ "path": "old/older.pdf" }))] })).await;
    assert_eq!(marked["completed"][0]["result"]["ids"].as_array().map(Vec::len), Some(2), "{marked}");
    // Which of the two it answers, one comment or several, its schema says.
    let offered = PdfDocument::open(FILE, &older).unwrap().agent_commands();
    let answers = offered.iter().find(|command| command.id == "file.compareMark").and_then(|command| command.output_schema.as_ref()).unwrap();
    assert_eq!(["id", "ids"].map(|name| answers["properties"][name]["type"].clone()), ["string", "array"], "{answers}");
    let threads = f.ok("run", json!({ "steps": [step("comment.list", json!({}))] })).await;
    assert_eq!(threads["completed"][0]["result"]["threads"].as_array().map(Vec::len), Some(2), "{threads}");
    assert_eq!(std::fs::read(f.workspace.join("old/older.pdf")).unwrap(), older, "the older version is only read");
    f.shutdown().await;
}
