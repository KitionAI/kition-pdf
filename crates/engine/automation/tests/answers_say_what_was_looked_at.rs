//! Regression `issue-answers-nobody-sees`: an answer never says that there is nothing where nothing was looked at, and a
//! command does not pass over in silence what it was given to do.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use kition_pdf_automation::{Automation, Content};
use serde_json::{Value, json};

fn workdir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kition-pdf-looked-at-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn automation(dir: &std::path::Path) -> Automation {
    Automation::new().with_root(dir).unwrap()
}

fn ok(a: &mut Automation, command: &str, params: Value) -> Value {
    match a.call(command, &params).unwrap_or_else(|e| panic!("{command}: {e}")).remove(0) {
        Content::Json(answer) => answer,
        other => panic!("{command}: {other:?}"),
    }
}

/// Two pages are shown and one can be found by its number: the page tree lists the page twice, as `kids` says.
fn file(kids: &str) -> Vec<u8> {
    let content = "BT /F1 12 Tf 72 700 Td (Name: ____________) Tj ET";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [6 0 R] >> >>".to_string(),
        format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", kids.matches('R').count()),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> /Annots [6 0 R] >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Annot /Subtype /Widget /FT /Sig /T (Approval) /Rect [72 100 200 140] /P 3 0 R >>".into(),
        "<< /Title (Draft) /Author (Robin) >>".into(),
    ];
    pdf(&objects, "/Info 7 0 R")
}

/// A file of `objects`, the first its catalog, with `more` in its trailer.
fn pdf(objects: &[String], more: &str) -> Vec<u8> {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        rows.push_str(&format!("{:010} 00000 n \n", out.len()));
        out.extend(format!("{} 0 obj\n{object}\nendobj\n", i + 1).bytes());
    }
    let at = out.len();
    out.extend(format!("{rows}trailer\n<< /Root 1 0 R {more} /Size {} >>\nstartxref\n{at}\n%%EOF\n", objects.len() + 1).bytes());
    out
}

/// A page of `content` with the font F1, and nothing else in the file.
fn page_of(content: &str, font: &str) -> Vec<u8> {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        content.to_string(),
        font.to_string(),
    ];
    pdf(&objects, "")
}

/// `text` shown with the font F1.
fn shows(text: &str) -> String {
    let content = format!("BT /F1 12 Tf 72 700 Td ({text}) Tj ET");
    format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len())
}

/// A font that is not in the file, described as `style` says.
fn described(name: &str, style: &str) -> String {
    format!(
        "<< /Type /Font /Subtype /TrueType /BaseFont /{name} /Encoding /WinAnsiEncoding /FirstChar 32 /LastChar 126 /Widths [{}] /FontDescriptor << /Type /FontDescriptor /FontName /{name} /Flags 32 /Ascent 900 /Descent -200 /FontBBox [0 -200 1000 900] {style} >> >>",
        "500 ".repeat(95)
    )
}

fn has(bytes: &[u8], word: &str) -> bool {
    bytes.windows(word.len()).any(|part| part == word.as_bytes())
}

#[test]
fn a_file_whose_structure_is_not_read_is_not_answered_for() {
    let dir = workdir("shown");
    std::fs::write(dir.join("whole.pdf"), file("3 0 R")).unwrap();
    std::fs::write(dir.join("shown.pdf"), file("3 0 R 3 0 R")).unwrap();
    let mut a = automation(&dir);
    let whole = ok(&mut a, "doc_open", json!({ "path": "whole.pdf" }));
    let shown = ok(&mut a, "doc_open", json!({ "path": "shown.pdf" }));
    assert_eq!((whole["editable"].as_bool(), shown["editable"].as_bool()), (Some(true), Some(false)), "{shown}");
    let why = shown["readOnlyReason"].as_str().unwrap();
    for (command, found) in [
        ("signature.list", "/count"),
        ("file.getHiddenInfo", "/total"),
        ("pdfa.verify", "/issues/0"),
        ("form.detectFields", "/fields/0"),
        ("file.auditSpace", "/categories/0"),
        ("accessibility.listFigures", "/count"),
        ("accessibility.check", "/results/0"),
    ] {
        // The same file, whole, has something of each.
        let answer = ok(&mut a, command, json!({ "doc": whole["doc"] }));
        assert!(answer.pointer(found).is_some(), "{command}: {answer}");
        let refused = a.call(command, &json!({ "doc": shown["doc"] })).unwrap_err().to_string();
        assert!(refused.contains("only the pages of this document can be shown") && refused.contains(why), "{command}: {refused}");
    }
    assert_eq!(ok(&mut a, "signature.list", json!({ "doc": whole["doc"] }))["count"], 1);
}

/// What the file lists of it is not empty either where its structure is not read: nothing was looked at.
#[test]
fn a_file_whose_structure_is_not_read_has_no_empty_lists() {
    let dir = workdir("lists");
    std::fs::write(dir.join("whole.pdf"), file("3 0 R")).unwrap();
    std::fs::write(dir.join("shown.pdf"), file("3 0 R 3 0 R")).unwrap();
    let mut a = automation(&dir);
    let whole = ok(&mut a, "doc_open", json!({ "path": "whole.pdf" }))["doc"].clone();
    let shown = ok(&mut a, "doc_open", json!({ "path": "shown.pdf" }))["doc"].clone();
    for (command, list) in [
        ("link.list", "links"),
        ("form.listFields", "fields"),
        ("content.list", "items"),
        ("comment.list", "threads"),
        ("bookmark.list", "bookmarks"),
        ("file.listRevisions", "revisions"),
        ("text.listLines", "lines"),
        ("text.listParagraphs", "paragraphs"),
        ("page.listImages", "images"),
    ] {
        let of =
            |doc: &Value| if matches!(list, "lines" | "paragraphs" | "images") { json!({ "doc": doc, "page": 1 }) } else { json!({ "doc": doc }) };
        let answer = ok(&mut a, command, of(&whole));
        assert!(answer[list].is_array(), "{command}: {answer}");
        let refused = a.call(command, &of(&shown)).map(|_| ()).unwrap_err().to_string();
        assert!(refused.contains("only the pages of this document can be shown"), "{command}: {refused}");
    }
    // The next comment of a file without one, and of one whose comments could not be read.
    for command in ["comment.next", "comment.previous"] {
        let none = |doc: &Value| a.call(command, &json!({ "doc": doc })).map(|_| ()).unwrap_err().to_string();
        let [none, unread] = [&whole, &shown].map(none);
        assert!(none.contains("the document has no comments"), "{command}: {none}");
        assert!(unread.contains("only the pages of this document can be shown"), "{command}: {unread}");
    }
}

/// The bookmarks of a file whose pages alone can be shown are read with its pages: they are listed as those of a whole file.
#[test]
fn bookmarks_of_a_file_that_is_only_shown_are_listed() {
    let dir = workdir("outline");
    let file = |kids: &str| {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /Outlines 4 0 R >>".to_string(),
            format!("<< /Type /Pages /Kids [{kids}] /Count {} >>", kids.matches('R').count()),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] >>".into(),
            "<< /Type /Outlines /First 5 0 R /Last 6 0 R /Count 2 >>".into(),
            "<< /Title (Harbour) /Parent 4 0 R /Next 6 0 R /First 7 0 R /Last 7 0 R /Count -1 /Dest [3 0 R /Fit] >>".into(),
            "<< /Title (Tides) /Parent 4 0 R /Prev 5 0 R /Dest [3 0 R /Fit] >>".into(),
            "<< /Title (Quay) /Parent 5 0 R /Dest [3 0 R /Fit] >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] >>".into(),
        ];
        pdf(&objects, "")
    };
    std::fs::write(dir.join("whole.pdf"), file("3 0 R 8 0 R")).unwrap();
    std::fs::write(dir.join("shown.pdf"), file("3 0 R 8 0 R 8 0 R")).unwrap();
    let mut a = automation(&dir);
    for name in ["whole.pdf", "shown.pdf"] {
        let doc = ok(&mut a, "doc_open", json!({ "path": name }));
        assert_eq!(doc["editable"], name == "whole.pdf", "{doc}");
        let mut list = |offset: u64| ok(&mut a, "bookmark.list", json!({ "doc": doc["doc"], "offset": offset }))["bookmarks"].clone();
        let all = list(0);
        let titles = [&all[0]["title"], &all[0]["children"][0]["title"], &all[1]["title"]];
        assert_eq!(titles, ["Harbour", "Quay", "Tides"], "{name}: {all}");
        assert_eq!((&all[0]["page"], &all[1]["page"]), (&json!(1), &json!(1)), "{name}: {all}");
        // Past the last one there is none.
        assert_eq!(list(3), json!([]), "{name}");
    }
}

/// A page whose content is damaged may have words and pictures that were not read: it is not said to have none.
#[test]
fn a_page_that_was_not_read_is_not_said_to_have_nothing_on_it() {
    let dir = workdir("page");
    let helvetica = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    std::fs::write(dir.join("blank.pdf"), page_of("<< /Length 0 >>\nstream\n\nendstream", helvetica)).unwrap();
    std::fs::write(dir.join("damaged.pdf"), page_of("<< /Filter /FlateDecode /Length 12 >>\nstream\nx~~~~~~~~~~~\nendstream", helvetica)).unwrap();
    let mut a = automation(&dir);
    let blank = ok(&mut a, "doc_open", json!({ "path": "blank.pdf" }))["doc"].clone();
    let damaged = ok(&mut a, "doc_open", json!({ "path": "damaged.pdf" }));
    assert_eq!(damaged["editable"], true, "{damaged}");
    for command in ["text.listLines", "text.listParagraphs", "page.listImages"] {
        assert_eq!(ok(&mut a, command, json!({ "doc": blank, "page": 1 }))["count"], 0, "{command}");
        let refused = a.call(command, &json!({ "doc": damaged["doc"], "page": 1 })).map(|_| ()).unwrap_err().to_string();
        assert!(
            refused.contains("page 1 could not be read in full, so this could not be looked for on it") && refused.contains("FlateDecode"),
            "{command}: {refused}"
        );
    }
}

/// What is not given of a paragraph's look stays as the paragraph has it, and what it has is known from the font as the
/// file describes it, not from the font's name.
#[test]
fn a_font_family_alone_leaves_bold_and_italic_as_they_are() {
    let dir = workdir("family");
    std::fs::write(dir.join("named.pdf"), page_of(&shows("Harbour notes"), &described("CIDFont#2BF1", "/FontWeight 700 /ItalicAngle -12"))).unwrap();
    let mut a = automation(&dir);
    let mut edited = |change: Value| {
        let doc = ok(&mut a, "doc_open", json!({ "path": "named.pdf" }))["doc"].clone();
        let was = ok(&mut a, "text.listParagraphs", json!({ "doc": doc, "page": 1 }))["paragraphs"][0].clone();
        assert_eq!((was["bold"].clone(), was["italic"].clone()), (json!(true), json!(true)), "{was}");
        let mut params = json!({ "doc": doc, "page": 1, "paragraph": 1 });
        params.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        let font = ok(&mut a, "text.edit", params)["paragraph"]["baseFont"].clone();
        ok(&mut a, "doc_close", json!({ "doc": doc, "discardChanges": true }));
        font
    };
    assert_eq!(edited(json!({ "fontFamily": "times" })), "Times-BoldItalic");
    assert_eq!(edited(json!({ "fontFamily": "times", "bold": false })), "Times-Italic");
    assert_eq!(edited(json!({ "fontFamily": "helvetica", "italic": false })), "Helvetica-Bold");
    assert_eq!(edited(json!({ "fontFamily": "courier", "bold": false, "italic": false })), "Courier");
}

/// A font may say that it is bold by nothing but its stems, and it may not say it: then the answer does not either, and the
/// font is not changed for a plain one without a word.
#[test]
fn a_font_family_alone_keeps_bold_or_asks_for_it() {
    let dir = workdir("stems");
    for (name, style) in [("stems.pdf", "/StemV 114 /ItalicAngle 0"), ("silent.pdf", "/StemV 80 /ItalicAngle 0")] {
        std::fs::write(dir.join(name), page_of(&shows("Harbour notes"), &described("CMBX10", style))).unwrap();
    }
    let mut a = automation(&dir);
    let mut open = |name: &str| ok(&mut a, "doc_open", json!({ "path": name }))["doc"].clone();
    let (stems, silent) = (open("stems.pdf"), open("silent.pdf"));
    let bold = |a: &mut Automation, doc: &Value| ok(a, "text.listParagraphs", json!({ "doc": doc, "page": 1 }))["paragraphs"][0]["bold"].clone();
    let edit = |doc: &Value, change: Value| {
        let mut params = json!({ "doc": doc, "page": 1, "paragraph": 1 });
        params.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        params
    };
    let font = |answer: Value| answer["paragraph"]["baseFont"].clone();

    assert_eq!(bold(&mut a, &stems), true);
    assert_eq!(font(ok(&mut a, "text.edit", edit(&stems, json!({ "fontFamily": "times" })))), "Times-Bold");

    assert_eq!(bold(&mut a, &silent), Value::Null);
    let refused = a.call("text.edit", &edit(&silent, json!({ "fontFamily": "times" }))).map(|_| ()).unwrap_err().to_string();
    assert!(refused.contains("nothing in the file says whether this paragraph is bold"), "{refused}");
    // What does not change the font asks for nothing, and with the answer the font changes.
    assert_eq!(font(ok(&mut a, "text.edit", edit(&silent, json!({ "fontSize": 14 })))), "CMBX10");
    assert_eq!(font(ok(&mut a, "text.edit", edit(&silent, json!({ "fontFamily": "times", "bold": true })))), "Times-Bold");
    assert_eq!(bold(&mut a, &silent), true);
}

/// Words that the font of a bold paragraph has no letters for are written in a bold one.
#[test]
fn letters_a_bold_font_does_not_have_stay_bold() {
    let dir = workdir("letters");
    std::fs::write(
        dir.join("stems.pdf"),
        page_of(&shows("Harbour notes"), &described("CMBX10", "/StemV 114").replace("/Encoding /WinAnsiEncoding", "")),
    )
    .unwrap();
    let mut a = automation(&dir);
    for place in ["paragraph", "line"] {
        let doc = ok(&mut a, "doc_open", json!({ "path": "stems.pdf" }))["doc"].clone();
        ok(&mut a, "text.edit", json!({ "doc": doc, "page": 1, place: 1, "text": "Caf\u{e9}" }));
        let lines = ok(&mut a, "text.listLines", json!({ "doc": doc, "page": 1 }))["lines"].clone();
        assert!(lines[0]["baseFont"].as_str().unwrap().ends_with("-Bold"), "{place}: {lines}");
    }
}

/// Some programs write the width of the letters where a font is described as that of its stems, and leave the weight out of
/// the program in the file: a plain font of theirs is not taken for bold, by what is answered and by what is written.
#[test]
fn a_plain_font_with_wide_stems_in_its_descriptor_stays_plain() {
    let dir = workdir("described");
    // A Type 1 program that says nothing but the width of its stems, with its private part in digits.
    let program = |stems: &str| {
        let mut key = 55665u16;
        let digits: String = format!("????dup /Private 8 dict dup begin {stems} /Subrs 0 array")
            .bytes()
            .map(|byte| {
                let sealed = byte ^ (key >> 8) as u8;
                key = u16::from(sealed).wrapping_add(key).wrapping_mul(52845).wrapping_add(22719);
                format!("{sealed:02X}")
            })
            .collect();
        let program = format!("%!PS-AdobeFont-1.0: F\n/FontMatrix [0.001 0 0 0.001 0 0] readonly def\ncurrentfile eexec\n{digits}");
        format!("<< /Length {} >>\nstream\n{program}\nendstream", program.len())
    };
    let mut a = automation(&dir);
    for (name, stems, described_stems, bold, kept) in [
        ("CMR10", "/StdVW [69] def", 118, json!(false), "Helvetica"),
        ("CMBX10", "/StdVW [114] def", 108, json!(true), "Helvetica-Bold"),
        // Where nothing says it, words alone are written as ever, in a plain font, and never refused.
        ("CMSS10", "", 118, Value::Null, "Helvetica"),
    ] {
        let style = format!("/StemV {described_stems} /FontFile 6 0 R");
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
            shows("Harbour notes"),
            described(name, &style).replace("/Subtype /TrueType", "/Subtype /Type1").replace("/Encoding /WinAnsiEncoding", ""),
            program(stems),
        ];
        std::fs::write(dir.join("notes.pdf"), pdf(&objects, "")).unwrap();
        for place in ["paragraph", "line"] {
            let doc = ok(&mut a, "doc_open", json!({ "path": "notes.pdf" }))["doc"].clone();
            let paragraphs = ok(&mut a, "text.listParagraphs", json!({ "doc": doc, "page": 1 }))["paragraphs"].clone();
            assert_eq!((&paragraphs[0]["text"], &paragraphs[0]["bold"]), (&json!("Harbour notes"), &bold), "{name}: {paragraphs}");
            // The font has no such letter.
            ok(&mut a, "text.edit", json!({ "doc": doc, "page": 1, place: 1, "text": "Caf\u{e9}" }));
            let lines = ok(&mut a, "text.listLines", json!({ "doc": doc, "page": 1 }))["lines"].clone();
            assert_eq!((&lines[0]["text"], &lines[0]["baseFont"]), (&json!("Caf\u{e9}"), &json!(kept)), "{name} {place}: {lines}");
        }
    }
}

/// A font that is not known to have the other slant is not exchanged for one that has it without a word.
#[test]
fn a_slant_that_is_not_there_is_refused() {
    let dir = workdir("slant");
    std::fs::write(dir.join("lora.pdf"), page_of(&shows("Harbour notes"), &described("Lora-Regular", ""))).unwrap();
    let mut a = automation(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "lora.pdf" }))["doc"].clone();
    let edit = |change: Value| {
        let mut params = json!({ "doc": doc, "page": 1, "paragraph": 1 });
        params.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        params
    };
    let font = |a: &mut Automation| ok(a, "text.listParagraphs", json!({ "doc": doc, "page": 1 }))["paragraphs"][0]["baseFont"].clone();
    let refused = a.call("text.edit", &edit(json!({ "italic": true }))).map(|_| ()).unwrap_err().to_string();
    assert!(refused.contains("Lora-Regular") && refused.contains("in this slant only") && refused.contains("fontFamily"), "{refused}");
    // No standard font has these letters, and the one that takes their place is upright.
    let greek = edit(json!({ "text": "\u{3b1}\u{3b2}\u{3b3}", "fontFamily": "times", "italic": true }));
    let refused = a.call("text.edit", &greek).map(|_| ()).unwrap_err().to_string();
    assert!(refused.contains("no italic font has the characters of this text"), "{refused}");
    assert_eq!(font(&mut a), "Lora-Regular");
    // The slant it has is none to change: the paragraph keeps its font.
    ok(&mut a, "text.edit", edit(json!({ "italic": false, "fontSize": 14 })));
    assert_eq!(font(&mut a), "Lora-Regular");
    ok(&mut a, "text.edit", edit(json!({ "fontFamily": "times", "italic": true })));
    assert_eq!(font(&mut a), "Times-Italic");
}

/// Words that are deleted are in the file as long as it holds a version that has them: that is told, before they are saved
/// too, and removing what is hidden takes them out of the file.
#[test]
fn deleted_words_are_told_and_gone_after_hidden_information_is_removed() {
    let dir = workdir("deleted");
    let helvetica = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    for name in ["memo.pdf", "saved.pdf"] {
        std::fs::write(dir.join(name), page_of(&shows("Confidential"), helvetica)).unwrap();
    }
    let mut a = automation(&dir);
    let open = |a: &mut Automation, name: &str| ok(a, "doc_open", json!({ "path": name }))["doc"].clone();
    let in_file = |name: &str| has(&std::fs::read(dir.join(name)).unwrap(), "Confidential");
    let hidden = |a: &mut Automation, doc: &Value| {
        let answer = ok(a, "file.getHiddenInfo", json!({ "doc": doc }));
        (answer["total"].clone(), answer["earlierRevisions"].clone())
    };
    let mut deleted = |name: &str| {
        let doc = open(&mut a, name);
        assert_eq!(hidden(&mut a, &doc), (json!(0), json!(0)), "{name} as it was");
        ok(&mut a, "text.edit", json!({ "doc": doc, "page": 1, "line": 1, "text": "" }));
        assert_eq!(hidden(&mut a, &doc), (json!(0), json!(1)), "{name}: deleted, and not saved yet");
        doc
    };
    let unsaved = deleted("memo.pdf");
    let saved = deleted("saved.pdf");
    // Saved after the file as it was, the word is still in it.
    ok(&mut a, "doc_save", json!({ "doc": saved }));
    assert!(in_file("saved.pdf"));
    let saved = open(&mut a, "saved.pdf");
    assert_eq!(hidden(&mut a, &saved).1, 1, "deleted and saved");

    for (doc, name) in [(unsaved, "memo.pdf"), (saved, "saved.pdf")] {
        ok(&mut a, "file.removeHidden", json!({ "doc": doc }));
        assert_eq!(hidden(&mut a, &doc).1, 0, "{name}: the next save writes the whole file");
        ok(&mut a, "doc_save", json!({ "doc": doc }));
        assert!(!in_file(name), "{name}");
        let again = open(&mut a, name);
        assert_eq!(hidden(&mut a, &again).1, 0, "{name}");
    }
}

/// Whether earlier versions are in a file whose index had to be rebuilt is not known, which is not none: taking out what is
/// hidden, or any change, writes it anew without them.
#[test]
fn earlier_versions_of_a_rebuilt_file_are_not_said_to_be_none() {
    let dir = workdir("rebuilt");
    let helvetica = "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>";
    std::fs::write(dir.join("memo.pdf"), page_of(&shows("Confidential"), helvetica)).unwrap();
    let mut a = automation(&dir);
    let memo = ok(&mut a, "doc_open", json!({ "path": "memo.pdf" }))["doc"].clone();
    ok(&mut a, "text.edit", json!({ "doc": memo, "page": 1, "line": 1, "text": "Notes" }));
    ok(&mut a, "doc_save", json!({ "doc": memo }));
    // Where the index begins is not where the file says it does.
    let mut bytes = std::fs::read(dir.join("memo.pdf")).unwrap();
    let at = bytes.windows(9).rposition(|part| part == b"startxref").unwrap();
    bytes.truncate(at);
    bytes.extend(b"startxref\n7\n%%EOF\n");
    let hidden = |a: &mut Automation, doc: &Value| ok(a, "file.getHiddenInfo", json!({ "doc": doc }));
    for (change, params) in [("file.removeHidden", json!({})), ("page.rotate", json!({ "pages": [1], "degrees": 90 }))] {
        std::fs::write(dir.join("rebuilt.pdf"), &bytes).unwrap();
        let doc = ok(&mut a, "doc_open", json!({ "path": "rebuilt.pdf" }))["doc"].clone();
        assert_eq!(ok(&mut a, "text.listLines", json!({ "doc": doc, "page": 1 }))["lines"][0]["text"], "Notes");
        let found = hidden(&mut a, &doc);
        assert!(found.as_object().unwrap().contains_key("earlierRevisions") && found["earlierRevisions"].is_null(), "{found}");
        assert!(found["notRemovableReason"].is_null(), "{found}");
        let mut all = json!({ "doc": doc });
        all.as_object_mut().unwrap().extend(params.as_object().unwrap().clone());
        ok(&mut a, change, all);
        assert_eq!(hidden(&mut a, &doc)["earlierRevisions"], 0, "{change}");
        ok(&mut a, "doc_save", json!({ "doc": doc }));
        assert!(!has(&std::fs::read(dir.join("rebuilt.pdf")).unwrap(), "Confidential"), "{change}");
    }
}

/// Finding what is hidden says where removing it is refused, and why: a file that is signed, and one whose security allows no
/// changes.
#[test]
fn what_keeps_hidden_information_in_a_file_is_told() {
    let dir = workdir("kept");
    std::fs::write(dir.join("memo.pdf"), file("3 0 R")).unwrap();
    let mut a = automation(&dir);
    let open = |a: &mut Automation, name: &str| ok(a, "doc_open", json!({ "path": name }))["doc"].clone();
    let memo = open(&mut a, "memo.pdf");
    assert!(ok(&mut a, "file.getHiddenInfo", json!({ "doc": memo }))["notRemovableReason"].is_null());

    ok(&mut a, "sign_id_create", json!({ "name": "Robin Quay", "key": "p256", "password": "secret1", "path": "robin.p12" }));
    let sign = json!({ "doc": memo, "id": "robin.p12", "password": "secret1", "field": "Approval", "out": "signed.pdf" });
    ok(&mut a, "sign_document", sign);
    let limited = open(&mut a, "memo.pdf");
    ok(&mut a, "file.protect", json!({ "doc": limited, "permissionsPassword": "boss", "changes": "none" }));
    ok(&mut a, "doc_save", json!({ "doc": limited, "path": "limited.pdf" }));

    for (name, why) in
        [("signed.pdf", "isn't possible in a signed document"), ("limited.pdf", "the document's security settings don't allow changes")]
    {
        let doc = open(&mut a, name);
        let told = ok(&mut a, "file.getHiddenInfo", json!({ "doc": doc }));
        let reason = told["notRemovableReason"].as_str().unwrap_or_else(|| panic!("{name}: {told}"));
        assert!(reason.contains(why), "{name}: {reason}");
        // As it is refused.
        let refused = a.call("file.removeHidden", &json!({ "doc": doc })).map(|_| ()).unwrap_err().to_string();
        assert!(refused.contains(reason), "{name}: {refused}");
    }
}

#[test]
fn paragraph_italic_without_font_keeps_the_source_family() {
    let dir = workdir("italic");
    std::fs::write(dir.join("whole.pdf"), file("3 0 R")).unwrap();
    let mut a = automation(&dir);
    let doc = ok(&mut a, "doc_open", json!({ "path": "whole.pdf" }))["doc"].clone();
    let mut edit = |change: Value| {
        let mut params = json!({ "doc": doc, "page": 1, "paragraph": 1 });
        params.as_object_mut().unwrap().extend(change.as_object().unwrap().clone());
        ok(&mut a, "text.edit", params)["paragraph"]["baseFont"].clone()
    };
    assert_eq!(edit(json!({ "fontFamily": "times", "bold": true })), "Times-Bold");
    assert_eq!(edit(json!({ "italic": true })), "Times-BoldItalic");
    assert_eq!(edit(json!({ "bold": false })), "Times-Italic");
    assert_eq!(edit(json!({ "italic": false })), "Times-Roman");
}

/// A document without a word has no text beside which to mark what is gone from it: the mark is at the top of its page.
#[test]
fn what_is_gone_from_a_document_without_text_is_marked() {
    let dir = workdir("compared");
    let mut a = automation(&dir);
    let old = ok(&mut a, "file.new", json!({ "from": "text", "text": "The box holds 900 beads." }))["doc"].clone();
    let blank = ok(&mut a, "file.new", json!({ "from": "blank" }))["doc"].clone();
    assert_eq!(ok(&mut a, "file.compare", json!({ "doc": blank, "other": old }))["deleted"], 1);
    assert_eq!(ok(&mut a, "file.compareMark", json!({ "doc": blank, "other": old }))["comments"], 1);
    let threads = ok(&mut a, "comment.list", json!({ "doc": blank }))["threads"].clone();
    assert_eq!(threads[0]["comments"][0]["body"], "Deleted: \"The box holds 900 beads.\"", "{threads}");
    assert_eq!(threads[0]["page"], 1);
    let at = &threads[0]["frame"];
    assert!(at["x"].as_f64().unwrap() < 72.0 && at["y"].as_f64().unwrap() < 72.0, "{at}");
}
