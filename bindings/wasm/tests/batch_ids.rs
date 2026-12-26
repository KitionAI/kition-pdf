//! An agent's ids mean what they meant when it read them, through every step of a batch: a page
//! deleted by one step does not turn the next step's page into the one after it.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

fn four_pages() -> PdfDocument {
    let mut doc = PdfDocument::create("Pages.pdf", 240, 200).unwrap();
    for at in 2..=4 {
        doc.execute("page.insertBlank", json!({ "at": at })).unwrap();
    }
    doc
}

fn pages(doc: &PdfDocument) -> Vec<String> {
    doc.objects().pages.iter().map(|page| format!("page:{}", page.id)).collect()
}

/// The ids and the `key`s of the items an agent's list answers.
fn listed(doc: &mut PdfDocument, command: &str, list: &str, key: &str) -> Vec<(String, String)> {
    let answer = doc.execute_for_agent(command, json!({})).unwrap();
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    answer[list].as_array().unwrap().iter().map(|item| (text(&item["id"]), text(&item[key]))).collect()
}

fn step(command: &str, params: Value) -> Value {
    json!({ "command": command, "params": params })
}

#[test]
fn a_batch_deletes_the_pages_it_names() {
    let mut doc = four_pages();
    let before = pages(&doc);
    let steps = json!([step("page.delete", json!({ "pages": [before[0]] })), step("page.delete", json!({ "pages": [before[1]] }))]);
    doc.execute_for_agent("edit.batch", json!({ "steps": steps })).unwrap();
    assert_eq!(pages(&doc), before[2..]);
    // The page a step before deleted is no page any more: the batch is refused and changes nothing.
    let steps = json!([step("page.delete", json!({ "pages": [before[2]] })), step("page.rotate", json!({ "pages": [before[2]], "degrees": 90 }))]);
    let refused = doc.execute_for_agent("edit.batch", json!({ "steps": steps })).unwrap_err();
    assert!(refused.contains("step 2") && refused.contains(&before[2]), "{refused}");
    assert_eq!(pages(&doc), before[2..]);
}

#[test]
fn a_page_keeps_its_id_when_marks_on_it_are_applied() {
    // An inserted page has an id of its own in the file; applying marks takes the rest of what
    // programs keep there.
    let mut doc = four_pages();
    let before = pages(&doc);
    doc.execute_for_agent("page.addText", json!({ "page": before[1], "text": "SECRET", "at": [20, 20] })).unwrap();
    let frame = json!({ "x": 10, "y": 10, "width": 200, "height": 60 });
    doc.execute_for_agent("redaction.mark", json!({ "page": before[1], "frame": frame })).unwrap();
    let steps = json!([step("redaction.apply", json!({})), step("page.rotate", json!({ "pages": [before[1]], "degrees": 90 }))]);
    doc.execute_for_agent("edit.batch", json!({ "steps": steps })).unwrap();
    assert_eq!(pages(&doc), before);
    let turned: Vec<Value> = doc.objects().pages.iter().map(|page| page.fields["rotation"].clone()).collect();
    assert_eq!(turned, [0, 90, 0, 0]);
}

#[test]
fn several_links_deleted_at_once_are_the_ones_named() {
    let mut doc = four_pages();
    for (at, url) in ["https://one.example/", "https://two.example/", "https://three.example/"].iter().enumerate() {
        let frame = json!({ "x": 10, "y": 20 + 40 * at, "width": 60, "height": 20 });
        doc.execute("link.add", json!({ "page": 1, "frame": frame, "url": url })).unwrap();
    }
    let links = listed(&mut doc, "link.list", "links", "url");
    assert_eq!(links.len(), 3);
    doc.execute_for_agent("link.delete", json!({ "ids": [links[0].0, links[1].0] })).unwrap();
    assert_eq!(listed(&mut doc, "link.list", "links", "url"), links[2..]);
}

#[test]
fn added_text_is_told_by_its_place_when_the_batch_began() {
    let mut doc = four_pages();
    for (at, text) in ["First", "Second", "Third", "Fourth"].iter().enumerate() {
        doc.execute("page.addText", json!({ "page": 1, "text": text, "at": [20, 20 + 40 * at] })).unwrap();
    }
    let texts = |doc: &mut PdfDocument| listed(doc, "content.list", "items", "text").into_iter().map(|(_, text)| text).collect::<Vec<_>>();
    let items = listed(&mut doc, "content.list", "items", "text");
    assert_eq!(texts(&mut doc), ["First", "Second", "Third", "Fourth"]);
    doc.execute_for_agent("content.delete", json!({ "ids": [items[0].0, items[1].0] })).unwrap();
    assert_eq!(texts(&mut doc), ["Third", "Fourth"]);
    assert!(doc.undo().unwrap().0);
    // One gone, the next changed: the change is the second's, not the third's.
    let steps = json!([
        step("content.delete", json!({ "id": items[0].0 })),
        step("content.set", json!({ "id": items[1].0, "text": "Changed" })),
        step("content.set", json!({ "id": items[3].0, "text": "Last" })),
    ]);
    doc.execute_for_agent("edit.batch", json!({ "steps": steps })).unwrap();
    assert_eq!(texts(&mut doc), ["Changed", "Third", "Last"]);
}

/// A page of 200 × 200 pt with two pictures of one size: a red one named `Red` at the left and a
/// blue one named `Blue` at the right.
fn two_pictures() -> PdfDocument {
    let picture = |rgb: &str| {
        format!(
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /BitsPerComponent 8 /ColorSpace /DeviceRGB /Filter /ASCIIHexDecode /Length 7 >>\nstream\n{rgb}>\nendstream"
        )
    };
    let drawing = "q 50 0 0 50 10 100 cm /Red Do Q q 50 0 0 50 110 100 cm /Blue Do Q";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Contents 4 0 R /Resources << /XObject << /Red 5 0 R /Blue 6 0 R >> >> >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{drawing}\nendstream", drawing.len()),
        picture("FF0000"),
        picture("0000FF"),
    ];
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (at, object) in objects.iter().enumerate() {
        offsets.push(bytes.len());
        bytes.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", at + 1).as_bytes());
    }
    let xref = bytes.len();
    bytes.extend_from_slice(b"xref\n0 7\n0000000000 65535 f \n");
    for offset in offsets {
        bytes.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    bytes.extend_from_slice(format!("trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    PdfDocument::open("Pictures.pdf", &bytes).unwrap()
}

#[test]
fn a_picture_is_told_by_its_own_drawing_wherever_a_step_moved_another() {
    let images = |doc: &mut PdfDocument| -> Vec<(String, String, Value)> {
        let page = pages(doc)[0].clone();
        let answer = doc.execute_for_agent("page.listImages", json!({ "page": page })).unwrap();
        let word = |value: &Value| value.as_str().unwrap_or_default().to_owned();
        answer["images"].as_array().unwrap().iter().map(|image| (word(&image["id"]), word(&image["name"]), image["frame"].clone())).collect()
    };
    let before = images(&mut two_pictures());
    let named = |name: &str| before.iter().find(|(_, own, _)| own == name).unwrap().clone();
    let (red, blue) = (named("Red"), named("Blue"));
    // The red one goes exactly where the blue one is; the blue one, named by its id, is deleted.
    for moved in [step("image.edit", json!({ "id": red.0, "frame": blue.2 })), step("object.move", json!({ "ids": [red.0], "offset": [100, 0] }))] {
        let mut doc = two_pictures();
        let steps = json!([moved, step("image.delete", json!({ "id": blue.0 }))]);
        doc.execute_for_agent("edit.batch", json!({ "steps": steps })).unwrap();
        let mut saved = PdfDocument::open("Pictures.pdf", &doc.save(Some("Pictures.pdf")).unwrap()).unwrap();
        let left: Vec<(String, Value)> = images(&mut saved).into_iter().map(|(_, name, frame)| (name, frame)).collect();
        assert_eq!(left, [("Red".to_owned(), blue.2.clone())]);
    }
}
