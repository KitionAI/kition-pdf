//! One way per thing (agent-interface standard, section 4), through the kits' MCP server's tools on
//! the `kition-pdf` executable, as an agent calls them:
//!
//! - the guide's start section stays within 3,500 characters;
//! - the start section's example of the guide runs as written (the file's own page and field ids
//!   and the `basis` filled in from the answers), and each step that makes something answers its id;
//! - written forms: each shared value type (a colour's three forms, a frame, four sides, a note's
//!   anchor) takes every member it lists and refuses one it does not; every command offered refuses
//!   a parameter it does not list, by name;
//! - each command and parameter `kit.json` keeps for the person (`agent.editorOnly`) is refused,
//!   naming the kept way, by Kition's tools and by the kit's own check; a command the engine lacks is
//!   unknown; the file is unchanged;
//! - read and write use one name: a field's value, a comment's text and colour, a link's address and
//!   frame, the metadata and the initial view, read and written back, change nothing;
//! - on the repository's PDFs (`conformance/`), two runs of two steps each with `basis`, one naming
//!   the other's answer with `as`, are not refused; each saves unchanged when nothing changed.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use std::collections::BTreeSet;

use common::*;
use kition_kit::KitDocument;
use kition_kits::tools::{self, CallOptions};
use kition_pdf_kit::PdfDocument;
use serde_json::{Map, Value, json};

const GUIDE: &str = include_str!("../../../agent/guide.md");
const MANIFEST: &str = include_str!("../../../kit.json");

/// `agent.editorOnly`: each key that keeps a command or parameter for the person, with what an
/// agent uses instead (a `false` entry opens a command Kition closes by default: not listed here).
fn closed() -> Vec<(String, String)> {
    let manifest: Value = serde_json::from_str(MANIFEST).unwrap();
    manifest["agent"]["editorOnly"]
        .as_object()
        .unwrap()
        .iter()
        .filter_map(|(key, instead)| instead.as_str().map(|instead| (key.clone(), instead.to_owned())))
        .collect()
}

/// The commands an agent is offered: the engine's, less those kept for the person and those
/// kition-sdk closes to agents' steps in every kit, which its tools run (`file.render` behind
/// `pdf_inspect`'s preview, `file.export` behind `pdf_export`).
fn offered() -> BTreeSet<String> {
    let kept: BTreeSet<String> = closed()
        .into_iter()
        .map(|(key, _)| key)
        .chain(kition_kit::schema::AGENT_CLOSED.iter().map(|key| (*key).to_owned()))
        .filter(|key| !key.contains('#'))
        .collect();
    let doc = PdfDocument::create(FILE, 612, 792).unwrap();
    doc.commands().into_iter().map(|command| command.id).filter(|id| !kept.contains(id)).collect()
}

/// One `pdf_run` of `steps` as the agent, without turning page numbers into ids: the answer or the
/// refusal (structured).
async fn run(f: &Fixture, input: Value) -> Result<Value, Value> {
    let mut input = input;
    input["path"] = json!(FILE);
    match tools::call_as(&f.kits, "pdf_run", &input, f.options, ME).await.unwrap() {
        Ok(output) => Ok(output.output),
        Err(error) => Err(error.structured()),
    }
}

/// The refusal's message of a `pdf_run` of one step.
async fn refused_step(f: &Fixture, command: &str, params: Value) -> String {
    match run(f, json!({ "steps": [{ "command": command, "params": params }] })).await {
        Ok(answer) => panic!("{command} ran for an agent: {answer}"),
        Err(refused) => refused["error"]["message"].as_str().unwrap_or_default().to_owned(),
    }
}

/// The ids of the agent's view of `fixture(pages)`: its pages, page 1's comment and field.
fn page_id(f: &Fixture, n: usize) -> String {
    format!("page:{}", on_disk(&f.file()).objects().pages[n - 1].id)
}

// ---- The guide's start section ----

/// The guide's start section, trimmed.
fn start() -> &'static str {
    GUIDE.split("<!-- agent-start -->").nth(1).unwrap().split("<!-- /agent-start -->").next().unwrap().trim()
}

#[test]
fn the_start_section_stays_within_its_budget() {
    let length = start().chars().count();
    assert!(length <= 3_500, "the start section is {length} characters");
}

/// The start section's first `json` block: the tool and its input.
fn start_example() -> (String, Value) {
    let block = start().split("```json").nth(1).unwrap().split("```").next().unwrap().trim();
    let (tool, input) = block.split_once(' ').unwrap();
    (tool.to_owned(), serde_json::from_str(input).unwrap_or_else(|error| panic!("the example's input is JSON ({error}): {input}")))
}

#[tokio::test(flavor = "multi_thread")]
async fn the_guides_start_example_runs_as_written() {
    let (tool, input) = start_example();
    assert_eq!(tool, "pdf_run");
    let text = input.to_string();
    for said in ["application.pdf", "page:p3", "\"values\":{\"name\"", "<revision>"] {
        assert!(text.contains(said), "the example names {said}");
    }
    // `application.pdf`: one page with the required field `name`.
    let mut doc = PdfDocument::create("application.pdf", 612, 792).unwrap();
    doc.execute("form.addField", json!({ "page": 1, "kind": "text", "frame": { "x": 72, "y": 600, "width": 228, "height": 24 }, "name": "name" }))
        .unwrap();
    let f = Fixture::from_bytes(&doc.save(None).unwrap(), CallOptions::default());
    f.ok("run", json!({ "steps": [step("form.setProps", json!({ "field": "name", "required": true }))] })).await;
    let (details, revision) = f.inspect().await;
    let page = details["pages"][0]["id"].as_str().unwrap().to_owned();
    // The example as written, with the file's path and its ids (form.fill names the field by its name).
    let written = text.replace("page:p3", &page).replace("<revision>", &revision);
    let mut written: Value = serde_json::from_str(&written).unwrap();
    written["path"] = json!(FILE);
    let ran = tools::call_as(&f.kits, &tool, &written, f.options, ME)
        .await
        .unwrap()
        .unwrap_or_else(|error| panic!("the start example: {}", error.structured()))
        .output;
    let results: Vec<&Value> = ran["completed"].as_array().unwrap().iter().map(|done| &done["result"]).collect();
    assert_eq!(results.len(), input["steps"].as_array().unwrap().len(), "{ran}");
    assert!(results[0]["id"].as_str().is_some_and(|id| id.starts_with("thread:")), "the comment thread's id: {ran}");
    assert!(results[2]["id"].as_str().is_some_and(|id| id.starts_with("page:")), "the new page's id: {ran}");
    assert_eq!(results[5]["id"], "bookmark:Application", "{ran}");
    // What it did: the field filled, the new page first, the page turned, the bookmark there.
    let after = on_disk(&f.file()).objects();
    assert_eq!(after.pages.len(), 2);
    assert_eq!(json!(format!("page:{}", after.pages[0].id)), results[2]["id"]);
    assert_eq!(format!("page:{}", after.pages[1].id), page);
    let filled = read_on_disk(&f.file(), "form.listFields", json!({}));
    assert_eq!(filled["fields"][0]["value"], "Ada Lovelace", "{filled}");
    f.shutdown().await;
}

// ---- Written forms ----

/// Each shared value type takes the members it lists, each one written, and refuses a member it
/// does not list, naming it; the file is unchanged by a refusal.
#[tokio::test(flavor = "multi_thread")]
async fn each_shared_type_takes_the_members_it_lists_and_refuses_others() {
    let f = Fixture::new(2);
    let (page, two) = (page_id(&f, 1), page_id(&f, 2));
    let square =
        |color: Value| json!({ "page": page, "kind": "rectangle", "frame": { "x": 100, "y": 100, "width": 80, "height": 40 }, "color": color });
    // A colour's three forms.
    for color in [json!({ "rgb": "#1F6F54" }), json!({ "gray": 0.5 }), json!({ "cmyk": [0, 0.5, 1, 0] })] {
        run(&f, json!({ "steps": [step("comment.add", square(color.clone()))] })).await.unwrap_or_else(|error| panic!("{color}: {error}"));
    }
    // A frame's four members, four sides, a note's anchor (its page and point).
    let ok = [
        step("link.add", json!({ "page": page, "frame": { "x": 100, "y": 300, "width": 100, "height": 20 }, "url": "https://example.com" })),
        step("page.setBox", json!({ "pages": [two], "margins": { "left": 10, "top": 12, "right": 14, "bottom": 16 } })),
        step("comment.add", json!({ "anchor": { "page": page, "point": { "x": 72, "y": 60 } }, "body": "Anchored" })),
    ];
    for one in ok {
        run(&f, json!({ "steps": [one.clone()] })).await.unwrap_or_else(|error| panic!("{one}: {error}"));
    }
    let before = std::fs::read(f.file()).unwrap();
    let wrong = [
        ("alpha", step("comment.add", square(json!({ "rgb": "#1F6F54", "alpha": 1 })))),
        (
            "depth",
            step("link.add", json!({ "page": page, "frame": { "x": 1, "y": 1, "width": 9, "height": 9, "depth": 1 }, "url": "https://example.com" })),
        ),
        ("inner", step("page.setBox", json!({ "pages": [two], "margins": { "left": 1, "top": 1, "right": 1, "bottom": 1, "inner": 1 } }))),
        ("z", step("comment.add", json!({ "anchor": { "page": page, "point": { "x": 1, "y": 1, "z": 1 } }, "body": "x" }))),
        ("index", step("comment.add", json!({ "anchor": { "page": page, "point": { "x": 1, "y": 1 }, "index": 1 }, "body": "x" }))),
    ];
    for (member, one) in wrong {
        let refused = run(&f, json!({ "steps": [one.clone()] })).await.err().unwrap_or_else(|| panic!("{one} was taken"));
        let message = refused["error"]["message"].as_str().unwrap_or_default();
        assert!(message.contains(member), "{one}: the refusal names `{member}`: {refused}");
    }
    // A colour written as text is not one of its forms.
    assert!(run(&f, json!({ "steps": [step("comment.add", square(json!("#1F6F54")))] })).await.is_err());
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "a refused step writes nothing");
    f.shutdown().await;
}

/// Every command offered refuses a parameter it does not list, naming it.
#[tokio::test(flavor = "multi_thread")]
async fn every_command_offered_refuses_a_parameter_it_does_not_list() {
    let f = Fixture::new(1);
    let before = std::fs::read(f.file()).unwrap();
    let offered = offered();
    assert!(offered.len() > 80, "{}", offered.len());
    let mut wrong = Vec::new();
    for command in &offered {
        let message = refused_step(&f, command, json!({ "colour": "red" })).await;
        if !message.contains("colour") {
            wrong.push(format!("{command}: {message}"));
        }
    }
    assert!(wrong.is_empty(), "{} commands:\n{}", wrong.len(), wrong.join("\n"));
    assert_eq!(std::fs::read(f.file()).unwrap(), before);
    f.shutdown().await;
}

// ---- Closed commands ----

/// Through the tools, every command and `<command>#<parameter>` the person keeps is refused, and the
/// refusal names the entry's kept way; a command the engine lacks is unknown; nothing is written.
/// The kit's own check refuses each closed command to an agent's origin too, naming the same way.
#[tokio::test(flavor = "multi_thread")]
async fn each_command_and_parameter_kept_for_a_person_is_refused_naming_the_kept_way() {
    let f = Fixture::new(1);
    let before = std::fs::read(f.file()).unwrap();
    let closed = closed();
    assert!(closed.len() >= 40, "{}", closed.len());
    let mut wrong = Vec::new();
    for (key, instead) in &closed {
        let (command, params) = match key.split_once('#') {
            Some((command, parameter)) => (command, Value::Object(Map::from_iter([(parameter.to_owned(), json!(1))]))),
            None => (key.as_str(), json!({})),
        };
        let message = refused_step(&f, command, params).await;
        if !message.contains(instead.as_str()) {
            wrong.push(format!("{key}: {message:?} does not name {instead:?}"));
        }
    }
    assert!(wrong.is_empty(), "{} entries:\n{}", wrong.len(), wrong.join("\n"));
    let unknown = run(&f, json!({ "steps": [step("page.notInTheEngine", json!({}))] })).await.unwrap_err();
    assert_eq!(unknown["error"]["code"], "unknown-command", "{unknown}");
    assert_eq!(std::fs::read(f.file()).unwrap(), before, "a refused call leaves the file as it was");
    f.shutdown().await;

    // The kit's own check, for a host that does not read kit.json: an agent's origin.
    let mut doc = PdfDocument::open(FILE, &fixture(1)).unwrap();
    let agent = kition_kit::kdm::Origin::agent("agent-me");
    for (command, instead) in closed.iter().filter(|(key, _)| !key.contains('#')) {
        let refused = doc.execute_as(command, json!({}), &agent).err().unwrap_or_else(|| panic!("{command} ran for an agent"));
        assert!(refused.contains(instead.as_str()), "{command}: {refused}");
        // The person's editor still has it.
        assert!(doc.commands().iter().any(|listed| listed.id == *command), "{command}");
    }
    let refused = doc.execute_as("page.notInTheEngine", json!({}), &agent).unwrap_err();
    assert!(refused.contains("not offered to agents"), "{refused}");
}

// ---- Read and write, one name ----

/// What the agent reads of an object, written back with the command that sets it, changes nothing
/// the file holds: the object model's values are the same before and after.
#[tokio::test(flavor = "multi_thread")]
async fn a_value_read_and_written_back_changes_nothing() {
    let mut doc = fixture_doc(2);
    doc.execute("link.add", json!({ "page": 1, "frame": { "x": 100, "y": 300, "width": 100, "height": 20 }, "url": "https://example.com/1" }))
        .unwrap();
    doc.execute("form.fill", json!({ "values": { "F1": "Ada" } })).unwrap();
    doc.execute("file.properties", json!({ "set": { "title": "Report", "author": "Kition" } })).unwrap();
    doc.execute("file.setInitialView", json!({ "layout": "twoUp", "navigation": "bookmarks" })).unwrap();
    let f = Fixture::from_bytes(&doc.save(None).unwrap(), CallOptions::default());
    let read = |command: &str, params: Value| step(command, params);
    let reads = f
        .ok(
            "run",
            json!({ "steps": [
                read("form.listFields", json!({})),
                read("comment.list", json!({})),
                read("link.list", json!({})),
                read("file.properties", json!({})),
            ] }),
        )
        .await;
    let result = |n: usize| reads["completed"][n]["result"].clone();
    let field = result(0)["fields"].as_array().unwrap().iter().find(|field| field["name"] == "F1").unwrap().clone();
    let thread = result(1)["threads"][0].clone();
    let comment = &thread["comments"][0];
    let link = result(2)["links"][0].clone();
    let properties = result(3);
    let mut view = properties["initialView"].as_object().unwrap().clone();
    view.retain(|_, value| !value.is_null());
    let mut metadata = properties["metadata"].as_object().unwrap().clone();
    metadata.retain(|_, value| value.as_str().is_some_and(|text| !text.is_empty()));
    let state = |f: &Fixture| on_disk(&f.file()).objects();
    let before = state(&f);
    let back = [
        step("form.fill", json!({ "values": { field["name"].as_str().unwrap(): field["value"] } })),
        step("comment.edit", json!({ "id": thread["id"], "body": comment["body"], "color": thread["color"] })),
        step("link.edit", json!({ "id": link["id"], "url": link["url"], "frame": link["frame"] })),
        step("file.properties", json!({ "set": metadata })),
        step("file.setInitialView", Value::Object(view)),
    ];
    for one in back {
        f.call("run", json!({ "steps": [one.clone()] })).await.unwrap_or_else(|error| panic!("{one}: {error}"));
        assert_eq!(format!("{:?}", state(&f)), format!("{before:?}"), "{one} changed what it wrote back");
    }
    f.shutdown().await;
}

// ---- The repository's PDFs ----

/// The PDFs in `conformance/`, by name.
fn corpus() -> Vec<(String, Vec<u8>)> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance");
    let mut out: Vec<(String, Vec<u8>)> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension().is_some_and(|ext| ext == "pdf"))
                .then(|| (path.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&path).unwrap()))
        })
        .collect();
    out.sort();
    out
}

/// On each of the repository's PDFs the agent can edit: a run of two steps with `basis` (a note,
/// named `as` `n`, and a reply to `$n`), then a second run with the answer's revision (a bookmark
/// and a turned page): neither is refused.
#[tokio::test(flavor = "multi_thread")]
async fn two_runs_of_two_steps_with_basis_are_not_refused_on_the_corpus() {
    let mut edited = Vec::new();
    for (name, bytes) in corpus() {
        let f = Fixture::from_bytes(&bytes, CallOptions::default());
        let seen = f.ok("inspect", json!({})).await;
        if seen["details"]["editable"] != true {
            f.shutdown().await;
            continue;
        }
        let page = seen["details"]["pages"][0]["id"].as_str().unwrap_or_else(|| panic!("{name}: {seen}")).to_owned();
        let first = run(
            &f,
            json!({ "basis": seen["revision"], "steps": [
                { "command": "comment.add", "as": "n", "params": { "anchor": { "page": page, "point": { "x": 72, "y": 72 } }, "body": "Checked" } },
                { "command": "comment.reply", "params": { "id": "$n", "body": "Agreed" } },
            ] }),
        )
        .await;
        // A file whose permissions allow no comments refuses them (not a conflict): it is not one
        // the agent can edit this way.
        if let Err(refused) = &first
            && refused["error"]["message"].as_str().is_some_and(|message| message.contains("security settings don't allow"))
        {
            f.shutdown().await;
            continue;
        }
        let first = first.unwrap_or_else(|error| panic!("{name}: the first run: {error}"));
        run(
            &f,
            json!({ "basis": first["revision"], "steps": [
                { "command": "bookmark.add", "params": { "title": "Checked", "page": page } },
                { "command": "page.rotate", "params": { "pages": [page], "degrees": 90 } },
            ] }),
        )
        .await
        .unwrap_or_else(|error| panic!("{name}: the second run: {error}"));
        let threads = read_on_disk(&f.file(), "comment.list", json!({}));
        assert!(
            threads["threads"].as_array().unwrap().iter().any(|thread| thread["comments"].as_array().is_some_and(|comments| comments.len() == 2)),
            "{name}: the note and its reply: {threads}"
        );
        edited.push(name);
        f.shutdown().await;
    }
    assert!(edited.len() >= 10, "the corpus's editable PDFs: {edited:?}");
}

/// Each of the repository's PDFs, which other programs wrote, opened and saved with no change, is the
/// same bytes, with the same object ids when opened again.
#[test]
fn a_pdf_another_program_made_saves_unchanged() {
    let mut saved_unchanged = 0;
    for (name, bytes) in corpus() {
        let Ok(doc) = PdfDocument::open(&name, &bytes) else { continue };
        let ids: Vec<String> = doc.objects().pages.iter().map(|page| page.id.clone()).collect();
        let saved = doc.save(Some(&name)).unwrap_or_else(|error| panic!("{name}: {error}"));
        assert_eq!(saved, bytes, "{name}: an unchanged document saves the file it opened");
        let again = PdfDocument::open(&name, &saved).unwrap();
        assert_eq!(again.objects().pages.iter().map(|page| page.id.clone()).collect::<Vec<_>>(), ids, "{name}");
        saved_unchanged += 1;
    }
    assert!(saved_unchanged >= 10, "the corpus's PDFs that open: {saved_unchanged}");
}
