use super::*;

fn build(objs: &[&str], trailer_extra: &str) -> Document {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offsets {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R {trailer_extra} >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(std::sync::Arc::new(out)).unwrap()
}

/// A page with embedded-font-free text, a note without the print flag, a link with a
/// JavaScript action, an interpolated image, and a document JavaScript.
fn messy() -> Document {
    build(
        &[
            "<< /Type /Catalog /Pages 2 0 R /Names << /JavaScript << /Names [(x) 9 0 R] >> >> /AA << /WC 9 0 R >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Im 8 0 R >> >> /Annots [6 0 R 7 0 R] >>",
            "<< /Length 44 >>\nstream\n1 0 0 rg BT /F1 12 Tf 10 10 Td (Hi) Tj ET /Im Do\nendstream",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /P 3 0 R /AP << /N 10 0 R >> >>",
            "<< /Type /Annot /Subtype /Link /Rect [40 10 80 30] /P 3 0 R /F 4 /A 9 0 R >>",
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8 /Interpolate true /Length 1 >>\nstream\n\u{0}\nendstream",
            "<< /Type /Action /S /JavaScript /JS (app.alert(1)) >>",
            "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Length 0 >>\nstream\n\nendstream",
        ],
        "/Info << /Title (Report) /Producer (Test) /CreationDate (D:20240105093000Z) >>",
    )
}

fn clauses(issues: &[Issue]) -> Vec<&'static str> {
    let mut c: Vec<&str> = issues.iter().map(|i| i.clause).collect();
    c.dedup();
    c
}

#[test]
fn verify_reports_what_breaks_pdfa() {
    let issues = verify(&messy(), Level::A2b);
    let msgs: Vec<&str> = issues.iter().map(|i| i.message.as_str()).collect();
    for want in [
        "The document has no XMP metadata",
        "Device colour is used, but there is no PDF/A output intent",
        "The document has additional actions (/AA)",
        "The document has document-level JavaScript",
        "A JavaScript action isn't allowed",
        "A Text annotation isn't set to print, or is hidden",
        "The font Helvetica isn't embedded",
        "An image asks to be interpolated",
    ] {
        assert!(msgs.contains(&want), "missing {want:?} in {msgs:#?}");
    }
    assert!(issues.iter().find(|i| i.message.starts_with("The font")).is_some_and(|i| !i.fixable));
    assert!(clauses(&issues).contains(&"6.6.2.1"));
}

#[test]
fn convert_fixes_all_but_fonts() {
    let mut doc = messy();
    let r = convert(&mut doc, Level::A2b).unwrap();
    assert!(r.fixed.iter().any(|f| f.contains("output intent")), "{:?}", r.fixed);
    let left: Vec<&str> = r.remaining.iter().map(|i| i.message.as_str()).collect();
    assert_eq!(left, ["The font Helvetica isn't embedded"], "{:#?}", r.remaining);
    let d = declared(&doc);
    assert_eq!(d.pdfa, Some((2, "B".into())));
    assert_eq!(d.output_intents, ["sRGB IEC61966-2.1"]);
    // The metadata carries the document information.
    let x = metadata(&doc).unwrap();
    assert_eq!(xmp::value(&x, "dc:title").as_deref(), Some("Report"));
    assert_eq!(xmp::value(&x, "xmp:CreateDate").as_deref(), Some("2024-01-05T09:30:00Z"));
    // It survives a save.
    let bytes = kition_pdf_cos::write_full(&doc, &Default::default()).unwrap();
    let back = Document::open(std::sync::Arc::new(bytes)).unwrap();
    assert_eq!(verify(&back, Level::A2b).len(), 1);
}

/// A font written into the resources that use it, as this kit writes a standard font for text it
/// adds to a page, is a font like any other: not embedded, it is named. One nothing draws with is
/// not asked for.
#[test]
fn a_font_written_in_the_resources_is_checked_too() {
    let page = |content: &str, note: &str| {
        let content = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
        let note = format!(
            "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << /Font << /Helv << /Type /Font /Subtype /Type1 /BaseFont /Courier >> >> >> /Length {} >>\nstream\n{note}\nendstream",
            note.len()
        );
        build(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
                "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /Font << /PCHelv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> /Annots [5 0 R] >>",
                &content,
                "<< /Type /Annot /Subtype /FreeText /Rect [10 10 30 30] /P 3 0 R /F 4 /AP << /N 6 0 R >> >>",
                &note,
            ],
            "",
        )
    };
    let fonts = |mut doc: Document| -> Vec<String> { convert(&mut doc, Level::A2b).unwrap().remaining.into_iter().map(|i| i.message).collect() };
    assert_eq!(
        fonts(page("BT /PCHelv 12 Tf (Hi) Tj ET", "BT /Helv 9 Tf (Hi) Tj ET")),
        ["The font Helvetica isn't embedded", "The font Courier isn't embedded"]
    );
    assert_eq!(fonts(page("BT /PCHelv2 12 Tf (Hi) Tj ET", "")), Vec::<String>::new(), "drawn with neither");
}

/// A file begins with its version and a comment of binary bytes (ISO 19005-2 §6.1.2). One without
/// the comment is written anew by a conversion, for a save that appends would keep its first lines.
#[test]
fn the_first_lines_of_a_file_are_those_of_pdfa() {
    let header = |doc: &Document| -> Vec<(String, bool)> {
        verify(doc, Level::A2b).into_iter().filter(|issue| issue.clause == "6.1.2").map(|issue| (issue.message, issue.fixable)).collect()
    };
    let lacks = |fixable| vec![("The file's first line isn't followed by a comment of binary bytes".to_owned(), fixable)];
    let plain =
        ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>", "<< /Type /Page /Parent 2 0 R >>"];
    let mut doc = build(&plain, "");
    assert_eq!((header(&doc), rewrites_file(&doc)), (lacks(true), true));
    let report = convert(&mut doc, Level::A2b).unwrap();
    assert!(report.remaining.is_empty(), "{:#?}", report.remaining);
    let bytes = kition_pdf_cos::write_incremental(&doc, &Default::default()).unwrap();
    let back = Document::open(std::sync::Arc::new(bytes)).unwrap();
    assert_eq!((header(&back), rewrites_file(&back)), (Vec::new(), false));

    // A signed file keeps its bytes, and what they lack is said.
    let signed = [plain[0], plain[1], plain[2], "<< /Type /Sig /ByteRange [0 1 2 3] /Contents <00> >>"];
    let mut doc = build(&signed, "");
    assert_eq!((header(&doc), rewrites_file(&doc)), (lacks(false), false));
    convert(&mut doc, Level::A2b).unwrap();
    assert!(!doc.full_save_required());
}

/// What draws the text of a font that is missing, for the tests: a box half an em wide for each of
/// `codes`.
fn boxes(codes: &'static [u8]) -> impl Fn(&[u8]) -> Option<kition_pdf_fonts::StandIn> {
    use kition_pdf_fonts::{ProgramGlyph, Segment, StandIn};
    let glyph = |code: &u8| {
        let outline = vec![Segment::Move([50.0, 0.0]), Segment::Line([450.0, 0.0]), Segment::Line([450.0, 700.0]), Segment::Line([50.0, 700.0])];
        (*code, ProgramGlyph { name: char::from(*code).to_string(), width: 500.0, outline })
    };
    move |_| Some(StandIn { name: "Boxes".into(), glyphs: codes.iter().map(glyph).collect(), ..StandIn::default() })
}

/// A page with "Hi" in a Helvetica written into its resources, and a text box whose appearance has
/// "Hi" in the same one.
fn two_uses() -> Document {
    build(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
            "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /Font << /PCHelv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> /Annots [5 0 R] >>",
            "<< /Length 31 >>\nstream\nBT /PCHelv 12 Tf (Hi) Tj ET    \nendstream",
            "<< /Type /Annot /Subtype /FreeText /Rect [10 10 30 30] /P 3 0 R /F 4 /AP << /N 6 0 R >> >>",
            "<< /Type /XObject /Subtype /Form /BBox [0 0 20 20] /Resources << /Font << /Helv << /Type /Font /Subtype /Type1 /BaseFont /Helvetica >> >> >> /Length 28 >>\nstream\nBT /Helv 9 Tf (Hi) Tj ET    \nendstream",
        ],
        "",
    )
}

/// The object the font `name` is in the resources of `holder`.
fn font_object(doc: &Document, holder: &Dict, name: &[u8]) -> ObjRef {
    let resources = doc.resolve(holder.get(b"Resources").unwrap());
    let fonts = doc.resolve(resources.as_dict().unwrap().get(b"Font").unwrap());
    match fonts.as_dict().unwrap().get(name) {
        Some(Object::Ref(r)) => *r,
        other => panic!("{other:?} is no reference"),
    }
}

/// A font the file does not hold is written into it with what draws its text: once for every place
/// that has the same one, with its glyphs, their advances, and a name that says it is not all of
/// the face.
#[test]
fn a_missing_font_is_written_in_with_what_draws_its_text() {
    let mut doc = two_uses();
    assert_eq!(embed_fonts(&mut doc, boxes(b"Hi")).unwrap(), 1);
    let page = kition_pdf_model::pages(&doc).remove(0).dict;
    let font = font_object(&doc, &page, b"PCHelv");
    let Object::Stream(appearance) = &*doc.get(ObjRef::new(6, 0)) else { panic!("the appearance") };
    assert_eq!(font_object(&doc, &appearance.dict, b"Helv"), font, "one font for both");

    let font = doc.get(font).as_dict().unwrap().clone();
    let name = String::from_utf8(font.name(b"BaseFont").unwrap().to_vec()).unwrap();
    let (tag, face) = name.split_once('+').unwrap();
    assert_eq!((tag.len(), tag.bytes().all(|b| b.is_ascii_uppercase()), face), (6, true, "Boxes"));
    assert_eq!(
        (font.name(b"Subtype"), font.get(b"FirstChar"), font.get(b"LastChar")),
        (Some(&b"Type1"[..]), Some(&Object::Int(72)), Some(&Object::Int(105)))
    );
    let widths = font.get(b"Widths").unwrap().as_array().unwrap();
    let half = |at: usize| matches!(widths[at], Object::Real(w) if w == 500.0);
    assert_eq!((widths.len(), half(0), half(33)), (34, true, true));
    let descriptor = doc.resolve(font.get(b"FontDescriptor").unwrap());
    let descriptor = descriptor.as_dict().unwrap();
    assert_eq!(descriptor.name(b"FontName"), Some(name.as_bytes()));
    let program = doc.resolve(descriptor.get(b"FontFile3").unwrap());
    let Object::Stream(program) = &*program else { panic!("a program") };
    assert_eq!(program.dict.name(b"Subtype"), Some(&b"Type1C"[..]));

    let report = convert(&mut doc, Level::A2b).unwrap();
    assert!(report.remaining.is_empty(), "{:#?}", report.remaining);
    let bytes = kition_pdf_cos::write_full(&doc, &Default::default()).unwrap();
    let back = Document::open(std::sync::Arc::new(bytes)).unwrap();
    assert!(verify(&back, Level::A2b).is_empty(), "{:#?}", verify(&back, Level::A2b));
}

/// Text that uses a character nothing here draws keeps its font as it is, and the font is still
/// named, as one that cannot be fixed.
#[test]
fn a_font_with_a_character_nothing_draws_stays_and_is_named() {
    let mut doc = two_uses();
    let said = |doc: &Document, codes: &'static [u8]| -> Vec<(String, bool)> {
        let fonts = verify_with(doc, Level::A2b, boxes(codes)).into_iter().filter(|issue| issue.clause == FONT_CLAUSE);
        fonts.map(|issue| (issue.message, issue.fixable)).collect()
    };
    let named = |fixable| vec![("The font Helvetica isn't embedded".to_owned(), fixable)];
    assert_eq!((said(&doc, b"Hi"), said(&doc, b"H")), (named(true), named(false)));
    assert_eq!(embed_fonts(&mut doc, boxes(b"H")).unwrap(), 0);
    let left: Vec<String> = convert(&mut doc, Level::A2b).unwrap().remaining.into_iter().map(|issue| issue.message).collect();
    assert_eq!(left, ["The font Helvetica isn't embedded"]);
}

/// A composite font reads its text by a character map and is left alone.
#[test]
fn a_composite_font_stays_and_is_named() {
    let mut doc = build(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
            "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /Font << /F1 5 0 R >> >> >>",
            "<< /Length 32 >>\nstream\nBT /F1 12 Tf <4F60597D> Tj ET   \nendstream",
            "<< /Type /Font /Subtype /Type0 /BaseFont /SimSun /Encoding /UniGB-UCS2-H /DescendantFonts [6 0 R] >>",
            "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /SimSun /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 2 >> >>",
        ],
        "",
    );
    assert_eq!(embed_fonts(&mut doc, boxes(b"O`Y}")).unwrap(), 0);
    let left: Vec<String> = convert(&mut doc, Level::A2b).unwrap().remaining.into_iter().map(|issue| issue.message).collect();
    assert_eq!(left, ["The font SimSun isn't embedded"]);
}

/// What is drawn with a font is not always written where the font is named: a form without resources of
/// its own, or that names no font, draws with those of the page, and a graphics state sets a font.
#[test]
fn a_font_is_written_in_only_with_every_character_drawn_with_it() {
    let page_with = |font: &str, subtype: &str, content: &str, form: &str| {
        let content = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
        let form = format!("<< /Type /XObject /Subtype {subtype} /BBox [0 0 99 99] /Length {} >>\nstream\n{form}\nendstream", form.len());
        let page = format!(
            "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /Font << /F1 {font} >> /XObject << /Fm 6 0 R >> /ExtGState << /GS 7 0 R >> >> >>"
        );
        build(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
                &page,
                &content,
                "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
                &form,
                "<< /Type /ExtGState /LW 1 >>",
                "/Form",
            ],
            "",
        )
    };
    let page = |content: &str, form: &str| page_with("5 0 R", "/Form", content, form);
    let written = |doc: &Document, codes: &'static [u8]| embed_fonts(&mut doc.clone(), boxes(codes)).unwrap();
    let named = page("BT /F1 12 Tf (Hi) Tj ET /Fm Do", "BT /F1 9 Tf (X) Tj ET");
    assert_eq!((written(&named, b"Hi"), written(&named, b"HXi")), (0, 1), "the form's own font name, the page's font");
    let lent = page("BT /F1 12 Tf (Hi) Tj ET /Fm Do", "BT (X) Tj ET");
    assert_eq!((written(&lent, b"Hi"), written(&lent, b"HXi")), (0, 1), "the font the page had set");
    let referred = page_with("5 0 R", "8 0 R", "BT /F1 12 Tf (Hi) Tj ET /Fm Do", "BT /F1 9 Tf (X) Tj ET");
    assert_eq!((written(&referred, b"Hi"), written(&referred, b"HXi")), (0, 1), "a form that says so in another object");

    // A font written into the page's resources that only the form draws with is used all the same.
    let inner = page_with("<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>", "/Form", "/Fm Do", "BT /F1 9 Tf (X) Tj ET");
    let named = |doc: &Document| verify(doc, Level::A2b).iter().any(|issue| issue.message == "The font Courier isn't embedded");
    assert!(named(&inner));
    let mut whole = inner.clone();
    assert_eq!((written(&inner, b"Hi"), embed_fonts(&mut whole, boxes(b"HXi")).unwrap()), (1, 2), "object 5, which nothing uses, is the other");
    assert!(!named(&whole));

    let state = build(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
            "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /ExtGState << /GS << /Font [5 0 R 12] >> >> >> >>",
            "<< /Length 24 >>\nstream\n/GS gs BT (Hi) Tj ET    \nendstream",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        ],
        "",
    );
    assert_eq!(written(&state, b"Hi"), 0, "what a graphics state's font draws is not followed");
    let left: Vec<String> = convert(&mut state.clone(), Level::A2b).unwrap().remaining.into_iter().map(|issue| issue.message).collect();
    assert_eq!(left, ["The font Helvetica isn't embedded"]);
}

/// A descriptor that names a program the file lacks, or something that is none, holds no font.
#[test]
fn a_font_program_that_is_not_there_is_missing() {
    for program in ["9 0 R", "4 0 R", "7 0 R", "10 0 R"] {
        let descriptor = format!("<< /Type /FontDescriptor /FontName /Arial /Flags 32 /FontFile2 {program} >>");
        let doc = |font: &str, text: &str| {
            let text = format!("<< /Length {} >>\nstream\nBT /F1 12 Tf {text} Tj ET\nendstream", text.len() + 19);
            build(
                &[
                    "<< /Type /Catalog /Pages 2 0 R >>",
                    "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
                    "<< /Type /Page /Parent 2 0 R /Contents [8 0 R] /Resources << /Font << /F1 5 0 R >> >> >>",
                    "<< /Type /Metadata /Note (no program) >>",
                    font,
                    &descriptor,
                    "<< /Length 0 >>\nstream\n\nendstream",
                    &text,
                    "null",
                    "<< /Filter /ASCIIHexDecode /Length 1 >>\nstream\n>\nendstream",
                ],
                "",
            )
        };
        let said = |doc: &Document| -> Vec<String> {
            verify(doc, Level::A2b).into_iter().filter(|issue| issue.clause == FONT_CLAUSE).map(|issue| issue.message).collect()
        };
        let mut simple = doc("<< /Type /Font /Subtype /TrueType /BaseFont /Arial /FontDescriptor 6 0 R >>", "(Hi)");
        assert_eq!(said(&simple), ["The font Arial isn't embedded"], "{program}");
        assert_eq!(embed_fonts(&mut simple, boxes(b"Hi")).unwrap(), 1, "{program}");
        assert_eq!(said(&simple), Vec::<String>::new(), "{program}");
        let descendant = "<< /Type /Font /Subtype /CIDFontType2 /BaseFont /Arial /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor 6 0 R >>";
        let composite =
            doc(&format!("<< /Type /Font /Subtype /Type0 /BaseFont /Arial /Encoding /Identity-H /DescendantFonts [{descendant}] >>"), "<00480049>");
        assert_eq!(said(&composite), ["The font Arial isn't embedded"], "{program}");
    }
}

/// Two codes of one glyph name with two advances become two glyphs, and both are still read, found and
/// copied as the letter they are.
#[test]
fn a_glyph_that_gets_a_name_of_its_own_is_still_read_as_its_letter() {
    use kition_pdf_fonts::{ProgramGlyph, Segment, StandIn, pdf::Metrics};
    let doc = |more: &str| {
        let font = format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Differences [65 /A /A] >> /FirstChar 65 /LastChar 66 /Widths [600 700] {more} >>"
        );
        build(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
                "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /Font << /F1 5 0 R >> >> >>",
                "<< /Length 25 >>\nstream\nBT /F1 12 Tf (AB) Tj ET  \nendstream",
                &font,
                "<< /Length 54 >>\nstream\n2 beginbfchar <41> <0058> <42> <00590059> endbfchar   \nendstream",
            ],
            "",
        )
    };
    let face = |name: &'static str| {
        move |_: &[u8]| {
            let glyph = |code: u8, width: f64| {
                let outline = vec![Segment::Move([50.0, 0.0]), Segment::Line([450.0, 0.0]), Segment::Line([450.0, 700.0])];
                (code, ProgramGlyph { name: name.into(), width, outline })
            };
            Some(StandIn { name: "Boxes".into(), glyphs: vec![glyph(65, 600.0), glyph(66, 700.0)], ..StandIn::default() })
        }
    };
    let read = |doc: &Document| Metrics::from_dict(doc, doc.get(ObjRef::new(5, 0)).as_dict().unwrap()).decode(b"AB");
    for (more, text) in [("", "AA"), ("/ToUnicode 6 0 R", "XYY")] {
        let mut doc = doc(more);
        assert_eq!(read(&doc), text);
        assert_eq!(embed_fonts(&mut doc, face("A")).unwrap(), 1);
        assert_eq!(read(&doc), text);
        let font = doc.get(ObjRef::new(5, 0)).as_dict().unwrap().clone();
        assert!(font.contains(b"FontDescriptor") && font.contains(b"ToUnicode"));
    }
    // What the map does not name is read by its glyph, not by the encoding of a font of symbols.
    let some = "<< /Length 27 >>\nstream\n1 beginbfchar <42> <00B0>  \nendstream";
    let mut symbols = build(
        &[
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
            "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /Font << /F1 5 0 R >> >> >>",
            "<< /Length 25 >>\nstream\nBT /F1 12 Tf (AB) Tj ET  \nendstream",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol /Encoding << /Differences [66 /degree] >> /FirstChar 65 /LastChar 66 /Widths [600 700] /ToUnicode 6 0 R >>",
            some,
        ],
        "",
    );
    assert_eq!(embed_fonts(&mut symbols, face("degree")).unwrap(), 1);
    assert_eq!(read(&symbols), "\u{b0}\u{b0}");
    // A name that says nothing cannot be told apart from another and stays as it is.
    assert_eq!(embed_fonts(&mut doc(""), face("odd.name")).unwrap(), 0);
}

/// A glyph of Symbol or ZapfDingbats under two advances is known by its name, so its font is written in
/// too, and the text is in the file for a reader that knows neither the font's new name nor its glyphs.
#[test]
fn a_sign_with_two_advances_is_written_in_and_read_as_before() {
    use kition_pdf_fonts::{ProgramGlyph, StandIn, pdf::Metrics};
    for (base, name, text) in [("Symbol", "alpha", "αα"), ("Symbol", "Delta", "ΔΔ"), ("ZapfDingbats", "a20", "✔✔")] {
        let font = format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /{base} /Encoding << /Differences [65 /{name} /{name}] >> /FirstChar 65 /LastChar 66 /Widths [600 700] >>"
        );
        let mut doc = build(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
                "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /Font << /F1 5 0 R >> >> >>",
                "<< /Length 25 >>\nstream\nBT /F1 12 Tf (AB) Tj ET  \nendstream",
                &font,
            ],
            "",
        );
        let read = |doc: &Document| Metrics::from_dict(doc, doc.get(ObjRef::new(5, 0)).as_dict().unwrap()).decode(b"AB");
        assert_eq!(read(&doc), text, "{base} {name}");
        let glyph = |code: u8, width: f64| (code, ProgramGlyph { name: name.into(), width, outline: Vec::new() });
        let face =
            |_: &[u8]| Some(StandIn { name: "Boxes".into(), symbolic: true, glyphs: vec![glyph(65, 600.0), glyph(66, 700.0)], ..StandIn::default() });
        assert_eq!(embed_fonts(&mut doc, face).unwrap(), 1, "{base} {name}");
        assert_eq!(read(&doc), text, "{base} {name}, written in");
        let written = doc.get(ObjRef::new(5, 0)).as_dict().unwrap().clone();
        assert!(written.name(b"BaseFont").unwrap().ends_with(b"+Boxes") && written.contains(b"ToUnicode"), "{base} {name}");
    }
}

/// What the document says a sign is stays, also where that is not what the font's own encoding says;
/// only what it does not say is added. A map that cannot be read is not replaced: the font stays, and
/// is named.
#[test]
fn a_map_the_document_has_for_signs_is_kept() {
    use kition_pdf_fonts::{ProgramGlyph, StandIn, pdf::Metrics};
    let doc = |map: &str| {
        build(
            &[
                "<< /Type /Catalog /Pages 2 0 R >>",
                "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
                "<< /Type /Page /Parent 2 0 R /Contents [4 0 R] /Resources << /Font << /F1 5 0 R >> >> >>",
                "<< /Length 25 >>\nstream\nBT /F1 12 Tf (ab) Tj ET  \nendstream",
                "<< /Type /Font /Subtype /Type1 /BaseFont /Symbol /FirstChar 97 /LastChar 98 /Widths [600 600] /ToUnicode 6 0 R >>",
                map,
            ],
            "",
        )
    };
    let glyph = |code: u8, name: &str| (code, ProgramGlyph { name: name.into(), width: 600.0, outline: Vec::new() });
    let face =
        |_: &[u8]| Some(StandIn { name: "Boxes".into(), symbolic: true, glyphs: vec![glyph(97, "alpha"), glyph(98, "beta")], ..StandIn::default() });
    let font = |doc: &Document| doc.get(ObjRef::new(5, 0)).as_dict().unwrap().clone();
    let stream = |data: &str| format!("<< /Length {} >>\nstream\n{data}\nendstream", data.len());

    // It names both: the same object says so afterwards.
    let mut whole = doc(&stream("1 begincodespacerange <00> <FF> endcodespacerange 1 beginbfrange <61> <62> <0058> endbfrange"));
    assert_eq!(embed_fonts(&mut whole, face).unwrap(), 1);
    assert_eq!(font(&whole).reference(b"ToUnicode"), Some(ObjRef::new(6, 0)));
    assert_eq!(Metrics::from_dict(&whole, &font(&whole)).decode(b"ab"), "XY");

    // It names one: every byte of it is there, and the other sign with it.
    let own = ["1 begincodespacerange <00> <FF> endcodespacerange", " 1 beginbfchar <61> <00580059> endbfchar % kept"];
    let mut part = doc(&stream(&own.concat()));
    assert_eq!(embed_fonts(&mut part, face).unwrap(), 1);
    let map = part.resolve(font(&part).get(b"ToUnicode").unwrap());
    let kition_pdf_cos::Object::Stream(map) = &*map else { panic!("no map") };
    let map = String::from_utf8(map.decoded().unwrap()).unwrap();
    assert!(map.starts_with(own[0]) && map.ends_with(own[1]), "{map}");
    assert_eq!(Metrics::from_dict(&part, &font(&part)).decode(b"ab"), "XYβ");

    // It cannot be read: its object, or its data.
    for map in ["<< /Length 2 /Key <48ZZ> >>\nstream\nhi\nendstream", "<< /Length 2 /Filter /FlateDecode >>\nstream\nhi\nendstream", "/Identity-H"] {
        let mut unread = doc(map);
        let before = font(&unread);
        assert_eq!(embed_fonts(&mut unread, face).unwrap(), 0, "{map}");
        assert_eq!(font(&unread), before, "{map}");
        assert!(verify(&unread, Level::A2b).iter().any(|issue| issue.message == "The font Symbol isn't embedded"), "{map}");
    }
}

#[test]
fn embedded_files_differ_between_parts() {
    let doc = build(
        &[
            "<< /Type /Catalog /Pages 2 0 R /Names << /EmbeddedFiles << /Names [(a.txt) 4 0 R] >> >> >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
            "<< /Type /Page /Parent 2 0 R >>",
            "<< /Type /Filespec /F (a.txt) /EF << /F 5 0 R >> >>",
            "<< /Type /EmbeddedFile /Length 2 >>\nstream\nhi\nendstream",
        ],
        "",
    );
    assert!(verify(&doc, Level::A2b).iter().any(|i| i.clause == "6.8" && !i.fixable));
    let mut d3 = doc.clone();
    assert!(verify(&d3, Level::A3b).iter().any(|i| i.message.contains("AFRelationship")));
    let r = convert(&mut d3, Level::A3b).unwrap();
    assert!(r.remaining.is_empty(), "{:#?}", r.remaining);
}

/// A page that paints a DeviceCMYK image (as `file.new` makes from a CMYK JPEG), with
/// `intent` as the catalog's extra entries and `extra` as more objects (from object 6 on).
fn cmyk_page(intent: &str, content: &str, extra: &[&str]) -> Document {
    let catalog = format!("<< /Type /Catalog /Pages 2 0 R {intent} >>");
    let stream = format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len());
    let mut objs = vec![
        catalog.as_str(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /XObject << /Im0 5 0 R >> >> >>",
        stream.as_str(),
        "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceCMYK /BitsPerComponent 8 /Length 4 >>\nstream\n\u{0}\u{0}\u{0}\u{0}\nendstream",
    ];
    objs.extend_from_slice(extra);
    build(&objs, "")
}

fn messages(issues: &[Issue]) -> Vec<&str> {
    issues.iter().map(|i| i.message.as_str()).collect()
}

/// Converting a CMYK-only document doesn't add an sRGB output intent (it would
/// describe a colour space the document doesn't use); the CMYK output intent it needs is
/// reported as not fixable instead.
#[test]
fn convert_does_not_give_cmyk_documents_an_srgb_output_intent() {
    let mut doc = cmyk_page("", "q 200 0 0 200 0 0 cm /Im0 Do Q", &[]);
    let r = convert(&mut doc, Level::A2b).unwrap();
    assert!(!r.fixed.iter().any(|f| f.contains("output intent")), "{:?}", r.fixed);
    assert!(declared(&doc).output_intents.is_empty());
    let left = messages(&r.remaining);
    assert!(left.contains(&"Device colour is used, but there is no PDF/A output intent"), "{left:#?}");
    assert!(left.contains(&"DeviceCMYK is used: it needs a CMYK output intent (not added automatically)"), "{left:#?}");
    assert!(r.remaining.iter().all(|i| !i.fixable));
}

/// Verify checks the output intent's colour space against the device colour the
/// pages use, not only that an output intent exists.
#[test]
fn verify_reports_an_output_intent_that_does_not_match_device_colour() {
    let intent = "/OutputIntents [<< /Type /OutputIntent /S /GTS_PDFA1 /OutputConditionIdentifier (X) /DestOutputProfile 6 0 R >>]";
    let profile = |n: u8| format!("<< /N {n} /Length 0 >>\nstream\n\nendstream");
    let (rgb, cmyk) = (profile(3), profile(4));
    let cmyk_msg = "DeviceCMYK is used, but the PDF/A output intent isn't a CMYK profile";
    let rgb_msg = "DeviceRGB is used, but the PDF/A output intent isn't an RGB profile";

    // CMYK content under an sRGB output intent (what convert used to write).
    let issues = verify(&cmyk_page(intent, "/Im0 Do", &[&rgb]), Level::A2b);
    assert!(messages(&issues).contains(&cmyk_msg), "{issues:#?}");
    assert!(issues.iter().find(|i| i.message == cmyk_msg).is_some_and(|i| i.clause == "6.2.4.3" && !i.fixable));

    // CMYK content under a CMYK output intent is fine; RGB and gray content beside it is not
    // and is, respectively.
    assert!(!messages(&verify(&cmyk_page(intent, "/Im0 Do 0 g", &[&cmyk]), Level::A2b)).iter().any(|m| m.contains("output intent")));
    let issues = verify(&cmyk_page(intent, "/Im0 Do 1 0 0 rg", &[&cmyk]), Level::A2b);
    assert!(messages(&issues).contains(&rgb_msg) && !messages(&issues).contains(&cmyk_msg), "{issues:#?}");

    // DefaultCMYK in the page's resources draws DeviceCMYK in that space, which PDF/A accepts
    // under any output intent.
    let catalog = format!("<< /Type /Catalog /Pages 2 0 R {intent} >>");
    let doc = build(
        &[
            catalog.as_str(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 200 200] >>",
            "<< /Type /Page /Parent 2 0 R /Contents 4 0 R /Resources << /ColorSpace << /DefaultCMYK [/ICCBased 7 0 R] >> /XObject << /Im0 5 0 R >> >> >>",
            "<< /Length 7 >>\nstream\n/Im0 Do\nendstream",
            "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceCMYK /BitsPerComponent 8 /Length 4 >>\nstream\n\u{0}\u{0}\u{0}\u{0}\nendstream",
            rgb.as_str(),
            cmyk.as_str(),
        ],
        "",
    );
    assert!(!messages(&verify(&doc, Level::A2b)).contains(&cmyk_msg), "DefaultCMYK covers DeviceCMYK");

    // Without /N, the ICC header's colour space decides.
    let mut header = vec![b' '; 128];
    header[16..20].copy_from_slice(b"CMYK");
    let header = String::from_utf8(header).unwrap();
    let headed = format!("<< /Length 128 >>\nstream\n{header}\nendstream");
    assert!(!messages(&verify(&cmyk_page(intent, "/Im0 Do", &[&headed]), Level::A2b)).contains(&cmyk_msg));
}
