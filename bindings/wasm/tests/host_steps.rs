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

fn undo(doc: &mut PdfDocument, command: &str, scope: &str) -> Result<Value, String> {
    doc.execute(command, json!({ "scope": scope }))
}

/// Which pages of the upright PDF lie on their side.
fn turned(doc: &PdfDocument) -> Vec<bool> {
    let side = |page: &Value| page["area"]["width"].as_f64().unwrap() > page["area"]["height"].as_f64().unwrap();
    doc.inspect().unwrap()["pages"].as_array().unwrap().iter().map(side).collect()
}

/// A quarter turn of page `number`: an agent names it by its id, a person and a host by its number.
fn turn(doc: &mut PdfDocument, number: usize, origin: &Origin) {
    let page = match origin.kind {
        kition_kit::kdm::OriginKind::Agent => doc.agent_inspect().unwrap()["pages"][number - 1]["id"].clone(),
        _ => json!(number),
    };
    doc.execute_as("page.rotate", json!({ "pages": [page], "degrees": 90 }), origin).unwrap();
}

fn turn_mine(doc: &mut PdfDocument, number: usize) {
    turn(doc, number, &Origin::person("person:local"));
}

#[test]
fn a_hosts_thread_survives_undo_and_redo_of_a_turn_on_the_same_page() {
    let mut doc = pdf();
    let host = Origin::new(kition_kit::kdm::OriginKind::System, "service:review").with_label("review");
    turn_mine(&mut doc, 1);
    doc.execute_as("comment.add", json!({ "page": 1, "kind": "note", "at": [72, 60], "body": "Please sign" }), &host).unwrap();
    let thread = doc.execute("comment.list", json!({})).unwrap()["threads"][0]["id"].clone();
    doc.execute_as("comment.reply", json!({ "id": thread, "body": "Signed.", "author": host.principal }), &host).unwrap();

    undo(&mut doc, "edit.undo", "person").unwrap();
    assert_eq!(turned(&doc), [false, false, false]);
    assert!(!doc.can_undo() && doc.can_redo());
    let saved = doc.save(None).unwrap();
    doc.mark_saved();
    let mut reopened = PdfDocument::open("saved.pdf", &saved).unwrap();
    assert_eq!(turned(&reopened), [false, false, false]);
    let listed = reopened.execute("comment.list", json!({})).unwrap();
    assert_eq!(listed["threads"][0]["comments"][1]["body"], "Signed.");
    assert!(!String::from_utf8_lossy(&saved).contains("service:review"));

    undo(&mut doc, "edit.redo", "person").unwrap();
    assert_eq!(turned(&doc), [true, false, false]);
    let listed = doc.execute("comment.list", json!({})).unwrap();
    let comments = listed["threads"][0]["comments"].as_array().unwrap();
    assert_eq!(comments.len(), 2);
    assert!(comments.iter().all(|comment| comment["author"] == host.principal));
    assert_eq!(doc.kdm_resets(), 0);
}

// regressions/issue-host-change-in-person-undo
#[test]
fn a_hosts_change_is_in_no_undo_history() {
    let (agent, host) = (Origin::agent("test"), Origin::system("test"));
    let mut doc = pdf();
    turn_mine(&mut doc, 1);
    turn(&mut doc, 2, &agent);
    turn(&mut doc, 3, &host);
    assert_eq!(turned(&doc), [true, true, true]);
    undo(&mut doc, "edit.undo", "person").unwrap();
    assert_eq!(turned(&doc), [false, true, true], "the person takes back their own step");
    assert!(!doc.can_undo(), "and has no other");
    undo(&mut doc, "edit.undo", "agent").unwrap();
    assert_eq!(turned(&doc), [false, false, true]);
    assert!(doc.dirty(), "the host's change is not in the file");
    // A host's change leaves what can be redone as it is.
    turn(&mut doc, 3, &host);
    for scope in ["person", "agent"] {
        undo(&mut doc, "edit.redo", scope).unwrap();
    }
    assert_eq!(turned(&doc), [true, true, false]);
}

/// A host's steps run as one, of which a later one fails, are taken back whole, with the person's undo and redo as before.
// regressions/issue-host-change-in-person-undo
#[test]
fn a_hosts_failed_steps_leave_no_change_and_the_persons_history() {
    let mut doc = pdf();
    turn_mine(&mut doc, 1);
    turn_mine(&mut doc, 2);
    undo(&mut doc, "edit.undo", "person").unwrap();
    let steps = json!({ "steps": [
        { "command": "page.rotate", "params": { "pages": [3], "degrees": 90 } },
        { "command": "page.rotate", "params": { "pages": [9], "degrees": 90 } },
    ] });
    assert!(doc.execute_as("edit.batch", steps, &Origin::system("test")).is_err());
    assert_eq!(turned(&doc), [true, false, false]);
    undo(&mut doc, "edit.redo", "person").unwrap();
    assert_eq!(turned(&doc), [true, true, false]);
    for _ in 0..2 {
        undo(&mut doc, "edit.undo", "person").unwrap();
    }
    assert_eq!(turned(&doc), [false, false, false]);
    assert!(!doc.dirty());
}

/// What a host wrote anew (a password) is no step, and no step from before it can be taken back without it.
// regressions/issue-host-change-in-person-undo
#[test]
fn a_file_a_host_protected_stays_protected() {
    let mut doc = pdf();
    turn_mine(&mut doc, 1);
    doc.execute_as("file.protect", json!({ "openPassword": "open sesame" }), &Origin::system("test")).unwrap();
    assert!(doc.encrypted() && !doc.can_undo());
    assert!(undo(&mut doc, "edit.undo", "person").is_err());
    assert_eq!(turned(&doc), [true, false, false]);
    turn_mine(&mut doc, 2);
    undo(&mut doc, "edit.undo", "person").unwrap();
    assert!(doc.encrypted());
    assert_eq!(turned(&doc), [true, false, false]);
}

/// A person's steps run as one, of which a later one fails, are taken back whole: what they could redo before is
/// still there, and doing it again keeps what a host changed in between.
// regressions/issue-redo-keeps-the-others-changes
#[test]
fn failed_person_batch_preserves_host_redo() {
    let mut doc = pdf();
    turn_mine(&mut doc, 1);
    undo(&mut doc, "edit.undo", "person").unwrap();
    turn(&mut doc, 2, &Origin::system("test"));
    let steps = json!({ "steps": [
        { "command": "page.rotate", "params": { "pages": [3], "degrees": 90 } },
        { "command": "page.rotate", "params": { "pages": [9], "degrees": 90 } },
    ] });
    for _ in 0..2 {
        assert!(doc.execute("edit.batch", steps.clone()).is_err());
        assert_eq!(turned(&doc), [false, true, false]);
        assert!(!doc.can_undo() && doc.can_redo());
        undo(&mut doc, "edit.redo", "person").unwrap();
        assert_eq!(turned(&doc), [true, true, false]);
        undo(&mut doc, "edit.undo", "person").unwrap();
        assert_eq!(turned(&doc), [false, true, false], "the host's change is no step of the person's");
    }
    assert_eq!(doc.kdm_resets(), 0);
    // Steps that all succeed are one, over the same change.
    doc.execute(
        "edit.batch",
        json!({ "steps": [
        { "command": "page.rotate", "params": { "pages": [1], "degrees": 90 } },
        { "command": "page.rotate", "params": { "pages": [3], "degrees": 90 } },
    ] }),
    )
    .unwrap();
    assert_eq!(turned(&doc), [true, true, true]);
    undo(&mut doc, "edit.undo", "person").unwrap();
    assert_eq!(turned(&doc), [false, true, false]);
    undo(&mut doc, "edit.redo", "person").unwrap();
    assert_eq!(turned(&doc), [true, true, true]);
}

/// What the person can do again stays when an agent makes a step in between, and leaves the agent's step.
// regressions/issue-redo-keeps-the-others-changes
#[test]
fn an_agents_step_stays_when_the_person_does_theirs_again() {
    let agent = Origin::agent("test");
    let mut doc = pdf();
    turn_mine(&mut doc, 1);
    undo(&mut doc, "edit.undo", "person").unwrap();
    turn(&mut doc, 2, &agent);
    undo(&mut doc, "edit.redo", "person").unwrap();
    assert_eq!(turned(&doc), [true, true, false]);
    undo(&mut doc, "edit.undo", "agent").unwrap();
    assert_eq!(turned(&doc), [true, false, false]);
    assert_eq!(doc.kdm_resets(), 0);
}
