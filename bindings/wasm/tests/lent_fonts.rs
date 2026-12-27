//! Regression (`regressions/issue-host-fonts`): text is added to a page in a font installed where
//! the host runs. The kit asks for the font before the command that writes the text runs (engine
//! contract E9b), takes it out of a collection and by its Chinese name, and says so when the host
//! has it but could not lend it. A test binary of its own: lent fonts are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_fontbook::testing::{TestFont, collection};
use kition_kit::KitDocument;
use kition_kit::fonts::{FontFamilyEntry, FontFile, FontUse};
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

fn run(doc: &mut PdfDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn font(font_family: &str, weight: u16, italic: bool) -> FontUse {
    FontUse { font_family: font_family.into(), weight: Some(weight), italic: Some(italic) }
}

fn title(family: &str) -> Value {
    json!({ "page": 1, "at": [72, 72], "width": 400, "text": "中文标题 Q1", "fontFamily": family })
}

#[test]
fn text_is_added_in_a_font_the_host_lends() {
    let mut doc = PdfDocument::create("notice.pdf", 612, 792).unwrap();
    let refused = |doc: &mut PdfDocument, family: &str| doc.execute("page.addText", title(family)).unwrap_err();
    assert!(refused(&mut doc, "测试宋体").contains("unknown font family"), "a host that lends no fonts");

    PdfDocument::set_font_families(&[
        FontFamilyEntry { font_family: "Test Song".into(), local_names: vec!["测试宋体".into()] },
        FontFamilyEntry { font_family: "Broken Hei".into(), local_names: Vec::new() },
    ]);
    // What the command needs, before it runs.
    assert_eq!(doc.command_fonts("page.addText", &title("测试宋体")), [font("测试宋体", 400, false)]);
    let mut bold = title("测试宋体");
    bold["bold"] = json!(true);
    assert_eq!(doc.command_fonts("page.addText", &bold), [font("测试宋体", 700, false)]);
    let batch = json!({ "steps": [{ "command": "page.addText", "params": bold }, { "command": "page.addText", "params": title("times") }, {}] });
    assert_eq!(doc.command_fonts("edit.batch", &batch), [font("测试宋体", 700, false)]);
    for (command, params) in [
        ("page.addText", title("courier")),
        ("page.addText", json!({ "fontFamily": 7 })),
        ("text.extract", title("Test Song")),
        ("page.addText", Value::Null),
    ] {
        assert!(doc.command_fonts(command, &params).is_empty(), "{command} {params}");
    }
    assert!(doc.font_families().is_empty());

    let song = collection(&[TestFont::new("Test Hei"), TestFont::new("Test Song").named("测试宋体").chars("中文标题")]);
    assert_eq!(PdfDocument::add_fonts(vec![FontFile { bytes: song.clone(), indices: vec![1] }]), 1);
    assert_eq!(PdfDocument::add_fonts(vec![FontFile { bytes: song, indices: vec![1] }]), 0, "lent again");

    run(&mut doc, "page.addText", title("测试宋体"));
    assert_eq!(run(&mut doc, "content.list", json!({}))["items"][0]["fontFamily"], json!("测试宋体"), "the name given is the name read");
    let text = run(&mut doc, "text.extract", json!({}))["pages"][0]["text"].as_str().unwrap_or_default().to_owned();
    assert!(text.contains("中文标题 Q1"), "{text:?}");
    let unembedded: Vec<String> = doc.check().into_iter().filter(|d| d.code == "pdf.font-not-embedded").map(|d| d.message).collect();
    assert!(unembedded.is_empty(), "{unembedded:#?}");

    // The document asks for the font again wherever it is opened next, in the styles it uses.
    let bytes = doc.save(Some("notice.pdf")).unwrap();
    assert!(bytes.windows(17).any(|window| window == b"/TestSong-Regular"), "the font the page names");
    let mut again = PdfDocument::open("notice.pdf", &bytes).unwrap();
    assert_eq!(again.font_families(), [font("测试宋体", 400, false)]);
    let restyle = json!({ "page": 1, "index": 1, "italic": true });
    assert_eq!(again.command_fonts("content.set", &restyle), [font("测试宋体", 400, true)]);
    run(&mut again, "content.set", restyle);
    assert_eq!(again.font_families(), [font("测试宋体", 400, true)]);

    let error = refused(&mut again, "Broken Hei");
    assert!(error.contains("\"Broken Hei\" is installed but could not be read"), "{error}");
    let error = refused(&mut again, "Nowhere Sans");
    assert!(error.contains("unknown font family \"Nowhere Sans\"") && error.contains("or a font installed on this computer"), "{error}");
}
