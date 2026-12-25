//! Regression (`regressions/issue-chinese-in-marks`): Chinese in a header, a footer or a watermark was
//! refused, and a measurement's label, the name on a stamp and the words over a redacted area became
//! `?`, the last for good. Now all of them are drawn from the kit's document fonts, as added page text
//! is, and the command asks for the font before it writes the text (engine contract E9c), also for a
//! text box an agent adds (`textBox`). A test binary of its own: the fonts are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use kition_kit::KitDocument;
use kition_pdf_fonts::package;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

const FILE: &str = "droid-sans-fallback/DroidSansFallbackFull.ttf";
const ARABIC: &str = "noto-sans-arabic/NotoSansArabic-Variable.ttf";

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

/// The files `command` waits for.
fn asked(doc: &PdfDocument, command: &str, params: &Value) -> Vec<String> {
    let _ = doc.command_fonts(command, params);
    let fonts = kition_kit::resources::FONTS;
    doc.package_resources().iter().map(|path| kition_kit::resources::file_of(fonts, path).expect("a font of the package").to_owned()).collect()
}

/// Runs `command` as a host does: the fonts it asks for first, which are `files`, then the command.
fn run_with(doc: &mut PdfDocument, command: &str, params: Value, files: &[&str]) -> Value {
    let wanted = asked(doc, command, &params);
    assert_eq!(wanted, files, "{command} {params}");
    for file in &wanted {
        assert!(PdfDocument::add_package_resource(&format!("{}/{file}", kition_kit::resources::FONTS), read(file)), "{file}");
    }
    if !wanted.is_empty() {
        doc.resources_came();
    }
    run(doc, command, params)
}

fn run(doc: &mut PdfDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn blank() -> PdfDocument {
    PdfDocument::create("notice.pdf", 612, 792).unwrap()
}

/// The text of the first page, whose comments and marks are part of it once flattened.
fn page_text(doc: &mut PdfDocument) -> String {
    run(doc, "text.extract", json!({}))["pages"][0]["text"].as_str().unwrap_or_default().to_owned()
}

/// What the appearances of the page's comments show as text: the page's, once they are part of it.
fn flattened(doc: &mut PdfDocument) -> String {
    let bytes = doc.save(Some("saved.pdf")).unwrap();
    let mut copy = PdfDocument::open("saved.pdf", &bytes).unwrap();
    run(&mut copy, "file.flatten", json!({}));
    page_text(&mut copy)
}

/// How many Type 3 fonts (glyphs drawn from a document font) each page has among its resources.
fn drawn_fonts(doc: &mut PdfDocument) -> Vec<Vec<String>> {
    let file = kition_pdf_cos::Document::open(Arc::new(doc.save(Some("saved.pdf")).unwrap())).unwrap();
    let of_page = |page: &kition_pdf_model::Page| {
        let resources = file.resolve(page.dict.get(b"Resources").unwrap()).as_dict().cloned().unwrap();
        let Some(fonts) = resources.get(b"Font").map(|fonts| file.resolve(fonts)) else { return Vec::new() };
        let fonts = fonts.as_dict().unwrap().iter().filter(|(_, font)| file.resolve(font).as_dict().unwrap().name(b"Subtype") == Some(b"Type3"));
        fonts.filter_map(|(_, font)| font.as_ref().map(|font: kition_pdf_cos::ObjRef| format!("{font:?}"))).collect()
    };
    kition_pdf_model::pages(&file).iter().map(of_page).collect()
}

#[test]
fn a_header_a_footer_and_a_watermark_are_written_in_chinese() {
    let _one = in_a_page();
    let mut doc = blank();
    run(&mut doc, "page.insertBlank", json!({ "at": 2 }));
    let marks = json!({ "headerCenter": "图书馆 Winter", "footerRight": "第 <<1>> 页，共 <<n>> 页" });
    run_with(&mut doc, "file.setHeaderFooter", marks, &[FILE]);
    let text = page_text(&mut doc);
    assert!(text.contains("图书馆 Winter") && text.contains("第 1 页，共 2 页"), "{text:?}");
    let fonts = drawn_fonts(&mut doc);
    assert!(fonts[0].len() == 1 && fonts[0] == fonts[1], "the pages share the glyphs: {fonts:?}");

    package::fonts_from_package();
    run_with(&mut doc, "file.setWatermark", json!({ "text": "机密\nDRAFT" }), &[FILE]);
    let text = page_text(&mut doc);
    assert!(text.contains("机密") && text.contains("DRAFT") && !text.contains('?'), "{text:?}");
    assert_eq!(drawn_fonts(&mut doc)[0].len(), 2);

    // The glyphs of a mark go with it: when it is replaced, and when it is taken away.
    run(&mut doc, "file.setWatermark", json!({ "text": "样本", "replace": true }));
    assert_eq!(drawn_fonts(&mut doc)[0].len(), 2);
    run(&mut doc, "file.setWatermark", json!({ "text": "SAMPLE", "replace": true }));
    assert_eq!(drawn_fonts(&mut doc)[0], fonts[0]);
    let text = page_text(&mut doc);
    assert!(text.contains("SAMPLE") && !text.contains("样本") && text.contains("图书馆"), "{text:?}");
}

/// Letters that join and run right to left are not written one by one from the left.
#[test]
fn a_mark_nothing_here_can_write_is_refused_and_changes_nothing() {
    let _one = in_a_page();
    let mut doc = blank();
    let before = doc.save(Some("saved.pdf")).unwrap();
    for (command, params, code) in [
        ("file.setHeaderFooter", json!({ "headerLeft": "مرحبا" }), "U+0645"),
        ("file.setWatermark", json!({ "text": "\u{e123}" }), "U+E123"),
        ("redaction.mark", json!({ "page": 1, "frame": { "x": 72, "y": 72, "width": 128, "height": 48 }, "overlay": "\u{e123}" }), "U+E123"),
    ] {
        for file in asked(&doc, command, &params) {
            assert!([ARABIC, FILE].contains(&file.as_str()), "{file}");
            PdfDocument::add_package_resource(&format!("{}/{file}", kition_kit::resources::FONTS), read(&file));
        }
        let refused = doc.execute(command, params).unwrap_err();
        assert!(refused.contains(code), "{command}: {refused}");
    }
    assert_eq!(doc.save(Some("saved.pdf")).unwrap(), before);
}

#[test]
fn the_words_over_a_redacted_area_are_written_in_chinese() {
    let _one = in_a_page();
    let mut doc = blank();
    run(&mut doc, "page.addText", json!({ "page": 1, "at": [80, 80], "width": 300, "text": "Secret 42" }));
    let area = json!({ "page": 1, "frame": { "x": 72, "y": 72, "width": 200, "height": 48 }, "overlay": "已遮盖" });
    run_with(&mut doc, "redaction.mark", area, &[FILE]);
    // What a mark looks for is on the page already, and is not written.
    package::fonts_from_package();
    assert!(asked(&doc, "redaction.mark", &json!({ "find": "已遮盖" })).is_empty());

    // The mark of a file opened later: applying it writes its words.
    let bytes = doc.save(Some("saved.pdf")).unwrap();
    let mut doc = PdfDocument::open("saved.pdf", &bytes).unwrap();
    let early = doc.execute("redaction.apply", json!({})).unwrap_err();
    assert!(early.contains("U+5DF2"), "never question marks for good: {early}");
    assert!(page_text(&mut doc).contains("Secret 42"), "and nothing was removed");
    package::fonts_from_package();
    run_with(&mut doc, "redaction.apply", json!({}), &[FILE]);
    let text = page_text(&mut doc);
    assert!(text.contains("已遮盖") && !text.contains('?') && !text.contains("Secret"), "{text:?}");
}

#[test]
fn a_comment_that_shows_chinese_on_the_page_is_drawn_with_it() {
    let _one = in_a_page();
    for (command, params, shown) in [
        (
            "comment.add",
            json!({ "page": 1, "kind": "textbox", "frame": { "x": 40, "y": 40, "width": 200, "height": 40 }, "body": "中文文本框" }),
            "中文文本框",
        ),
        ("comment.add", json!({ "page": 1, "kind": "stamp", "at": [300, 300], "stamp": "approved", "dynamic": true, "name": "张三" }), "By 张三 at"),
        ("measure.distance", json!({ "page": 1, "points": [[72, 72], [400, 72]], "label": "临街" }), "临街: 4.56 in"),
    ] {
        package::fonts_from_package();
        let mut doc = blank();
        run_with(&mut doc, command, params, &[FILE]);
        let text = flattened(&mut doc);
        assert!(text.contains(shown) && !text.contains('?'), "{command}: {text:?}");
    }
}

/// An agent's word for a text box is `textBox`, and it is one step of a batch.
#[test]
fn a_text_box_an_agent_adds_asks_for_its_font() {
    let _one = in_a_page();
    let doc = blank();
    let of = |kind: &str| json!({ "page": "page:p4", "kind": kind, "frame": { "x": 40, "y": 40, "width": 200, "height": 40 }, "body": "中文文本框" });
    assert!(asked(&doc, "comment.add", &of("rectangle")).is_empty(), "its body is not on the page");
    for kind in ["textBox", "callout"] {
        package::fonts_from_package();
        assert_eq!(asked(&doc, "comment.add", &of(kind)), [FILE], "{kind}");
    }
    package::fonts_from_package();
    assert_eq!(asked(&doc, "edit.batch", &json!({ "steps": [{ "command": "comment.add", "params": of("textBox") }] })), [FILE]);
}

/// A colour draws a measurement's label again.
#[test]
fn what_is_drawn_again_asks_for_its_font_too() {
    let _one = in_a_page();
    let mut doc = blank();
    run_with(&mut doc, "measure.distance", json!({ "page": 1, "points": [[72, 72], [400, 72]], "label": "临街" }), &[FILE]);
    package::fonts_from_package();
    let list = run(&mut doc, "comment.list", json!({}));
    let id = list["threads"][0]["id"].as_str().or(list["comments"][0]["id"].as_str()).unwrap_or_else(|| panic!("{list}"));
    let style = json!({ "id": id, "color": { "rgb": "#FF0000" } });
    run_with(&mut doc, "comment.edit", style, &[FILE]);
    let text = flattened(&mut doc);
    assert!(text.contains("临街: 4.56 in"), "{text:?}");
    // A note's text is not drawn on the page.
    package::fonts_from_package();
    let mut doc = blank();
    assert!(asked(&doc, "comment.add", &json!({ "page": 1, "at": [40, 40], "body": "中文批注" })).is_empty());
    run(&mut doc, "comment.add", json!({ "page": 1, "at": [40, 40], "body": "中文批注" }));
}
