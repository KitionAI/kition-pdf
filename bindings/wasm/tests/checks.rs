//! `pdf_check` against its catalogue (`agent/checks.json`, KHP A38): every fixture in
//! `conformance/` (written by `examples/checks.rs`) reports its code when opened, every
//! code it reports is catalogued, and `basic.pdf` reports nothing.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use std::path::Path;

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::Value;

fn repo() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn check(fixture: &str) -> Vec<kition_kit::diagnostics::Diagnostic> {
    let bytes = std::fs::read(repo().join("conformance").join(fixture)).unwrap_or_else(|error| panic!("{fixture}: {error}"));
    PdfDocument::open(fixture, &bytes).unwrap_or_else(|error| panic!("{fixture}: {error}")).check()
}

#[test]
fn every_fixture_reports_its_code() {
    let catalogue: Vec<Value> = serde_json::from_str(&std::fs::read_to_string(repo().join("agent/checks.json")).unwrap()).unwrap();
    let codes: Vec<&str> = catalogue.iter().map(|entry| entry["code"].as_str().unwrap()).collect();
    let mut failures = Vec::new();
    for entry in &catalogue {
        let (code, fixture) = (entry["code"].as_str().unwrap(), entry["fixture"].as_str().unwrap());
        let found = check(fixture);
        if !found.iter().any(|d| d.code == code && serde_json::to_value(d.severity).unwrap() == entry["severity"]) {
            failures.push(format!("{fixture} does not report {code}: {:?}", found.iter().map(|d| &d.code).collect::<Vec<_>>()));
        }
        for d in &found {
            if !codes.contains(&d.code.as_str()) {
                failures.push(format!("{fixture} reports {} outside the catalogue", d.code));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

#[test]
fn the_basic_fixture_is_clean() {
    let found: Vec<String> = check("basic.pdf").into_iter().map(|d| d.code).collect();
    assert_eq!(found, Vec::<String>::new());
}

/// `pdf.unreadable` is answered by the check for bytes that do not parse, but such bytes never open:
/// `PdfDocument::open` refuses them first, so no fixture exists and the code is not in the catalogue.
#[test]
fn bytes_that_do_not_parse_do_not_open() {
    assert!(PdfDocument::open("broken.pdf", b"not a pdf at all").is_err());
}

/// The fix of `pdf.broken-link` (`link.delete` with the link's id, as an agent runs it where the
/// kit serves agents) takes the dead link away and leaves the page's other links.
#[test]
fn the_broken_link_fix_deletes_the_dead_link() {
    kition_pdf_kit::serve_agents_only();
    let bytes = std::fs::read(repo().join("conformance/check-broken-link.pdf")).unwrap();
    let mut doc = PdfDocument::open("check-broken-link.pdf", &bytes).unwrap();
    let found = doc.check();
    let fix = found.iter().find(|d| d.code == "pdf.broken-link").and_then(|d| d.fix.clone()).expect("a fix");
    let agent = kition_pdf_engine::Origin::agent("agent:check");
    doc.execute_as(&fix.command, fix.params.clone().unwrap_or_default(), &agent).unwrap();
    assert!(!doc.check().iter().any(|d| d.code == "pdf.broken-link"), "{:?}", doc.check());
}

/// `overflow.pdf` holds each kind of overflow a page can (KHP A40): text cut off in a form field and
/// in a text box, and a note outside its page. Each names its object, which the preview draws.
#[test]
fn the_overflow_fixture_reports_text_and_page() {
    let bytes = std::fs::read(repo().join("conformance/overflow.pdf")).unwrap();
    let mut doc = PdfDocument::open("overflow.pdf", &bytes).unwrap();
    let found = doc.check();
    let of = |code: &str| found.iter().filter(|d| d.code == code).collect::<Vec<_>>();
    assert_eq!(of("pdf.text-overflow").len(), 2, "{found:?}");
    assert_eq!(of("pdf.annotation-off-page").len(), 1, "{found:?}");
    for d in found.iter().filter(|d| d.code == "pdf.text-overflow" || d.code == "pdf.annotation-off-page") {
        let drawn = doc.execute("file.render", serde_json::json!({ "target": d.target })).unwrap_or_else(|error| panic!("{}: {error}", d.code));
        assert!(drawn["png"].as_str().is_some_and(|png| !png.is_empty()));
    }
}

/// A field that sizes its text to its box shows a short value whole; a value too long for the
/// smallest size is cut off, and reported.
#[test]
fn a_fields_text_is_reported_only_when_it_is_cut_off() {
    let mut doc = PdfDocument::create("Fits.pdf", 612, 792).unwrap();
    let field = serde_json::json!({ "page": 1, "kind": "text", "frame": { "x": 72, "y": 72, "width": 120, "height": 20 }, "name": "City" });
    doc.execute("form.addField", field).unwrap();
    let mut fill = |value: &str| {
        doc.execute("form.fill", serde_json::json!({ "values": { "City": value } })).unwrap();
        doc.check().iter().filter(|d| d.code == "pdf.text-overflow").count()
    };
    assert_eq!(fill("Utrecht"), 0);
    assert_eq!(fill(&"The quarterly figures cover every region. ".repeat(8)), 1);
}

/// Text and pictures added to a page that is turned afterwards are judged where they are seen
/// (regression `issue-added-content-on-a-page-turned-later`): the check says nothing of what is on
/// the page, and still tells what is not.
#[test]
fn added_content_on_a_page_turned_later_is_judged_where_it_is_seen() {
    let off_page = |doc: &PdfDocument| doc.check().iter().filter(|d| d.code == "pdf.content-off-page").count();
    let mut doc = PdfDocument::create("Turned.pdf", 612, 792).unwrap();
    doc.execute("page.addText", serde_json::json!({ "page": 1, "text": "ABC TEST 123", "at": [72, 70], "width": 480 })).unwrap();
    for turns in 1..=5 {
        doc.execute("page.rotate", serde_json::json!({ "pages": [1], "degrees": 90 })).unwrap();
        assert_eq!(off_page(&doc), 0, "turned {turns} times");
        doc.execute("content.set", serde_json::json!({ "page": 1, "index": 1, "text": format!("EDITED {turns}") })).unwrap();
        assert_eq!(off_page(&doc), 0, "turned {turns} times and retyped");
    }
    doc.execute("content.set", serde_json::json!({ "page": 1, "index": 1, "frame": { "x": 700, "y": 600, "width": 20, "height": 480 } })).unwrap();
    assert_eq!(off_page(&doc), 1, "moved out of the page");
}
