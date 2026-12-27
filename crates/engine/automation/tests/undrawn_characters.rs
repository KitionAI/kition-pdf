//! Regression (`regressions/issue-undrawn-characters`): text no font here can draw (Chinese in a
//! headless process, which has no face for it) showed as `?` while every tool answered success, and
//! flattening then left only the `?` on the page: the value was gone. Now the tool that draws it
//! warns, naming the characters, and flattening refuses. A test binary of its own: it needs a
//! process to which no face was added.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use kition_pdf_automation::{Automation, Content};
use kition_pdf_engine::Session;
use serde_json::{Value, json};

fn json_of(content: Vec<Content>) -> Value {
    match content.into_iter().next() {
        Some(Content::Json(v)) => v,
        other => panic!("expected JSON: {other:?}"),
    }
}

fn tool(a: &mut Automation, name: &str, args: Value) -> Value {
    json_of(a.call(name, &args).unwrap_or_else(|e| panic!("{name} {args}: {e}")))
}

fn refused(a: &mut Automation, name: &str, args: Value) -> String {
    match a.call(name, &args) {
        Err(e) => e.to_string(),
        Ok(answer) => panic!("{name} {args} was not refused: {answer:?}"),
    }
}

/// A folder of the test `test`, holding `bytes` as `file.pdf`, and the file open.
fn open(test: &str, bytes: &[u8]) -> (Automation, u64, PathBuf) {
    let dir = std::env::temp_dir().join(format!("kition-pdf-undrawn-{test}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("file.pdf"), bytes).unwrap();
    let mut a = Automation::new().with_root(&dir).unwrap();
    let doc = tool(&mut a, "doc_open", json!({"path": "file.pdf"}))["doc"].as_u64().unwrap();
    (a, doc, dir)
}

/// A new blank page, open.
fn setup(test: &str) -> (Automation, u64) {
    let (a, doc, _) = open(test, &Session::new().create_blank(300.0, 400.0, 1).unwrap());
    (a, doc)
}

fn frame(y: u32) -> Value {
    json!({ "x": 20, "y": y, "width": 200, "height": 22 })
}

/// The one warning of an answer names each of `chars` and no other character.
fn warns(answer: &Value, chars: &str) {
    let warnings = answer["warnings"].as_array().unwrap_or_else(|| panic!("no warning: {answer}"));
    assert_eq!(warnings.len(), 1, "{answer}");
    let warning = warnings[0].as_str().unwrap();
    for c in chars.chars() {
        assert!(warning.contains(c), "{c} is not named: {warning}");
    }
    assert_eq!(warning.matches("U+").count(), chars.chars().count(), "only these are named: {warning}");
}

/// A blank page with a Helvetica text field `nm`.
fn setup_field(test: &str) -> (Automation, u64) {
    let (mut a, doc) = setup(test);
    tool(&mut a, "form.addField", json!({ "doc": doc, "page": 1, "kind": "text", "name": "nm", "frame": frame(20) }));
    (a, doc)
}

fn fill(a: &mut Automation, doc: u64, value: &str) -> Value {
    tool(a, "form.fill", json!({ "doc": doc, "values": { "nm": value } }))
}

fn value(a: &mut Automation, doc: u64) -> Value {
    tool(a, "form.listFields", json!({ "doc": doc }))["fields"][0]["value"].clone()
}

fn page_text(a: &mut Automation, doc: u64) -> String {
    tool(a, "text.extract", json!({ "doc": doc }))["pages"][0]["text"].as_str().unwrap().to_owned()
}

/// A one-page file whose objects from the fourth on are `objects`, with the widgets `annots` and the
/// form `form`.
fn file(form: &str, annots: &str, objects: &[&str]) -> Vec<u8> {
    let fixed = [
        format!("<< /Type /Catalog /Pages 2 0 R /AcroForm << {form} >> >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 300 400] >>".to_owned(),
        format!("<< /Type /Page /Parent 2 0 R /Annots [{annots}] >>"),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in fixed.iter().map(String::as_str).chain(objects.iter().copied()).enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).bytes());
    out.extend(offsets.iter().flat_map(|offset| format!("{offset:010} 00000 n \n").into_bytes()));
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", offsets.len() + 1).bytes());
    out
}

#[test]
fn a_value_drawn_as_question_marks_is_warned_of() {
    let (mut a, doc) = setup_field("fill");
    let latin = fill(&mut a, doc, "Zhang?");
    assert!(latin.get("warnings").is_none(), "the field's font draws all of it: {latin}");
    warns(&fill(&mut a, doc, "张三 Zhang"), "张三");
    // A property that draws the value again.
    let props = |a: &mut Automation, props: Value| {
        let mut all = json!({ "doc": doc, "field": "nm" });
        all.as_object_mut().unwrap().extend(props.as_object().unwrap().clone());
        tool(a, "form.setProps", all)
    };
    warns(&props(&mut a, json!({ "align": "center" })), "张三");
    // Through the tool that runs a command by its id, once.
    let measured = json!({ "doc": doc, "page": 1, "points": [[20, 60], [220, 60]], "label": "李" });
    warns(&tool(&mut a, "command_run", json!({ "id": "measure.distance", "params": measured })), "李");
    // An undo draws nothing, and nothing is left over for the next edit.
    let undone = tool(&mut a, "edit_undo", json!({ "doc": doc }));
    assert!(undone.get("warnings").is_none(), "{undone}");
    let latin = fill(&mut a, doc, "Zhang");
    assert!(latin.get("warnings").is_none(), "{latin}");
}

#[test]
fn a_value_drawn_as_question_marks_is_never_flattened() {
    let (mut a, doc) = setup_field("flatten");
    fill(&mut a, doc, "张三 Zhang");

    let flatten = json!({ "doc": doc, "fields": "flatten" });
    let why = refused(&mut a, "file.flatten", flatten.clone());
    assert!(why.contains('张') && why.contains('三') && why.contains("page 1"), "{why}");
    let why = refused(&mut a, "file.removeHidden", json!({ "doc": doc, "categories": ["formFields"] }));
    assert!(why.contains('张'), "taking the form away flattens it: {why}");
    assert_eq!(value(&mut a, doc), "张三 Zhang", "the field and its value are still there");

    // A value that can be drawn again is flattened as ever, question marks of its own included.
    fill(&mut a, doc, "Zhang? Who?");
    tool(&mut a, "file.flatten", flatten);
    assert_eq!(tool(&mut a, "form.listFields", json!({ "doc": doc }))["fields"], json!([]));
    assert_eq!(page_text(&mut a, doc), "Zhang? Who?");
}

/// A field of one line shows its value's line breaks as spaces, not as `?`.
#[test]
fn a_line_break_in_a_field_of_one_line_is_a_space() {
    let (mut a, doc) = setup_field("line-break");
    let filled = fill(&mut a, doc, "Li\nZhang\r\nZhao");
    assert!(filled.get("warnings").is_none(), "{filled}");
    tool(&mut a, "file.flatten", json!({ "doc": doc }));
    assert_eq!(page_text(&mut a, doc), "Li Zhang Zhao");
}

/// What the page shows is what is judged: the file says nothing of it, and the session that wrote it
/// is gone.
#[test]
fn a_file_that_shows_question_marks_is_judged_by_what_it_shows() {
    let (mut a, doc) = setup_field("saved");
    fill(&mut a, doc, "张三");
    tool(&mut a, "doc_save", json!({ "doc": doc, "path": "saved.pdf" }));
    let again = tool(&mut a, "doc_open", json!({ "path": "saved.pdf" }))["doc"].clone();
    assert!(refused(&mut a, "file.flatten", json!({ "doc": again })).contains('张'), "saved and opened again");

    // The same from another program: a text box and a field whose appearances show "??".
    let shows = "<< /Type /XObject /Subtype /Form /BBox [0 0 200 20] /Resources << /Font << /F 4 0 R >> >> /Length 30 >>\nstream\nBT /F 12 Tf 2 6 Td (??) Tj ET \nendstream";
    let bytes = file(
        "/Fields [5 0 R] /DA (/F 12 Tf 0 g) /DR << /Font << /F 4 0 R >> >>",
        "5 0 R 6 0 R",
        &[
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (nm) /V <FEFF5F204E09> /P 3 0 R /Rect [20 300 220 320] /F 4 /DA (/F 12 Tf 0 g) /AP << /N 7 0 R >> >>",
            "<< /Type /Annot /Subtype /FreeText /Contents <FEFF674E56DB> /P 3 0 R /Rect [20 200 220 220] /F 4 /DA (/F 12 Tf 0 g) /AP << /N 7 0 R >> >>",
            shows,
        ],
    );
    let (mut a, doc, _) = open("other-program", &bytes);
    let why = refused(&mut a, "file.flatten", json!({ "doc": doc, "fields": "flatten", "comments": "keep" }));
    assert!(why.contains('张') && why.contains('三'), "{why}");
    let why = refused(&mut a, "file.flatten", json!({ "doc": doc, "comments": "flatten", "fields": "keep" }));
    assert!(why.contains('李') && why.contains('四'), "{why}");
}

/// A field's own composite font (`UniJIS-UCS2-H`) writes `?` for what two bytes can't hold.
#[test]
fn a_font_of_two_byte_characters_is_judged_too() {
    let bytes = file(
        "/Fields [5 0 R] /DA (/HeiMin 12 Tf 0 g) /DR << /Font << /HeiMin 4 0 R >> >>",
        "5 0 R",
        &[
            "<< /Type /Font /Subtype /Type0 /BaseFont /HeiseiMin-W3 /Encoding /UniJIS-UCS2-H /DescendantFonts [<< /Type /Font /Subtype /CIDFontType0 /BaseFont /HeiseiMin-W3 /CIDSystemInfo << /Registry (Adobe) /Ordering (Japan1) /Supplement 6 >> >>] >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (nm) /P 3 0 R /Rect [20 300 220 320] /F 4 /DA (/HeiMin 12 Tf 0 g) >>",
        ],
    );
    let (mut a, doc, _) = open("ucs2", &bytes);
    let held = fill(&mut a, doc, "令和");
    assert!(held.get("warnings").is_none(), "the field's font has these: {held}");
    warns(&fill(&mut a, doc, "\u{20000}令"), "\u{20000}");
    let why = refused(&mut a, "file.flatten", json!({ "doc": doc }));
    assert!(why.contains("U+20000") && !why.contains('令'), "{why}");
    assert_eq!(value(&mut a, doc), "\u{20000}令");
    fill(&mut a, doc, "令和");
    tool(&mut a, "file.flatten", json!({ "doc": doc }));
    assert_eq!(tool(&mut a, "form.listFields", json!({ "doc": doc }))["fields"], json!([]));
}

#[test]
fn every_tool_that_draws_typed_text_warns() {
    let point = |x: u32, y: u32| json!([x, y]);
    let tools = [
        ("comment.add", json!({ "kind": "textbox", "frame": frame(20), "body": "文本框AB" }), "文本框", "comments"),
        ("comment.add", json!({ "kind": "stamp", "at": [150, 150], "stamp": "approved", "dynamic": true, "name": "赵" }), "赵", "comments"),
        ("measure.distance", json!({ "points": [point(20, 60), point(220, 60)], "label": "边长" }), "边长", "comments"),
        ("fillSign.add", json!({ "kind": "text", "at": [20, 80], "text": "签名李" }), "签名李", "comments"),
        ("form.addField", json!({ "kind": "button", "frame": frame(120), "caption": "提交 Go" }), "提交", "fields"),
    ];
    for (i, (name, params, characters, part)) in tools.into_iter().enumerate() {
        let (mut a, doc) = setup(&format!("tool-{i}"));
        let mut args = json!({ "doc": doc, "page": 1 });
        args.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        warns(&tool(&mut a, name, args), characters);
        let why = refused(&mut a, "file.flatten", json!({ "doc": doc, part: "flatten" }));
        assert!(characters.chars().all(|c| why.contains(c)), "{name}: {why}");
    }

    // The words over a redacted area are for good: they are refused before anything is marked.
    let (mut a, doc) = setup("redact");
    let why = refused(&mut a, "redaction.mark", json!({ "doc": doc, "page": 1, "frame": frame(160), "overlay": "已删" }));
    assert!(why.contains("U+5DF2"), "{why}");
}

/// A list box shows the options its box has room for; one below it is neither warned of nor lost.
#[test]
fn only_what_the_page_shows_counts() {
    let (mut a, doc) = setup("list");
    let option = |label: &str| json!({ "value": label, "label": label });
    let list = |options: Value| json!({ "doc": doc, "page": 1, "kind": "listBox", "name": "nm", "frame": { "x": 20, "y": 20, "width": 200, "height": 30 }, "options": options });
    let below = tool(&mut a, "form.addField", list(json!([option("One"), option("Two"), option("Three"), option("Four"), option("五")])));
    assert!(below.get("warnings").is_none(), "{below}");
    tool(&mut a, "file.flatten", json!({ "doc": doc }));
    assert!(page_text(&mut a, doc).starts_with("One"));

    let (mut a, doc) = setup("list-top");
    warns(&tool(&mut a, "form.addField", list(json!([option("一"), option("Two")]))), "一");
    assert!(refused(&mut a, "file.flatten", json!({ "doc": doc })).contains('一'));
}

/// Each step of a batch warns of its own text, and the batch does not say it again.
#[test]
fn a_batch_warns_step_by_step() {
    let (mut a, doc) = setup_field("batch");
    let step = |value: &str| json!({ "command": "form.fill", "params": { "values": { "nm": value } } });
    let answer = tool(&mut a, "edit.batch", json!({ "doc": doc, "steps": [step("张"), step("Zhang"), step("李")] }));
    assert!(answer.get("warnings").is_none(), "{answer}");
    let told = answer.to_string();
    assert_eq!((told.matches("warnings").count(), told.matches("U+5F20").count(), told.matches("U+674E").count()), (2, 1, 1), "{answer}");
}
