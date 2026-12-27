//! Regression: `file.flatten` flattens only what it names (naming
//! comments leaves the form fields alone, and naming fields leaves the comments), and a push
//! button's caption takes the text colour, font and size its Appearance tab sets.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

fn run(doc: &mut PdfDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

/// A page with a text field, a button and a rectangle comment.
fn form() -> PdfDocument {
    let mut doc = PdfDocument::create("form.pdf", 612, 792).unwrap();
    run(
        &mut doc,
        "form.addField",
        json!({ "page": 1, "kind": "text", "frame": { "x": 72, "y": 100, "width": 228, "height": 24 }, "name": "member" }),
    );
    run(
        &mut doc,
        "form.addField",
        json!({ "page": 1, "kind": "button", "frame": { "x": 72, "y": 200, "width": 160, "height": 40 }, "name": "send", "caption": "Send" }),
    );
    run(&mut doc, "comment.add", json!({ "page": 1, "kind": "rectangle", "frame": { "x": 72, "y": 300, "width": 228, "height": 60 } }));
    doc
}

fn counts(doc: &mut PdfDocument) -> (usize, usize) {
    let fields = run(doc, "form.listFields", json!({}))["fields"].as_array().map_or(0, Vec::len);
    let comments = run(doc, "comment.list", json!({}))["threads"].as_array().map_or(0, Vec::len);
    (fields, comments)
}

#[test]
fn flatten_flattens_only_what_it_names() {
    let mut doc = form();
    assert_eq!(counts(&mut doc), (2, 1));
    run(&mut doc, "file.flatten", json!({ "comments": "flatten" }));
    assert_eq!(counts(&mut doc), (2, 0), "naming comments keeps the fields");

    let mut doc = form();
    run(&mut doc, "file.flatten", json!({ "fields": "flatten" }));
    assert_eq!(counts(&mut doc), (0, 1), "naming fields keeps the comments");

    let mut doc = form();
    run(&mut doc, "file.flatten", json!({ "comments": "keep" }));
    assert_eq!(counts(&mut doc), (0, 1), "comments: false flattens the fields");

    let mut doc = form();
    run(&mut doc, "file.flatten", json!({}));
    assert_eq!(counts(&mut doc), (0, 0), "naming neither flattens both");
}

/// A page with a rectangle, a reply to it, a reply to that reply (which stands first) and a sound, none of them with a
/// picture of its own in the file.
fn commented() -> PdfDocument {
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Annots [6 0 R 5 0 R 4 0 R 7 0 R] >>",
        "<< /Type /Annot /Subtype /Square /Rect [10 10 60 60] /C [1 0 0] /NM (a) /Contents (Here) >>",
        "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /IRT 4 0 R /NM (b) /Contents (Where) >>",
        "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /IRT 5 0 R /NM (c) /Contents (There) >>",
        "<< /Type /Annot /Subtype /Sound /Rect [100 100 120 120] /Sound 8 0 R /NM (d) /Contents (Listen) >>",
        "<< /Type /Sound /R 8000 /Length 2 >>\nstream\nab\nendstream",
    ];
    file(&objects)
}

/// A document of `objects`, numbered from 1; the first is its catalog.
fn file(objects: &[&str]) -> PdfDocument {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (at, object) in objects.iter().enumerate() {
        table.push_str(&format!("{:010} 00000 n \n", bytes.len()));
        bytes.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", at + 1).as_bytes());
    }
    let xref = bytes.len();
    bytes.extend_from_slice(format!("{table}trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    PdfDocument::open("commented.pdf", &bytes).unwrap()
}

/// Flattening takes away the comments it drew into the page, with the whole talk under them, and leaves one it can draw
/// nothing of: its text and its sound would be gone otherwise.
// regressions/issue-flatten-drops-comment
#[test]
fn a_comment_nothing_can_be_drawn_of_stays_when_the_others_are_flattened() {
    let mut doc = commented();
    let answer = run(&mut doc, "file.flatten", json!({ "comments": "flatten" }));
    let left = run(&mut doc, "comment.list", json!({}));
    let said: Vec<&Value> = left["threads"].as_array().unwrap().iter().map(|thread| &thread["comments"][0]["body"]).collect();
    assert_eq!(said, [&json!("Listen")], "{left}");
    let warnings = answer["warnings"].as_array().unwrap_or_else(|| panic!("the answer says so: {answer}"));
    assert_eq!(warnings.len(), 1, "{answer}");
    assert!(warnings[0].as_str().unwrap().starts_with("1 comment on page 1 stays a comment"), "{answer}");
    let saved = doc.save(None).unwrap();
    assert!(String::from_utf8_lossy(&saved).contains("/Subtype /Sound"));

    // One that is drawn is no reason to warn.
    assert!(run(&mut form(), "file.flatten", json!({})).get("warnings").is_none());
}

/// A picture that shows nothing (an empty one, one that cannot be read, one put on a rectangle without a width) is
/// none, and a thread is not parted: the replies to a comment that stays, stay with it, with a picture or without.
// regressions/issue-flatten-drops-comment
#[test]
fn an_empty_picture_keeps_the_comment_and_its_replies() {
    let ink = "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 14 >>\nstream\n0 0 10 10 re f\nendstream";
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Annots [6 0 R 5 0 R 4 0 R 7 0 R 8 0 R 9 0 R] >>",
        "<< /Type /Annot /Subtype /Sound /Rect [100 100 120 120] /Sound 13 0 R /NM (a) /Contents (Listen) /AP << /N 10 0 R >> >>",
        "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /IRT 4 0 R /NM (b) /Contents (Where) /AP << /N 12 0 R >> >>",
        "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /IRT 5 0 R /NM (c) /Contents (There) /AP << /N 12 0 R >> >>",
        "<< /Type /Annot /Subtype /Stamp /Rect [100 140 120 160] /NM (d) /Contents (Damaged) /AP << /N 11 0 R >> >>",
        "<< /Type /Annot /Subtype /Stamp /Rect [60 60 60 80] /NM (e) /Contents (Thin) /AP << /N 12 0 R >> >>",
        "<< /Type /Annot /Subtype /Stamp /Rect [20 60 40 80] /NM (f) /Contents (Seen) /AP << /N 12 0 R >> >>",
        "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 3 >>\nstream\nq Q\nendstream",
        "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Filter /Nonesuch /Length 14 >>\nstream\n0 0 10 10 re f\nendstream",
        ink,
        "<< /Type /Sound /R 8000 /Length 2 >>\nstream\nab\nendstream",
    ];
    let mut doc = file(&objects);
    let answer = run(&mut doc, "file.flatten", json!({ "comments": "flatten" }));
    assert!(answer["warnings"][0].as_str().unwrap().starts_with("3 comments on page 1 stay comments"), "{answer}");
    let saved = doc.save(None).unwrap();
    let mut again = PdfDocument::open("commented.pdf", &saved).unwrap();
    for doc in [&mut doc, &mut again] {
        let left = run(doc, "comment.list", json!({}));
        let mut said: Vec<Vec<&str>> = (left["threads"].as_array().unwrap().iter())
            .map(|thread| thread["comments"].as_array().unwrap().iter().map(|c| c["body"].as_str().unwrap()).collect())
            .collect();
        said.iter_mut().for_each(|thread| thread.sort_unstable());
        said.sort();
        assert_eq!(said, [vec!["Damaged"], vec!["Listen", "There", "Where"], vec!["Thin"]], "{left}");
    }
}

// regressions/issue-flatten-drops-comment
#[test]
fn painting_nothing_keeps_the_comment_and_its_reply() {
    for ops in ["q S Q", "0 0 10 10 re n f", "BT /F 8 Tf 3 Tr (A) Tj ET", "20 20 2 2 re f"] {
        let picture = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Resources << /Font << /F 7 0 R >> >> /Length {} >>\nstream\n{ops}\nendstream",
            ops.len()
        );
        let mut doc = file(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Annots [4 0 R 5 0 R 8 0 R] >>",
            "<< /Type /Annot /Subtype /Sound /Rect [100 100 120 120] /Sound 10 0 R /NM (a) /Contents (Listen) /AP << /N 6 0 R >> >>",
            "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /IRT 4 0 R /NM (b) /Contents (Where) /AP << /N 9 0 R >> >>",
            &picture,
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Type /Annot /Subtype /Stamp /Rect [60 60 80 80] /NM (c) /Contents (White) /AP << /N 9 0 R >> >>",
            "<< /Type /XObject /Subtype /Form /BBox [0 0 10 10] /Length 18 >>\nstream\n1 g 0 0 10 10 re f\nendstream",
            "<< /Type /Sound /R 8000 /Length 2 >>\nstream\nab\nendstream",
        ]);
        let answer = run(&mut doc, "file.flatten", json!({ "comments": "flatten" }));
        assert!(answer["warnings"][0].as_str().unwrap().starts_with("1 comment on page 1 stays a comment"), "{ops}: {answer}");
        let mut again = PdfDocument::open("commented.pdf", &doc.save(None).unwrap()).unwrap();
        let left = run(&mut again, "comment.list", json!({}));
        assert_eq!(left["threads"].as_array().unwrap().len(), 1, "{ops}: {left}");
        assert_eq!(left["threads"][0]["comments"][0]["body"], "Listen", "{ops}: {left}");
        assert_eq!(left["threads"][0]["comments"][1]["body"], "Where", "{ops}: {left}");
    }
}

/// The page's pixels (RGBA) and its width.
fn page(doc: &PdfDocument) -> (Vec<u8>, usize, f64, f64) {
    let pages = doc.inspect().unwrap()["pages"].as_array().unwrap().clone();
    let area = &pages[0]["area"];
    let (x, y) = (area["x"].as_f64().unwrap(), area["y"].as_f64().unwrap());
    let (w, h) = (area["width"].as_f64().unwrap() as u32, area["height"].as_f64().unwrap() as u32);
    (doc.render(x, y, 1.0, w, h).unwrap(), w as usize, f64::from(w) / 612.0, f64::from(h) / 792.0)
}

/// Pixels inside the button (top-left-origin points [72, 200, 232, 240]) that are near `rgb`.
fn button_pixels(doc: &PdfDocument, rgb: [u8; 3]) -> usize {
    let (px, w, kx, ky) = page(doc);
    let mut n = 0;
    for y in (200.0 * ky) as usize..(240.0 * ky) as usize {
        for x in (72.0 * kx) as usize..(232.0 * kx) as usize {
            let p = &px[(y * w + x) * 4..(y * w + x) * 4 + 3];
            if p.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) < 40) {
                n += 1;
            }
        }
    }
    n
}

#[test]
fn a_button_caption_takes_its_text_colour() {
    let mut doc = form();
    let black_before = button_pixels(&doc, [0, 0, 0]);
    assert!(black_before > 20, "the caption draws in black at first ({black_before})");
    run(
        &mut doc,
        "form.setProps",
        json!({ "field": "send", "appearance": { "fill": { "rgb": "#5645d4" }, "border": null, "textColor": { "rgb": "#ffffff" } } }),
    );
    assert_eq!(button_pixels(&doc, [0, 0, 0]), 0, "no black caption is left");
    let white = button_pixels(&doc, [255, 255, 255]);
    assert!(white > 20, "the caption draws in white ({white})");
    // Saved and opened again, it still does.
    let mut again = PdfDocument::open("form.pdf", &doc.save(Some("form.pdf")).unwrap()).unwrap();
    assert!(button_pixels(&again, [255, 255, 255]) > 20);
    // Flattening comments keeps the button and its look.
    run(&mut again, "file.flatten", json!({ "comments": "flatten" }));
    assert_eq!(counts(&mut again).0, 2);
    assert!(button_pixels(&again, [255, 255, 255]) > 20);
}
