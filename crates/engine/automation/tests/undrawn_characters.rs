//! Regression (`regressions/issue-undrawn-characters`): text no font here can draw (Chinese in a
//! headless process, which has no face for it) showed as `?` while every tool answered success, and
//! flattening then left only the `?` on the page: the value was gone. Now the tool that draws it
//! warns, naming the characters, and flattening refuses. A test binary of its own: it needs a
//! process to which no face was added.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_pdf_automation::{Automation, Content};
use kition_pdf_engine::Session;
use serde_json::{Value, json};

fn tool(a: &mut Automation, name: &str, args: Value) -> Value {
    match a.call(name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}")).remove(0) {
        Content::Json(v) => v,
        other => panic!("expected JSON: {other:?}"),
    }
}

/// A new blank page, open.
fn setup(test: &str) -> (Automation, u64) {
    let dir = std::env::temp_dir().join(format!("kition-pdf-undrawn-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let s = Session::new();
    std::fs::write(dir.join("blank.pdf"), s.create_blank(300.0, 400.0, 1).unwrap().as_slice()).unwrap();
    let mut a = Automation::new().with_root(&dir).unwrap();
    let doc = tool(&mut a, "doc_open", json!({"path": "blank.pdf"}))["doc"].as_u64().unwrap();
    (a, doc)
}

fn frame(y: u32) -> Value {
    json!({ "x": 20, "y": y, "width": 200, "height": 22 })
}

/// The one warning of an answer names each of `chars`.
fn warns(answer: &Value, chars: &str) {
    let warnings = answer["warnings"].as_array().unwrap_or_else(|| panic!("no warning: {answer}"));
    assert_eq!(warnings.len(), 1, "{answer}");
    let warning = warnings[0].as_str().unwrap();
    for c in chars.chars() {
        assert!(warning.contains(c), "{c} is not named: {warning}");
    }
}

/// A blank page with a Helvetica text field `nm`.
fn setup_field(test: &str) -> (Automation, u64) {
    let (mut a, doc) = setup(test);
    tool(&mut a, "form.addField", json!({ "doc": doc, "page": 1, "kind": "text", "name": "nm", "frame": frame(20) }));
    (a, doc)
}

#[test]
fn a_value_drawn_as_question_marks_is_warned_of() {
    let (mut a, doc) = setup_field("fill");
    let latin = tool(&mut a, "form.fill", json!({ "doc": doc, "values": { "nm": "Zhang" } }));
    assert!(latin.get("warnings").is_none(), "the field's font draws all of it: {latin}");
    warns(&tool(&mut a, "form.fill", json!({ "doc": doc, "values": { "nm": "张三 Zhang" } })), "张三");
}

#[test]
fn a_value_drawn_as_question_marks_is_never_flattened() {
    let (mut a, doc) = setup_field("flatten");
    tool(&mut a, "form.fill", json!({ "doc": doc, "values": { "nm": "张三 Zhang" } }));

    let flatten = json!({ "doc": doc, "fields": "flatten" });
    let refused = a.call("file.flatten", &flatten).expect_err("flattening would lose the value").to_string();
    assert!(refused.contains('张') && refused.contains('三'), "{refused}");
    let fields = tool(&mut a, "form.listFields", json!({ "doc": doc }));
    assert_eq!(fields["fields"][0]["value"], "张三 Zhang", "the field and its value are still there: {fields}");

    // A value that can be drawn again is flattened as ever.
    tool(&mut a, "form.fill", json!({ "doc": doc, "values": { "nm": "Zhang" } }));
    tool(&mut a, "file.flatten", flatten);
}

#[test]
fn every_tool_that_draws_typed_text_warns() {
    let (mut a, doc) = setup("tools");
    warns(&tool(&mut a, "comment.add", json!({ "doc": doc, "page": 1, "kind": "textbox", "frame": frame(20), "body": "文本框AB" })), "文本框");
    warns(&tool(&mut a, "fillSign.add", json!({ "doc": doc, "page": 1, "kind": "text", "at": [20, 80], "text": "签名李" })), "签名李");
    warns(&tool(&mut a, "form.addField", json!({ "doc": doc, "page": 1, "kind": "button", "frame": frame(120), "caption": "提交" })), "提交");
    let area = json!({ "doc": doc, "page": 1, "frame": frame(160), "overlay": "已删" });
    warns(&tool(&mut a, "redaction.mark", area), "已删");

    let refused = a.call("file.flatten", &json!({ "doc": doc, "comments": "flatten" })).expect_err("the text boxes").to_string();
    assert!(refused.contains('文'), "{refused}");
}
