//! An agent working through the person's open editor meets the kit's agent face, as the headless
//! `kition-pdf` serves it (kition-sdk 8dfc553: the page's `agentInspect`, `agentCommands`, and an
//! agent's steps as `executeAs` with an agent origin, on the document and on its draft): it reads
//! each page by its id, is offered only the allow-list in the agent's forms, and its steps take and
//! answer ids. The person, and the host, keep the editor's face in the same page. This process does
//! not serve agents only (no `serve_agents_only`), as the editor's page does not.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_pdf_kit::{EDITOR_ONLY, PdfDocument};
use serde_json::{Value, json};

fn document() -> PdfDocument {
    let mut doc = PdfDocument::create("Face.pdf", 612, 792).unwrap();
    doc.execute("page.insertBlank", json!({ "at": 2 })).unwrap();
    doc
}

#[test]
fn an_agent_reads_pages_by_id_and_the_person_reads_the_editors_view() {
    let doc = document();
    let agent = doc.agent_inspect().unwrap();
    let pages = agent["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 2, "{agent}");
    for page in pages {
        assert!(page["id"].as_str().is_some_and(|id| id.starts_with("page:")), "{page}");
        assert!(page.get("area").is_none() && page.get("index").is_none(), "the canvas layout is the editor's: {page}");
    }
    assert!(agent.get("viewRotation").is_none() && agent.get("layout").is_none(), "the view is the editor's: {agent}");

    let person = doc.inspect().unwrap();
    assert!(person["pages"][0]["area"].is_object(), "the editor still reads where each page lies: {person}");
    assert_eq!(person["viewRotation"], json!(0));
}

#[test]
fn an_agent_is_offered_the_allow_list_and_never_the_editors_own_commands() {
    let doc = document();
    let offered: Vec<String> = doc.agent_commands().into_iter().map(|command| command.id).collect();
    assert!(offered.iter().any(|id| id == "comment.add"), "{offered:?}");
    for (withheld, _) in EDITOR_ONLY.iter() {
        assert!(!offered.contains(withheld), "{withheld} is the editor's: {offered:?}");
    }
    let page = doc.agent_commands().into_iter().find(|command| command.id == "comment.add").unwrap();
    let schema = page.schema.unwrap().to_string();
    assert!(schema.contains("page:"), "the agent's form names pages by id: {schema}");

    let person: Vec<String> = doc.commands().into_iter().map(|command| command.id).collect();
    assert!(person.iter().any(|id| id == "file.inspect"), "the person's editor keeps its own commands");
}

#[test]
fn an_agents_steps_through_the_editor_take_and_answer_ids() {
    let mut doc = document();
    let agent = Origin::agent("agent:face");
    let page: String = doc.agent_inspect().unwrap()["pages"][1]["id"].as_str().unwrap().to_owned();
    let made = doc
        .execute_as("comment.add", json!({ "anchor": { "page": page, "point": { "x": 72, "y": 60 } }, "body": "through the editor" }), &agent)
        .unwrap();
    let id = made["id"].as_str().unwrap_or_else(|| panic!("a made comment answers its id: {made}"));
    assert!(id.starts_with("thread:"), "a thread's id: {made}");

    let listed = doc.execute_as("comment.list", json!({}), &agent).unwrap();
    let thread = listed["threads"].as_array().unwrap().iter().find(|thread| thread["id"] == json!(id)).cloned();
    let thread = thread.unwrap_or_else(|| panic!("the agent reads its comment by the id it was given: {listed}"));
    assert_eq!(thread["anchor"]["page"], json!(page), "{thread}");
    // Its first comment has an id of its own, the annotation's (`comment:…`).
    let first = thread["comments"][0]["id"].as_str().unwrap_or_default();
    assert!(first.starts_with("comment:") && first.strip_prefix("comment:") == id.strip_prefix("thread:"), "{thread}");

    let refused = doc.execute_as("file.inspect", json!({}), &agent).unwrap_err();
    assert!(refused.contains("is the editor's") && refused.contains("pdf_inspect"), "{refused}");
    let numbered = doc.execute_as("comment.add", json!({ "page": 1, "kind": "note", "at": [10, 10], "body": "by number" }), &agent);
    assert!(numbered.is_err(), "the editor's page number is not an agent's form: {numbered:?}");

    // The person and the host in the same page keep the editor's forms.
    let host = Origin::system("host");
    doc.execute_as("comment.add", json!({ "page": 1, "kind": "note", "at": [10, 10], "body": "by the host" }), &host).unwrap();
    let person = doc.execute("comment.list", json!({ "page": 1 })).unwrap();
    let bodies: Vec<Value> = person["threads"].as_array().unwrap().iter().map(|thread| thread["comments"][0]["body"].clone()).collect();
    assert_eq!(bodies, [json!("by the host")], "{person}");
}
