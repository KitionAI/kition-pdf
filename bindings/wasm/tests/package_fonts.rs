//! Regression (`regressions/issue-package-fonts`): in a page and in the headless program the kit's
//! Chinese, Japanese and Arabic fonts are files its host brings, read once a PDF needs one (engine
//! contract E9c). The Chinese one was read before every PDF opened. A PDF that names a Chinese or
//! Japanese font it does not embed asks for one when it opens, and its pages are drawn again once it
//! came; a command that writes such text says so before it runs, since the text goes into the file
//! while it does. A test binary of its own: the fonts are the process's.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

use kition_kit::KitDocument;
use kition_kit::fonts::FontUse;
use kition_pdf_fonts::package;
use kition_pdf_kit::PdfDocument;
use serde_json::{Value, json};

const FILE: &str = "droid-sans-fallback/DroidSansFallbackFull.ttf";
const FAMILY: &str = "Droid Sans Fallback";
const GOTHIC: &str = "biz-udpgothic/BIZUDPGothic-Regular.ttf";
const MINCHO: &str = "biz-udmincho/BIZUDMincho-Regular.ttf";
const DOCUMENT_MINCHO: &str = "shippori-mincho/ShipporiMincho-Regular.ttf";
const ARIMO: &str = "arimo/Arimo-Variable.ttf";
const ARABIC: &str = "noto-sans-arabic/NotoSansArabic-Variable.ttf";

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
    package::fonts_from_package();
    one
}

/// The file, from the kition-resources checkout `KITION_RESOURCES_DIR` names, or the one next to the
/// repository (it is public, so a missing one fails the test).
fn read(file: &str) -> Vec<u8> {
    let dir = std::env::var_os("KITION_RESOURCES_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../kition-resources")));
    let path = dir.join("fonts").join(file);
    std::fs::read(&path)
        .unwrap_or_else(|error| panic!("{}: {error}. Clone https://github.com/KitionAI/kition-resources next to this repository", path.display()))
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

/// The files `command` waits for.
fn asked(doc: &PdfDocument, command: &str, params: &Value) -> Vec<String> {
    let families = doc.command_fonts(command, params).len();
    let files = doc.fonts_wanted();
    assert_eq!(families, files.len(), "{command} {params}: {files:?}");
    files
}

/// The names of the fonts whose glyphs `doc` holds once saved.
fn drawn_from(doc: &mut PdfDocument) -> String {
    String::from_utf8_lossy(&doc.save(Some("saved.pdf")).unwrap()).into_owned()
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
    package::fonts_from_package();
    assert!(needs(&doc, "edit.batch", &batch));
    package::fonts_from_package();
    let named = json!({ "page": 1, "at": [40, 40], "text": "Hours", "fontFamily": FAMILY });
    assert!(needs(&doc, "page.addText", &named), "the font by its name");
    package::fonts_from_package();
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
    package::fonts_from_package();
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
    package::fonts_from_package();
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

/// Russian text in Arial, which most programs leave out of a PDF, needs a face of the kit too
/// (`regressions/issue-letters-of-fonts-not-in-the-file`).
#[test]
fn letters_the_standard_fonts_lack_are_asked_for_when_the_file_opens() {
    let font = |map: &str| {
        [
            stream(4, "", "BT /F1 40 Tf 10 30 Td <024B02710001> Tj ET"),
            format!("5 0 obj << /Type /Font /Subtype /Type0 /BaseFont /ArialMT /Encoding /Identity-H /DescendantFonts [6 0 R] {map} >> endobj"),
            "6 0 obj << /Type /Font /Subtype /CIDFontType2 /BaseFont /ArialMT /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /W [587 [722] 625 [521]] >> endobj".into(),
            stream(8, "", "begincmap 1 begincodespacerange <0000> <FFFF> endcodespacerange 2 beginbfchar <024B> <0421> <0271> <0447> endbfchar endcmap"),
        ]
        .join("\n")
    };
    for map in ["/ToUnicode 8 0 R", ""] {
        let _one = in_a_page();
        let bytes = pdf("/Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >>", &font(map));
        let mut doc = PdfDocument::open("bill.pdf", &bytes).unwrap();
        let export = doc.command_fonts("file.export", &json!({ "format": "png" }));
        assert_eq!(export.iter().map(|font| font.font_family.as_str()).collect::<Vec<_>>(), ["Arimo"], "{map}");
        let (without, _) = picture(&doc);
        assert_eq!(give(&mut doc), [ARIMO], "{map}");
        let (with, drawn) = picture(&doc);
        assert!(with != without && drawn > 100, "{map}: {drawn} dark pixels");
        assert!(doc.fonts_wanted().is_empty() && !doc.dirty());
        assert_eq!(doc.command_fonts("page.addText", &text("Счёт")).len(), 0, "no text is written with it");
    }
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
    package::fonts_from_package();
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

/// Japanese text has the kit's Japanese face, and the Chinese one for a character that lacks.
#[test]
fn a_command_that_writes_japanese_or_arabic_waits_for_that_font() {
    let _one = in_a_page();
    let mut doc = PdfDocument::create("notice.pdf", 612, 792).unwrap();
    assert_eq!(asked(&doc, "page.addText", &text("日本語のテキスト")), [GOTHIC, FILE]);
    assert_eq!(give(&mut doc), [GOTHIC, FILE]);
    run(&mut doc, "page.addText", text("日本語のテキスト"));
    assert!(drawn_from(&mut doc).contains("/BIZUDPGothic-Regular"));

    package::fonts_from_package();
    let mut doc = PdfDocument::create("notice.pdf", 612, 792).unwrap();
    assert_eq!(asked(&doc, "page.addText", &text("مرحبا World")), [ARABIC]);
    let early = doc.execute("page.addText", text("مرحبا World")).unwrap_err();
    assert!(early.contains("Arabic font"), "never written as question marks: {early}");
    assert_eq!(give(&mut doc), [ARABIC]);
    run(&mut doc, "page.addText", text("مرحبا World"));
    assert!(drawn_from(&mut doc).contains("/NotoSansArabic"));
}

/// Text of a page is written again in a face of the page's own kind: the edit is tried on a copy to
/// find it.
#[test]
fn text_written_over_a_pages_own_waits_for_the_face_it_takes() {
    let _one = in_a_page();
    let page = |base: &str| {
        pdf(
            "/Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >>",
            &[
                stream(4, "", "BT /F1 20 Tf 20 30 Td (Original) Tj ET"),
                format!("5 0 obj << /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding /WinAnsiEncoding >> endobj"),
            ]
            .join("\n"),
        )
    };
    let says = |text: &str| json!({ "page": 1, "line": 1, "text": text });
    for (base, words, file) in
        [("Helvetica", "これは日本語", GOTHIC), ("Times-Roman", "これは日本語", DOCUMENT_MINCHO), ("Times-Roman", "图书馆", FILE)]
    {
        package::fonts_from_package();
        let bytes = page(base);
        let mut doc = PdfDocument::open("page.pdf", &bytes).unwrap();
        assert!(asked(&doc, "text.edit", &says("Changed")).is_empty());
        assert_eq!(asked(&doc, "text.edit", &says(words)), [file], "{base} {words}");
        assert_eq!(doc.save(Some("page.pdf")).unwrap(), bytes, "trying it changed nothing");
        assert_eq!(give(&mut doc), [file]);
        run(&mut doc, "text.edit", says(words));
        // No other font of the kit is there, so its glyphs are that file's.
        assert!(run(&mut doc, "text.listLines", json!({ "page": 1 })).to_string().contains(words), "{base} {words}");
        assert!(picture(&doc).1 > 100, "{base} {words}");
    }
}

/// A Japanese font a PDF names and does not embed is drawn in the kit's Chinese face until its own
/// Japanese one came.
#[test]
fn a_page_that_names_a_japanese_font_is_drawn_in_the_nearest_face_first() {
    let _one = in_a_page();
    let mincho = SONG.replace("STSong-Light", "HeiseiMin-W3").replace("UniGB-UCS2-H", "UniJIS-UCS2-H").replace("(GB1)", "(Japan1)");
    let bytes =
        pdf("/Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >>", &[stream(4, "", "BT /F1 40 Tf 20 30 Td <65E5672C> Tj ET"), mincho].join("\n"));
    let mut doc = PdfDocument::open("heisei.pdf", &bytes).unwrap();
    assert_eq!(asked(&doc, "file.export", &json!({ "format": "png" })), [MINCHO, FILE]);
    let (_, blank) = picture(&doc);
    assert!(give_font(FILE, read(FILE)));
    doc.resources_came();
    let (nearest, drawn) = picture(&doc);
    assert!(drawn > blank + 300, "{drawn} dark pixels, {blank} without a font");
    assert_eq!(doc.fonts_wanted(), [MINCHO]);
    assert_eq!(give(&mut doc), [MINCHO]);
    let (own, drawn) = picture(&doc);
    assert!(own != nearest && drawn > blank + 300, "{drawn} dark pixels");
    assert!(doc.fonts_wanted().is_empty() && !doc.dirty());
}
