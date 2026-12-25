//! `pdf_export` with `options: {pages}`, through the kits' tools and the real program as an agent
//! calls it: the string its command's schema shows, which the export's own answer advises, writes
//! those pages in every format, and no other form is taken.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::Fixture;
use kition_kits::tools::CallOptions;
use serde_json::{Value, json};

fn three_pages() -> Fixture {
    Fixture::from_bytes(&common::fixture(3), CallOptions::default())
}

/// The files `answer` says it wrote, by name.
fn written(answer: &Value) -> Vec<String> {
    let files = answer["files"].as_array().unwrap_or_else(|| panic!("files: {answer}"));
    files.iter().map(|file| file["path"].as_str().unwrap().to_owned()).collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_range_of_pages_is_exported_as_the_schema_and_the_answer_say() {
    let f = three_pages();
    let catalog = f.ok("commands", json!({ "query": "export" })).await;
    let pages = &catalog["export"]["options"]["pages"];
    assert_eq!(pages["type"], "string", "{catalog}");
    assert!(pages["description"].as_str().unwrap().contains("1-3"), "it shows how the pages are written: {pages}");
    for (format, magic) in [("png", &b"\x89PNG"[..]), ("jpg", &[0xff, 0xd8, 0xff][..])] {
        let answer = f.ok("export", json!({ "to": format!("Out.{format}"), "options": { "pages": "1-3", "dpi": 36 } })).await;
        let files = written(&answer);
        assert_eq!(files.len(), 3, "{format}: {answer}");
        for file in &files {
            assert!(std::fs::read(f.workspace.join(file)).unwrap().starts_with(magic), "{file}");
        }
        let one = f.ok("export", json!({ "to": format!("One.{format}"), "options": { "pages": "2", "dpi": 36 } })).await;
        assert_eq!(written(&one), [format!("One.{format}")]);
    }
    let answer = f.ok("export", json!({ "to": "Out.txt", "options": { "pages": "1,3" } })).await;
    let text = std::fs::read_to_string(f.workspace.join(&written(&answer)[0])).unwrap();
    assert_eq!([1, 2, 3].map(|page| text.contains(&format!("Page {page}"))), [true, false, true], "{text}");
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_other_form_of_the_pages_is_taken() {
    let f = three_pages();
    let page = f.inspect().await.0["pages"][0]["id"].clone();
    for pages in [json!([page]), json!([1, 2]), json!(2), page] {
        for to in ["Out.png", "Out.txt"] {
            let refused = f.refused("export", json!({ "to": to, "options": { "pages": pages } })).await;
            assert_eq!(refused["error"]["code"], "invalid-params", "{pages}: {refused}");
            assert!(refused.to_string().contains("1-3"), "it says how they are written: {refused}");
        }
    }
    f.shutdown().await;
}
