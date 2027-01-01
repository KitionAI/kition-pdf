//! The date codes an agent reads for Fill & Sign (`fillSign.setDateFormat`, `fillSign.add`'s `format`) are the ones it
//! may write, and a pattern in other letters is answered with the right one.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_kit::kdm::Origin;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

fn set(doc: &mut PdfDocument, format: &str) -> Result<Value, String> {
    doc.execute_as("fillSign.setDateFormat", json!({ "format": format }), &Origin::agent("agent:dates"))
}

#[test]
fn the_date_codes_an_agent_reads_are_the_ones_it_may_write() {
    let mut doc = PdfDocument::create("Dates.pdf", 612, 792).unwrap();
    let commands = doc.agent_commands();
    let text = |id: &str| {
        let command = commands.iter().find(|command| command.id == id).unwrap();
        (command.description.clone(), command.schema.as_ref().unwrap()["format"]["description"].as_str().unwrap().to_owned())
    };
    let (described, format) = text("fillSign.setDateFormat");
    let (_, codes) = described.split_once("codes: ").unwrap_or_else(|| panic!("{described}"));
    let (codes, examples) = codes.split_once(", such as ").unwrap();
    let codes: Vec<&str> =
        codes.split(|c: char| !c.is_ascii_alphabetic()).filter(|word| word.chars().all(|c| "yMdE".contains(c)) && !word.is_empty()).collect();
    assert_eq!(codes, ["yyyy", "yy", "MMMM", "MMM", "MM", "M", "dd", "d", "EEEE", "EEE"], "{described}");
    for code in codes {
        set(&mut doc, code).unwrap_or_else(|error| panic!("{code}: {error}"));
    }
    for example in ["yyyy-MM-dd", "EEEE, MMMM d, yyyy"] {
        assert!(examples.contains(example), "{examples}");
        assert_eq!(set(&mut doc, example).unwrap()["format"], example);
    }
    assert!(format.contains("yyyy-MM-dd"), "{format}");
    // The pattern the description calls the default is the one a new document answers.
    let mut new = PdfDocument::create("New.pdf", 612, 792).unwrap();
    let held = new.execute_as("fillSign.setDateFormat", json!({}), &Origin::agent("agent:dates")).unwrap();
    assert_eq!(held["format"], "M/d/yyyy");
    assert!(examples.contains("M/d/yyyy (the default)"), "{examples}");

    let (_, format) = text("fillSign.add");
    assert!(format.contains("dd.MM.yyyy"), "{format}");
    let page = doc.agent_inspect().unwrap()["pages"][0]["id"].clone();
    let date = json!({ "page": page, "kind": "date", "at": [72, 72], "format": "dd.MM.yyyy" });
    doc.execute_as("fillSign.add", date, &Origin::agent("agent:dates")).unwrap();
}

#[test]
fn a_date_pattern_in_other_letters_is_answered_with_the_right_one() {
    let mut doc = PdfDocument::create("Dates.pdf", 612, 792).unwrap();
    let refused = set(&mut doc, "yyyy-mm-dd").unwrap_err();
    assert!(refused.contains("write \"yyyy-MM-dd\""), "{refused}");
    assert_eq!(set(&mut doc, "yyyy-MM-dd").unwrap()["format"], "yyyy-MM-dd");
    // What is wrong is said in the letters an agent writes, never in the engine's own.
    for format in ["yyy-MM-dd", "HH:mm", "on"] {
        let refused = set(&mut doc, format).unwrap_err();
        assert!(refused.contains("MMMM, MMM, MM and M (the month)") && !refused.contains("mmmm"), "{format}: {refused}");
    }
    assert_eq!(set(&mut doc, "d \\de MMMM").unwrap()["format"], "d \\de MMMM");
    // Words around the date are written as they are.
    let due = set(&mut doc, "Due yyyy").unwrap();
    assert!(due["today"].as_str().unwrap().starts_with("Due 2"), "{due}");
    // The editor keeps the letters of its preferences.
    assert_eq!(doc.execute("fillSign.setDateFormat", json!({ "format": "yyyy-mm-dd" })).unwrap()["format"], "yyyy-mm-dd");
}
