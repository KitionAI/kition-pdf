//! `file.render` (KHP A24, A39: the preview, its `target` and `scale`) and `file.export` (KHP A41,
//! KitCommon CM-F): the pictures hold the document's pixels, and each file is of the format asked.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing, clippy::panic)]

use base64::Engine as _;
use kition_kit::KitDocument;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

/// A document of three pages: page 1 with a field, a note, a link and a line of text, the others blank.
fn document() -> PdfDocument {
    let mut doc = PdfDocument::create("Report.pdf", 612, 792).unwrap();
    for (command, params) in [
        ("page.insertBlank", json!({ "at": 2 })),
        ("page.insertBlank", json!({ "at": 3 })),
        ("page.addText", json!({ "page": 1, "at": [72, 72], "text": "Quarterly report", "fontSize": 24 })),
        ("form.addField", json!({ "page": 1, "kind": "text", "frame": { "x": 72, "y": 600, "width": 228, "height": 24 }, "name": "Name" })),
        ("comment.add", json!({ "page": 1, "kind": "note", "at": [400, 300], "body": "Look here" })),
        ("link.add", json!({ "page": 1, "frame": { "x": 72, "y": 200, "width": 100, "height": 20 }, "toPage": 2 })),
    ] {
        doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"));
    }
    doc
}

fn bytes(answer: &Value, key: &str) -> Vec<u8> {
    base64::engine::general_purpose::STANDARD.decode(answer[key].as_str().unwrap_or_else(|| panic!("no {key}: {answer}"))).unwrap()
}

/// The width and height a PNG says it has.
fn png_size(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
    let at = |i: usize| u32::from_be_bytes(png[i..i + 4].try_into().unwrap());
    (at(16), at(20))
}

fn render(doc: &mut PdfDocument, params: Value) -> Value {
    let answer = doc.execute("file.render", params.clone()).unwrap_or_else(|error| panic!("{params}: {error}"));
    let size = png_size(&bytes(&answer, "png"));
    assert_eq!(json!([size.0, size.1]), json!([answer["pixelWidth"], answer["pixelHeight"]]), "{params}");
    answer
}

fn refused(doc: &mut PdfDocument, command: &str, params: Value) -> String {
    doc.execute(command, params.clone()).err().unwrap_or_else(|| panic!("{command} ran with {params}"))
}

fn page_ids(doc: &mut PdfDocument) -> Vec<String> {
    let read = doc.agent_inspect().unwrap();
    read["pages"].as_array().unwrap().iter().map(|page| page["id"].as_str().unwrap().to_owned()).collect()
}

#[test]
fn a_page_target_draws_that_page_alone_at_the_scale_asked() {
    let mut doc = document();
    let pages = page_ids(&mut doc);
    let first = render(&mut doc, json!({ "target": { "id": pages[0] } }));
    assert_eq!((&first["pixelWidth"], &first["pixelHeight"]), (&json!(612), &json!(792)));
    let second = render(&mut doc, json!({ "target": { "id": pages[1] } }));
    assert_ne!(first["png"], second["png"], "page 2 is blank");
    // A diagnostic's target names the page by `part`.
    assert_eq!(render(&mut doc, json!({ "target": { "part": pages[1] } }))["png"], second["png"]);
    let twice = render(&mut doc, json!({ "target": { "id": pages[0] }, "scale": 2 }));
    assert_eq!((&twice["pixelWidth"], &twice["pixelHeight"]), (&json!(1224), &json!(1584)));
    let small = render(&mut doc, json!({ "target": { "id": pages[0] }, "scale": 2, "maxSize": 396 }));
    assert_eq!((&small["pixelWidth"], &small["pixelHeight"], &small["scale"]), (&json!(306), &json!(396), &json!(0.5)));
}

#[test]
fn every_object_a_read_names_is_drawn_where_it_lies() {
    let mut doc = document();
    let first = |doc: &mut PdfDocument, command: &str, params: Value, list: &str| {
        // An agent's read names every object by its id.
        let answer = doc.execute_for_agent(command, params).unwrap_or_else(|error| panic!("{command}: {error}"));
        answer[list][0]["id"].as_str().unwrap_or_else(|| panic!("{command}: {answer}")).to_owned()
    };
    let page = page_ids(&mut doc)[0].clone();
    let ids = [
        (first(&mut doc, "comment.list", json!({ "page": page }), "threads"), [400.0, 300.0]),
        (first(&mut doc, "link.list", json!({}), "links"), [120.0, 210.0]),
        (first(&mut doc, "form.listFields", json!({}), "fields"), [180.0, 610.0]),
        (first(&mut doc, "object.list", json!({ "page": page }), "objects"), [90.0, 75.0]),
    ];
    let mut pictures = Vec::new();
    for (id, [x, y]) in &ids {
        let answer = render(&mut doc, json!({ "target": { "objectId": id, "part": page } }));
        assert_eq!(answer["page"], json!(page), "{id}");
        let area = &answer["area"];
        let side = |key: &str| area[key].as_f64().unwrap();
        assert!(side("x") <= *x && *x <= side("x") + side("width"), "{id}: {area}");
        assert!(side("y") <= *y && *y <= side("y") + side("height"), "{id}: {area}");
        assert!(side("width") < 612.0 && side("height") < 200.0, "{id}: only its place, {area}");
        assert_eq!(answer["offPage"], Value::Null);
        pictures.push(answer["png"].clone());
    }
    for (i, picture) in pictures.iter().enumerate() {
        assert!(!pictures[..i].contains(picture), "each place has its own picture");
    }
}

/// Without a target the picture is the document's pages one under another, however the person turned
/// or laid out the editor's view.
#[test]
fn the_whole_document_does_not_follow_the_editors_view() {
    let mut doc = document();
    let plain = render(&mut doc, json!({}));
    assert!(plain["pixelHeight"].as_u64().unwrap() > 3 * 792);
    doc.execute("view.rotate", json!({ "angle": 90 })).unwrap();
    assert_eq!(render(&mut doc, json!({}))["png"], plain["png"]);
}

#[test]
fn an_object_off_its_page_says_so() {
    let bytes = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../../conformance/check-annotation-off-page.pdf")).unwrap();
    let mut doc = PdfDocument::open("off.pdf", &bytes).unwrap();
    let target = doc.check().into_iter().find(|d| d.code == "pdf.annotation-off-page").unwrap().target;
    let answer = render(&mut doc, json!({ "target": target }));
    assert_eq!(answer["offPage"], json!(true));
    assert!(answer["pixelWidth"].as_u64().unwrap() > 612, "the place beside the page is shown: {}", answer["area"]);
}

#[test]
fn a_target_that_names_nothing_is_refused() {
    let mut doc = document();
    doc.execute("bookmark.add", json!({ "title": "Start", "page": 1 })).unwrap();
    for (params, says) in [
        (json!({ "target": { "id": "page:none" } }), "pdf_inspect"),
        (json!({ "target": { "id": "thread:none" } }), "comment.list"),
        (json!({ "target": { "id": "bookmark:Start" } }), "bookmark"),
        (json!({ "target": { "id": "nothing" } }), "no id"),
        (json!({ "target": {} }), "names nothing"),
        (json!({ "target": "page:none" }), "object"),
        (json!({ "scale": 3 }), "scale"),
        (json!({ "maxSize": 5000 }), "maxSize"),
        (json!({ "zoom": 1 }), "zoom"),
    ] {
        let error = refused(&mut doc, "file.render", params.clone());
        assert!(error.contains(says), "{params}: {error}");
    }
}

#[test]
fn every_format_the_manifest_declares_is_made() {
    let manifest: Value = serde_json::from_str(include_str!("../../../kit.json")).unwrap();
    let mut doc = document();
    let before = doc.save(None).unwrap();
    let declared: Vec<(String, String)> = manifest["exports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| (entry["extension"].as_str().unwrap().to_owned(), entry["mime"].as_str().unwrap().to_owned()))
        .collect();
    assert_eq!(declared.len(), 5);
    for (format, mime) in &declared {
        let answer = doc.execute("file.export", json!({ "format": format })).unwrap_or_else(|error| panic!("{format}: {error}"));
        assert_eq!((answer["extension"].as_str(), answer["mime"].as_str()), (Some(format.as_str()), Some(mime.as_str())));
        let file = bytes(&answer, "data");
        match format.as_str() {
            "png" => assert_eq!(png_size(&file), (1275, 1650), "150 dpi"),
            "jpg" => assert!(file.starts_with(&[0xff, 0xd8, 0xff])),
            "docx" => assert!(file.starts_with(b"PK")),
            _ => assert!(String::from_utf8(file).unwrap().contains("Quarterly report"), "{format}"),
        }
    }
    assert_eq!(doc.save(None).unwrap(), before, "an export changes nothing");
}

#[test]
fn a_range_of_pages_is_a_picture_each() {
    let mut doc = document();
    let outputs = kition_kit::testing::check_outputs(&mut doc, "file.export", json!({ "format": "png", "pages": "1-2", "dpi": 36 })).unwrap();
    assert_eq!(outputs.len(), 2);
    let one = doc.execute("file.export", json!({ "format": "png", "pages": "3", "dpi": 72 })).unwrap();
    assert_eq!(png_size(&bytes(&one, "data")), (612, 792));
    let text = doc.execute("file.export", json!({ "format": "txt", "pages": "2-3" })).unwrap();
    assert!(!String::from_utf8(bytes(&text, "data")).unwrap().contains("Quarterly"), "page 1 is not among them");
}

/// The number in the footer of each page is that of the page in its file, so a web page of pages that do not
/// follow each other has the footer once.
#[test]
fn a_web_page_of_some_pages_has_their_footer_once() {
    let mut doc = document();
    doc.execute("file.setHeaderFooter", json!({ "footerCenter": "Sheet <<1>>" })).unwrap();
    for pages in ["1,3", "2-3"] {
        let answer = doc.execute("file.export", json!({ "format": "html", "pages": pages })).unwrap();
        let html = String::from_utf8(bytes(&answer, "data")).unwrap();
        assert_eq!(html.matches("Sheet ").count(), 1, "{pages}: {html}");
    }
}

/// A page that is damaged in part is exported as far as it can be read, and the answer says so, to the editor and to an
/// agent (`regressions/issue-export-says-what-it-lacks`).
#[test]
fn an_export_says_which_page_could_not_be_read_in_full() {
    let content = b"BT /F1 12 Tf 72 700 Td (First part) Tj ET";
    // A zlib stream that says it holds eight bytes as they are and holds four.
    let cut = [0x78, 0x9c, 0x01, 0x08, 0x00, 0xf7, 0xff, 0x00, 0x00, 0xff, 0xff];
    let stream = |dict: &str, data: &[u8]| [format!("<< {dict} /Length {} >>\nstream\n", data.len()).as_bytes(), data, b"\nendstream"].concat();
    let page = |contents: &str| {
        let resources = "/Resources << /Font << /F1 << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >>";
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents [{contents}] {resources} >>").into_bytes()
    };
    let objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page("5 0 R"),
        page("5 0 R 6 0 R"),
        stream("", content),
        stream("/Filter /FlateDecode", &cut),
    ];
    let mut file = b"%PDF-1.7\n".to_vec();
    let mut rows = String::new();
    for (i, object) in objects.iter().enumerate() {
        rows.push_str(&format!("{:010} 00000 n \n", file.len()));
        file.extend([format!("{} 0 obj\n", i + 1).as_bytes(), object, b"\nendobj\n"].concat());
    }
    let (size, at) = (objects.len() + 1, file.len());
    file.extend(format!("xref\n0 {size}\n0000000000 65535 f \n{rows}trailer\n<< /Root 1 0 R /Size {size} >>\nstartxref\n{at}\n%%EOF\n").bytes());
    let mut doc = PdfDocument::open("Damaged.pdf", &file).unwrap();
    for format in ["txt", "docx", "html"] {
        let answer = doc.execute("file.export", json!({ "format": format })).unwrap();
        let told = answer["warnings"].as_array().unwrap_or_else(|| panic!("{format} says nothing: {answer}"));
        assert_eq!(told.len(), 1, "{format}: {told:?}");
        let told = told[0].as_str().unwrap();
        assert!(told.starts_with("page 2 could not be read in full") && told.contains("FlateDecode"), "{format}: {told}");
        assert!(format == "docx" || String::from_utf8(bytes(&answer, "data")).unwrap().matches("First part").count() == 2, "{format}");
        assert_eq!(doc.execute_for_agent("file.export", json!({ "format": format })).unwrap()["warnings"], answer["warnings"], "{format}");
        assert_eq!(doc.execute("file.export", json!({ "format": format, "pages": "1" })).unwrap().get("warnings"), None, "{format}");
    }
}

#[test]
fn an_export_it_cannot_make_is_refused() {
    let mut doc = document();
    for (params, says) in [
        (json!({}), "format"),
        (json!({ "format": "pdf" }), "png, jpg, txt, docx, html"),
        (json!({ "format": "png", "pages": "4" }), "page 4"),
        (json!({ "format": "png", "pages": "2-1" }), "backwards"),
        (json!({ "format": "png", "pages": 1 }), "string"),
        (json!({ "format": "png", "dpi": 5000 }), "dpi"),
        (json!({ "format": "png", "quality": 80 }), "quality"),
        (json!({ "format": "txt", "dpi": 72 }), "dpi"),
        (json!({ "format": "jpg", "quality": 0 }), "quality"),
    ] {
        let error = refused(&mut doc, "file.export", params.clone());
        assert!(error.contains(says), "{params}: {error}");
    }
}
