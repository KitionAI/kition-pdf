//! A host's steps through the tools (`origin: "system"`) are in the form `pdf_commands` lists, as
//! an agent's are, on a closed PDF and on an open one (agent-interface R16), and the PDF is
//! summed up by what is in it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::sync::LazyLock;

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_kit::testing::check_host_steps;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

/// The file of a PDF of three pages: opened again, its pages keep their ids.
static FILE: LazyLock<Vec<u8>> = LazyLock::new(|| {
    let mut doc = PdfDocument::create("application.pdf", 612, 792).unwrap();
    for at in [2, 3] {
        doc.execute("page.insertBlank", json!({ "at": at })).unwrap();
    }
    doc.save(None).unwrap()
});

fn pdf() -> PdfDocument {
    PdfDocument::open("application.pdf", &FILE).unwrap()
}

/// Runs `step`; `page:p3` stands for the id of the file's third page, as in the guide.
fn step(doc: &mut PdfDocument, step: &Value, origin: &Origin) -> Result<Value, String> {
    let third = pdf().agent_inspect().unwrap()["pages"][2]["id"].as_str().unwrap().to_owned();
    let params = serde_json::from_str(&step["params"].to_string().replace("page:p3", &third)).unwrap();
    doc.execute_as(step["command"].as_str().unwrap(), params, origin)
}

/// The steps of the guide's first `pdf_run`, without the one that fills its form in.
fn guide() -> Value {
    let guide = include_str!("../../../agent/guide.md").split("\npdf_run ").nth(1).unwrap();
    let run = serde_json::Deserializer::from_str(guide).into_iter::<Value>().next().unwrap().unwrap();
    run["steps"].as_array().unwrap().iter().filter(|step| step["command"] != "form.fill").cloned().collect()
}

// regressions/issue-host-steps-refused
#[test]
fn a_hosts_steps_run_as_an_agents_do() {
    let doc = check_host_steps(&guide(), pdf, step).unwrap();
    assert_eq!(doc.summary(), "4 pages");
}

// regressions/issue-host-steps-refused
#[test]
fn a_hosts_comment_names_pages_as_an_agents_does() {
    let steps = json!([
        { "command": "comment.add", "as": "asked", "params": { "anchor": { "page": "page:p3", "point": { "x": 72, "y": 60 } }, "body": "Please sign" } },
        { "command": "comment.reply", "params": { "id": "$asked", "body": "Signed." } },
        { "command": "comment.list", "params": {} },
    ]);
    check_host_steps(&steps, pdf, step).unwrap();
}

// regressions/issue-summary-is-a-size
#[test]
fn a_pdf_is_summed_up_by_what_is_in_it() {
    assert_eq!(PdfDocument::create("One.pdf", 612, 792).unwrap().summary(), "1 page");
    assert_eq!(pdf().summary(), "3 pages");
}
