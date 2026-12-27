//! What a check mark, a resolved thread and a review status write into the PDF: a state reply that
//! names who set it only by a name they have, and that keeps the file fit for PDF/A.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

const STATES: [(&str, &str); 3] = [("comment.mark", "Marked"), ("comment.resolve", "Completed"), ("comment.setReviewState", "Accepted")];

/// A page with a note of Alice's, and the note's thread as an agent names it.
fn noted() -> (PdfDocument, Value) {
    let mut doc = PdfDocument::create("States.pdf", 612, 792).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Check this", "name": "Alice" })).unwrap();
    let thread = doc.execute_as("comment.list", json!({}), &Origin::agent("person:local")).unwrap()["threads"][0]["id"].clone();
    (doc, thread)
}

fn set(doc: &mut PdfDocument, command: &str, thread: &Value, name: Option<&str>, origin: &Origin) {
    let mut params = json!({ "id": thread });
    if command == "comment.setReviewState" {
        params["reviewState"] = json!("accepted");
    }
    if let Some(name) = name {
        params["name"] = json!(name);
    }
    doc.execute_as(command, params, origin).unwrap_or_else(|error| panic!("{command}: {error}"));
}

/// What the file's annotations say, each with its author's name.
fn said(doc: &mut PdfDocument) -> Vec<(String, Option<String>)> {
    let listed = doc.execute("file.properties", json!({})).unwrap();
    let mut said: Vec<_> = listed["annotations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| (a["contents"].as_str().unwrap_or_default().to_owned(), a["author"].as_str().map(str::to_owned)))
        .collect();
    said.sort();
    said
}

#[test]
fn a_state_is_set_by_the_callers_own_name() {
    let plain = Origin::agent("person:local");
    let named = Origin::agent("person:local").with_label("claude-code-x3k9");
    let person = Origin::person("person:local");
    for (command, state) in STATES {
        for (origin, given, name) in [(&plain, None, None), (&named, None, Some("claude-code-x3k9")), (&person, Some("Bob"), Some("Bob"))] {
            let (mut doc, thread) = noted();
            set(&mut doc, command, &thread, given, origin);
            let text = name.map_or_else(|| state.to_owned(), |name| format!("{state} set by {name}"));
            let mut want = vec![("Check this".to_owned(), Some("Alice".to_owned())), (text, name.map(str::to_owned))];
            want.sort();
            assert_eq!(said(&mut doc), want, "{command}");
            let saved = doc.save(None).unwrap();
            let mut again = PdfDocument::open("States.pdf", &saved).unwrap();
            assert_eq!(said(&mut again), want, "{command}, saved");
            // Who an agent without a name is stays beside the file, as a comment's author does.
            assert!(!String::from_utf8_lossy(&saved).contains("agent:local"), "{command}");
        }
    }
}

#[test]
fn a_state_leaves_the_file_fit_for_pdfa() {
    let agent = Origin::agent("person:local");
    for (command, _) in STATES {
        let (mut doc, thread) = noted();
        set(&mut doc, command, &thread, None, &agent);
        let answer = doc.execute_as("pdfa.convert", json!({ "level": "2b" }), &agent).unwrap();
        assert_eq!((&answer["compliant"], &answer["issues"]), (&json!(true), &json!([])), "{command}");
        let mut saved = PdfDocument::open("States.pdf", &doc.save(None).unwrap()).unwrap();
        assert_eq!(saved.execute("pdfa.verify", json!({ "level": "2b" })).unwrap()["compliant"], json!(true), "{command}, saved");
    }
}

/// Text added to a page and a text box draw in Helvetica, which the file names and does not hold: no
/// PDF/A as it is, and one after a conversion, which writes the font in.
#[test]
fn a_font_the_file_does_not_hold_is_no_pdfa() {
    for (command, params) in [
        ("page.addText", json!({ "page": 1, "at": [72, 72], "text": "Hello" })),
        (
            "comment.add",
            json!({ "page": 1, "kind": "textbox", "frame": { "x": 72, "y": 72, "width": 150, "height": 40 }, "body": "Hello", "name": "Alice" }),
        ),
    ] {
        let mut doc = PdfDocument::create("Fonts.pdf", 612, 792).unwrap();
        doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"));
        let answer = doc.execute("pdfa.verify", json!({ "level": "2b" })).unwrap();
        assert_eq!(answer["compliant"], json!(false), "{command}");
        assert_eq!(fonts_named(&answer), [("The font Helvetica isn't embedded", true)], "{command}");
        let answer = doc.execute("pdfa.convert", json!({ "level": "2b" })).unwrap();
        assert_eq!((&answer["compliant"], &answer["issues"]), (&json!(true), &json!([])), "{command}");
        let mut saved = PdfDocument::open("Fonts.pdf", &doc.save(None).unwrap()).unwrap();
        assert_eq!(saved.execute("pdfa.verify", json!({ "level": "2b" })).unwrap()["compliant"], json!(true), "{command}, saved");
    }
}

/// The findings about fonts, each with whether a conversion writes the font in.
fn fonts_named(answer: &Value) -> Vec<(&str, bool)> {
    let issues = answer["issues"].as_array().unwrap().iter();
    issues.filter_map(|issue| Some((issue["message"].as_str().filter(|said| said.starts_with("The font"))?, issue["fixable"] == true))).collect()
}

/// A font nothing here can write in is still named after a conversion, and the file is not called
/// compliant.
#[test]
fn a_font_that_cannot_be_written_in_is_no_pdfa_after_a_conversion() {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        "<< /Length 40 >>\nstream\nBT /F1 18 Tf 20 700 Td <4F60597D> Tj ET \nendstream",
        "<< /Type /Font /Subtype /Type0 /BaseFont /SimSun /Encoding /UniGB-UCS2-H /DescendantFonts [6 0 R] >>",
        "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /SimSun /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 2 >> >>",
    ];
    let mut file = "%PDF-1.7\n".to_owned();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (at, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", file.len()));
        file.push_str(&format!("{} 0 obj\n{object}\nendobj\n", at + 1));
    }
    let end = file.len();
    file.push_str(&format!("{table}trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{end}\n%%EOF\n", objects.len() + 1));
    let mut doc = PdfDocument::open("Chinese.pdf", file.as_bytes()).unwrap();
    let answer = doc.execute("pdfa.convert", json!({ "level": "2b" })).unwrap();
    assert_eq!((&answer["compliant"], fonts_named(&answer)), (&json!(false), vec![("The font SimSun isn't embedded", false)]));
    assert_eq!(answer["issues"].as_array().unwrap().len(), 1, "{answer}");
}
