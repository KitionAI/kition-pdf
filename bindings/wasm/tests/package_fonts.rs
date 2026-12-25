//! Regression (`regressions/issue-package-fonts`): in a page the kit's Chinese font is a file of its
//! package, read once a PDF needs it (engine contract E9c). It was read before every PDF opened. A
//! PDF that names a Chinese font it does not embed asks for it when it opens, and its pages are
//! drawn again once it came; a command that writes Chinese says so before it runs, since the text
//! goes into the file while it does. A test binary of its own: the fonts are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kition_kit::KitDocument;
use kition_kit::fonts::FontUse;
use kition_pdf_fonts::package;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

const FILE: &str = "DroidSansFallbackFull.ttf";
const FAMILY: &str = "Droid Sans Fallback";

/// The font files a document needs of the kit's package, by name.
trait FontsWanted {
    fn fonts_wanted(&self) -> Vec<String>;
}

impl FontsWanted for PdfDocument {
    fn fonts_wanted(&self) -> Vec<String> {
        font_files(self.package_resources())
    }
}

/// Those opening a file needs.
fn fonts_to_open(name: &str, bytes: &[u8]) -> Vec<String> {
    font_files(PdfDocument::package_resources_to_open(name, bytes))
}

fn font_files(paths: Vec<String>) -> Vec<String> {
    paths.iter().map(|path| kition_kit::resources::file_of(kition_kit::resources::FONTS, path).expect("a font of the package").to_owned()).collect()
}

/// Gives the engine a font file of the kit's package: whether it has something new.
fn give_font(file: &str, bytes: Vec<u8>) -> bool {
    PdfDocument::add_package_resource(&format!("{}/{file}", kition_kit::resources::FONTS), bytes)
}

/// A process as a page has it, for one test at a time: no file of the package came.
fn in_a_page() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    let one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
    package::as_in_a_page();
    one
}

/// The file, from the kition-fonts checkout `KITION_FONTS_DIR` names, or the one next to the
/// repository (it is public, so a missing one fails the test).
fn read(file: &str) -> Vec<u8> {
    let dir = std::env::var_os("KITION_FONTS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../kition-fonts")));
    let path = dir.join("fonts/droid-sans-fallback").join(file);
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("{}: {error}. Clone https://github.com/KitionAI/kition-fonts next to this repository", path.display()))
}

/// What the page's editor does: gives the engine the files it asks for, and tells the document.
fn give(doc: &mut PdfDocument) -> Vec<String> {
    let asked = doc.fonts_wanted();
    for file in &asked {
        assert!(give_font(file, read(file)), "{file}");
    }
    if !asked.is_empty() {
        doc.resources_came();
    }
    asked
}

fn run(doc: &mut PdfDocument, command: &str, params: Value) -> Value {
    doc.execute(command, params).unwrap_or_else(|error| panic!("{command}: {error}"))
}

fn text(says: &str) -> Value {
    json!({ "page": 1, "at": [40, 40], "width": 400, "text": says })
}

fn needs(doc: &PdfDocument, command: &str, params: &Value) -> bool {
    let fonts = doc.command_fonts(command, params);
    assert!(fonts.iter().all(|font: &FontUse| font.font_family == FAMILY), "{command} {params}: {fonts:?}");
    !fonts.is_empty()
}

/// The page as the canvas shows it, and how many of its pixels are dark.
fn picture(doc: &PdfDocument) -> (Vec<u8>, usize) {
    let pixels = doc.render(0.0, 0.0, 1.0, doc.width(), doc.height()).unwrap();
    let dark = pixels.as_chunks::<4>().0.iter().filter(|pixel| pixel[0] < 100).count();
    (pixels, dark)
}

/// A page with `objects` and `page` in its dictionary; the readers find the objects themselves.
fn pdf(page: &str, objects: &str) -> Vec<u8> {
    format!(
        "%PDF-1.7
1 0 obj << /Type /Catalog /Pages 2 0 R >> endobj
2 0 obj << /Type /Pages /Kids [3 0 R] /Count 1 >> endobj
3 0 obj << /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] {page} >> endobj
{objects}
trailer << /Root 1 0 R >>
%%EOF"
    )
    .into_bytes()
}

/// A Chinese font a PDF names and does not embed, as objects 5 to 7.
const SONG: &str = "5 0 obj << /Type /Font /Subtype /Type0 /BaseFont /STSong-Light /Encoding /UniGB-UCS2-H /DescendantFonts [6 0 R] >> endobj
6 0 obj << /Type /Font /Subtype /CIDFontType0 /BaseFont /STSong-Light /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> /FontDescriptor 7 0 R /DW 1000 >> endobj
7 0 obj << /Type /FontDescriptor /FontName /STSong-Light /Flags 6 /FontBBox [0 -141 1000 859] /ItalicAngle 0 /Ascent 859 /Descent -141 /CapHeight 700 /StemV 80 >> endobj";

fn stream(number: u32, dict: &str, content: &str) -> String {
    format!("{number} 0 obj << {dict} /Length {} >> stream\n{content}\nendstream endobj", content.len())
}

#[test]
fn a_pdf_without_chinese_reads_no_font() {
    let _one = in_a_page();
    let mut doc = PdfDocument::create("notice.pdf", 612, 792).unwrap();
    assert!(doc.fonts_wanted().is_empty());
    for (command, params) in [
        ("page.addText", text("Winter hours \u{2013} caf\u{e9} \u{20ac}5")),
        // Neither is drawn on a page in the document's own words.
        ("text.find", json!({ "query": "中文" })),
        ("comment.add", json!({ "page": 1, "at": [40, 40], "body": "中文批注" })),
        ("bookmark.add", json!({ "title": "中文", "page": 1 })),
        ("file.render", json!({ "page": 1 })),
    ] {
        assert!(!needs(&doc, command, &params), "{command} {params}");
    }
    run(&mut doc, "page.addText", text("Winter hours"));
    assert!(doc.fonts_wanted().is_empty());
    let bytes = doc.save(Some("notice.pdf")).unwrap();
    assert!(fonts_to_open("notice.pdf", &bytes).is_empty());
}

#[test]
fn a_command_that_writes_chinese_waits_for_the_font() {
    let _one = in_a_page();
    let mut doc = PdfDocument::create("notice.pdf", 612, 792).unwrap();
    let batch = json!({ "steps": [{ "command": "page.addText", "params": text("图书馆") }] });
    assert!(needs(&doc, "page.addText", &text("图书馆冬季开放时间")));
    package::as_in_a_page();
    assert!(needs(&doc, "edit.batch", &batch));
    package::as_in_a_page();
    let named = json!({ "page": 1, "at": [40, 40], "text": "Hours", "fontFamily": FAMILY });
    assert!(needs(&doc, "page.addText", &named), "the font by its name");
    package::as_in_a_page();
    assert!(needs(
        &doc,
        "comment.add",
        &json!({ "page": 1, "kind": "textbox", "frame": { "x": 40, "y": 40, "width": 200, "height": 40 }, "body": "中文" })
    ));

    assert_eq!(give(&mut doc), [FILE]);
    run(&mut doc, "page.addText", text("图书馆冬季开放时间"));
    assert!(!needs(&doc, "page.addText", &text("图书馆")), "it is here");
    let bytes = doc.save(Some("notice.pdf")).unwrap();
    let name = b"/DroidSansFallback-Regular";
    assert!(bytes.windows(name.len()).any(|window| window == name), "the text is drawn from it");

    // Opened again, the page carries its glyphs: nothing is read until the text is written again.
    package::as_in_a_page();
    let mut again = PdfDocument::open("notice.pdf", &bytes).unwrap();
    assert!(again.fonts_wanted().is_empty());
    let restyle = json!({ "page": 1, "index": 1, "fontSize": 30 });
    assert!(needs(&again, "content.set", &restyle), "the item's own text is written again");
    assert_eq!(give(&mut again), [FILE]);
    run(&mut again, "content.set", restyle);
    let shown = run(&mut again, "text.extract", json!({}));
    assert!(shown["pages"][0]["text"].as_str().unwrap().contains("图书馆冬季开放时间"), "{shown}");
}

#[test]
fn a_form_is_filled_with_chinese() {
    let _one = in_a_page();
    let mut doc = PdfDocument::create("form.pdf", 612, 792).unwrap();
    run(&mut doc, "form.addField", json!({ "page": 1, "kind": "text", "name": "Name", "frame": { "x": 40, "y": 40, "width": 200, "height": 24 } }));
    let fill = |value: &str| json!({ "values": { "Name": value } });
    assert!(!needs(&doc, "form.fill", &fill("Ana")));
    assert!(needs(&doc, "form.fill", &fill("王小明")));
    assert_eq!(give(&mut doc), [FILE]);
    let (_, empty) = picture(&doc);
    run(&mut doc, "form.fill", fill("王小明"));
    let filled = picture(&doc);
    assert!(filled.1 > empty + 40, "{} dark pixels, {empty} in the empty field", filled.1);

    // Its style changes on another day: the value is written again.
    let bytes = doc.save(Some("form.pdf")).unwrap();
    package::as_in_a_page();
    let again = PdfDocument::open("form.pdf", &bytes).unwrap();
    assert!(!needs(&again, "page.rotate", &json!({ "pages": [1], "degrees": 90 })));
    assert!(needs(&again, "form.setProps", &json!({ "name": "Name", "readOnly": true })));
}

#[test]
fn a_page_that_names_a_chinese_font_is_drawn_again_once_it_came() {
    let _one = in_a_page();
    let bytes = pdf(
        "/Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >>",
        &[stream(4, "", "BT /F1 40 Tf 20 30 Td <4E2D6587> Tj ET"), SONG.into()].join("\n"),
    );
    let mut doc = PdfDocument::open("song.pdf", &bytes).unwrap();
    assert_eq!(doc.fonts_wanted(), [FILE], "asked for before a page is drawn");
    let (without, blank) = picture(&doc);
    let (revision, stamps) = (doc.revision(), doc.page_stamps());
    assert_eq!(give(&mut doc), [FILE]);
    let (with, drawn) = picture(&doc);
    assert!(with != without && drawn > blank + 300, "{drawn} dark pixels, {blank} without the font");
    assert!(doc.revision() > revision && doc.page_stamps() != stamps, "the canvas and the thumbnails draw it again");
    assert!(!doc.dirty() && doc.fonts_wanted().is_empty());

    // As a document that is opened when the font is there.
    let mut later = PdfDocument::open("song.pdf", &bytes).unwrap();
    assert!(picture(&later).0 == with, "whichever came first");
    let revision = later.revision();
    later.resources_came();
    assert_eq!(later.revision(), revision, "nothing to draw again");
    assert_eq!(later.save(Some("song.pdf")).unwrap(), bytes, "the file is as it was");
}

/// A form's font is not among the page's own: drawing the page finds it, and a command that draws
/// the page into a file waits for it.
#[test]
fn a_chinese_font_inside_a_form_is_found_too() {
    let _one = in_a_page();
    let form = stream(
        8,
        "/Type /XObject /Subtype /Form /BBox [0 0 200 100] /Resources << /Font << /F1 5 0 R >> >>",
        "BT /F1 40 Tf 20 30 Td <4E2D6587> Tj ET",
    );
    let bytes = pdf("/Contents 4 0 R /Resources << /XObject << /X1 8 0 R >> >>", &[stream(4, "", "/X1 Do"), form, SONG.into()].join("\n"));
    let mut doc = PdfDocument::open("form.pdf", &bytes).unwrap();
    assert!(needs(&doc, "file.export", &json!({ "format": "png" })));
    package::as_in_a_page();
    assert!(doc.fonts_wanted().is_empty(), "the page names no font");
    let (_, blank) = picture(&doc);
    assert_eq!(give(&mut doc), [FILE], "drawing it found the font");
    assert!(picture(&doc).1 > blank + 300);
}

/// A text box whose program drew no picture of it gets one for the screen while the file opens.
#[test]
fn a_text_box_without_a_picture_of_its_own_is_drawn_again() {
    let _one = in_a_page();
    let note = "8 0 obj << /Type /Annot /Subtype /FreeText /Rect [20 20 180 80] /DA (/Helv 30 Tf 0 g) /Contents <FEFF4E2D6587> >> endobj";
    let bytes = pdf("/Annots [8 0 R]", note);
    let mut doc = PdfDocument::open("note.pdf", &bytes).unwrap();
    let (without, _) = picture(&doc);
    assert_eq!(give(&mut doc), [FILE]);
    let (with, _) = picture(&doc);
    assert!(with != without);
    assert!(!doc.dirty());
    assert!(picture(&PdfDocument::open("note.pdf", &bytes).unwrap()).0 == with, "whichever came first");
}

#[test]
fn a_form_of_xfa_packets_gets_the_font_before_it_opens() {
    let _one = in_a_page();
    let plain = pdf("", "");
    assert!(fonts_to_open("plain.pdf", &plain).is_empty());
    let xfa = String::from_utf8(plain).unwrap().replace("/Type /Catalog", "/Type /Catalog /AcroForm << /Fields [] /XFA (<xdp/>) >>");
    assert_eq!(fonts_to_open("xfa.pdf", xfa.as_bytes()), [FILE]);
}

#[test]
fn a_font_that_cannot_be_read_is_done_without() {
    let _one = in_a_page();
    let mut doc = PdfDocument::create("notice.pdf", 612, 792).unwrap();
    assert!(needs(&doc, "page.addText", &text("中文")));
    let early = doc.execute("page.addText", text("中文")).unwrap_err();
    assert_eq!(doc.fonts_wanted(), [FILE]);
    assert!(!give_font(FILE, Vec::new()));
    doc.resources_came();
    assert!(doc.fonts_wanted().is_empty() && !needs(&doc, "page.addText", &text("中文")), "not asked for again");
    assert_eq!(doc.execute("page.addText", text("中文")).unwrap_err(), early, "refused as where there is no such font");
    assert!(early.contains("U+4E2D"), "{early}");
    let named = json!({ "page": 1, "at": [40, 40], "text": "Hours", "fontFamily": FAMILY });
    assert!(doc.execute("page.addText", named).unwrap_err().contains("unknown font family"));
    assert!(!give_font("Other.ttf", read(FILE)), "no file of the package");
}
