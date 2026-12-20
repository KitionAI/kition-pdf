//! A PDF holds its comments (annotations) but names their authors by name only. Through the real `kition-pdf` process with a workspace, as `kition mcp`
//! runs it, a thread written in one session is kept in the workspace's document data when the
//! file is saved: the comments part, a `mirror` (the file holds the comments and wins; the part
//! gives back what the file cannot hold, the authors' user ids). The next session brings the part
//! in (`model.reconcileComments`, served by `with_comment_members`): the thread is back once, with
//! its author's id. Before, the headless kit served neither member: nothing was brought in.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};

use kition_kits::{Caller, DocumentView, KitDefinition, KitManager};
use serde_json::{Map, Value, json};

const FILE: &str = "Plan.pdf";

fn kits(dir: &Path) -> KitManager {
    let kit = KitDefinition::from_manifest_text(include_str!("../../../kit.json")).unwrap();
    KitManager::new(Some(dir.to_path_buf()), vec![(kit, Some(PathBuf::from(env!("CARGO_BIN_EXE_kition-pdf"))))])
}

fn params(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

/// The comments parts stored under `dir`.
fn parts(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(parts(&path));
        } else if path.file_name().is_some_and(|name| name == "comments.json") {
            found.push(path);
        }
    }
    found
}

/// Each comment the document lists: its body and its author.
async fn comments(kits: &KitManager, view: &DocumentView) -> Vec<(String, String)> {
    let listed = kits.execute(Caller::User, view.kit_id, &view.document_id, "comment.list", Map::new()).await.unwrap().result.unwrap();
    listed["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|thread| thread["comments"].as_array().cloned().unwrap_or_default())
        .map(|comment| (comment["body"].as_str().unwrap_or_default().to_owned(), comment["author"].as_str().unwrap_or_default().to_owned()))
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_thread_keeps_its_author_through_the_mirror_part() {
    let dir = std::env::temp_dir().join(format!("kition-pdf-document-data-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir = std::fs::canonicalize(dir).unwrap();

    let first = kits(&dir);
    let view = first.create_at(Caller::User, FILE, Map::new()).await.unwrap();
    let file = view.path.clone().unwrap();
    // The agent writes the thread, naming the page by its id as pdf_inspect lists it.
    let inspected = match kition_kits::tools::call(&first, "pdf_inspect", &json!({ "path": file })).await {
        Some(Ok(answer)) => answer.output,
        other => panic!("pdf_inspect: {:?}", other.map(|answer| answer.map(|_| ()).map_err(|error| error.structured()))),
    };
    let page = inspected["details"]["pages"][0]["id"].clone();
    assert!(page.as_str().is_some_and(|id| id.starts_with("page:")), "{inspected}");
    let thread = json!({"anchor": {"page": page, "point": {"x": 100, "y": 100}}, "body": "Check this before it ships."});
    first.execute(Caller::Agent, view.kit_id, &view.document_id, "comment.add", params(thread)).await.unwrap();
    let written = comments(&first, &view).await;
    assert_eq!(written.len(), 1, "{written:?}");
    assert!(!written[0].1.is_empty(), "the comment has an author: {written:?}");
    let saved = first.save(Caller::User, view.kit_id, &view.document_id).await.unwrap();
    assert!(saved.warnings.is_empty(), "the comments are kept with the save: {:?}", saved.warnings);
    first.shutdown().await;
    let stored = parts(&dir.join(".kition"));
    assert_eq!(stored.len(), 1, "the save keeps the comments part beside the file: {stored:?}");
    let part: Value = serde_json::from_slice(&std::fs::read(&stored[0]).unwrap()).unwrap();
    assert_eq!(part["role"], "mirror", "{part}");
    assert_eq!(part["threads"][0]["comments"][0]["author"], written[0].1.as_str(), "the part keeps the author's id: {part}");

    let second = kits(&dir);
    let view = second.open(Caller::User, &file).await.unwrap();
    assert_eq!(comments(&second, &view).await, written, "the next session has the thread once, with its author's id");
    second.shutdown().await;
    let _ = std::fs::remove_dir_all(dir);
}
