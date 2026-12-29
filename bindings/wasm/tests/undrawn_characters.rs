//! Regression (`regressions/issue-undrawn-characters`): the editor's controls run commands without
//! reading their answers, so the engine also counts the edits that drew some of their text as `?`;
//! and a font that came since draws the text again before it is flattened. A test binary of its own:
//! the fonts are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kition_kit::KitDocument;
use kition_pdf_fonts::package;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

const FILE: &str = "droid-sans-fallback/DroidSansFallbackFull.ttf";

/// A process as a page has it, for one test at a time: no file of the package came.
fn in_a_page() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    package::fonts_from_package();
    one
}

/// The file, from the kition-resources checkout `KITION_RESOURCES_DIR` names, or the one next to the
/// repository (it is public, so a missing one fails the test).
fn read(file: &str) -> Vec<u8> {
    let dir = std::env::var_os("KITION_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../kition-resources")));
    let path = dir.join("fonts").join(file);
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("{}: {error}. Clone https://github.com/KitionAI/kition-resources next to this repository", path.display()))
}

fn run(doc: &mut PdfDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

/// Runs `command` as a host does that has the font it asks for.
fn run_with_font(doc: &mut PdfDocument, command: &str, params: Value) -> Value {
    let _ = doc.command_fonts(command, &params);
    let path = format!("{}/{FILE}", kition_kit::resources::FONTS);
    assert_eq!(doc.package_resources(), std::slice::from_ref(&path), "{command} {params}");
    assert!(PdfDocument::add_package_resource(&path, read(FILE)));
    doc.resources_came();
    run(doc, command, params)
}

fn frame(y: u32) -> Value {
    json!({ "x": 20, "y": y, "width": 200, "height": 24 })
}

/// A page with a text field `nm` that shows "Zhang".
fn form() -> PdfDocument {
    let mut doc = PdfDocument::create("form.pdf", 300, 400).unwrap();
    run(&mut doc, "form.addField", json!({ "page": 1, "kind": "text", "name": "nm", "frame": frame(20) }));
    run(&mut doc, "form.fill", json!({ "values": { "nm": "Zhang" } }));
    doc
}

fn page_text(doc: &mut PdfDocument) -> String {
    run(doc, "text.extract", json!({}))["pages"][0]["text"].as_str().unwrap_or_default().to_owned()
}

#[test]
fn the_editor_reads_how_many_edits_drew_question_marks() {
    let _one = in_a_page();
    let mut doc = form();
    assert_eq!(doc.undrawn(), json!({ "edits": 0, "characters": "" }));
    run(&mut doc, "form.fill", json!({ "values": { "nm": "张三 Zhang" } }));
    assert_eq!(doc.undrawn(), json!({ "edits": 1, "characters": "三张" }), "in the order of their codes");
    run(&mut doc, "edit.undo", json!({}));
    run(&mut doc, "form.fill", json!({ "values": { "nm": "Li" } }));
    assert_eq!(doc.undrawn()["edits"], 1, "neither an undo nor a value the font has");
    let text_box = |body: &str| json!({ "command": "comment.add", "params": { "page": 1, "kind": "textbox", "frame": frame(80), "body": body } });
    run(&mut doc, "edit.batch", json!({ "steps": [text_box("李"), text_box("Li"), text_box("王")] }));
    assert!(doc.undrawn()["edits"].as_u64() > Some(1), "{}", doc.undrawn());
    // A refused edit changed nothing, and draws nothing.
    let before = doc.undrawn();
    doc.execute("file.flatten", json!({})).unwrap_err();
    assert_eq!(doc.undrawn(), before);
    let bytes = doc.save(Some("saved.pdf")).unwrap();
    assert_eq!(PdfDocument::open("saved.pdf", &bytes).unwrap().undrawn()["edits"], 0, "it is the session's, not the file's");
}

/// A write that answers only a warning still answers what it changed.
#[test]
fn an_agent_reads_the_warning_and_what_changed() {
    let _one = in_a_page();
    let mut doc = form();
    let mut reset_to = |default: &str| {
        run(&mut doc, "form.setProps", json!({ "field": "nm", "default": default }));
        doc.execute_for_agent("form.reset", json!({ "fields": ["nm"] })).unwrap()
    };
    let latin = reset_to("Li");
    assert!(latin["changed"].is_array() && latin.get("warnings").is_none(), "{latin}");
    let answer = reset_to("张");
    assert_eq!(answer["changed"], latin["changed"], "{answer}");
    assert!(answer["warnings"][0].as_str().is_some_and(|warning| warning.contains("U+5F20")), "{answer}");
}

/// The host had no font when the values were written, and has it when they are made page content.
#[test]
fn a_font_that_came_since_draws_the_text_before_it_is_flattened() {
    let _one = in_a_page();
    for (command, params) in [("file.flatten", json!({})), ("file.removeHidden", json!({ "categories": ["formFields"] }))] {
        package::fonts_from_package();
        let mut doc = form();
        run(&mut doc, "form.fill", json!({ "values": { "nm": "张三 Zhang" } }));
        let button = json!({ "page": 1, "kind": "button", "frame": frame(80), "caption": "提交" });
        run(&mut doc, "form.addField", button);
        let undrawn = doc.undrawn();
        assert_eq!(undrawn["edits"], 2, "{undrawn}");
        run_with_font(&mut doc, command, params);
        let text = page_text(&mut doc);
        assert!(text.contains("张三 Zhang") && text.contains("提交") && !text.contains('?'), "{command}: {text:?}");
        assert_eq!(doc.undrawn(), undrawn, "{command} drew all of it");
    }
}

/// A button's caption is drawn from the document fonts, as a field's value is.
#[test]
fn a_buttons_caption_asks_for_its_font() {
    let _one = in_a_page();
    let mut doc = PdfDocument::create("form.pdf", 300, 400).unwrap();
    let button = json!({ "page": 1, "kind": "button", "name": "send", "frame": frame(80), "caption": "提交" });
    let answer = run_with_font(&mut doc, "form.addField", button);
    assert!(answer.get("warnings").is_none(), "{answer}");
    // Its text colour draws it again, in an editor that has not loaded the font yet.
    package::fonts_from_package();
    let look = json!({ "field": "send", "appearance": { "textColor": { "rgb": "#0000FF" } } });
    let answer = run_with_font(&mut doc, "form.setProps", look);
    assert!(answer.get("warnings").is_none(), "{answer}");
    run(&mut doc, "file.flatten", json!({ "fields": "flatten" }));
    assert_eq!(page_text(&mut doc), "提交");
}

/// A batch of the object model answers each command's own answer, its warning with it.
#[test]
fn a_model_batch_answers_what_its_commands_drew_as_question_marks() {
    let _one = in_a_page();
    let mut doc = form();
    let fill = |value: &str| json!({ "op": "command", "id": "form.fill", "params": { "values": { "nm": value } } });
    let batch = json!({ "ops": [fill("Zhang"), fill("张三 Zhang")] });
    let answer = kition_kit::session::model::Exchange::new().batch(&mut doc, &batch, false).unwrap();
    assert!(answer["results"][0].get("warnings").is_none(), "{answer}");
    let warnings = answer["results"][1]["warnings"].as_array().unwrap_or_else(|| panic!("no warning: {answer}"));
    assert_eq!(warnings.len(), 1, "{answer}");
    let warning = warnings[0].as_str().unwrap();
    assert!(warning.contains('张') && warning.contains('三'), "{warning}");
}
