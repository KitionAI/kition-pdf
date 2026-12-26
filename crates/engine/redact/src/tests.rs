use std::sync::Arc;

use kition_pdf_annot::{Meta, NewAnnotation, Shape, Style, add_annotation, rect_quad};
use kition_pdf_cos::{Document, SaveOptions, write_full, write_incremental};

use super::*;

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut v = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    v.extend_from_slice(data);
    v.extend_from_slice(b"\nendstream");
    v
}

fn pdf(objs: Vec<Vec<u8>>) -> Document {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
        out.extend_from_slice(o);
        out.extend_from_slice(b"\nendobj\n");
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

/// A font where every glyph is 500 units wide (so a 10 pt glyph advances 5 pt).
const FONT: &str = "<< /Type /Font /Subtype /TrueType /BaseFont /Arial /FirstChar 32 /LastChar 126 /Widths 95 0 R /FontDescriptor << /Ascent 800 /Descent -200 >> >>";

fn widths() -> Vec<u8> {
    format!("[{}]", vec!["500"; 95].join(" ")).into_bytes()
}

/// One 300×300 page with `content`, font /F1, and extra resources/objects.
fn one_page(content: &[u8], extra_res: &str, extra: Vec<Vec<u8>>) -> Document {
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> {extra_res} >> >>")
            .into_bytes(),
        stream("", content),
        FONT.replace("95 0 R", "6 0 R").into_bytes(),
        widths(),
    ];
    objs.extend(extra);
    pdf(objs)
}

fn mark(doc: &mut Document, page: usize, rects: &[[f64; 4]], overlay: &str) {
    let shape = Shape::Redact { quads: rects.iter().map(|r| rect_quad(*r)).collect(), overlay: overlay.into(), look: Default::default() };
    let style = Style::default_for(&shape);
    add_annotation(doc, &NewAnnotation { page, shape, style, contents: String::new(), author: "Tester".into() }, &Meta::default()).unwrap();
}

/// The decoded content streams of a page, joined.
fn content(doc: &Document, page: usize) -> String {
    let p = &kition_pdf_model::pages(doc)[page];
    let (_, data) = page_streams(doc, &p.dict, page).unwrap();
    data.iter().map(|d| String::from_utf8_lossy(d).into_owned()).collect::<Vec<_>>().join("\n")
}

/// Glyphs (and inline images) of page `page` under `rects` (the verifier's count).
fn under(doc: &mut Document, page: usize, rects: &[[f64; 4]]) -> usize {
    let p = kition_pdf_model::pages(doc).swap_remove(page);
    let (_, data) = page_streams(doc, &p.dict, page).unwrap();
    let res = p.dict.get(b"Resources").and_then(|r| doc.resolve(r).as_dict().cloned()).unwrap_or_default();
    let mut rep = Report::default();
    let mut scope = Scope::new(rects, Mode::Verify, &mut rep);
    process(doc, &mut scope, &data, &res, kition_pdf_content::Matrix::IDENTITY).residue
}

fn reopen(doc: &Document) -> Document {
    Document::open(Arc::new(write_incremental(doc, &SaveOptions::default()).unwrap())).unwrap()
}

#[test]
fn glyphs_under_a_mark_go_and_the_rest_stays_put() {
    // "AB1234CD" from x = 10 at 10 pt: each glyph 5 pt wide; 1234 spans x 20–40.
    let mut doc = one_page(b"BT /F1 10 Tf 10 100 Td (AB1234CD) Tj ET", "", vec![]);
    assert_eq!(under(&mut doc, 0, &[[40.0, 95.0, 50.0, 110.0]]), 2, "C and D before");
    mark(&mut doc, 0, &[[20.0, 95.0, 40.0, 110.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.marks, r.glyphs), (1, 4));
    let c = content(&doc, 0);
    assert!(c.contains("[(AB) -2000 (CD)] TJ"), "{c}");
    assert!(!c.contains("1234"));
    assert_eq!(under(&mut doc, 0, &[[40.0, 95.0, 50.0, 110.0]]), 2, "C and D are where they were");
    assert_eq!(under(&mut doc, 0, &[[20.0, 95.0, 40.0, 110.0]]), 0);
    // The mark became a black box drawn into the page; the annotation is gone.
    assert!(marks(&doc).is_empty());
    assert!(c.contains("0 0 0 rg") && c.contains("20 95 20 15 re f"), "{c}");
    let doc = reopen(&doc);
    assert!(!content(&doc, 0).contains("1234"));
}

#[test]
fn added_text_parameters_do_not_keep_redacted_text() {
    // An Edit ▸ Add content item: its stream dictionary keeps the source text under /PCAdded.
    let mut doc = pdf(vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents [4 0 R] /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        stream("/PCMark /Added /PCAdded << /Kind /Text /Text (AB1234CD) >>", b"BT /F1 10 Tf 10 100 Td (AB1234CD) Tj ET"),
        FONT.replace("95 0 R", "6 0 R").into_bytes(),
        widths(),
    ]);
    mark(&mut doc, 0, &[[20.0, 95.0, 40.0, 110.0]], "");
    apply(&mut doc, None).unwrap();
    assert!(!content(&doc, 0).contains("1234"));
    let bytes = write_full(&doc, &SaveOptions::default()).unwrap();
    assert!(!bytes.windows(4).any(|w| w == b"1234"), "redacted text left in the saved file");
}

#[test]
fn operators_split_across_content_streams_are_redacted_whole() {
    // One content stream in three pieces, split between tokens: a marked-content dictionary
    // ends in the second piece, and the TJ array that ends it shows its glyphs with the
    // operator in the third.
    let mut doc = pdf(vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents [4 0 R 7 0 R 8 0 R] /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        stream("", b"/P << /MCID 0"),
        FONT.replace("95 0 R", "6 0 R").into_bytes(),
        widths(),
        stream("", b">> BDC BT /F1 10 Tf 10 100 Td [(AB1234CD)]"),
        stream("", b"TJ ET EMC BT /F1 10 Tf 10 200 Td (KEEP) Tj ET"),
    ]);
    assert_eq!(under(&mut doc, 0, &[[20.0, 95.0, 40.0, 110.0]]), 4, "the verifier sees the split TJ");
    mark(&mut doc, 0, &[[20.0, 95.0, 40.0, 110.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!(r.glyphs, 4, "{r:?}");
    let c = content(&doc, 0);
    assert!(!c.contains("1234"), "redacted glyphs left in the page: {c}");
    assert!(c.contains("KEEP"), "{c}");
    assert_eq!(under(&mut doc, 0, &[[40.0, 95.0, 50.0, 110.0]]), 2, "C and D are where they were");
    // Every operator still has its operands: none was cut off from them.
    for op in kition_pdf_content::parse(c.as_bytes()).ops {
        let want = match op.op.as_slice() {
            b"TJ" | b"Tj" => 1,
            b"BDC" | b"Tf" | b"Td" => 2,
            _ => continue,
        };
        assert_eq!(op.operands.len(), want, "{} lost its operands in {c}", String::from_utf8_lossy(&op.op));
    }
    let doc = reopen(&doc);
    assert!(!content(&doc, 0).contains("1234"));
}

#[test]
fn kerning_spacing_scaling_and_line_operators_are_honoured() {
    // TJ kerning, character and word spacing, 50% horizontal scaling, ' and ".
    let src = b"BT /F1 10 Tf 2 Tc 4 Tw 50 Tz 12 TL 0 200 Td [(AB) -1000 (C D)] TJ (EF) ' 1 0 (GH) \" ET";
    let mut doc = one_page(src, "", vec![]);
    // Line 1 (y 200): A at 0, B at 3.5 (advance (5+2)×0.5), kern +5 → C at 12, space at 15.5,
    // D at 21 (space advance (5+2+4)×0.5 = 5.5). Remove C only.
    mark(&mut doc, 0, &[[12.2, 195.0, 14.8, 210.0]], "");
    // Line 2 (y 188) "EF" and line 3 (y 176) "GH" (Tw 1, Tc 0): remove F and G.
    mark(&mut doc, 0, &[[3.8, 183.0, 6.0, 198.0 - 10.0], [0.2, 171.0, 2.3, 180.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!(r.glyphs, 3, "{r:?}");
    let c = content(&doc, 0);
    assert!(c.contains("[(AB) -1700 ( D)] TJ"), "{c}");
    assert!(c.contains("T*\n[(E) -700] TJ"), "{c}");
    assert!(c.contains("1 Tw\n0 Tc\nT*\n[-500 (H)] TJ"), "{c}");
    // Everything else stays readable where it was.
    assert_eq!(under(&mut doc, 0, &[[20.0, 195.0, 30.0, 210.0]]), 1, "D");
    assert_eq!(under(&mut doc, 0, &[[2.6, 171.0, 6.0, 180.0]]), 1, "H");
}

#[test]
fn rotated_text_and_composite_fonts() {
    // A Type0 Identity-H font (two-byte codes) with /W widths, and a 90° text matrix.
    let t0 = b"<< /Type /Font /Subtype /Type0 /BaseFont /X /Encoding /Identity-H /DescendantFonts [<< /Type /Font /Subtype /CIDFontType2 /BaseFont /X /DW 1000 /W [1 [500 500] 3 4 250] >>] >>".to_vec();
    let src = b"BT /F2 10 Tf 0 1 -1 0 100 50 Tm <0001000200030004> Tj ET";
    let mut doc = one_page(src, "", vec![]);
    let font_ref = doc.add(Object::Dict(Dict::new()));
    let parsed = {
        let mut lx = kition_pdf_cos::Lexer::new(&t0, 0);
        lx.object().unwrap()
    };
    doc.set(font_ref, parsed);
    let page = kition_pdf_model::pages(&doc)[0].obj;
    doc.update_dict(page, |d| {
        let mut res = d.get(b"Resources").and_then(Object::as_dict).cloned().unwrap();
        let mut fonts = res.get(b"Font").and_then(Object::as_dict).cloned().unwrap();
        fonts.set(b"F2".to_vec(), Object::Ref(font_ref));
        res.set(b"Font".to_vec(), Object::Dict(fonts));
        d.set(b"Resources".to_vec(), Object::Dict(res));
    })
    .unwrap();
    // Glyphs run upwards from y 50: CID1 50–55, CID2 55–60, CID3 60–62.5, CID4 62.5–65.
    mark(&mut doc, 0, &[[85.0, 55.5, 105.0, 61.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!(r.glyphs, 2, "CIDs 2 and 3");
    let c = content(&doc, 0);
    assert!(c.contains("[<0001> -750 <0004>] TJ") || c.contains("[(\\000\\001) -750 (\\000\\004)] TJ"), "{c}");
}

/// One page that shows `text` (hex) 10 pt high from x 40, y 100, in a font that names the CMap
/// `encoding`: a glyph is as wide as it is high, but CID 0 twice as wide.
fn page_in(encoding: &str, text: &str) -> Document {
    pdf(vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        stream("", format!("BT /F1 10 Tf 40 100 Td <{text}> Tj 0 -50 Td <{text}> Tj ET").as_bytes()),
        format!("<< /Type /Font /Subtype /Type0 /BaseFont /STSong-Light /Encoding /{encoding} /DescendantFonts [6 0 R] >>").into_bytes(),
        b"<< /Type /Font /Subtype /CIDFontType0 /BaseFont /STSong-Light /DW 1000 /W [0 [2000]] >>".to_vec(),
    ])
}

/// The strings the first page shows, in order.
fn shown(doc: &Document) -> Vec<Vec<u8>> {
    let p = kition_pdf_model::pages(doc).swap_remove(0);
    let (_, data) = page_streams(doc, &p.dict, 0).unwrap();
    let mut out = Vec::new();
    for op in kition_pdf_content::parse(&data.join(&b'\n')).ops.iter().filter(|op| op.is("Tj") || op.is("TJ")) {
        for item in op.operands.iter().flat_map(|o| o.as_array().map_or_else(|| vec![o.clone()], Clone::clone)) {
            out.extend(item.as_string().map(|s| s.bytes.to_vec()));
        }
    }
    out
}

#[test]
fn the_character_under_the_mark_goes_in_a_font_that_names_a_cmap() {
    // Two characters, x 40-50 and 50-60, the second under the mark. No code here is CID 0.
    for (encoding, text) in [("GBK-EUC-H", "D5C5B9FA"), ("UniGB-UCS2-H", "5F2056FD")] {
        let mut doc = page_in(encoding, text);
        mark(&mut doc, 0, &[[50.0, 95.0, 60.0, 112.0]], "");
        assert_eq!(apply(&mut doc, None).unwrap().glyphs, 1, "{encoding}");
        let whole: Vec<u8> = (0..8).step_by(2).map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap()).collect();
        assert_eq!(shown(&doc), [whole[..2].to_vec(), whole], "{encoding}: the first character stays, the second is gone");
    }
}

#[test]
fn a_mark_on_a_line_nobody_can_measure_is_refused() {
    // FEFE is no code of GBK: how far the characters after it move along is not known.
    let refused = |encoding: &str, rect: [f64; 4]| {
        let mut doc = page_in(encoding, "D5C5FEFEB9FA");
        mark(&mut doc, 0, &[rect], "");
        apply(&mut doc, None).map(|r| r.glyphs)
    };
    let unmeasured = Err(RedactError::Unmeasured { page: 1, font: "STSong-Light".into() });
    assert_eq!(refused("GBK-EUC-H", [70.0, 95.0, 80.0, 112.0]), unmeasured);
    assert_eq!(refused("GBK-EUC-H", [40.0, 95.0, 50.0, 112.0]), Ok(1), "the character before it stands where it stands");
    assert_eq!(refused("GBK-EUC-H", [40.0, 120.0, 80.0, 140.0]), Ok(0), "nothing under the mark is in that font");
    assert_eq!(refused("Unheard-H", [40.0, 95.0, 50.0, 112.0]), unmeasured, "a CMap nobody knows");
}

#[test]
fn images_are_removed_or_have_their_pixels_cleared() {
    // Image 1 is fully covered; image 2 (4×1 gray, all white) is half covered.
    let img = stream("/Type /XObject /Subtype /Image /Width 4 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", &[255, 255, 255, 255]);
    let src = b"q 10 0 0 10 10 10 cm /Im1 Do Q q 40 0 0 10 100 100 cm /Im2 Do Q";
    let mut doc = one_page(src, "/XObject << /Im1 7 0 R /Im2 7 0 R >>", vec![img]);
    mark(&mut doc, 0, &[[5.0, 5.0, 25.0, 25.0], [95.0, 95.0, 120.0, 115.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.images_removed, r.images_cleared), (1, 1), "{r:?}");
    let c = content(&doc, 0);
    assert!(!c.contains("/Im1 Do") && !c.contains("/Im2 Do"), "{c}");
    let p = kition_pdf_model::pages(&doc).swap_remove(0);
    let res = doc.resolve(p.dict.get(b"Resources").unwrap()).as_dict().cloned().unwrap();
    let xo = doc.resolve(res.get(b"XObject").unwrap()).as_dict().cloned().unwrap();
    let new = xo.iter().find(|(k, _)| k.starts_with(b"PCRedacted")).map(|(_, v)| v.clone()).expect("a cleared copy");
    let Object::Stream(s) = &*doc.resolve(&new) else { panic!() };
    assert_eq!(s.decoded().unwrap(), [0, 0, 255, 255], "pixels 1–2 (x 100–120) cleared");
    let Object::Stream(orig) = &*doc.get(ObjRef::new(7, 0)) else { panic!() };
    assert_eq!(orig.decoded().unwrap(), [255; 4], "the shared original is untouched");
}

#[test]
fn vectors_are_removed_or_clipped_and_inline_images_go() {
    let src = b"0 g 10 10 20 20 re f 0 0 300 300 re f q 10 0 0 10 50 50 cm BI /W 1 /H 1 /CS /G /BPC 8 ID \x80 EI Q 1 0 0 RG 150 150 m 160 160 l S";
    let mut doc = one_page(src, "", vec![]);
    mark(&mut doc, 0, &[[5.0, 5.0, 35.0, 35.0], [45.0, 45.0, 65.0, 65.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.paths_removed, r.paths_clipped, r.images_removed), (1, 1, 1), "{r:?}");
    let c = content(&doc, 0);
    assert!(!c.contains("10 10 20 20 re"), "{c}");
    assert!(c.contains("W*\nn\n0 0 300 300 re\nf\nQ"), "the page-size rect is clipped: {c}");
    assert!(!c.contains("BI"), "{c}");
    assert!(c.contains("150 150 m"), "the line elsewhere stays");
}

#[test]
fn shared_form_xobjects_are_copied_not_changed() {
    let form =
        stream("/Type /XObject /Subtype /Form /BBox [0 0 300 300] /Resources << /Font << /F1 5 0 R >> >>", b"BT /F1 10 Tf 10 100 Td (SECRET) Tj ET");
    let mut objs: Vec<Vec<u8>> = vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 8 0 R] /Count 2 /MediaBox [0 0 300 300] /Resources << /XObject << /Fm 7 0 R >> >> >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec(),
        stream("", b"/Fm Do"),
        FONT.replace("95 0 R", "6 0 R").into_bytes(),
        widths(),
        form,
    ];
    objs.push(b"<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_vec());
    let mut doc = pdf(objs);
    mark(&mut doc, 0, &[[0.0, 90.0, 300.0, 120.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.glyphs, r.forms_rewritten), (6, 1), "{r:?}");
    assert!(content(&doc, 0).contains("/PCRedacted1 Do"));
    assert_eq!(content(&doc, 1), "/Fm Do", "page 2 shares the stream and the form: untouched");
    assert_eq!(under(&mut doc, 1, &[[0.0, 90.0, 300.0, 120.0]]), 6);
    assert_eq!(under(&mut doc, 0, &[[0.0, 90.0, 300.0, 120.0]]), 0);
}

#[test]
fn comments_links_and_fields_under_a_mark_go() {
    let mut doc = one_page(b"", "", vec![]);
    // A comment under the mark, a link elsewhere, and a text field under the mark.
    let square = Shape::Rectangle { rect: [20.0, 20.0, 40.0, 40.0] };
    add_annotation(
        &mut doc,
        &NewAnnotation { page: 0, style: Style::default_for(&square), shape: square, contents: "x".into(), author: "a".into() },
        &Meta::default(),
    )
    .unwrap();
    let link = Shape::Rectangle { rect: [200.0, 200.0, 220.0, 220.0] };
    add_annotation(
        &mut doc,
        &NewAnnotation { page: 0, style: Style::default_for(&link), shape: link, contents: "keep".into(), author: "a".into() },
        &Meta::default(),
    )
    .unwrap();
    kition_pdf_forms::add_field(&mut doc, 0, [10.0, 50.0, 100.0, 70.0], &kition_pdf_forms::NewField::Text { multiline: false }, Some("ssn")).unwrap();
    mark(&mut doc, 0, &[[0.0, 0.0, 120.0, 80.0]], "REDACTED");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.annotations, r.fields), (1, 1), "{r:?}");
    assert!(kition_pdf_forms::fields(&doc).is_empty());
    let p = kition_pdf_model::pages(&doc).swap_remove(0);
    assert_eq!(annots_of(&doc, &p.dict).len(), 1, "only the far rectangle stays");
    let c = content(&doc, 0);
    assert!(c.contains("(REDACTED) Tj"), "overlay text: {c}");
}

#[test]
fn nothing_to_apply_and_clearing_marks() {
    let mut doc = one_page(b"BT /F1 10 Tf 10 100 Td (AB) Tj ET", "", vec![]);
    assert_eq!(apply(&mut doc, None), Err(RedactError::NothingToApply));
    mark(&mut doc, 0, &[[0.0, 0.0, 50.0, 50.0]], "");
    assert_eq!(marks(&doc).len(), 1);
    assert_eq!(clear_marks(&mut doc, None), Ok(1));
    assert!(marks(&doc).is_empty());
    assert!(content(&doc, 0).contains("(AB) Tj"));
}

#[test]
fn unreadable_content_fails_closed() {
    let mut doc = one_page(b"", "", vec![]);
    let page = kition_pdf_model::pages(&doc)[0].obj;
    let bad = doc.add(Object::Stream(Stream::from_raw(
        {
            let mut d = Dict::new();
            d.set(b"Filter".to_vec(), Object::name("DCTDecode"));
            d
        },
        b"garbage".to_vec(),
    )));
    doc.update_dict(page, |d| d.set(b"Contents".to_vec(), Object::Ref(bad))).unwrap();
    mark(&mut doc, 0, &[[0.0, 0.0, 50.0, 50.0]], "");
    assert_eq!(apply(&mut doc, None), Err(RedactError::Unreadable(1)));
}

/// A document with something in every hidden-information category.
fn hidden_fixture() -> Document {
    let content = b"BT /F1 10 Tf 10 100 Td (Visible) Tj 3 Tr (Hidden) Tj 0 Tr ET BT /F1 10 Tf 500 500 Td (Offpage) Tj ET /OC /L1 BDC BT /F1 10 Tf 10 50 Td (Layer) Tj ET EMC";
    let objs: Vec<Vec<u8>> = vec![
        // 1 catalog
        b"<< /Type /Catalog /Pages 2 0 R /Metadata 7 0 R /Names << /EmbeddedFiles << /Names [(a.txt) 8 0 R] >> /JavaScript << /Names [(init) 9 0 R] >> >> /OpenAction 9 0 R /Outlines 10 0 R /PageMode /UseOutlines /PieceInfo << /App << /Private 1 >> >> /OCProperties << /OCGs [13 0 R 14 0 R] /D << /OFF [13 0 R] /Order [13 0 R 14 0 R] >> >> /AcroForm << /Fields [17 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        // 3 page
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /Properties << /L1 13 0 R >> >> /Annots [15 0 R 16 0 R 17 0 R 18 0 R 19 0 R] /PieceInfo << /App << /Private 2 >> >> /AA << /O 9 0 R >> >>".to_vec(),
        stream("", content),
        FONT.replace("95 0 R", "6 0 R").into_bytes(),
        widths(),
        stream("/Type /Metadata /Subtype /XML", b"<x:xmpmeta/>"),
        b"<< /Type /Filespec /F (a.txt) /EF << /F 20 0 R >> >>".to_vec(),
        b"<< /S /JavaScript /JS (app.alert(1)) >>".to_vec(),
        b"<< /Type /Outlines /First 11 0 R /Last 12 0 R /Count 2 >>".to_vec(),
        b"<< /Title (One) /Parent 10 0 R /Next 12 0 R >>".to_vec(),
        b"<< /Title (Two) /Parent 10 0 R /Prev 11 0 R >>".to_vec(),
        b"<< /Type /OCG /Name (Secret layer) >>".to_vec(),
        b"<< /Type /OCG /Name (Shown layer) >>".to_vec(),
        // 15 comment + 16 its pop-up, 17 widget, 18 link, 19 attachment
        b"<< /Type /Annot /Subtype /Square /Rect [10 10 50 50] /C [1 0 0] /Popup 16 0 R >>".to_vec(),
        b"<< /Type /Annot /Subtype /Popup /Rect [60 10 160 60] /Parent 15 0 R >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V (Ada) /Rect [10 200 150 220] /A 9 0 R >>".to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [10 230 50 240] /A << /S /URI /URI (https://example.org) >> >>".to_vec(),
        b"<< /Type /Annot /Subtype /FileAttachment /Rect [200 10 210 20] /FS 8 0 R >>".to_vec(),
        stream("", b"attached"),
    ];
    let mut doc = pdf(objs);
    let info = doc.add(Object::Dict({
        let mut d = Dict::new();
        d.set(b"Title".to_vec(), kition_pdf_cos::PdfString::text("Secret plan"));
        d.set(b"Author".to_vec(), kition_pdf_cos::PdfString::text("Ada"));
        d
    }));
    doc.trailer_mut().set(b"Info".to_vec(), Object::Ref(info));
    doc
}

#[test]
fn hidden_information_is_counted_and_removed() {
    use crate::sanitize::{Hidden, remove_hidden, sanitize, scan};
    let mut doc = hidden_fixture();
    let counts: std::collections::HashMap<Hidden, usize> = scan(&doc).into_iter().collect();
    assert_eq!(counts[&Hidden::Metadata], 3, "two Info entries and the XMP stream");
    assert_eq!(counts[&Hidden::Attachments], 2, "the embedded file and the attachment annotation");
    assert_eq!(counts[&Hidden::Comments], 1);
    assert_eq!(counts[&Hidden::FormFields], 1);
    assert_eq!(counts[&Hidden::HiddenText], 6 + 7, "Hidden (render mode 3) and Offpage (off the page)");
    assert_eq!(counts[&Hidden::HiddenLayers], 2, "one off layer and its block");
    assert_eq!(counts[&Hidden::Bookmarks], 2);
    assert_eq!(counts[&Hidden::LinksActionsScripts], 5, "link, open action, page actions, widget action, document script");
    assert_eq!(counts[&Hidden::PrivateData], 2);

    // Only hidden text first.
    let done = remove_hidden(&mut doc, &[Hidden::HiddenText]).unwrap();
    assert_eq!(done, [(Hidden::HiddenText, 13)]);
    let c = content(&doc, 0);
    assert!(c.contains("(Visible)") && !c.contains("Hidden") && !c.contains("Offpage") && c.contains("(Layer)"), "{c}");
    assert!(doc.full_save_required());

    // Then everything.
    let done = sanitize(&mut doc).unwrap();
    assert!(done.iter().all(|(h, _)| *h != Hidden::HiddenText));
    let c = content(&doc, 0);
    assert!(!c.contains("Layer") && c.contains("(Visible)"), "{c}");
    let doc = reopen(&doc);
    let after: Vec<(Hidden, usize)> = scan(&doc).into_iter().filter(|(_, n)| *n > 0).collect();
    // A full save writes a fresh /Info with the modification date only.
    assert!(after.iter().all(|(h, _)| *h == Hidden::Metadata), "{after:?}");
    let cat = doc.get(doc.root().unwrap()).as_dict().cloned().unwrap();
    for k in [&b"Outlines"[..], b"OpenAction", b"PieceInfo", b"AcroForm", b"Metadata"] {
        assert!(!cat.contains(k), "{}", String::from_utf8_lossy(k));
    }
    assert!(kition_pdf_forms::fields(&doc).is_empty());
    let p = kition_pdf_model::pages(&doc).swap_remove(0);
    assert!(annots_of(&doc, &p.dict).is_empty());
    let shown = doc.object_numbers().into_iter().any(|n| match &*doc.get(ObjRef::new(n, doc.generation(n))) {
        Object::Stream(s) => s.decoded().is_ok_and(|d| d.windows(5).any(|w| w == b"(Ada)")),
        _ => false,
    });
    assert!(shown, "the field's value stays visible as page content");
}

#[test]
fn overlay_text_takes_its_font_size_colour_alignment_and_repeats() {
    let mut doc = one_page(b"BT /F1 12 Tf 20 250 Td (Secret salary figures) Tj ET", "", Vec::new());
    let look =
        kition_pdf_annot::OverlayLook { font: kition_pdf_annot::OverlayFont::Courier, size: 8.0, color: [0.0, 0.0, 1.0], align: 0, repeat: true };
    let shape = Shape::Redact { quads: vec![rect_quad([10.0, 200.0, 290.0, 270.0])], overlay: "REDACTED".into(), look };
    let style = Style::default_for(&shape);
    add_annotation(&mut doc, &NewAnnotation { page: 0, shape, style, contents: String::new(), author: "T".into() }, &Meta::default()).unwrap();
    let m = &marks(&doc)[0];
    assert_eq!(m.look, look, "the look round-trips through /DA, /Q and /Repeat");
    apply(&mut doc, None).unwrap();
    let doc = reopen(&doc);
    let c = content(&doc, 0);
    assert!(c.contains("0 0 1 rg /PCCour 8 Tf"), "{c}");
    // 70 pt high at 8 pt × 1.2 leading: several lines, each the word repeated.
    assert!(c.matches(" Tm (REDACTED REDACTED").count() >= 5, "{c}");
    assert!(c.contains("1 0 0 1 11 "), "left aligned at the area's edge: {c}");
    let p = &kition_pdf_model::pages(&doc)[0];
    let fonts = p
        .dict
        .get(b"Resources")
        .and_then(|r| doc.resolve(r).as_dict().cloned())
        .and_then(|r| r.get(b"Font").and_then(|f| doc.resolve(f).as_dict().cloned()))
        .unwrap();
    assert!(fonts.contains(b"PCCour") && !fonts.contains(b"PCTimes"));
}

#[test]
fn redaction_codes_join_in_set_order_and_reject_strangers() {
    use crate::codes::{CODE_SETS, CodeSet};
    let foia = CodeSet::from_id("foia").unwrap();
    assert_eq!(foia.overlay(&["(b)(6)", "(b)(1)(A)", "(b)(6)"]), Ok("(b)(1)(A), (b)(6)".into()));
    assert_eq!(foia.overlay(&[]), Ok(String::new()));
    assert_eq!(foia.overlay(&["(b)(6)", "(k)(1)"]), Err("(k)(1)"));
    let privacy = CodeSet::from_id("privacyAct").unwrap();
    assert_eq!(privacy.overlay(&["(k)(7)", "(d)(5)"]), Ok("(d)(5), (k)(7)".into()));
    assert_eq!(CodeSet::from_id("gdpr"), None);
    assert!(CODE_SETS.iter().all(|s| !s.codes.is_empty() && s.codes.iter().all(|c| !c.is_empty())));
}

#[test]
fn tags_lose_what_redaction_removed() {
    let content = b"/P <</MCID 0>> BDC BT /F1 10 Tf 10 200 Td (SECRET) Tj ET EMC /P <</MCID 1>> BDC BT /F1 10 Tf 10 100 Td (Public) Tj ET EMC";
    let mut doc = pdf(vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 7 0 R /MarkInfo << /Marked true >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /StructParents 0 /Resources << /Font << /F1 5 0 R >> >> >>".to_vec(),
        stream("", content),
        FONT.replace("95 0 R", "6 0 R").into_bytes(),
        widths(),
        b"<< /Type /StructTreeRoot /K 8 0 R >>".to_vec(),
        b"<< /S /Document /P 7 0 R /K [9 0 R 10 0 R] >>".to_vec(),
        b"<< /S /P /P 8 0 R /Pg 3 0 R /ActualText (SECRET) /Alt (the secret) /K 0 >>".to_vec(),
        b"<< /S /P /P 8 0 R /Pg 3 0 R /ActualText (Public) /K 1 >>".to_vec(),
    ]);
    mark(&mut doc, 0, &[[5.0, 195.0, 60.0, 212.0]], "");
    let report = apply(&mut doc, None).unwrap();
    assert_eq!(report.tags, 1);
    let secret = doc.get(kition_pdf_cos::ObjRef::new(9, 0)).as_dict().cloned().unwrap();
    assert!(secret.get(b"ActualText").is_none() && secret.get(b"Alt").is_none());
    assert!(secret.get(b"K").is_none(), "its marked content is empty now");
    let public = doc.get(kition_pdf_cos::ObjRef::new(10, 0)).as_dict().cloned().unwrap();
    assert_eq!(public.get(b"K").and_then(Object::as_int), Some(1));
    assert!(public.get(b"ActualText").is_some(), "untouched content keeps its tags");
}

/// Is `needle` anywhere in the document as a full save writes it: in an object's own data or in
/// what a stream holds?
fn in_file(doc: &Document, needle: &[u8]) -> bool {
    let saved = Document::open(Arc::new(write_full(doc, &SaveOptions::default()).unwrap())).unwrap();
    let has = |data: &[u8]| data.windows(needle.len()).any(|w| w == needle);
    saved.object_numbers().into_iter().any(|n| {
        let object = saved.get(ObjRef::new(n, saved.generation(n)));
        let mut own = Vec::new();
        let inside = match &*object {
            Object::Stream(s) => {
                kition_pdf_cos::serialize(&Object::Dict(s.dict.clone()), &mut own);
                has(&s.raw) || s.decoded().is_ok_and(|d| has(&d))
            }
            o => {
                kition_pdf_cos::serialize(o, &mut own);
                false
            }
        };
        inside || has(&own)
    })
}

fn gray(width: usize, extra: &str, samples: &[u8]) -> Vec<u8> {
    stream(
        &format!(
            "/Type /XObject /Subtype /Image /Width {width} /Height {} /ColorSpace /DeviceGray /BitsPerComponent 8 {extra}",
            samples.len() / width
        ),
        samples,
    )
}

/// The picture the page draws now: the one its rewritten content names.
fn cleared_picture(doc: &Document) -> Stream {
    let p = kition_pdf_model::pages(doc).swap_remove(0);
    let res = doc.resolve(p.dict.get(b"Resources").unwrap()).as_dict().cloned().unwrap();
    let xo = doc.resolve(res.get(b"XObject").unwrap()).as_dict().cloned().unwrap();
    let new = xo.iter().find(|(k, _)| k.starts_with(b"PCRedacted")).map(|(_, v)| v.clone()).expect("a cleared copy");
    let Object::Stream(s) = &*doc.resolve(&new) else { panic!() };
    s.clone()
}

#[test]
fn redacted_pictures_leave_the_file() {
    // Im1 is covered whole, Im2 in part; a form with a picture of its own is covered in part.
    let form = stream("/Type /XObject /Subtype /Form /BBox [0 0 40 10] /Resources << /XObject << /In 10 0 R >> >>", b"q 40 0 0 10 0 0 cm /In Do Q");
    let mut doc = one_page(
        b"q 10 0 0 10 10 10 cm /Im1 Do Q q 40 0 0 10 100 100 cm /Im2 Do Q q 1 0 0 1 200 200 cm /Fm Do Q",
        "/XObject << /Im1 7 0 R /Im2 8 0 R /Fm 9 0 R >>",
        vec![gray(4, "", b"abcd"), gray(8, "", b"efghEFGH"), form, gray(8, "", b"ijklIJKL")],
    );
    for shown in [b"abcd", b"efgh", b"ijkl", b"EFGH"] {
        assert!(in_file(&doc, shown));
    }
    mark(&mut doc, 0, &[[5.0, 5.0, 25.0, 25.0], [95.0, 95.0, 120.0, 115.0], [195.0, 195.0, 220.0, 215.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.images_removed, r.images_cleared, r.forms_rewritten), (1, 2, 1), "{r:?}");
    for gone in [b"abcd", b"efgh", b"ijkl"] {
        assert!(!in_file(&doc, gone), "{} is still in the file", String::from_utf8_lossy(gone));
    }
    assert!(in_file(&doc, b"\0\0\0\0EFGH") && in_file(&doc, b"\0\0\0\0IJKL"), "what is beside the marks stays");
}

#[test]
fn a_picture_another_page_draws_stays_there_only() {
    // Two pages with one resource dictionary: page 1 draws Im1 and Im2, page 2 only Im2.
    let page =
        |contents: usize| format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents {contents} 0 R /Resources 6 0 R >>").into_bytes();
    let both = b"q 10 0 0 10 10 10 cm /Im1 Do Q q 10 0 0 10 50 10 cm /Im2 Do Q";
    let mut doc = pdf(vec![
        b"<< /Type /Catalog /Pages 2 0 R >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /Resources 6 0 R >>".to_vec(),
        page(5),
        page(9),
        stream("", both),
        b"<< /XObject 10 0 R >>".to_vec(),
        gray(4, "", b"abcd"),
        gray(4, "", b"efgh"),
        stream("", b"q 10 0 0 10 50 10 cm /Im2 Do Q"),
        b"<< /Im1 7 0 R /Im2 8 0 R >>".to_vec(),
    ]);
    mark(&mut doc, 0, &[[0.0, 0.0, 100.0, 50.0]], "");
    assert_eq!(apply(&mut doc, None).unwrap().images_removed, 2);
    assert!(!in_file(&doc, b"abcd"), "only page 1 drew it, though page 2's resources name it");
    assert!(in_file(&doc, b"efgh"), "page 2 still shows it");
    let doc = reopen_full(&doc);
    assert_eq!(content(&doc, 1), "q 10 0 0 10 50 10 cm /Im2 Do Q");
    let p = kition_pdf_model::pages(&doc).swap_remove(1);
    let res = doc.resolve(p.dict.get(b"Resources").unwrap()).as_dict().cloned().unwrap();
    let xo = doc.resolve(res.get(b"XObject").unwrap()).as_dict().cloned().unwrap();
    assert!(xo.contains(b"Im2") && !xo.contains(b"Im1"));
}

fn reopen_full(doc: &Document) -> Document {
    Document::open(Arc::new(write_full(doc, &SaveOptions::default()).unwrap())).unwrap()
}

#[test]
fn a_mark_on_a_scan_clears_only_what_it_covers() {
    // A photograph (JPEG): 64 × 16, dark left half, light right half. The mark covers the left
    // quarter: the picture stays, without it.
    let samples: Vec<u8> = (0..16 * 64).map(|i| if i % 64 < 32 { 60 } else { 200 }).collect();
    let mut jpeg = Vec::new();
    image_crate_jpeg(&mut jpeg, &samples, 64, 16);
    let scan = stream("/Type /XObject /Subtype /Image /Width 64 /Height 16 /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /DCTDecode", &jpeg);
    let mut doc = one_page(b"q 256 0 0 64 0 0 cm /Im1 Do Q", "/XObject << /Im1 7 0 R >>", vec![scan]);
    mark(&mut doc, 0, &[[-1.0, -1.0, 64.0, 65.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.images_removed, r.images_cleared), (0, 1), "{r:?}");
    assert!(!in_file(&doc, &jpeg[jpeg.len() / 2..]), "the original scan left the file");
    let new = cleared_picture(&doc);
    assert_eq!(new.dict.name(b"Filter"), Some(&b"DCTDecode"[..]), "a scan stays the size of a scan");
    let decoded = image_crate_decode(&new.raw);
    let at = |x: usize| decoded[8 * 64 + x];
    assert!(at(4) < 12, "cleared: {}", at(4));
    assert!((50..70).contains(&at(28)) && (190..210).contains(&at(50)), "kept: {} {}", at(28), at(50));

    // A fax page: 8 × 2 black pixels. Its cleared half is black by value and drawn over; the
    // other half is still the fax's.
    let bits = "00100110101000101".to_owned() + "11" + "000000000001000000000001";
    let fax: Vec<u8> = bits.as_bytes().chunks(8).map(|c| (0..8).fold(0, |b, i| b << 1 | u8::from(c.get(i) == Some(&b'1')))).collect();
    let page = |extra: &str| {
        stream(
            &format!("/Type /XObject /Subtype /Image /Width 8 /Height 2 {extra} /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 8 /Rows 2 >>"),
            &fax,
        )
    };
    let mut doc = one_page(b"q 80 0 0 20 0 0 cm /Im1 Do Q", "/XObject << /Im1 7 0 R >>", vec![page("/ImageMask true")]);
    mark(&mut doc, 0, &[[-1.0, -1.0, 40.0, 21.0]], "");
    assert_eq!(apply(&mut doc, None).unwrap().images_cleared, 1);
    assert_eq!(cleared_picture(&doc).decoded().unwrap(), [0xF0, 0xF0], "a stencil paints its zeros: only the right half does");
    assert!(!in_file(&doc, &fax));
}

#[test]
fn a_narrow_picture_of_countless_rows_is_removed_whole() {
    // One bit a row is under the limit, the byte each row takes is not: two gigabytes, asked for
    // by the picture's height, which its few encoded rows say nothing of.
    let fax = stream(
        "/Type /XObject /Subtype /Image /Width 1 /Height 2147483647 /ColorSpace /DeviceGray /BitsPerComponent 1 /Filter /CCITTFaxDecode /DecodeParms << /K -1 /Columns 1 /Rows 2 >>",
        b"\xF0\x01\x00\x10",
    );
    let mut doc = one_page(b"q 80 0 0 20 0 0 cm /Im1 Do Q", "/XObject << /Im1 7 0 R >>", vec![fax]);
    mark(&mut doc, 0, &[[-1.0, -1.0, 81.0, 10.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.images_removed, r.images_cleared), (1, 0), "{r:?}");
}

fn image_crate_jpeg(out: &mut Vec<u8>, samples: &[u8], w: u32, h: u32) {
    let mut e = ::image::codecs::jpeg::JpegEncoder::new_with_quality(out, 95);
    e.encode(samples, w, h, ::image::ExtendedColorType::L8).unwrap();
}

fn image_crate_decode(data: &[u8]) -> Vec<u8> {
    ::image::load_from_memory_with_format(data, ::image::ImageFormat::Jpeg).unwrap().into_luma8().into_raw()
}

#[test]
fn the_mask_of_a_picture_is_cleared_with_it() {
    // A signature as many programs place it: one black pixel, its shape in the soft mask.
    let mut doc = one_page(b"q 40 0 0 10 0 0 cm /Im1 Do Q", "/XObject << /Im1 7 0 R >>", vec![gray(1, "/SMask 8 0 R", b"\0"), gray(4, "", b"abcd")]);
    mark(&mut doc, 0, &[[-1.0, -1.0, 12.0, 11.0]], "");
    assert_eq!(apply(&mut doc, None).unwrap().images_cleared, 1);
    assert!(!in_file(&doc, b"abcd") && in_file(&doc, b"\0bcd"));
    // A stencil mask: a sample of 1 is masked out.
    let stencil = stream("/Type /XObject /Subtype /Image /Width 8 /Height 1 /ImageMask true /BitsPerComponent 1", &[0b0000_0000]);
    let mut doc = one_page(b"q 80 0 0 10 0 0 cm /Im1 Do Q", "/XObject << /Im1 7 0 R >>", vec![gray(1, "/Mask 8 0 R", b"\0"), stencil]);
    mark(&mut doc, 0, &[[-1.0, -1.0, 40.0, 11.0]], "");
    apply(&mut doc, None).unwrap();
    let Object::Stream(m) = &*doc.resolve(cleared_picture(&doc).dict.get(b"Mask").unwrap()) else { panic!() };
    assert_eq!(m.decoded().unwrap(), [0b1111_0000]);
}

#[test]
fn text_that_stands_in_for_redacted_text_goes_with_it() {
    let spans: &[u8] = b"/Span <</ActualText (SECRET one) /Lang (en)>> BDC BT /F1 10 Tf 10 200 Td (Sec) Tj ET EMC \
        /Span /Own BDC BT /F1 10 Tf 10 180 Td (Sec) Tj ET EMC \
        /Span /Ref BDC /Span <</E (SECRET four)>> BDC BT /F1 10 Tf 10 160 Td (Sec) Tj ET EMC EMC \
        /Span <</ActualText (Public)>> BDC BT /F1 10 Tf 10 100 Td (Pub) Tj ET EMC";
    let mut doc = one_page(
        spans,
        "/Properties << /Own << /ActualText (SECRET two) >> /Ref 7 0 R /Other 8 0 R >>",
        vec![b"<< /ActualText (SECRET three) /MCID 4 >>".to_vec(), b"<< /ActualText (Unused) >>".to_vec()],
    );
    mark(&mut doc, 0, &[[5.0, 155.0, 60.0, 212.0]], "");
    assert_eq!(apply(&mut doc, None).unwrap().glyphs, 9);
    assert!(!in_file(&doc, b"SECRET"), "{}", content(&doc, 0));
    let c = content(&doc, 0);
    assert!(c.contains("/Lang (en)") && c.contains("/MCID 4"), "the rest of the lists stays: {c}");
    assert!(c.contains("/ActualText (Public)") && in_file(&doc, b"Unused"), "{c}");
}

#[test]
fn tags_of_removed_things_let_go_of_them() {
    // A tagged link, and a form whose own marked content is tagged through /Stm. The element
    // above them spells out the whole paragraph.
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 300 300] /Resources << /Font << /F1 5 0 R >> >>",
        b"/P <</MCID 0>> BDC BT /F1 10 Tf 10 200 Td (SECRET) Tj ET EMC BT /F1 10 Tf 10 50 Td (Public) Tj ET",
    );
    let mut doc = pdf(vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R /MarkInfo << /Marked true >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Annots [12 0 R] /Thumb 13 0 R /PieceInfo << /App << /Private (SECRET) >> >> /Resources << /XObject << /Fm 7 0 R >> >> >>".to_vec(),
        stream("", b"/Fm Do"),
        FONT.replace("95 0 R", "6 0 R").into_bytes(),
        widths(),
        form,
        b"<< /Type /StructTreeRoot /K 9 0 R >>".to_vec(),
        b"<< /S /Sect /P 8 0 R /T (Section) /ActualText (SECRET address) /K [10 0 R 11 0 R] >>".to_vec(),
        b"<< /S /P /P 9 0 R /Pg 3 0 R /Alt (SECRET) /K << /Type /MCR /Pg 3 0 R /Stm 7 0 R /MCID 0 >> >>".to_vec(),
        b"<< /S /Link /P 9 0 R /Pg 3 0 R /T (SECRET link) /K [<< /Type /OBJR /Obj 12 0 R /Pg 3 0 R >>] >>".to_vec(),
        b"<< /Type /Annot /Subtype /Link /Rect [10 200 60 210] /A << /S /URI /URI (mailto:SECRET@example.org) >> >>".to_vec(),
        gray(4, "", b"abcd"),
    ]);
    mark(&mut doc, 0, &[[5.0, 195.0, 70.0, 212.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.glyphs, r.annotations, r.tags), (6, 1, 2), "{r:?}");
    assert!(!in_file(&doc, b"SECRET"));
    assert!(!in_file(&doc, b"abcd"), "the page's small picture");
    assert!(in_file(&doc, b"Public") && in_file(&doc, b"(Section)"));
    let element = |n: u32| doc.get(ObjRef::new(n, 0)).as_dict().cloned().unwrap();
    let mcr = element(10).get(b"K").and_then(Object::as_dict).cloned().expect("the paragraph keeps its content");
    assert!(matches!(&*doc.resolve(mcr.get(b"Stm").unwrap()), Object::Stream(_)), "in the rewritten form");
    assert_eq!(element(11).get(b"K").and_then(Object::as_array).map(Vec::len), Some(0), "the link's reference is gone");
}

#[test]
fn replies_to_a_removed_comment_go_too() {
    // The note was moved under the mark; its reply and their pop-ups stayed where they were.
    let note =
        |rect: &str, text: &str, more: &str| format!("<< /Type /Annot /Subtype /Text /Rect [{rect}] /Contents ({text}) {more} >>").into_bytes();
    let mut doc = one_page(
        b"",
        "",
        vec![
            note("20 20 40 40", "SECRET note", "/Popup 8 0 R"),
            b"<< /Type /Annot /Subtype /Popup /Rect [200 20 280 60] /Parent 7 0 R >>".to_vec(),
            note("200 200 220 220", "about SECRET", "/IRT 7 0 R /Popup 10 0 R"),
            b"<< /Type /Annot /Subtype /Popup /Rect [200 100 280 140] /Parent 9 0 R >>".to_vec(),
            note("200 240 220 260", "another", ""),
        ],
    );
    let page = kition_pdf_model::pages(&doc)[0].obj;
    let list: Vec<Object> = (7..=11).map(|n| Object::Ref(ObjRef::new(n, 0))).collect();
    doc.update_dict(page, |d| d.set(b"Annots".to_vec(), Object::Array(list))).unwrap();
    mark(&mut doc, 0, &[[0.0, 0.0, 60.0, 60.0]], "");
    assert_eq!(apply(&mut doc, None).unwrap().annotations, 2);
    let p = kition_pdf_model::pages(&doc).swap_remove(0);
    assert_eq!(annots_of(&doc, &p.dict).len(), 1);
    assert!(!in_file(&doc, b"SECRET") && in_file(&doc, b"another"));
}

#[test]
fn outlines_under_a_mark_leave_no_coordinates() {
    // A word as one outline that goes on beside the mark, a stroke through it, a straight rule,
    // and the same outline as a clip.
    let word = "10 100 m 90 100 l 90 110 l 33.25 107.5 l 21.75 103.25 l 10 110 l h";
    let src = format!("{word} f 5 105 m 27.125 106.375 l 95 105 l S 0 104 m 200 104 l S q {word} W n 0 0 300 300 re f Q 0 0 300 300 re S");
    let mut doc = one_page(src.as_bytes(), "", vec![]);
    let area = [[20.0, 95.0, 40.0, 112.0]];
    assert!(under(&mut doc, 0, &area) >= 5, "the verifier sees outlines inside a region");
    mark(&mut doc, 0, &area, "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.paths_removed, r.paths_clipped), (0, 5), "{r:?}");
    let c = content(&doc, 0);
    for gone in ["33.25", "21.75", "27.125"] {
        assert!(!c.contains(gone), "{gone} is still in {c}");
    }
    assert!(c.contains("0 104 m\n20 104 l\n40 104 m\n200 104 l\nS"), "the rule is interrupted: {c}");
    assert!(c.contains("90 110 l") && c.contains("0 0 300 300 re"), "{c}");
    assert_eq!(under(&mut doc, 0, &area), 0);
    // A clip that is covered whole lets nothing through, and says nothing of its shape.
    let mut doc = one_page(b"q 21.75 100 m 33.25 107.5 l 25 103 l W* n 0 0 300 300 re f Q", "", vec![]);
    mark(&mut doc, 0, &area, "");
    apply(&mut doc, None).unwrap();
    assert!(content(&doc, 0).contains("0 0 0 0 re\nW*\nn"), "{}", content(&doc, 0));
}

#[test]
fn a_mark_over_the_corner_of_a_shape_cuts_the_corner_out() {
    // The clip around the shape turns outside every mark, also the ones it does not touch.
    let mut doc = one_page(b"50 50 50 50 re f", "", vec![]);
    let area = [[30.0, 30.0, 70.0, 70.0], [104.0, 104.0, 120.0, 120.0]];
    mark(&mut doc, 0, &area, "");
    let r = apply(&mut doc, None).unwrap();
    assert_eq!((r.paths_removed, r.paths_clipped), (0, 1), "{r:?}");
    assert_eq!(under(&mut doc, 0, &area), 0, "{}", content(&doc, 0));
}

#[test]
fn a_page_keeps_its_id_and_loses_what_programs_kept_of_it() {
    let data = b"<< /App << /Private (SECRET) >> /KitionPDF << /LastModified (D:20260101000000Z) /Private << /Id (page-7) /Other (SECRET) >> >> >>";
    let mut doc = one_page(b"BT /F1 10 Tf 10 100 Td (AB) Tj ET", "", vec![data.to_vec()]);
    let page = kition_pdf_model::pages(&doc)[0].obj;
    doc.update_dict(page, |d| d.set(b"PieceInfo".to_vec(), Object::Ref(ObjRef::new(7, 0)))).unwrap();
    mark(&mut doc, 0, &[[5.0, 95.0, 12.0, 112.0]], "");
    apply(&mut doc, None).unwrap();
    assert!(in_file(&doc, b"page-7") && !in_file(&doc, b"SECRET") && !in_file(&doc, b"/App"));
}

#[test]
fn an_xfa_form_loses_its_second_copy() {
    let bytes = kition_pdf_xfa::fixtures::static_shell("<form1><page1><name>SECRET</name><agree>1</agree></page1></form1>");
    let mut doc = Document::open(Arc::new(bytes)).unwrap();
    assert!(in_file(&doc, b"SECRET"));
    mark(&mut doc, 0, &[[70.0, 690.0, 310.0, 730.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert!(r.xfa && r.fields == 1, "{r:?}");
    assert!(!in_file(&doc, b"SECRET"));
    let left: Vec<String> = kition_pdf_forms::fields(&doc).into_iter().map(|f| f.name).collect();
    assert_eq!(left, ["form1[0].page1[0].agree[0]"], "the other field is still a field");
}

/// The XML of an XFA form, as the document holds it.
fn xml(doc: &Document) -> Option<String> {
    kition_pdf_xfa::read_packets(doc).unwrap().map(|p| p.xdp)
}

#[test]
fn an_xfa_form_no_mark_lies_on_stays_as_it_is() {
    let form = "<form1><page1><name>Ada</name><agree>1</agree></page1><history>unseen</history></form1>";
    let bytes = Arc::new(kition_pdf_xfa::fixtures::static_shell(form));
    let mut doc = Document::open(bytes.clone()).unwrap();
    let before = xml(&doc).expect("an XFA form");
    mark(&mut doc, 0, &[[400.0, 100.0, 500.0, 200.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert!(!r.xfa && r.fields == 0, "{r:?}");
    assert_eq!(xml(&reopen_full(&doc)), Some(before.clone()), "the form's data, bound to a field or not");

    // The same file, saying that its pages only stand for a form nobody laid out.
    let mut doc = Document::open(bytes).unwrap();
    let root = doc.root().unwrap();
    doc.update_dict(root, |c| c.set(b"NeedsRendering".to_vec(), Object::Bool(true))).unwrap();
    let mut elsewhere = doc.clone();
    mark(&mut elsewhere, 0, &[[400.0, 100.0, 500.0, 200.0]], "");
    assert!(apply(&mut elsewhere, None).is_ok_and(|r| !r.xfa));
    assert_eq!(xml(&elsewhere), Some(before));
    mark(&mut doc, 0, &[[70.0, 690.0, 310.0, 730.0]], "");
    assert_eq!(apply(&mut doc, None), Err(RedactError::UnreadXfa));
}

#[test]
fn a_page_laid_out_from_an_xfa_form_is_the_form() {
    // The title of the form, which no field covers: a program that reads XFA draws it from the XML.
    let mut doc = Document::open(Arc::new(kition_pdf_xfa::fixtures::shell(&kition_pdf_xfa::fixtures::template(1)))).unwrap();
    kition_pdf_xfa::render_into(&mut doc).unwrap();
    let mut beside = doc.clone();
    mark(&mut doc, 0, &[[200.0, 742.0, 412.0, 758.0]], "");
    let r = apply(&mut doc, None).unwrap();
    assert!(r.xfa && r.glyphs > 0 && r.fields == 0, "{r:?}");
    assert!(!in_file(&doc, b"Sample Form"));
    // Nothing of the form stands in the margin.
    mark(&mut beside, 0, &[[2.0, 2.0, 20.0, 20.0]], "");
    let r = apply(&mut beside, None).unwrap();
    assert!(!r.xfa && in_file(&beside, b"Sample Form"), "{r:?}");
}

#[test]
fn a_field_under_a_mark_goes_and_not_its_namesake() {
    // Two pages with a field of one name each, as a page copied with its form has.
    let field = |value: &str, page: usize| {
        format!("<< /Type /Annot /Subtype /Widget /FT /Tx /T (name) /V ({value}) /Rect [10 10 90 30] /P {page} 0 R /DA (/Helv 10 Tf 0 g) >>")
            .into_bytes()
    };
    let page = |annot: usize| format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Annots [{annot} 0 R] >>").into_bytes();
    let mut doc = pdf(vec![
        b"<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec(),
        page(5),
        page(6),
        field("FIRST", 3),
        field("SECOND", 4),
    ]);
    mark(&mut doc, 1, &[[0.0, 0.0, 100.0, 50.0]], "");
    assert_eq!(apply(&mut doc, None).unwrap().fields, 1);
    assert!(in_file(&doc, b"FIRST") && !in_file(&doc, b"SECOND"));
    assert_eq!(kition_pdf_forms::fields(&doc).len(), 1);
}

#[test]
fn removed_hidden_information_leaves_the_file() {
    use crate::sanitize::{Hidden, remove_hidden};
    // A form drawn only on a hidden layer; a tagged link and a tagged field.
    let mut doc = pdf(vec![
        b"<< /Type /Catalog /Pages 2 0 R /StructTreeRoot 8 0 R /OCProperties << /OCGs [7 0 R] /D << /OFF [7 0 R] >> >> /AcroForm << /Fields [11 0 R] >> >>".to_vec(),
        b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec(),
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 300] /Contents 4 0 R /Annots [10 0 R 11 0 R] /Resources << /XObject << /Fm 9 0 R >> /Properties << /L1 7 0 R >> /Font << /F1 5 0 R >> >> >>".to_vec(),
        stream("", b"/OC /L1 BDC /Fm Do EMC BT /F1 10 Tf 10 50 Td (Public) Tj ET"),
        FONT.replace("95 0 R", "6 0 R").into_bytes(),
        widths(),
        b"<< /Type /OCG /Name (Draft) >>".to_vec(),
        b"<< /Type /StructTreeRoot /K [<< /S /Link /K << /Type /OBJR /Obj 10 0 R >> >> << /S /Form /K << /Type /OBJR /Obj 11 0 R >> >>] >>".to_vec(),
        stream("/Type /XObject /Subtype /Form /BBox [0 0 300 300] /Resources << /Font << /F1 5 0 R >> >>", b"BT /F1 10 Tf 10 100 Td (HIDDEN) Tj ET"),
        b"<< /Type /Annot /Subtype /Link /Rect [10 230 50 240] /A << /S /URI /URI (https://example.org/TOKEN) >> >>".to_vec(),
        b"<< /Type /Annot /Subtype /Widget /FT /Tx /T (ssn) /TU (TOOLTIP) /Rect [10 200 150 220] /DA (/Helv 10 Tf 0 g) >>".to_vec(),
    ]);
    remove_hidden(&mut doc, &[Hidden::HiddenLayers]).unwrap();
    assert!(!in_file(&doc, b"HIDDEN") && in_file(&doc, b"TOKEN") && in_file(&doc, b"TOOLTIP"));
    remove_hidden(&mut doc, &[Hidden::LinksActionsScripts]).unwrap();
    assert!(!in_file(&doc, b"TOKEN") && in_file(&doc, b"TOOLTIP"));
    remove_hidden(&mut doc, &[Hidden::FormFields]).unwrap();
    assert!(!in_file(&doc, b"TOOLTIP") && in_file(&doc, b"Public"));
}
