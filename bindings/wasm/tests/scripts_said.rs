//! `file.properties` says a PDF holds JavaScript (`hasJavascript`) when it holds a script, wherever
//! the script is, and not for an action of another kind.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

/// A one-page PDF with `catalog` and `page` as more entries of those two, and `more` as its objects
/// from 4 on.
fn pdf(catalog: &str, page: &str, more: &[&str]) -> Vec<u8> {
    let mut objects = vec![
        format!("<< /Type /Catalog /Pages 2 0 R {catalog} >>"),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>".to_owned(),
        format!("<< /Type /Page /Parent 2 0 R {page} >>"),
    ];
    objects.extend(more.iter().map(|object| (*object).to_owned()));
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

fn says(doc: &mut PdfDocument) -> Value {
    doc.execute("file.properties", json!({})).unwrap()["hasJavascript"].clone()
}

fn opened(bytes: &[u8]) -> Value {
    says(&mut PdfDocument::open("Scripts.pdf", bytes).unwrap())
}

/// The button and the link that lead back into their own chain of actions end too.
const PLAIN: [&str; 6] = [
    "<< /S /URI /URI (https://example.com) /Next [5 0 R 6 0 R] >>",
    "<< /S /ResetForm /Next 4 0 R >>",
    "<< /S /GoTo /D [3 0 R /Fit] >>",
    "<< /Type /Annot /Subtype /Widget /FT /Btn /Ff 65536 /T (Go) /Rect [10 10 50 30] /P 3 0 R /A 4 0 R /AA << /D 5 0 R >> >>",
    "<< /Type /Annot /Subtype /Link /Rect [60 10 90 30] /P 3 0 R /A 4 0 R >>",
    "<< /Type /Annot /Subtype /Widget /Parent 7 0 R /Rect [10 50 50 70] /P 3 0 R >>",
];
const FORM: &str = "/AcroForm << /Fields [7 0 R] >>";
const ANNOTS: &str = "/Annots [7 0 R 8 0 R]";

#[test]
fn an_action_that_is_no_script_is_not_javascript() {
    let catalog = format!("{FORM} /OpenAction 6 0 R /AA << /WC 5 0 R >>");
    let page = format!("{ANNOTS} /AA << /O 6 0 R >>");
    assert_eq!(opened(&pdf(&catalog, &page, &PLAIN)), json!(false));
    assert_eq!(opened(&pdf("/OpenAction [3 0 R /Fit]", "", &[])), json!(false));
}

#[test]
fn a_script_is_found_wherever_it_is() {
    const SCRIPT: &str = "<< /S /JavaScript /JS (app.alert\\(1\\)) >>";
    let form = |button: &str| {
        let mut objects = PLAIN;
        objects[3] = button;
        pdf(FORM, ANNOTS, &[&objects[..], &[SCRIPT]].concat())
    };
    const BUTTON: &str = "<< /Type /Annot /Subtype /Widget /FT /Btn /Ff 65536 /T (Go) /Rect [10 10 50 30] /P 3 0 R";
    // A file with the script alone, named as `/AA` and as an open action.
    let alone = |catalog: &str, page: &str| pdf(catalog, page, &[SCRIPT]);
    for (what, bytes) in [
        ("a named script", alone("/Names << /JavaScript << /Names [(start) 4 0 R] >> >>", "")),
        ("run when the document opens", alone("/OpenAction 4 0 R", "")),
        ("run when the document closes", alone("/AA << /WC 4 0 R >>", "")),
        ("run when the page is shown", alone("", "/AA << /O 4 0 R >>")),
        ("a link's", pdf("", "/Annots [5 0 R]", &[SCRIPT, "<< /Type /Annot /Subtype /Link /Rect [60 10 90 30] /P 3 0 R /A 4 0 R >>"])),
        ("a button's", form(&format!("{BUTTON} /A 10 0 R >>"))),
        ("a button's for an event", form(&format!("{BUTTON} /A 4 0 R /AA << /E 10 0 R >> >>"))),
        ("after another action", form(&format!("{BUTTON} /A << /S /URI /URI (https://example.com) /Next [6 0 R 10 0 R] >> >>"))),
        // Its second widget's; the first has none.
        (
            "a second widget's",
            pdf(
                "/AcroForm << /Fields [5 0 R] >>",
                "",
                &[
                    SCRIPT,
                    "<< /FT /Tx /T (Name) /Kids [6 0 R 7 0 R] >>",
                    "<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [10 10 50 30] >>",
                    "<< /Type /Annot /Subtype /Widget /Parent 5 0 R /Rect [10 50 50 70] /AA << /K 4 0 R >> >>",
                ],
            ),
        ),
    ] {
        assert_eq!(opened(&bytes), json!(true), "{what}");
    }
}

/// The report's steps: a button that opens a web address, then a password.
#[test]
fn a_button_that_opens_an_address_is_no_script() {
    let mut doc = PdfDocument::create("Button.pdf", 612, 792).unwrap();
    doc.execute("form.addField", json!({ "page": 1, "kind": "button", "name": "Site", "frame": { "x": 72, "y": 72, "width": 120, "height": 30 } }))
        .unwrap();
    doc.execute("form.setActions", json!({ "field": "Site", "actions": [{ "trigger": "mouseUp", "url": "https://example.com" }] })).unwrap();
    assert_eq!(says(&mut doc), json!(false));
    let fields = doc.execute("file.properties", json!({})).unwrap()["fields"].clone();
    assert_eq!(fields[0]["hasActions"], json!(true), "it has an action");
    doc.execute("file.protect", json!({ "permissionsPassword": "owner" })).unwrap();
    assert_eq!(says(&mut doc), json!(false), "a password adds none");
}
