//! An agent rearranges the pages of a file that labels them (i, ii, iii, 1, 2), through the kits'
//! tools and the real program: every page keeps its label, the answer says that nothing was
//! renumbered, and an undo gives the file back.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use common::{Fixture, step};
use serde_json::{Value, json};

/// The labels an agent reads, in page order (null: none).
async fn labels(f: &Fixture) -> Value {
    f.inspect().await.0["pages"].as_array().unwrap().iter().map(|page| page["label"].clone()).collect()
}

async fn run(f: &Fixture, command: &str, params: Value) -> Value {
    let answer = f.ok("run", json!({ "steps": [step(command, params)] })).await;
    answer["completed"][0]["result"].clone()
}

/// Front matter i to iii, then 1 and 2.
async fn labelled() -> Fixture {
    let f = Fixture::new(5);
    run(&f, "page.number", json!({ "from": 1, "to": 3, "style": "lowerRoman" })).await;
    run(&f, "page.number", json!({ "from": 4, "to": 5, "style": "decimal" })).await;
    assert_eq!(labels(&f).await, json!(["i", "ii", "iii", "1", "2"]));
    f
}

#[tokio::test(flavor = "multi_thread")]
async fn a_page_keeps_its_label_wherever_it_goes() {
    let f = labelled().await;
    let edits = [
        ("page.delete", json!({ "pages": [2] }), json!(["i", "iii", "1", "2"])),
        ("page.move", json!({ "pages": [4], "to": 1 }), json!(["1", "i", "ii", "iii", "2"])),
        ("page.duplicate", json!({ "pages": [2] }), json!(["i", "ii", "ii", "iii", "1", "2"])),
        // A page without a label is listed by where it is.
        ("page.insertBlank", json!({ "at": 2 }), json!(["i", "2", "ii", "iii", "1", "2"])),
    ];
    for (command, params, wanted) in edits {
        let answer = run(&f, command, params).await;
        assert_eq!(answer["labelsKept"], true, "{command}: {answer}");
        assert_eq!(labels(&f).await, wanted, "{command}");
        run(&f, "edit.undo", json!({})).await;
        assert_eq!(labels(&f).await, json!(["i", "ii", "iii", "1", "2"]), "{command}, undone");
    }
    f.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_without_labels_gets_none() {
    let f = Fixture::new(3);
    for (command, params) in [
        ("page.move", json!({ "pages": [3], "to": 1 })),
        ("page.insertBlank", json!({ "at": 2 })),
        ("page.duplicate", json!({ "pages": [1] })),
        ("page.delete", json!({ "pages": [2] })),
    ] {
        let answer = run(&f, command, params).await;
        assert!(answer.get("labelsKept").is_none(), "{command}: {answer}");
        assert!(labels(&f).await.as_array().unwrap().iter().all(Value::is_null), "{command}");
    }
    f.shutdown().await;
}
