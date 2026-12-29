//! `template.instantiate` (`KitTemplates 1.0`, the kits' engine row of section 12) on the PDF kit,
//! as a host calls it: kition-headless's conformance check (`template_ready`) with sample PDFs.
//! A PDF carries no Kition identity, so the fork is the bytes as they are (TI1); the new PDF is
//! written anew with no earlier revision and created and modified now, and the comments a template
//! holds are left out by default and kept on request (TI4, TI5); a file of another format and a
//! package of another kit's document are refused, and an existing target is never replaced (TI6).
//! The page's steps (`PdfDocument::fork_file` and `instantiate_format`) are checked on the same
//! samples (`check_with_page`). Beside it, what the format step writes: the times, the author and
//! title given, and the form a template holds, still fillable.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_headless::template_ready::{self, Page, Template, TemplateProbe};
use kition_headless::{FileIdentity, Headless, KitInfo};
use kition_kit::KitDocument;
use kition_kit::template::{InstantiateFormatParams, TemplateComments, TemplateProperties};
use kition_pdf_kit::PdfDocument;
use serde_json::json;

const MANIFEST: &str = include_str!("../../../kit.json");

/// The comments a PDF holds, as `comment.list` lists them, and the revisions it keeps beyond its
/// first.
struct Probe;

impl TemplateProbe for Probe {
    fn comments(&self, file: &[u8], _format: &str) -> Result<usize, String> {
        kition_pdf_engine::instance::comment_count(file)
    }

    fn history(&self, file: &[u8], _format: &str) -> Result<usize, String> {
        kition_pdf_engine::instance::past_revisions(file)
    }
}

/// A one-page letter with a title, saved and then saved again with a comment (an incremental
/// update, so the file keeps its first revision too).
fn reviewed() -> Vec<u8> {
    let mut doc = PdfDocument::create("Letter.pdf", 612, 792).unwrap();
    doc.execute("file.properties", json!({ "set": { "title": "Letter" } })).unwrap();
    let first = doc.save(None).unwrap();
    let mut doc = PdfDocument::open("Letter.pdf", &first).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Write the date here." })).unwrap();
    doc.save(None).unwrap()
}

/// A one-page form: a required name, a date and a size to choose, with no comment.
fn form() -> Vec<u8> {
    let mut doc = PdfDocument::create("Order.pdf", 612, 792).unwrap();
    for (kind, name, y) in [("text", "name", 100), ("date", "Date1", 140)] {
        doc.execute("form.addField", json!({ "page": 1, "kind": kind, "name": name, "frame": { "x": 72, "y": y, "width": 200, "height": 22 } }))
            .unwrap();
    }
    doc.execute(
        "form.addField",
        json!({ "page": 1, "kind": "comboBox", "name": "size", "frame": { "x": 72, "y": 180, "width": 120, "height": 22 },
                "options": [{ "value": "S", "label": "Small" }, { "value": "L", "label": "Large" }] }),
    )
    .unwrap();
    doc.execute("form.setProps", json!({ "field": "name", "required": true, "label": "Your name" })).unwrap();
    doc.save(None).unwrap()
}

fn backend() -> Headless<PdfDocument> {
    let info = KitInfo::from_manifest(MANIFEST, kition_pdf_kit::SANDBOXED, kition_pdf_kit::EDITOR_STATE).unwrap();
    Headless::<PdfDocument>::with_kdm_state_port(info).with_file_identity(FileIdentity::NotEmbedded)
}

#[test]
fn pdfs_instantiate_as_templates_by_the_rules() {
    let reviewed = reviewed();
    let past = Probe.history(&reviewed, "pdf").unwrap();
    assert!(past >= 1, "the sample keeps its earlier revisions");
    let order = form();
    let order_past = Probe.history(&order, "pdf").unwrap();
    let templates = [Template::new("letter.pdf", reviewed).comments(1).history(past), Template::new("order.pdf", order).history(order_past)];
    if let Err(failures) = template_ready::check_with_page(MANIFEST, &templates, &Probe, Page::of::<PdfDocument>(), backend) {
        panic!("template.instantiate breaks the rules:\n{}", failures.join("\n"));
    }
}

fn params(comments: TemplateComments, properties: TemplateProperties) -> InstantiateFormatParams {
    InstantiateFormatParams { instantiates_as: None, now: "2026-12-19T09:30:00Z".into(), properties, comments }
}

#[test]
fn the_new_pdf_is_created_now_with_the_properties_given() {
    let properties = TemplateProperties { author: Some("Ada Lovelace".into()), title: Some("Lease 42".into()) };
    let template = reviewed();
    let made = PdfDocument::instantiate_format(&template, "pdf", &params(TemplateComments::Drop, properties.clone())).unwrap();
    assert_eq!((made.format.as_str(), made.lossy.len()), ("pdf", 0));
    assert_eq!(made.properties, properties, "both properties are written and reported");
    let doc = kition_pdf_cos::Document::open(std::sync::Arc::new(made.bytes.clone())).unwrap();
    let info = doc.resolve(doc.trailer().get(b"Info").unwrap());
    let text = |key: &[u8]| info.as_dict().unwrap().get(key).map(|v| doc.resolve(v).as_string().unwrap().to_text());
    assert_eq!(text(b"CreationDate").as_deref(), Some("D:20261219093000Z"));
    assert_eq!(text(b"ModDate").as_deref(), Some("D:20261219093000Z"));
    assert_eq!((text(b"Author").as_deref(), text(b"Title").as_deref()), (Some("Ada Lovelace"), Some("Lease 42")));
    assert_eq!(doc.revisions().len(), 1, "no earlier revision goes with it");
    // The same call gives the same bytes (a pure function).
    let again = PdfDocument::instantiate_format(&template, "pdf", &params(TemplateComments::Drop, properties)).unwrap();
    assert_eq!(again.bytes, made.bytes);
    // Without properties none is reported; a template format the kit does not have is refused.
    let plain = PdfDocument::instantiate_format(&reviewed(), "pdf", &params(TemplateComments::Keep, TemplateProperties::default())).unwrap();
    assert!(plain.properties.is_empty());
    assert_eq!(kition_pdf_engine::instance::comment_count(&plain.bytes).unwrap(), 1, "kept on request");
    let mut asked = params(TemplateComments::Drop, TemplateProperties::default());
    asked.instantiates_as = Some("pdf".into());
    assert!(matches!(PdfDocument::instantiate_format(&reviewed(), "pdf", &asked), Err(kition_kit::template::TemplateError::Unsupported(_))));
    assert!(matches!(
        PdfDocument::instantiate_format(b"not a pdf", "pdf", &params(TemplateComments::Drop, TemplateProperties::default())),
        Err(kition_kit::template::TemplateError::Invalid(_))
    ));
}

#[test]
fn a_form_template_gives_a_form_to_fill() {
    let made = PdfDocument::instantiate_format(&form(), "pdf", &params(TemplateComments::Drop, TemplateProperties::default())).unwrap();
    let mut doc = PdfDocument::open("Order 42.pdf", &made.bytes).unwrap();
    let receipt = doc.execute("form.fill", json!({ "values": { "Date1": "2026-12-18", "size": "L", "colour": "red" } })).unwrap();
    assert_eq!(
        (&receipt["entered"], &receipt["unmatched"], &receipt["omitted"], &receipt["requiredEmpty"], &receipt["rejected"]),
        (&json!(["Date1", "size"]), &json!(["colour"]), &json!(["name"]), &json!(["name"]), &json!([])),
        "{receipt}"
    );
    let fields = doc.execute("form.listFields", json!({})).unwrap();
    let field = |name: &str| fields["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap().clone();
    assert_eq!(
        (field("Date1")["kind"].clone(), field("Date1")["valueKind"].clone(), field("Date1")["value"].clone()),
        (json!("date"), json!("date"), json!("2026-12-18"))
    );
    assert_eq!((field("size")["kind"].clone(), field("size")["value"].clone()), (json!("comboBox"), json!("L")));
    assert_eq!((field("name")["label"].clone(), field("name")["required"].clone()), (json!("Your name"), json!(true)));
}
