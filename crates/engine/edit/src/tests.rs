use std::sync::Arc;

use kition_pdf_cos::{Document, SaveOptions, write_incremental};
use kition_pdf_fonts::TestFace::{Face, Script};

use super::*;
use crate::images::reading_images;
use crate::text::reading_pieces;

/// Three pages: an upright page with content that leaves the graphics state changed (an
/// unbalanced `cm`), a page rotated 90° and one with inherited, shared resources.
fn fixture() -> Document {
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R] /Count 3 /MediaBox [0 0 600 800] /Resources 6 0 R >>".into(),
        "<< /Type /Page /Parent 2 0 R /Contents 7 0 R >>".into(),
        "<< /Type /Page /Parent 2 0 R /Rotate 90 /Contents [7 0 R] >>".into(),
        "<< /Type /Page /Parent 2 0 R >>".into(),
        "<< /Font << /F1 8 0 R >> >>".into(),
        "<< /Length 37 >>\nstream\n2 0 0 2 0 0 cm BT /F1 9 Tf (Hi) Tj ET\nendstream".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>".into(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

fn reopen(doc: &Document) -> Document {
    let bytes = write_incremental(doc, &SaveOptions::default()).unwrap();
    hayro_syntax::Pdf::new(bytes.clone()).expect("parses");
    Document::open(Arc::new(bytes)).unwrap()
}

/// The decoded content streams of a page, in order.
fn streams(doc: &Document, page: usize) -> Vec<String> {
    let p = &kition_pdf_model::pages(doc)[page];
    let c = p.dict.get(b"Contents").cloned();
    let list = match c.map(|c| doc.resolve(&c)).as_deref() {
        Some(Object::Array(a)) => a.clone(),
        Some(_) => vec![p.dict.get(b"Contents").cloned().unwrap()],
        None => vec![],
    };
    list.iter().map(|o| String::from_utf8_lossy(&stream_bytes(doc, o).unwrap()).into_owned()).collect()
}

fn cx() -> Context {
    Context { date: (2026, 10, 1) }
}

#[test]
fn tokens_expand() {
    let c = cx();
    assert_eq!(expand("Page <<1>> of <<n>>", 3, 10, 0, &c), "Page 3 of 10");
    assert_eq!(expand("<<1 of n>> · <<Page 1>> · <<1/n>>", 2, 5, 0, &c), "2 of 5 · Page 2 · 2/5");
    assert_eq!(expand("<<m/d/yyyy>> <<yyyy-mm-dd>> <<mmmm d, yyyy>>", 1, 1, 0, &c), "10/1/2026 2026-10-01 October 1, 2026");
    assert_eq!(expand("<<Bates Number#6#100#ABC#-X>>", 1, 1, 104, &c), "ABC000104-X");
    assert_eq!(expand("keep <<unknown>> and <<unclosed", 1, 1, 0, &c), "keep <<unknown>> and <<unclosed");
    assert_eq!(bates_start("x <<Bates Number#6#100#A#B>>"), Some(100));
}

#[test]
fn header_and_footer_are_drawn_in_display_space_and_wrap_the_original_content() {
    let mut doc = fixture();
    let hf = HeaderFooter {
        text: ["Left".into(), String::new(), "<<Page 1 of n>>".into(), String::new(), "Confidential (draft)".into(), String::new()],
        ..HeaderFooter::default()
    };
    add_header_footer(&mut doc, &[0, 1, 2], &hf, false, &cx()).unwrap();
    let doc = reopen(&doc);
    let s0 = streams(&doc, 0);
    // q-wrapper, original, Q-wrapper, header/footer.
    assert_eq!(s0.len(), 4, "{s0:?}");
    assert_eq!((s0[0].as_str(), s0[2].as_str()), ("q %Kition PDF\n", "Q %Kition PDF\n"));
    let mark = &s0[3];
    assert!(mark.contains("/PCMark /HeaderFooter") && mark.contains("(Page 1 of 3) Tj") && mark.contains("(Confidential \\(draft\\)) Tj"), "{mark}");
    assert!(mark.contains("1 0 0 1 0 0 cm"), "upright page: identity");
    // The rotated page maps display space onto its rotated crop box.
    let s1 = streams(&doc, 1);
    assert!(s1.last().unwrap().contains("0 1 -1 0 600 0 cm") && s1.last().unwrap().contains("(Page 2 of 3)"), "{s1:?}");
    // A page without content gets just the mark; its inherited resources are copied, not changed.
    assert_eq!(streams(&doc, 2).len(), 1);
    let p2 = &kition_pdf_model::pages(&doc)[2];
    let res = doc.resolve(p2.dict.get(b"Resources").unwrap());
    let fonts = doc.resolve(res.as_dict().unwrap().get(b"Font").unwrap());
    assert!(fonts.as_dict().unwrap().contains(b"PCHelv") && fonts.as_dict().unwrap().contains(b"F1"));
    let shared = doc.get(kition_pdf_cos::ObjRef::new(6, 0));
    let shared_fonts = doc.resolve(shared.as_dict().unwrap().get(b"Font").unwrap());
    assert!(!shared_fonts.as_dict().unwrap().contains(b"PCHelv"), "the shared dictionary is untouched");
    assert_eq!(marks_present(&doc), [MarkKind::HeaderFooter]);
}

#[test]
fn header_start_number_that_would_wrap_is_refused_without_drawing() {
    // u32::MAX is a valid start_number on its own, but there is no room for a second page
    // number after it. The old code wrapped the second page to zero; now the whole run is
    // refused and the document keeps no header at all.
    let mut doc = fixture();
    let hf = HeaderFooter {
        text: [String::new(), String::new(), "<<1>>".into(), String::new(), String::new(), String::new()],
        start_number: u32::MAX,
        ..HeaderFooter::default()
    };
    let err = add_header_footer(&mut doc, &[0, 1], &hf, false, &cx()).unwrap_err();
    assert!(err.to_string().contains("leaves no room"), "{err}");
    assert!(marks_present(&doc).is_empty(), "nothing is drawn when the run is refused");
    // A single page still fits the start number itself.
    add_header_footer(&mut doc, &[0], &hf, false, &cx()).unwrap();
    assert_eq!(marks_present(&doc).len(), 1);
}

#[test]
fn replace_and_remove_restore_the_original_content() {
    let mut doc = fixture();
    let original = streams(&doc, 0);
    let mut hf = HeaderFooter::default();
    hf.text[1] = "First".into();
    add_header_footer(&mut doc, &[0], &hf, false, &cx()).unwrap();
    hf.text[1] = "Second".into();
    add_header_footer(&mut doc, &[0], &hf, true, &cx()).unwrap();
    let s = streams(&doc, 0);
    assert_eq!(s.iter().filter(|x| x.contains("/PCMark")).count(), 1, "replaced, not added");
    assert!(s.last().unwrap().contains("(Second)"));
    add_watermark(&mut doc, &[0], &Watermark { text: "DRAFT".into(), ..Watermark::default() }, false).unwrap();
    add_background(&mut doc, &[0], &Background { color: [1.0, 1.0, 0.9], opacity: 1.0, ..Background::default() }, false).unwrap();
    assert_eq!(marks_present(&doc).len(), 3);
    assert_eq!(remove_marks(&mut doc, &[0], MarkKind::HeaderFooter).unwrap(), 1);
    assert_eq!(remove_marks(&mut doc, &[0], MarkKind::Watermark).unwrap(), 1);
    let s = streams(&doc, 0);
    assert!(s[0].contains("/PCMark /Background"), "the background stays behind: {s:?}");
    assert_eq!(remove_marks(&mut doc, &[0], MarkKind::Background).unwrap(), 1);
    assert_eq!(streams(&reopen(&doc), 0), original, "back to exactly the original content");
}

/// A header and a footer say which they are. The ones of files that call both a header are found all the
/// same, to be replaced and to be removed.
#[test]
fn footers_are_marked_as_footers_and_marks_of_older_files_are_replaced() {
    let page = stream("", "BT /F1 12 Tf 72 400 Td (Text) Tj ET");
    let old = stream(
        "/PCMark /HeaderFooter",
        "q\n/Artifact <</Type /Pagination /Subtype /Header /PCMark /HeaderFooter>> BDC\n1 0 0 1 0 0 cm\nBT\n/F1 8 Tf\n1 0 0 1 72 750 Tm (Old top) Tj\n1 0 0 1 72 36 Tm (Old foot) Tj\nET\nEMC\nQ\n",
    );
    let mut doc = build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> >> /Contents [4 0 R 6 0 R] >>",
        &page,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        &old,
    ]);
    let read = |doc: &Document| -> Vec<(String, Option<MarkPlace>)> {
        reading_pieces(doc, 0).unwrap().into_iter().map(|piece| (piece.text, piece.mark)).collect()
    };
    let text = || ("Text".to_owned(), None);
    let of = |text: &str, place: MarkPlace| (text.to_owned(), Some(place));
    assert_eq!(read(&doc), [text(), of("Old top", MarkPlace::Header), of("Old foot", MarkPlace::Footer)]);
    let mut hf = HeaderFooter::default();
    (hf.text[0], hf.text[4]) = ("Top".into(), "Foot".into());
    add_header_footer(&mut doc, &[0], &hf, true, &cx()).unwrap();
    let doc_now = reopen(&doc);
    assert_eq!(read(&doc_now), [text(), of("Top", MarkPlace::Header), of("Foot", MarkPlace::Footer)]);
    let marks: Vec<String> = streams(&doc_now, 0).into_iter().filter(|content| content.contains("/PCMark")).collect();
    let [mark] = &marks[..] else { panic!("{marks:?}") };
    let (header, footer) = mark.split_once("EMC").unwrap();
    assert!(header.contains("/Subtype /Header /Attached [/Top]") && header.contains("(Top)"), "{mark}");
    assert!(footer.contains("/Subtype /Footer /Attached [/Bottom]") && footer.contains("(Foot)"), "{mark}");
    assert_eq!(remove_marks(&mut doc, &[0], MarkKind::HeaderFooter).unwrap(), 1);
    assert_eq!(read(&reopen(&doc)), [text()]);
}

/// What marks the content of a page holds inside it too: in the forms and the images drawn there, by
/// properties in the resources, and from one content stream to the next.
#[test]
fn page_marks_hold_for_all_they_go_around() {
    let first = stream("", "/Artifact /Edge BDC /Fm1 Do q 20 0 0 10 5 770 cm /Im1 Do Q BT /F1 12 Tf 72 20 Td (foot) Tj ET");
    let second = stream(
        "",
        "EMC BT /F1 12 Tf 72 400 Td (text) Tj ET /Artifact <</Type /Pagination /Subtype /Watermark>> BDC q 200 0 0 200 100 100 cm /Im1 Do Q EMC q 9 0 0 9 9 9 cm /Im1 Do Q",
    );
    let form =
        stream("/Type /XObject /Subtype /Form /BBox [0 0 600 800] /Resources << /Font << /F1 6 0 R >> >>", "BT /F1 12 Tf 72 780 Td (head) Tj ET");
    let image = stream("/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", "A");
    let doc = build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 6 0 R >> /XObject << /Fm1 7 0 R /Im1 8 0 R >> /Properties << /Edge << /Type /Pagination >> >> >> /Contents [4 0 R 5 0 R] >>",
        &first,
        &second,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        &form,
        &image,
    ]);
    let texts: Vec<_> = reading_pieces(&doc, 0).unwrap().into_iter().map(|piece| (piece.text, piece.mark)).collect();
    let expected = [("text", None), ("head", Some(MarkPlace::Header)), ("foot", Some(MarkPlace::Footer))];
    assert_eq!(texts, expected.map(|(text, mark)| (text.to_owned(), mark)));
    let images: Vec<_> = reading_images(&doc, 0).unwrap().into_iter().map(|image| image.mark).collect();
    assert_eq!(images, [Some(MarkPlace::Header), Some(MarkPlace::Backdrop), None]);
}

/// The streams of a page are one, split between any two tokens, for its pictures too: a mark whose operator
/// begins the next stream is around what follows, and a picture named at the end of one is drawn.
#[test]
fn page_marks_and_pictures_hold_from_one_stream_to_the_next() {
    let pieces =
        ["q 200 0 0 200 100 100 cm /Artifact <</Type /Pagination /Subtype /Watermark>>", "BDC /Im1 Do EMC Q q 20 0 0 10 5 400 cm /Im1", "Do Q"]
            .map(|piece| stream("", piece));
    let image = stream("/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", "A");
    let doc = build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /XObject << /Im1 7 0 R >> >> /Contents [4 0 R 5 0 R 6 0 R] >>",
        &pieces[0],
        &pieces[1],
        &pieces[2],
        &image,
    ]);
    let images: Vec<_> = reading_images(&doc, 0).unwrap().into_iter().map(|image| (image.mark, image.rect)).collect();
    assert_eq!(images, [(Some(MarkPlace::Backdrop), [100.0, 100.0, 300.0, 300.0]), (None, [5.0, 400.0, 25.0, 410.0])]);
}

/// A page that is the watermark of another one brings its own footer, and its own header: they are of the
/// watermark, and say nothing of the page.
#[test]
fn the_outermost_mark_says_what_its_content_is() {
    let marked = |what: &str, y: i64, text: &str| {
        format!("/Artifact <</Type /Pagination /Subtype /{what}>> BDC BT /F1 12 Tf 72 {y} Td ({text}) Tj ET q 9 0 0 9 9 {y} cm /Im1 Do Q EMC ")
    };
    let page = stream("", &format!("/Artifact <</Type /Pagination /Subtype /Watermark>> BDC /Fm1 Do EMC {}", marked("Header", 20, "old foot")));
    let form = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> /XObject << /Im1 7 0 R >> >>",
        &(marked("Footer", 30, "its foot") + &marked("Header", 780, "its head")),
    );
    let image = stream("/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", "A");
    let doc = build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> /XObject << /Fm1 6 0 R /Im1 7 0 R >> >> /Contents 4 0 R >>",
        &page,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        &form,
        &image,
    ]);
    let (behind, foot) = (Some(MarkPlace::Backdrop), Some(MarkPlace::Footer));
    let texts: Vec<_> = reading_pieces(&doc, 0).unwrap().into_iter().map(|piece| (piece.text, piece.mark)).collect();
    assert_eq!(texts, [("its foot".to_owned(), behind), ("its head".to_owned(), behind), ("old foot".to_owned(), foot)]);
    let images: Vec<_> = reading_images(&doc, 0).unwrap().into_iter().map(|image| image.mark).collect();
    assert_eq!(images, [behind, behind, foot]);
}

#[test]
fn watermarks_rotate_fade_and_can_go_behind() {
    let mut doc = fixture();
    let wm = Watermark { text: "CONFIDENTIAL\nDo not copy".into(), opacity: 0.3, rotation: 45.0, behind: true, ..Watermark::default() };
    add_watermark(&mut doc, &[0], &wm, false).unwrap();
    let s = streams(&doc, 0);
    assert!(s[0].contains("/PCMark /Watermark"), "behind: first");
    assert!(s[0].contains("/PCGS30 gs") && s[0].contains("0.707 0.707 -0.707 0.707 300 400 cm"), "{}", s[0]);
    assert!(s[0].contains("(CONFIDENTIAL) Tj") && s[0].contains("(Do not copy) Tj"));
    assert_eq!(s.len(), 2, "no wrapper needed for content behind");
}

#[test]
fn invalid_requests_change_nothing() {
    let mut doc = fixture();
    assert!(matches!(add_header_footer(&mut doc, &[0], &HeaderFooter::default(), false, &cx()), Err(EditError::Invalid(_))));
    assert!(matches!(add_watermark(&mut doc, &[0], &Watermark::default(), false), Err(EditError::Invalid(_))));
    assert_eq!(
        add_background(&mut doc, &[9], &Background { color: [1.0; 3], opacity: 1.0, ..Background::default() }, false),
        Err(EditError::NoSuchPage(9))
    );
    assert!(!doc.is_modified());
}

#[test]
fn flattening_draws_appearances_into_the_page_and_removes_the_comments() {
    use kition_pdf_annot::{Meta, NewAnnotation, NoteIcon, Shape, Style, add_annotation, add_reply};
    let mut doc = fixture();
    let meta = Meta { date: None, id: "x".into(), author_id: None };
    let add = |doc: &mut Document, shape: Shape| {
        let style = Style::default_for(&shape);
        add_annotation(doc, &NewAnnotation { page: 0, shape, style, contents: "c".into(), author: "a".into() }, &meta).unwrap()
    };
    add(&mut doc, Shape::Rectangle { rect: [10.0, 10.0, 110.0, 60.0] });
    let note = add(&mut doc, Shape::Note { at: [200.0, 700.0], icon: NoteIcon::Comment });
    add_reply(&mut doc, 0, note, "reply", "b", &meta).unwrap();
    let before = streams(&doc, 0);
    let n = flatten(&mut doc, &[0], true, false).unwrap();
    assert_eq!(n, 2, "the rectangle and the note icon are drawn; the reply has nothing to draw");
    let doc = reopen(&doc);
    let p = &kition_pdf_model::pages(&doc)[0];
    assert!(!p.dict.contains(b"Annots"), "comments, pop-up and reply are gone");
    let s = streams(&doc, 0);
    assert_eq!(s.len(), before.len() + 3, "wrapped original + flattened content: {s:?}");
    let flat = s.last().unwrap();
    assert!(flat.contains("/PCFl0 Do") && flat.contains("/PCFl1 Do"), "{flat}");
    // The rectangle's appearance is drawn at its rectangle (bbox = rect, identity mapping).
    assert!(flat.contains("q 1 0 0 1 0 0 cm /PCFl0 Do Q"), "{flat}");
    // The note's 20×20 icon box is mapped onto its rect at (200, 680).
    assert!(flat.contains("1 0 0 1 200 680 cm /PCFl1 Do"), "{flat}");
    let res = doc.resolve(p.dict.get(b"Resources").unwrap());
    let xo = doc.resolve(res.as_dict().unwrap().get(b"XObject").unwrap());
    assert!(xo.as_dict().unwrap().contains(b"PCFl1"));
    assert!(marks_present(&doc).is_empty(), "flattened content is not a removable mark");
}

/// A supported note with no stored appearance is still drawn by viewers. Flattening must
/// generate that appearance and bake it into the page, not delete a comment that shows an icon.
#[test]
fn flattening_keeps_a_note_whose_appearance_is_missing() {
    let page = stream("", " ");
    let mut doc = build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents 4 0 R /Annots [5 0 R] >>",
        &page,
        "<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Contents (Synthetic note) /Name /Comment /Open false /F 0 >>",
    ]);
    assert_eq!(flatten(&mut doc, &[0], true, false).unwrap(), 1, "the note icon is drawn");
    let doc = reopen(&doc);
    let p = &kition_pdf_model::pages(&doc)[0];
    assert!(!p.dict.contains(b"Annots"), "the note is gone once its icon is baked in");
    let flat = streams(&doc, 0).pop().unwrap();
    assert!(flat.contains("q 1 0 0 1 10 10 cm /PCFl0 Do Q"), "{flat}");
}

/// `regressions/issue-one-annotation-list-of-two-pages`: two pages have one list of comments. Those of one page go into
/// its content and stay on the other, and both pages get theirs when both are flattened.
#[test]
fn flattening_one_of_two_pages_with_one_list_leaves_the_comments_of_the_other() {
    let doc = build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 /MediaBox [0 0 200 200] >>",
        "<< /Type /Page /Parent 2 0 R /Annots 5 0 R >>",
        "<< /Type /Page /Parent 2 0 R /Annots 5 0 R >>",
        "[6 0 R << /Type /Annot /Subtype /Square /Rect [50 50 90 90] /C [1 0 0] /AP << /N 7 0 R >> >>]",
        "<< /Type /Annot /Subtype /Square /Rect [10 10 30 30] /C [1 0 0] /AP << /N 7 0 R >> >>",
        &stream("/Type /XObject /Subtype /Form /BBox [0 0 20 20]", "1 0 0 rg 0 0 20 20 re f"),
    ]);
    let comments = |doc: &Document, page: usize| {
        let page = &kition_pdf_model::pages(doc)[page];
        page.dict.get(b"Annots").map_or(0, |list| doc.resolve(list).as_array().unwrap().len())
    };
    let drawn = |doc: &Document, page: usize| streams(doc, page).concat().matches(" Do Q").count();
    for (pages, left, merged) in [(&[0][..], [0, 2], [2, 0]), (&[1], [2, 0], [0, 2]), (&[0, 1], [0, 0], [2, 2])] {
        let mut doc = doc.clone();
        assert_eq!(flatten(&mut doc, pages, true, false).unwrap(), merged.iter().sum::<usize>(), "{pages:?}");
        let doc = reopen(&doc);
        assert_eq!(([0, 1].map(|page| comments(&doc, page)), [0, 1].map(|page| drawn(&doc, page))), (left, merged), "{pages:?}");
    }
}

/// `regressions/issue-looks-that-stay-upright`: a comment that is not to turn with its page (`NoRotate`)
/// is upright on a page shown turned, about the upper-left corner of its rectangle, and stays where it
/// was shown when it is merged into the page.
#[test]
fn flattening_keeps_a_comment_upright_that_does_not_turn_with_its_page() {
    let flat = |rotate: i64, flags: i64, subtype: &str| {
        let mut doc = build(&[
            "<< /Type /Catalog /Pages 2 0 R >>",
            &format!("<< /Type /Pages /Kids [3 0 R] /Count 1 /Rotate {rotate} >>"),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources << >> /Contents 4 0 R /Annots [5 0 R] >>",
            &stream("", " "),
            &format!("<< /Type /Annot /Subtype /{subtype} /Rect [120 30 130 50] /F {flags} /AP << /N 6 0 R >> >>"),
            &stream("/Type /XObject /Subtype /Form /BBox [0 0 10 20]", "0 0 10 20 re f"),
        ]);
        assert_eq!(flatten(&mut doc, &[0], true, false).unwrap(), 1);
        streams(&reopen(&doc), 0).pop().unwrap()
    };
    for (rotate, flags, subtype, placement) in [
        (0, 20, "Stamp", "q 1 0 0 1 120 30 cm"),
        (90, 4, "Stamp", "q 1 0 0 1 120 30 cm"),
        (90, 20, "Text", "q 1 0 0 1 120 30 cm"),
        // The box was 10 wide and 20 high, below and right of (120, 50).
        (90, 20, "Stamp", "q 0 1 -1 0 140 50 cm"),
        (180, 20, "Stamp", "q -1 0 0 -1 120 70 cm"),
        (270, 20, "Stamp", "q 0 -1 1 0 100 50 cm"),
    ] {
        let content = flat(rotate, flags, subtype);
        assert!(content.contains(&format!("{placement} /PCFl0 Do Q")), "{rotate} {flags} {subtype}: {content}");
    }
}

/// Display space is in points, so on a `/UserUnit 2` page an item's box maps to half as many
/// user-space units. Items record the `/UserUnit` they were written for; one without it was
/// written when display space was in user-space units, and reads back scaled to points.
#[test]
fn added_items_follow_the_page_user_unit() {
    let mut doc = fixture();
    let page = kition_pdf_model::pages(&doc)[2].obj;
    doc.update_dict(page, |d| d.set(b"UserUnit".to_vec(), Object::Int(2))).unwrap();
    let text = AddedText { rect: [72.0, 600.0, 300.0, 700.0], text: "Scaled".into(), size: 14.0, ..AddedText::default() };
    add_content(&mut doc, 2, &Content::Text(text.clone())).unwrap();
    add_content(&mut doc, 0, &Content::Text(text.clone())).unwrap();
    let doc = reopen(&doc);
    let all = list_added(&doc);
    let on = |page: usize| all.iter().find(|a| a.page == page).unwrap();
    let Content::Text(t) = &on(2).content else { panic!() };
    assert_eq!((t.rect[0], t.rect[2], t.rect[3], t.size), (72.0, 300.0, 700.0, 14.0), "read back as written");
    assert!(streams(&doc, 2).iter().any(|s| s.starts_with("q 0.5 0 0 0.5 0 0 cm")), "display points to user space");
    let recorded = |doc: &Document, a: &Added| {
        doc.get(a.obj).as_dict().and_then(|d| d.get(b"PCAdded").cloned()).and_then(|p| p.as_dict().and_then(|p| p.get(b"UserUnit").cloned()))
    };
    assert!(recorded(&doc, on(0)).is_none(), "a page without /UserUnit records nothing");
    assert_eq!(recorded(&doc, on(2)).and_then(|u| u.as_f64()), Some(2.0));
    // The same item as an earlier version wrote it: no record, box and size in user-space units.
    let mut legacy = doc.clone();
    let Object::Stream(mut s) = (*legacy.get(on(2).obj)).clone() else { panic!() };
    let mut params = s.dict.get(b"PCAdded").and_then(|p| p.as_dict().cloned()).unwrap();
    params.remove(b"UserUnit");
    s.dict.set(b"PCAdded".to_vec(), Object::Dict(params));
    legacy.set(on(2).obj, Object::Stream(s));
    let Content::Text(old) = &list_added(&legacy).into_iter().find(|a| a.page == 2).unwrap().content else { panic!() };
    assert_eq!((old.rect[0], old.rect[2], old.rect[3], old.size), (144.0, 600.0, 1400.0, 28.0), "scaled to points");
}

#[test]
fn added_text_and_images_are_page_content_that_stays_editable() {
    let mut doc = fixture();
    let text = AddedText { rect: [72.0, 600.0, 300.0, 700.0], text: "Approved by Ada\nSecond line".into(), size: 14.0, ..AddedText::default() };
    assert_eq!(add_content(&mut doc, 0, &Content::Text(text.clone())).unwrap(), 0);
    // An 1×1 gray image, placed on the rotated page.
    let mut d = Dict::new();
    d.set(b"Type".to_vec(), Object::name("XObject"));
    d.set(b"Subtype".to_vec(), Object::name("Image"));
    d.set(b"Width".to_vec(), Object::Int(1));
    d.set(b"Height".to_vec(), Object::Int(1));
    d.set(b"ColorSpace".to_vec(), Object::name("DeviceGray"));
    d.set(b"BitsPerComponent".to_vec(), Object::Int(8));
    let img = doc.add(Object::Stream(Stream::from_raw(d, vec![128])));
    add_content(&mut doc, 1, &Content::Image(AddedImage::new([10.0, 10.0, 110.0, 60.0], img))).unwrap();
    let doc2 = reopen(&doc);
    let all = list_added(&doc2);
    assert_eq!(all.len(), 2);
    let Content::Text(t) = &all[0].content else { panic!() };
    assert_eq!((t.text.as_str(), t.size), ("Approved by Ada\nSecond line", 14.0));
    assert_eq!(t.rect, [72.0, 700.0 - 2.0 * 14.0 * 1.2, 300.0, 700.0], "the box height follows the two lines");
    let page0 = streams(&doc2, 0).join("\n");
    assert!(page0.contains("(Approved by Ada) Tj") && page0.contains("(Second line) Tj") && page0.contains("/PCFHelvetica 14 Tf"), "{page0}");
    // The rotated page draws in display space: the view matrix comes first.
    let page1 = streams(&doc2, 1).join("\n");
    assert!(page1.contains("q 0 1 -1 0 600 0 cm") && page1.contains(&format!("/PCImg{} Do", img.num)), "{page1}");
    // Edit: move, restyle, retype; then delete.
    let mut doc = doc2;
    let moved = AddedText {
        rect: [100.0, 500.0, 300.0, 520.0],
        text: "Approved".into(),
        bold: true,
        family: Family::Times,
        align: Align::Right,
        color: [1.0, 0.0, 0.0],
        ..text
    };
    update_content(&mut doc, 0, 0, &Content::Text(moved)).unwrap();
    let page0 = streams(&doc, 0).join("\n");
    assert!(page0.contains("/PCFTimesBold 14 Tf 1 0 0 rg") && !page0.contains("Second line"), "{page0}");
    assert!(
        update_content(&mut doc, 1, 0, &Content::Text(AddedText { text: "x".into(), rect: [0.0, 0.0, 50.0, 10.0], ..AddedText::default() })).is_err(),
        "kinds don't change"
    );
    delete_content(&mut doc, 0, 0).unwrap();
    assert_eq!(list_added(&doc).len(), 1);
    assert!(!streams(&doc, 0).join("").contains("Approved"));
    assert!(add_content(&mut doc, 0, &Content::Text(AddedText { rect: [0.0, 0.0, 100.0, 10.0], ..AddedText::default() })).is_err(), "empty text");
    // Page marks ignore added items.
    assert!(marks_present(&doc).is_empty());
}

#[test]
fn added_arabic_text_is_shaped_in_display_order_and_stays_searchable() {
    let mut doc = fixture();
    let text =
        AddedText { rect: [72.0, 600.0, 400.0, 700.0], text: "مرحبا World".into(), size: 14.0, align: Align::Right, ..AddedText::default() };
    kition_pdf_fonts::check_test_faces(&[Script("Arab")]).unwrap_or_else(|e| panic!("{e}"));
    if kition_pdf_fonts::document_arabic_font().is_none() {
        eprintln!("skipping the Arabic drawing checks: built without kition-resources (KITION_RESOURCES_DIR unset)");
        let err = add_content(&mut doc, 0, &Content::Text(text)).unwrap_err();
        assert!(matches!(&err, EditError::Invalid(m) if m.contains("KITION_RESOURCES_DIR")), "{err:?}");
        assert!(!doc.is_modified(), "nothing is written when the font is missing");
        return;
    }
    add_content(&mut doc, 0, &Content::Text(text.clone())).unwrap();
    // A second Arabic item on the same page keeps its own fonts.
    add_content(&mut doc, 0, &Content::Text(AddedText { text: "شكرا".into(), rect: [72.0, 500.0, 400.0, 520.0], ..text.clone() })).unwrap();
    let doc = reopen(&doc);
    let added = list_added(&doc);
    let Content::Text(t) = &added[0].content else { panic!() };
    assert_eq!(t.text, "مرحبا World", "the logical text is kept for editing");
    let s = streams(&doc, 0);
    let item = s.iter().find(|s| s.contains("(World) Tj")).unwrap();
    // A right-to-left paragraph: "World" is drawn left of the Arabic word.
    let x_before = |s: &str, at: usize| -> f64 {
        let tm = s[..at].rfind("1 0 0 1 ").unwrap() + 8;
        s[tm..].split(' ').next().unwrap().parse().unwrap()
    };
    let latin_x = x_before(item, item.find("(World) Tj").unwrap());
    let arabic_at = item.find("/PCAr").unwrap();
    let arabic_x = x_before(item, item[arabic_at..].find(" Tj").unwrap() + arabic_at);
    assert!(latin_x < arabic_x, "{item}");
    // The Arabic glyphs come from Type 3 fonts whose ToUnicode maps give back each letter.
    let p = &kition_pdf_model::pages(&doc)[0];
    let res = doc.resolve(p.dict.get(b"Resources").unwrap());
    let fonts = doc.resolve(res.as_dict().unwrap().get(b"Font").unwrap()).as_dict().unwrap().clone();
    let arabic: Vec<_> = fonts.iter().filter(|(k, _)| k.starts_with(b"PCAr")).map(|(_, v)| doc.resolve(v).as_dict().unwrap().clone()).collect();
    assert_eq!(arabic.len(), 2, "one font per item");
    let mut mapped = String::new();
    for f in &arabic {
        assert_eq!(f.name(b"Subtype"), Some(&b"Type3"[..]));
        mapped += &String::from_utf8_lossy(&stream_bytes(&doc, f.get(b"ToUnicode").unwrap()).unwrap());
    }
    for letter in ["0645", "0631", "062D", "0628", "0627", "0634", "0643"] {
        assert!(mapped.contains(&format!("<{letter}>")), "{letter} in {mapped}");
    }
}

/// The `PCAr` font names in page `page`'s resources.
fn arabic_font_names(doc: &Document, page: usize) -> Vec<String> {
    let p = &kition_pdf_model::pages(doc)[page];
    let Some(res) = p.dict.get(b"Resources").map(|r| doc.resolve(r)) else { return vec![] };
    let Some(fonts) = res.as_dict().and_then(|r| r.get(b"Font")).map(|f| doc.resolve(f)) else { return vec![] };
    fonts.as_dict().unwrap().iter().map(|(k, _)| String::from_utf8_lossy(k).into_owned()).filter(|k| k.starts_with("PCAr")).collect()
}

#[test]
fn arabic_items_keep_their_own_fonts_through_saves_updates_and_deletes() {
    let mut doc = fixture();
    let text = AddedText { rect: [72.0, 600.0, 400.0, 700.0], text: "مرحبا".into(), size: 14.0, ..AddedText::default() };
    if kition_pdf_fonts::document_arabic_font().is_none() {
        // An item that already holds Arabic (stored by an older version, drawn as "?") can still
        // be moved and retyped without the face.
        add_content(&mut doc, 0, &Content::Text(AddedText { text: "x".into(), ..text.clone() })).unwrap();
        update_content(&mut doc, 0, 0, &Content::Text(text)).unwrap();
        assert!(streams(&doc, 0).join("").contains("(?????) Tj"));
        return;
    }
    // A full save renumbers objects but keeps resource names, so a font named after its object
    // number may meet a name already on the page: here, every name it could take.
    let mut taken = Dict::new();
    for num in 1..2_000 {
        taken.set(format!("PCAr{num}").into_bytes(), Object::name("Taken"));
    }
    let mut res = Dict::new();
    res.set(b"Font".to_vec(), Object::Dict(taken));
    let page = kition_pdf_model::pages(&doc)[0].obj;
    doc.update_dict(page, |d| d.set(b"Resources".to_vec(), Object::Dict(res))).unwrap();
    add_content(&mut doc, 0, &Content::Text(text.clone())).unwrap();
    add_content(&mut doc, 0, &Content::Text(AddedText { text: "شكرا".into(), rect: [72.0, 500.0, 400.0, 520.0], ..text.clone() })).unwrap();
    let names = arabic_font_names(&doc, 0);
    assert_eq!(names.len(), 1_999 + 2, "nothing replaced");
    let p = &kition_pdf_model::pages(&doc)[0];
    let fonts = doc.resolve(p.dict.get(b"Resources").unwrap()).as_dict().unwrap().get(b"Font").cloned().unwrap();
    let fonts = doc.resolve(&fonts).as_dict().unwrap().clone();
    assert_eq!(fonts.iter().filter(|(_, v)| v.as_name() == Some(&b"Taken"[..])).count(), 1_999);
    let first = own(&doc, 0);
    assert!(first.len() == 1 && first[0].contains('_'), "a free name, not a taken one: {first:?}");
    // Updating an item swaps its fonts; deleting it removes them.
    update_content(&mut doc, 0, 0, &Content::Text(AddedText { text: "أهلا".into(), ..text })).unwrap();
    let names = arabic_font_names(&doc, 0);
    assert!(names.len() == 2_001 && !names.contains(&first[0]), "the replaced item's font is gone");
    delete_content(&mut doc, 0, 0).unwrap();
    delete_content(&mut doc, 0, 0).unwrap();
    assert_eq!(arabic_font_names(&doc, 0).len(), 1_999, "only the page's own names are left");
    reopen(&doc);
}

/// The `PCAr` fonts the stream of added item `index` on page 0 shows text with.
fn own(doc: &Document, index: usize) -> Vec<String> {
    let s = String::from_utf8_lossy(&stream_bytes(doc, &Object::Ref(list_added(doc)[index].obj)).unwrap()).into_owned();
    let mut names: Vec<String> =
        s.split_whitespace().filter_map(|w| w.strip_prefix('/')).filter(|w| w.starts_with("PCAr")).map(String::from).collect();
    names.dedup();
    names
}

#[test]
fn odd_arabic_text_never_panics() {
    let mut doc = fixture();
    let long = "بسم الله ".repeat(2_000);
    for s in ["\u{202E}ب\u{064B}\u{064B} (]", "\u{064B}", "ا\u{200F}\u{2067}b\u{2069}", "ا\n\nب\tc", "ﷺ ١٢٣ 456", long.as_str()] {
        let r = add_content(&mut doc, 0, &Content::Text(AddedText { rect: [0.0, 800.0, 300.0, 780.0], text: s.into(), ..AddedText::default() }));
        assert_eq!(r.is_ok(), kition_pdf_fonts::document_arabic_font().is_some(), "{:?}: {r:?}", s.chars().take(12).collect::<String>());
    }
    // U+2029 and U+0085 (paragraph and line separators) have no WinAnsi code, so the standard font
    // would draw them as `?`: refused, by name, rather than written. Laying it out still
    // mustn't panic.
    let r = add_content(
        &mut doc,
        0,
        &Content::Text(AddedText { rect: [0.0, 800.0, 300.0, 780.0], text: "ا\u{2029}ب\rc\u{85}د\n".into(), ..AddedText::default() }),
    );
    assert!(r.is_err(), "{r:?}");
    if kition_pdf_fonts::document_arabic_font().is_some() {
        assert!(matches!(&r, Err(EditError::Invalid(m)) if m.contains("U+2029") || m.contains("U+0085")), "{r:?}");
    }
    // A character the face lacks is an error that names it, not a box or a crash.
    if kition_pdf_fonts::document_arabic_font().is_some() && !kition_pdf_fonts::arabic_has('\u{FDFD}') {
        let r = add_content(
            &mut doc,
            0,
            &Content::Text(AddedText { rect: [0.0, 800.0, 300.0, 780.0], text: "ب \u{FDFD}".into(), ..AddedText::default() }),
        );
        assert!(matches!(&r, Err(EditError::Invalid(m)) if m.contains('\u{FDFD}')), "{r:?}");
    }
}

/// One page with Helvetica (WinAnsi) and a subset font that has only the glyphs it uses.
fn text_page(content: &str) -> Document {
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        // Subset: glyphs for a (97) and b (98) only.
        "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+Arial /FirstChar 97 /LastChar 99 /Widths [500 520 0] /Encoding /WinAnsiEncoding >>"
            .into(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

fn descriptor_text_page() -> Document {
    let content = "BT /F1 12 Tf 72 700 Td (ab) Tj ET";
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /TrueType /BaseFont /ABCDEF+NeutralFace /FirstChar 97 /LastChar 98 /Widths [500 500] /FontDescriptor 6 0 R /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /FontDescriptor /FontName /NeutralFace /Flags 262208 /ItalicAngle -12 /FontWeight 700 /Ascent 900 /Descent -250 >>".into(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

/// The Japanese fallback face comes from kition-resources, an optional build input. Built without it,
/// the build has no Japanese face by design and the test is skipped; built with a checkout that
/// lacks a face in `needs`, the test fails and names the face.
fn without_kition_fonts(test: &str, needs: &[kition_pdf_fonts::TestFace]) -> bool {
    if let Err(missing) = kition_pdf_fonts::check_test_faces(needs) {
        panic!("{test}: {missing}");
    }
    if kition_pdf_fonts::document_japanese_font().is_some() {
        return false;
    }
    eprintln!("skipping {test}: built without kition-resources (KITION_RESOURCES_DIR unset)");
    true
}

#[test]
fn japanese_line_uses_unicode_type3_fallback() {
    if without_kition_fonts("japanese_line_uses_unicode_type3_fallback", &[Face("BIZ UDPGothic", "Regular")]) {
        return;
    }
    let mut doc = text_page("BT /F2 12 Tf 72 700 Td (ab) Tj ET");
    let replacement = "25362738こんにちは、お元気ですか？ 2.3444";
    let result = text::replace_line(&mut doc, 0, 0, replacement).unwrap();
    assert_eq!(result.substituted.as_deref(), Some("BIZ UDPGothic Type3"));
    let bytes = page_content_bytes(&doc, 0);
    let content = String::from_utf8_lossy(&bytes);
    assert!(content.contains("/PCJp"), "{content}");
    let reopened = reopen(&doc);
    assert_eq!(text::text_lines(&reopened, 0).unwrap()[0].text, replacement);
}

fn styled_text_page(base: &str) -> Document {
    let mut doc = text_page("BT /F1 12 Tf 72 700 Td (Original) Tj ET");
    let r = kition_pdf_cos::ObjRef::new(5, 0);
    let mut font = doc.get(r).as_dict().unwrap().clone();
    font.set(b"BaseFont".to_vec(), kition_pdf_cos::Object::name(base));
    doc.set(r, kition_pdf_cos::Object::Dict(font));
    doc
}

fn fallback_paths(doc: &Document) -> Vec<Vec<u8>> {
    let p = kition_pdf_model::pages(doc).swap_remove(0);
    let res = doc.resolve(p.dict.get(b"Resources").unwrap());
    let fonts = doc.resolve(res.as_dict().unwrap().get(b"Font").unwrap());
    let font = doc.resolve(fonts.as_dict().unwrap().get(b"PCJp").unwrap());
    let procs = doc.resolve(font.as_dict().unwrap().get(b"CharProcs").unwrap());
    procs
        .as_dict()
        .unwrap()
        .iter()
        .map(|(_, object)| match &*doc.resolve(object) {
            kition_pdf_cos::Object::Stream(s) => s.decoded().unwrap(),
            other => panic!("expected a glyph stream, got {other:?}"),
        })
        .collect()
}

#[test]
fn japanese_line_fallback_uses_real_source_family_and_weight() {
    if without_kition_fonts(
        "japanese_line_fallback_uses_real_source_family_and_weight",
        &[Face("BIZ UDPGothic", "Regular"), Face("Shippori Mincho", "Regular")],
    ) {
        return;
    }
    let mut sans = styled_text_page("Helvetica");
    let mut bold = descriptor_text_page();
    let mut serif = styled_text_page("ABCDEF+ShipporiMincho-Regular");
    let replacement = "見本商会　御中";
    text::replace_line(&mut sans, 0, 0, replacement).unwrap();
    text::replace_line(&mut bold, 0, 0, replacement).unwrap();
    text::replace_line(&mut serif, 0, 0, replacement).unwrap();
    assert_ne!(fallback_paths(&sans), fallback_paths(&serif), "sans source must not use Mincho outlines");
    if kition_pdf_fonts::KITION_FONTS.iter().any(|f| f.family == "BIZ UDPGothic" && f.style == "Bold") {
        assert_ne!(fallback_paths(&sans), fallback_paths(&bold), "bold must change the actual glyph paths");
    }
    for doc in [&sans, &bold, &serif] {
        assert_eq!(text::text_lines(&reopen(doc), 0).unwrap()[0].text, replacement);
    }
}

#[test]
fn japanese_paragraph_fallback_honors_requested_family_and_weight() {
    if without_kition_fonts(
        "japanese_paragraph_fallback_honors_requested_family_and_weight",
        &[Face("BIZ UDPGothic", "Regular"), Face("Shippori Mincho", "Regular")],
    ) {
        return;
    }
    let replacement = "見本商会　御中";
    let mut regular = styled_text_page("Helvetica");
    let mut bold = styled_text_page("Helvetica");
    let mut serif = styled_text_page("Helvetica");
    text::replace_block(&mut regular, 0, 0, replacement).unwrap();
    text::rewrite_block(
        &mut bold,
        0,
        0,
        Some(replacement),
        &text::BlockStyle { family: Some((added::Family::Helvetica, true, false)), ..Default::default() },
    )
    .unwrap();
    text::rewrite_block(
        &mut serif,
        0,
        0,
        Some(replacement),
        &text::BlockStyle { family: Some((added::Family::Times, false, false)), ..Default::default() },
    )
    .unwrap();
    assert_ne!(fallback_paths(&regular), fallback_paths(&serif), "requested serif must change actual outlines");
    if kition_pdf_fonts::KITION_FONTS.iter().any(|f| f.family == "BIZ UDPGothic" && f.style == "Bold") {
        assert_ne!(fallback_paths(&regular), fallback_paths(&bold), "requested bold must change actual outlines");
        let mut source_bold = styled_text_page("Helvetica-Bold");
        text::replace_block(&mut source_bold, 0, 0, replacement).unwrap();
        assert_eq!(fallback_paths(&bold), fallback_paths(&source_bold));
    }
    for doc in [&regular, &bold, &serif] {
        assert_eq!(text::text_blocks(&reopen(doc), 0).unwrap()[0].text, replacement);
    }
}

#[test]
fn japanese_fallback_reports_the_face_after_save_and_reopen() {
    if without_kition_fonts("japanese_fallback_reports_the_face_after_save_and_reopen", &[Script("Jpan")]) {
        return;
    }
    // F2 is (a subset of) Arial: a regular sans face, so the fallback is the regular Gothic.
    let face = kition_pdf_fonts::document_japanese_font_for_style(false, false).unwrap();
    let expected = format!("{}-{}", face.family, face.style).replace(' ', "");
    for paragraph in [false, true] {
        let mut doc = text_page("BT /F2 12 Tf 72 700 Td (ab) Tj ET");
        let replacement = "見本商会　御中";
        if paragraph {
            text::replace_block(&mut doc, 0, 0, replacement).unwrap();
        } else {
            text::replace_line(&mut doc, 0, 0, replacement).unwrap();
        }
        for d in [&doc, &reopen(&doc)] {
            let lines = text::text_lines(d, 0).unwrap();
            assert_eq!(lines[0].text, replacement);
            assert_eq!(lines[0].base_font, expected, "report the real fallback face, not an empty BaseFont");
            assert_eq!(text::text_blocks(d, 0).unwrap()[0].base_font, expected);
        }
    }
}

#[test]
fn cyrillic_in_a_serif_line_falls_back_to_a_face_that_has_it() {
    if without_kition_fonts("cyrillic_in_a_serif_line_falls_back_to_a_face_that_has_it", &[Script("Jpan")]) {
        return;
    }
    let replacement = "Привет, world";
    let has_all = |f: &kition_pdf_fonts::KitionFont| replacement.chars().all(|ch| kition_pdf_fonts::japanese_glyph_from(f, ch).is_ok());
    if !kition_pdf_fonts::KITION_FONTS.iter().any(|f| f.covers("Jpan") && has_all(f)) {
        eprintln!("skipping: no Japanese fallback face has Cyrillic");
        return;
    }
    for paragraph in [false, true] {
        let mut doc = styled_text_page("Times-Roman");
        if paragraph {
            text::replace_block(&mut doc, 0, 0, replacement).unwrap();
        } else {
            text::replace_line(&mut doc, 0, 0, replacement).unwrap();
        }
        assert_eq!(text::text_lines(&reopen(&doc), 0).unwrap()[0].text, replacement);
    }
}

#[test]
fn japanese_paragraph_uses_unicode_type3_fallback() {
    if without_kition_fonts("japanese_paragraph_uses_unicode_type3_fallback", &[Script("Jpan")]) {
        return;
    }
    let mut doc = text_page("BT /F2 12 Tf 72 700 Td (ab) Tj ET");
    let replacement = "こんにちは、お元気ですか？ 2.3444 日本語の文章";
    text::replace_block(&mut doc, 0, 0, replacement).unwrap();
    let reopened = reopen(&doc);
    assert_eq!(text::text_blocks(&reopened, 0).unwrap()[0].text, replacement);
}

/// Every Type 3 fallback glyph starts with a well-formed `d1`: six operands, the second 0, and a
/// box that encloses every point of the glyph. A viewer may show a bullet for a glyph whose `d1`
/// has the wrong operand count.
#[test]
fn type3_fallback_glyphs_declare_a_well_formed_d1() {
    if without_kition_fonts("type3_fallback_glyphs_declare_a_well_formed_d1", &[Face("BIZ UDPGothic", "Regular")]) {
        return;
    }
    // Cyrillic is respaced (shifted by its side bearing), and its box must move with it.
    let mut glyphs = Vec::new();
    for replacement in ["見本商会 御中", "София 2027"] {
        let mut doc = text_page("BT /F2 12 Tf 72 700 Td (ab) Tj ET");
        text::replace_line(&mut doc, 0, 0, replacement).unwrap();
        glyphs.extend(fallback_paths(&reopen(&doc)));
    }
    assert!(!glyphs.is_empty());
    for glyph in glyphs {
        let text = String::from_utf8(glyph).unwrap();
        let mut lines = text.lines();
        let d1: Vec<&str> = lines.next().unwrap().split_whitespace().collect();
        assert_eq!(d1.len(), 7, "six operands and d1: {d1:?}");
        assert_eq!(d1[6], "d1");
        let n: Vec<f64> = d1[..6].iter().map(|v| v.parse().unwrap()).collect();
        assert_eq!(n[1], 0.0, "wy");
        assert!(n[2] <= n[4] && n[3] <= n[5], "box: {n:?}");
        for line in lines.filter(|l| l.ends_with(" m") || l.ends_with(" l")) {
            let p: Vec<f64> = line.split_whitespace().take(2).map(|v| v.parse().unwrap()).collect();
            assert!(p[0] >= n[2] && p[0] <= n[4] && p[1] >= n[3] && p[1] <= n[5], "{line} outside {n:?}");
        }
    }
}

/// Shippori Mincho, the serif fallback, has no Cyrillic: Bulgarian replacement text in a serif
/// line takes a fallback face that has every letter instead of failing on the first one.
#[test]
fn cyrillic_replacement_in_a_serif_line_uses_a_face_with_the_letters() {
    if without_kition_fonts(
        "cyrillic_replacement_in_a_serif_line_uses_a_face_with_the_letters",
        &[Face("Shippori Mincho", "Regular"), Face("BIZ UDMincho", "Regular")],
    ) {
        return;
    }
    let replacement = "София 2027";
    for paragraph in [false, true] {
        let mut doc = styled_text_page("ABCDEF+Garamond");
        if paragraph {
            text::replace_block(&mut doc, 0, 0, replacement).unwrap();
        } else {
            text::replace_line(&mut doc, 0, 0, replacement).unwrap();
        }
        let lines = text::text_lines(&reopen(&doc), 0).unwrap();
        assert_eq!(lines[0].text, replacement);
        // Letters are spaced by their shape, not one em each (the faces' full-width Cyrillic).
        let widths = fallback_widths(&doc);
        assert!(widths.iter().all(|w| *w > 300.0 && *w < 900.0), "{widths:?}");
        assert!(widths.windows(2).any(|w| w[0] != w[1]), "proportional: {widths:?}");
    }
}

/// The `/Widths` of the page's Type 3 fallback font, for its Cyrillic letters.
fn fallback_widths(doc: &Document) -> Vec<f64> {
    let p = kition_pdf_model::pages(doc).swap_remove(0);
    let res = doc.resolve(p.dict.get(b"Resources").unwrap());
    let fonts = doc.resolve(res.as_dict().unwrap().get(b"Font").unwrap());
    let font = doc.resolve(fonts.as_dict().unwrap().get(b"PCJp").unwrap());
    let font = font.as_dict().unwrap();
    let widths = doc.resolve(font.get(b"Widths").unwrap()).as_array().unwrap().iter().filter_map(|w| w.as_f64()).collect::<Vec<_>>();
    // "София 2027": the first five codes are the letters.
    widths[..5].to_vec()
}

#[test]
fn japanese_paragraph_keeps_ideographic_spaces() {
    if without_kition_fonts("japanese_paragraph_keeps_ideographic_spaces", &[Script("Jpan")]) {
        return;
    }
    let mut doc = text_page("BT /F1 12 Tf 72 700 Td (Original paragraph) Tj ET");
    let replacement = "　見本商会　　御中　";
    let style = text::BlockStyle { width: Some(400.0), ..Default::default() };
    text::rewrite_block(&mut doc, 0, 0, Some(replacement), &style).unwrap();
    let reopened = reopen(&doc);
    let lines = text::text_lines(&reopened, 0).unwrap();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, replacement);
    assert_eq!(text::text_blocks(&reopened, 0).unwrap()[0].text, replacement);
    // Restyling the saved paragraph without new text must also preserve its spacing.
    let mut doc = reopened;
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { size: Some(14.0), ..style }).unwrap();
    assert_eq!(text::text_lines(&reopen(&doc), 0).unwrap()[0].text, replacement);
}

/// Without kition-resources there is no Japanese face: editing in Japanese is a clear error that
/// leaves the page untouched, never a panic; Latin edits work as before.
#[test]
fn japanese_edit_without_kition_fonts_is_a_clear_error() {
    let mut doc = text_page("BT /F2 12 Tf 72 700 Td (ab) Tj ET");
    let before = page_content_bytes(&doc, 0);
    let line = text::replace_line(&mut doc, 0, 0, "日本語の文字");
    let block = text::replace_block(&mut doc, 0, 0, "日本語の文字");
    if kition_pdf_fonts::document_japanese_font().is_some() {
        eprintln!("built with kition-resources: the Japanese edits succeed (checked by the tests above)");
        assert!(line.is_ok() && block.is_ok());
        return;
    }
    for result in [line.map(|_| ()), block.map(|_| ())] {
        let Err(EditError::Invalid(msg)) = result else { panic!("expected a clear error, got {result:?}") };
        assert!(msg.contains("Japanese fallback font") && msg.contains("KITION_RESOURCES_DIR"), "{msg}");
    }
    assert_eq!(page_content_bytes(&doc, 0), before);
    let latin = text::replace_line(&mut doc, 0, 0, "Hello").unwrap();
    assert_eq!(text::text_lines(&reopen(&doc), 0).unwrap()[0].text, "Hello", "{latin:?}");
}
#[test]
fn font_descriptor_style_is_exposed_even_with_a_neutral_name() {
    let doc = descriptor_text_page();
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.len(), 1);
    assert!(lines[0].bold && lines[0].italic, "{:?}", lines[0]);
    let blocks = text::text_blocks(&doc, 0).unwrap();
    assert!(blocks[0].bold && blocks[0].italic, "{:?}", blocks[0]);
}

#[test]
fn mixed_font_runs_are_not_merged_into_one_source_style() {
    let doc = text_page("BT /F1 12 Tf 72 700 Td (Regular) Tj /F2 12 Tf 150 700 Td (Subset) Tj ET");
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.len(), 2);
    assert_ne!(lines[0].font, lines[1].font);
}

#[test]
fn missing_glyphs_preserve_source_style_in_fallback() {
    let mut doc = descriptor_text_page();
    let result = text::replace_line(&mut doc, 0, 0, "Styled €").unwrap();
    assert_eq!(result.substituted.as_deref(), Some("Helvetica-BoldOblique"));
    let bytes = page_content_bytes(&doc, 0);
    let content = String::from_utf8_lossy(&bytes);
    assert!(content.contains("/PCEdHelveticaBoldOblique 12 Tf"), "{content}");
}

#[test]
fn text_lines_are_found_and_replaced_in_place() {
    let mut doc =
        text_page("BT /F1 12 Tf 72 700 Td (Hello) Tj 40 0 Td [(wor) -20 (ld)] TJ 0 -20 Td (Second line) Tj ET BT /F2 10 Tf 72 600 Td (ab) Tj ET");
    let lines = text::text_lines(&doc, 0).unwrap();
    let texts: Vec<&str> = lines.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(texts, ["Hello world", "Second line", "ab"]);
    assert!((lines[0].rect[0] - 72.0).abs() < 0.01 && lines[0].rect[1] < 700.0 && lines[0].rect[3] > 700.0, "{:?}", lines[0].rect);
    assert!((lines[0].size - 12.0).abs() < 1e-9 && lines[0].base_font == "Helvetica");
    let second = lines[1].rect;
    let r = text::replace_line(&mut doc, 0, 0, "Goodbye, café").unwrap();
    assert_eq!(r.substituted, None);
    let doc = reopen(&doc);
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines[0].text, "Goodbye, café");
    assert_eq!(lines[1].text, "Second line");
    assert_eq!(lines[1].rect, second);
}

/// A page whose content is one stream in three pieces, split between tokens: a marked-content
/// dictionary closes at the start of the middle piece, and the `TJ` array that ends it is shown
/// by the operator that starts the last one.
fn split_streams_page() -> Document {
    let piece = |s: &str| format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len());
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents [4 0 R 5 0 R 6 0 R] /Resources << /Font << /F1 7 0 R >> >> >>".into(),
        piece("/P << /MCID 0"),
        piece(">> BDC BT /F1 12 Tf 72 700 Td (Target) Tj 0 -20 Td [(After) -20 (wards)]"),
        piece("TJ ET EMC"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    document_of(&objs)
}

/// A file of the objects `objs`, numbered from 1; the first is its catalogue.
fn document_of(objs: &[String]) -> Document {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

/// A string one stream ends with and the next one shows is on the page: the text as it reads left
/// it out, and with it a document exported from the page.
#[test]
fn text_shown_across_two_streams_is_read() {
    let blocks = text::reading_blocks(&split_streams_page(), 0).unwrap();
    assert_eq!(blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["Target Afterwards"]);
}

/// The pieces of a line are read from left to right in whatever order the page draws them; an
/// accent drawn over the letter before it stays after it.
#[test]
fn pieces_of_a_line_drawn_backwards_are_read_in_their_order() {
    let read = |content: &str| {
        let doc = document_of(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
            "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /UniGB-UCS2-H /DescendantFonts [7 0 R] >>".into(),
            "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Any-Light /DW 500 /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> >>".into(),
        ]);
        text::reading_blocks(&doc, 0).unwrap().into_iter().map(|b| b.text).collect::<Vec<_>>()
    };
    // `I` is 3.3 points wide at 12 points, `i` 2.7.
    assert_eq!(read("BT /F1 12 Tf 75.3 700 Td (i) Tj -3.3 0 Td (I) Tj ET"), ["Ii"]);
    assert_eq!(read("BT /F1 12 Tf 84 700 Td (c) Tj -5.5 0 Td (b) Tj -5 0 Td (a) Tj 17 0 Td (d) Tj ET"), ["abcd"]);
    assert_eq!(read("BT /F1 12 Tf 78.5 700 Td (i) Tj -6.1 0 Td (I) Tj ET"), ["I i"], "with the space between them");
    assert_eq!(read("BT /F1 12 Tf 75.3 700 Td [(i) 497 (I)] TJ ET"), ["Ii"], "in one operator");
    assert_eq!(read("BT /F1 12 Tf 84 700 Td [(c) 958 (b) 973 (a) -861 (d)] TJ ET"), ["abcd"]);
    assert_eq!(read("BT /F1 12 Tf 78.5 700 Td [(i) 730 (I)] TJ ET"), ["I i"]);
    assert_eq!(read("BT /F1 12 Tf 75.3 700 Td [0 (i) 497 0 (I) 0] TJ ET"), ["Ii"], "moves by nothing");
    assert_eq!(read("BT /F1 12 Tf 72 700 Td [(A) -667 (C) 1389 (B)] TJ ET"), ["ABC"], "a gap filled afterwards");
    assert_eq!(read("BT /F1 12 Tf 84 700 Td [(W) 900 900 (I)] TJ ET"), ["I W"], "two moves back, neither past the letter alone");
    assert_eq!(read("BT /F1 12 Tf 84 700 Td [300 (i) 944 (H)] TJ ET"), ["Hi"], "a move before the first letter");
    assert_eq!(read("BT /F1 12 Tf 72 700 Td [(B) -111 -111 (g) 778 (i)] TJ ET"), ["Big"], "two moves on that leave room for a letter");
    assert_eq!(read("BT /F1 12 Tf 90 Tz 72 700 Td [(B) -111 -111 (g) 778 (i)] TJ ET"), ["Big"], "in letters set narrower");
    assert_eq!(read("BT /F1 12 Tf 110 Tz 72 700 Td [(B) -190 (g) 746 (i)] TJ ET"), ["Big"], "and wider");
    assert_eq!(read("BT /F1 12 Tf 72 700 Td [(A) -667 (C)] TJ [1389 (B)] TJ ET"), ["ABC"], "a gap another operator fills");
    // A long line, each of whose pieces is drawn before the last: it is put in order once.
    let digits: String = (0..20_000).map(|n| char::from(b'0' + (n % 7) as u8)).collect();
    let drawn: String = digits.chars().map(|digit| format!("({digit}) Tj -5.2 0 Td ")).collect();
    assert_eq!(read(&format!("BT /F1 12 Tf 140000 700 Td {drawn}ET")), [digits.chars().rev().collect::<String>()]);
    // An accent starts at most of its letter's left, or a little: it is over the letter all the same.
    for back in [0.7, 2.1] {
        let content = format!("BT /F1 12 Tf 72 700 Td (i) Tj -{back} 0 Td (\\264) Tj {:.1} 0 Td (t) Tj ET", back + 3.0);
        assert_eq!(read(&content), ["i\u{B4}t"], "{back} to the left");
        let content = format!("BT /F1 12 Tf 75.5 700 Td (n) Tj -3.5 0 Td (i) Tj -{back} 0 Td (\\264) Tj ET");
        assert_eq!(read(&content), ["i\u{B4}n"], "{back} to the left, before a letter drawn first");
    }
    // An accent drawn after the letters that follow its own.
    assert_eq!(read("BT /F1 12 Tf 72 700 Td (i) Tj 3 0 Td (t) Tj -3.7 0 Td (\\264) Tj ET"), ["i\u{B4}t"]);
    assert_eq!(read("BT /F1 12 Tf 75 700 Td (t) Tj -3 0 Td (i) Tj 0.5 0 Td (\\264) Tj ET"), ["i\u{B4}t"], "over a part of the next one too");
    let two = "BT /F1 12 Tf 72 700 Td (i) Tj 2.664 0 Td (j) Tj -4.146 0 Td (^) Tj 2.664 0 Td (^) Tj ET";
    assert_eq!(read(two), ["i^j^"], "two that touch, each over its own");
    // Letters read from right to left stay as they are drawn.
    assert_eq!(read("BT /F2 12 Tf 84 700 Td <05D0> Tj -5.9 0 Td <05D1> Tj ET"), ["\u{5D0}\u{5D1}"]);
    assert_eq!(read("BT /F1 12 Tf 72 700 Td [(A) 120 (V) -20 (A) -400 (V)] TJ ET"), ["AVA V"]);
}

/// A piece in another font that is drawn after the line it stands in was read after all of the line,
/// whose gap for it read as a space.
#[test]
fn a_line_is_parted_where_a_piece_of_another_font_stands_in_it() {
    let read = |content: &str| {
        let doc = document_of(&[
            "<< /Type /Catalog /Pages 2 0 R >>".into(),
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R >> >> >>".into(),
            format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into(),
        ]);
        let of = |b: text::TextBlock| (b.text, b.rect[0].round() as i64, b.rect[2].round() as i64);
        text::reading_blocks(&doc, 0).unwrap().into_iter().map(of).collect::<Vec<_>>()
    };
    let of = |parts: &[(&str, i64, i64)]| parts.iter().map(|(text, from, to)| ((*text).to_owned(), *from, *to)).collect::<Vec<_>>();
    // `$` is 6.7 points wide at 12 points, `100` 23.4 at 14.
    let price = "BT /F1 12 Tf 72 700 Td ($) Tj 34 0 Td (/mo) Tj ET";
    assert_eq!(read(price), of(&[("$ /mo", 72, 126)]), "a gap nothing stands in");
    let bold = |x: f64, y: f64, text: &str| format!("{price} BT /F2 14 Tf {x} {y} Td ({text}) Tj ET");
    let parted = [("$", 72, 79), ("/mo", 106, 126), ("100", 81, 104)];
    assert_eq!(read(&bold(81.0, 700.0, "100")), of(&parted));
    assert_eq!(read(&bold(81.0, 701.5, "100")), of(&[parted[0], parted[1], ("100", 81, 104)]), "a little higher");
    assert_eq!(read(&bold(81.0, 712.0, "100"))[0].0, "$ /mo", "on another line");
    assert_eq!(read(&bold(81.0, 700.0, "10000"))[0].0, "$ /mo", "wider than the gap");
    // In one operator, with more than one gap, and one that stays a space.
    let row = "BT /F1 12 Tf 72 700 Td [(A) -2000 (B) -2000 (C) -500 (D)] TJ ET BT /F2 12 Tf 84 700 Td (x) Tj 32 0 Td (y) Tj ET";
    let texts: Vec<String> = read(row).into_iter().map(|part| part.0).collect();
    assert_eq!(texts, ["A", "B", "C D", "x", "y"]);
    // A narrow letter before the gap is no piece in it, and a font may be set below zero and mirrored.
    assert_eq!(read("BT /F1 12 Tf 40 Tz 72 700 Td [(i) -1000 (n)] TJ ET")[0].0, "i n");
    let mirrored = "BT /F1 -12 Tf -100 Tz 72 700 Td [(A) -1000 (B)] TJ ET BT /F2 12 Tf 84 700 Td (x) Tj ET";
    let mut letters: Vec<char> = read(mirrored).into_iter().flat_map(|part| part.0.chars().collect::<Vec<_>>()).filter(|c| *c != ' ').collect();
    letters.sort_unstable();
    assert_eq!(letters, ['A', 'B', 'x']);
    // Two lines of many pieces, each in the gaps of the other.
    let pieces = |from: usize, font: &str| {
        let shown: String = (0..5000).map(|_| "[(a) -2000] TJ ").collect();
        format!("BT /{font} 12 Tf {from} 700 Td {shown} ET ")
    };
    assert_eq!(read(&format!("{}{}", pieces(72, "F1"), pieces(87, "F2"))).len(), 10_000);
    // Many lines and pieces are looked through once.
    let many: String = (0..4000)
        .map(|n| format!("BT /F1 12 Tf {} 700 Td (a) Tj 30 0 Td (b) Tj ET BT /F2 12 Tf {} 700 Td (c) Tj ET ", n * 50, n * 50 + 15))
        .collect();
    assert_eq!(read(&many).len(), 12_000);
}

/// The pieces of a page with the content `content`, whose fonts are Helvetica, its bold, and a Chinese one
/// that names a predefined CMap: the text of each, and whether it goes on with the one before.
fn pieces_of(content: &str) -> Vec<TextPiece> {
    let doc = document_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R /F2 6 0 R /F3 7 0 R >> >> >>".into(),
        stream("", content),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /UniGB-UCS2-H /DescendantFonts [8 0 R] >>".into(),
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Any-Light /DW 500 /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> >>"
            .into(),
    ]);
    reading_pieces(&doc, 0).unwrap()
}

/// What is exported is read as the lines are: across the streams of a page, from left to right in whatever
/// order it is drawn, parted around the pieces of other lines and at wide spaces, and through forms.
#[test]
fn the_pieces_of_a_page_are_read_in_their_order() {
    let texts = |pieces: &[TextPiece]| -> Vec<String> { pieces.iter().map(|piece| piece.text.clone()).collect() };
    let read = |content: &str| texts(&pieces_of(content));
    assert_eq!(texts(&reading_pieces(&split_streams_page(), 0).unwrap()), ["Target", "Afterwards"]);
    for (content, text) in [
        ("75.3 700 Td (i) Tj -3.3 0 Td (I) Tj", "Ii"),
        ("84 700 Td (c) Tj -5.5 0 Td (b) Tj -5 0 Td (a) Tj 17 0 Td (d) Tj", "abcd"),
        ("78.5 700 Td (i) Tj -6.1 0 Td (I) Tj", "I i"),
        ("84 700 Td [(c) 958 (b) 973 (a) -861 (d)] TJ", "abcd"),
        ("72 700 Td [(A) -667 (C) 1389 (B)] TJ", "ABC"),
        ("72 700 Td [(A) -667 (C)] TJ [1389 (B)] TJ", "ABC"),
        ("110 Tz 72 700 Td [(B) -190 (g) 746 (i)] TJ", "Big"),
        ("72 700 Td (i) Tj 3 0 Td (t) Tj -3.7 0 Td (\\264) Tj", "i\u{B4}t"),
        ("72 700 Td (i) Tj 2.664 0 Td (j) Tj -4.146 0 Td (^) Tj 2.664 0 Td (^) Tj", "i^j^"),
        ("72 700 Td [(A) 120 (V) -20 (A) -400 (V)] TJ", "AVA V"),
        ("40 Tz 72 700 Td [(i) -1000 (n)] TJ", "i n"),
    ] {
        assert_eq!(read(&format!("BT /F1 12 Tf {content} ET")), [text], "{content}");
    }
    assert_eq!(read("BT /F3 12 Tf 84 700 Td <05D0> Tj -5.9 0 Td <05D1> Tj ET"), ["\u{5D0}\u{5D1}"], "as it is drawn, from right to left");
    // A wide space parts a text, whose parts say that they are of one; a piece that stands in it parts two.
    let parts = |content: &str| {
        let of = |piece: TextPiece| (piece.text, piece.rect[0].round() as i64, piece.rect[2].round() as i64, piece.goes_on);
        pieces_of(content).into_iter().map(of).collect::<Vec<_>>()
    };
    let of = |parts: &[(&str, i64, i64, bool)]| parts.iter().map(|(text, from, to, on)| ((*text).to_owned(), *from, *to, *on)).collect::<Vec<_>>();
    let price = "BT /F1 12 Tf 72 700 Td ($) Tj 34 0 Td (/mo) Tj ET";
    assert_eq!(parts(price), of(&[("$", 72, 79, false), ("/mo", 106, 126, true)]));
    let filled = format!("{price} BT /F2 14 Tf 81 700 Td (100) Tj ET");
    assert_eq!(parts(&filled), of(&[("$", 72, 79, false), ("/mo", 106, 126, false), ("100", 81, 104, false)]));
    let row = "BT /F1 12 Tf 72 700 Td [(A) -2000 (B) -2000 (C) -500 (D)] TJ ET BT /F2 12 Tf 84 700 Td (x) Tj 32 0 Td (y) Tj ET";
    assert_eq!(read(row), ["A", "B", "C D", "x", "y"]);
    // Chinese characters that stand apart one by one are a line; words, and one far from the next, are not.
    let spaced = |spaces: [i64; 4]| {
        let [a, b, c, d] = spaces;
        read(&format!("BT /F3 12 Tf 72 700 Td [<5F20> {a} <4E00> {b} <4E00> {c} <5F204E00> {d} <5F204E00>] TJ ET"))
    };
    let (one, two) = ("\u{4E00}", "\u{5F20}\u{4E00}");
    assert_eq!(spaced([-1500, -1500, 0, 0]), [format!("\u{5F20} {one} {one}{two}{two}")]);
    assert_eq!(spaced([-1500, -3500, -1500, -1500]), [format!("\u{5F20} {one}"), format!("{one} {two}"), two.to_owned()]);
    // Every piece stands in the line it reads along, however that is turned.
    for (matrix, turn) in [("1 0 0 1", 0), ("0 1 -1 0", 9_000), ("-1 0 0 -1", 18_000), ("0 -1 1 0", 27_000), ("0.8 0.6 -0.6 0.8", 3_687)] {
        let pieces = pieces_of(&format!("BT /F1 12 Tf {matrix} 300 400 Tm (One) Tj /F2 12 Tf 25 0 Td (two) Tj ET"));
        assert_eq!(texts(&pieces), ["One", "two"]);
        assert!(pieces.iter().all(|piece| piece.turn == turn), "{pieces:?}");
        let [one, two] = &pieces[..] else { panic!("{pieces:?}") };
        assert!((one.baseline - two.baseline).abs() < 0.05 && (two.rect[0] - one.rect[0] - 25.0).abs() < 0.05, "{matrix}: {pieces:?}");
        assert!(one.rect[1] < one.baseline && one.baseline < one.rect[3], "{matrix}: {pieces:?}");
    }
    let doc = page_of_a_font_without_a_unicode_map();
    assert_eq!(texts(&reading_pieces(&doc, 0).unwrap()), ["Latin", "\u{5F20}\u{4E00}", "\u{4E8C}"]);
}

/// A page with a line in Helvetica, one in a font that names a predefined CMap and has no
/// `ToUnicode` map, and one more of that font drawn by a form.
fn page_of_a_font_without_a_unicode_map() -> Document {
    let stream = |dict: &str, s: &str| format!("<< {dict} /Length {} >>\nstream\n{s}\nendstream", s.len());
    let fonts = "/Resources << /Font << /F1 5 0 R /F2 6 0 R >> /XObject << /Fm 8 0 R >> >>";
    document_of(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R {fonts} >>"),
        stream("", "BT /F1 12 Tf 72 700 Td (Latin) Tj ET BT /F2 12 Tf 72 600 Td <5F204E00> Tj ET /Fm Do"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
        "<< /Type /Font /Subtype /Type0 /BaseFont /Any-Light /Encoding /UniGB-UCS2-H /DescendantFonts [7 0 R] >>".into(),
        "<< /Type /Font /Subtype /CIDFontType0 /BaseFont /Any-Light /CIDSystemInfo << /Registry (Adobe) /Ordering (GB1) /Supplement 4 >> >>".into(),
        stream(&format!("/Type /XObject /Subtype /Form /BBox [0 0 600 800] {fonts}"), "BT /F2 12 Tf 72 500 Td <4E8C> Tj ET"),
    ])
}

/// The lines in such a font were dropped as empty: from the list of lines, and without a word from
/// a document exported from the page.
#[test]
fn lines_of_a_font_without_a_unicode_map_are_read() {
    let doc = page_of_a_font_without_a_unicode_map();
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Latin", "\u{5F20}\u{4E00}"]);
    assert!(lines.iter().all(|l| l.decodable));
    let blocks = text::reading_blocks(&doc, 0).unwrap();
    assert_eq!(blocks.iter().map(|b| b.text.as_str()).collect::<Vec<_>>(), ["Latin", "\u{5F20}\u{4E00}", "\u{4E8C}"]);
}

/// Such a line keeps the codes of what stays when it is edited.
#[test]
fn a_line_of_a_font_without_a_unicode_map_is_edited_in_its_own_codes() {
    let mut doc = page_of_a_font_without_a_unicode_map();
    let edit = text::replace_line(&mut doc, 0, 1, "\u{4E00}\u{5F20}\u{4E00}").unwrap();
    assert_eq!(edit.substituted, None);
    let doc = reopen(&doc);
    assert_eq!(text::text_lines(&doc, 0).unwrap()[1].text, "\u{4E00}\u{5F20}\u{4E00}");
}

/// The page's pieces joined back into one stream: every operator must still have its operands.
fn assert_split_tokens_kept(doc: &Document, new_text: &str) {
    let joined = streams(doc, 0).join("\n");
    assert!(joined.contains(new_text) && !joined.contains("Target"), "{joined}");
    assert!(joined.contains("[(After) -20 (wards)]"), "the text after the line is gone: {joined}");
    for op in kition_pdf_content::parse(joined.as_bytes()).ops {
        let want = match op.op.as_slice() {
            b"BDC" => 2,
            b"TJ" => 1,
            _ => continue,
        };
        assert_eq!(op.operands.len(), want, "{} lost its operands: {joined}", String::from_utf8_lossy(&op.op));
    }
}

#[test]
fn editing_text_keeps_the_tokens_a_stream_shares_with_its_neighbours() {
    let mut doc = split_streams_page();
    assert_eq!(text::text_lines(&doc, 0).unwrap()[0].text, "Target");
    text::replace_line(&mut doc, 0, 0, "Edited").unwrap();
    assert_split_tokens_kept(&reopen(&doc), "Edited");
    // A paragraph rewrite: "Target" and the line after it (split across pieces) are one
    // paragraph, rewritten whole without stray tokens.
    let mut doc = split_streams_page();
    assert_eq!(text::text_blocks(&doc, 0).unwrap().len(), 1);
    text::replace_block(&mut doc, 0, 0, "Rewrapped").unwrap();
    let (joined, ops) = joined_ops(&reopen(&doc));
    assert!(joined.contains("Rewrapped") && !joined.contains("Target") && !joined.contains("wards"), "{joined}");
    assert!(ops.iter().find(|o| o.is("BDC")).is_some_and(|o| o.operands.len() == 2), "{joined}");
}

/// The operators of the page's pieces joined back into one stream, each checked for operands.
fn joined_ops(doc: &Document) -> (String, Vec<kition_pdf_content::Op>) {
    let joined = streams(doc, 0).join("\n");
    let ops = kition_pdf_content::parse(joined.as_bytes());
    assert_eq!(ops.skipped, 0, "stray tokens: {joined}");
    (joined, ops.ops)
}

#[test]
fn a_line_whose_operator_starts_the_next_stream_can_be_edited() {
    // `[(After) -20 (wards)]` ends one piece and its `TJ` starts the next.
    let doc = split_streams_page();
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Target", "Afterwards"]);
    assert!(lines[1].rect[1] < lines[0].rect[1] && lines[1].rect[2] > lines[1].rect[0] + 40.0, "{:?}", lines[1].rect);

    // Retyping it replaces the operator whole, in both pieces it spans.
    let mut doc = split_streams_page();
    text::replace_line(&mut doc, 0, 1, "Later").unwrap();
    let doc = reopen(&doc);
    let (joined, ops) = joined_ops(&doc);
    assert!(!joined.contains("After") && !joined.contains("wards") && joined.contains("Target"), "{joined}");
    assert!(ops.iter().filter(|o| o.is("TJ")).count() == 0, "{joined}");
    assert!(ops.iter().find(|o| o.is("BDC")).is_some_and(|o| o.operands.len() == 2), "{joined}");
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Target", "Later"]);
    // The pieces stay pieces: the first is untouched, the marked content still closes.
    let pieces = streams(&doc, 0);
    assert_eq!(pieces.len(), 3);
    assert_eq!(pieces[0].trim(), "/P << /MCID 0");
    assert!(pieces[2].contains("EMC") && !pieces[2].contains("TJ"), "{pieces:?}");

    // As a paragraph with the line before it: both lines are rewritten.
    let mut doc = split_streams_page();
    let blocks = text::text_blocks(&doc, 0).unwrap();
    let last = blocks.iter().position(|b| b.text.contains("Afterwards")).unwrap();
    text::replace_block(&mut doc, 0, last, "Rewrapped").unwrap();
    let doc = reopen(&doc);
    let (joined, ops) = joined_ops(&doc);
    assert!(!joined.contains("wards") && joined.contains("Rewrapped"), "{joined}");
    assert!(ops.iter().find(|o| o.is("BDC")).is_some_and(|o| o.operands.len() == 2), "{joined}");
    assert!(text::text_lines(&doc, 0).unwrap().iter().any(|l| l.text == "Rewrapped"));
}

#[test]
fn win_ansi_high_glyphs_use_helvetica_not_the_fallback_font() {
    // š ž Š Ž Œ Ÿ ƒ † ‰ (WinAnsi 0x80–0x9F) are standard-font glyphs: no Type3 fallback.
    let text = "Šumava žaba œuvre Ÿ ƒ † ‰ €";
    let mut doc = text_page("BT /F2 10 Tf 72 600 Td (ab) Tj ET");
    let r = text::replace_line(&mut doc, 0, 0, text).unwrap();
    assert_eq!(r.substituted.as_deref(), Some("Helvetica"));
    let lines = text::text_lines(&reopen(&doc), 0).unwrap();
    assert_eq!((lines[0].text.as_str(), lines[0].base_font.as_str()), (text, "Helvetica"));
    let mut doc = text_page("BT /F2 10 Tf 72 600 Td (ab) Tj ET");
    let r = text::replace_block(&mut doc, 0, 0, text).unwrap();
    assert!(r.substituted.as_deref().is_none_or(|s| !s.contains("Type3")), "{:?}", r.substituted);
    let lines = text::text_lines(&reopen(&doc), 0).unwrap();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>().join(" "), text);
}

#[test]
fn a_font_change_keeps_each_runs_rendering_mode() {
    // Read the modes back from the page, including the state inherited across text objects.
    let modes = |doc: &Document| {
        let mut mode = 0;
        let mut stack = Vec::new();
        let mut shown = Vec::new();
        for op in kition_pdf_content::parse(&page_content_bytes(&reopen(doc), 0)).ops {
            match op.op.as_slice() {
                b"q" => stack.push(mode),
                b"Q" => mode = stack.pop().unwrap(),
                b"Tr" => mode = op.operands[0].as_int().unwrap(),
                b"Tj" | b"TJ" => {
                    let parts = op.operands[0].as_array().unwrap_or(&op.operands);
                    for s in parts.iter().filter_map(Object::as_string) {
                        shown.extend(s.bytes.iter().filter(|b| **b != b' ').map(|b| (*b, mode)));
                    }
                }
                _ => {}
            }
        }
        shown
    };
    let mut line = text_page("BT /F2 10 Tf 72 600 Td 3 Tr (a) Tj 0 Tr (b) Tj ET BT /F1 12 Tf 72 400 Td (Z) Tj ET");
    assert!(text::replace_line(&mut line, 0, 0, "abc").unwrap().substituted.is_some());
    assert_eq!(modes(&line), [(b'a', 3), (b'b', 0), (b'c', 0), (b'Z', 0)]);

    for family in [Some((added::Family::Times, false, false)), None] {
        let mut block = text_page("BT /F1 10 Tf 72 600 Td 3 Tr (a) Tj 0 Tr (b ) Tj 1 Tr (c) Tj 2 Tr (d) Tj ET");
        let style = text::BlockStyle { family, width: Some(11.0), ..Default::default() };
        text::rewrite_block(&mut block, 0, 0, None, &style).unwrap();
        assert_eq!(modes(&block), [(b'a', 3), (b'b', 0), (b'c', 1), (b'd', 2)]);
    }
}

#[test]
fn missing_glyphs_substitute_helvetica_and_impossible_text_is_refused() {
    let mut doc = text_page("BT /F2 10 Tf 72 600 Td (ab) Tj ET");
    // "c" has no glyph in the subset: Helvetica takes over for this line.
    let r = text::replace_line(&mut doc, 0, 0, "abc").unwrap();
    assert_eq!(r.substituted.as_deref(), Some("Helvetica"));
    let doc2 = reopen(&doc);
    let lines = text::text_lines(&doc2, 0).unwrap();
    assert_eq!((lines[0].text.as_str(), lines[0].base_font.as_str()), ("abc", "Helvetica"));
    // Neither the standard font nor the kition-resources Japanese faces have this emoji.
    let mut doc = text_page("BT /F1 12 Tf 72 700 Td (Hello) Tj ET");
    assert!(text::replace_line(&mut doc, 0, 0, "\u{1f4a9}").is_err());
    assert!(text::replace_line(&mut doc, 0, 5, "x").is_err(), "no such line");
}

#[test]
fn paragraphs_are_found_and_rewrapped() {
    let mut doc = text_page(
        "BT 0 0 1 rg /F1 10 Tf 12 TL 72 700 Td (The quick brown fox) Tj T* (jumps over the) Tj T* (lazy dog.) Tj ET \
         BT /F1 10 Tf 72 600 Td (Next paragraph) Tj ET",
    );
    let blocks = text::text_blocks(&doc, 0).unwrap();
    let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts, ["The quick brown fox jumps over the lazy dog.", "Next paragraph"]);
    assert_eq!(blocks[0].lines, [0, 1, 2]);
    let width = blocks[0].rect[2] - blocks[0].rect[0];
    let next = blocks[1].rect;
    let long = "Kition PDF rewraps a paragraph to its own width when its text changes, keeping the font, size, colour and line spacing.";
    assert_eq!(text::replace_block(&mut doc, 0, 0, long).unwrap().substituted, None);
    let doc = reopen(&doc);
    let lines = text::text_lines(&doc, 0).unwrap();
    let blocks = text::text_blocks(&doc, 0).unwrap();
    assert_eq!(blocks[0].text, long);
    assert!(blocks[0].lines.len() > 3, "more lines: {}", blocks[0].lines.len());
    for i in &blocks[0].lines {
        assert!(lines[*i].rect[2] - lines[*i].rect[0] <= width + 1.0, "line {} fits", lines[*i].text);
    }
    // Same left edge, same spacing (12 pt).
    assert!((lines[0].rect[0] - 72.0).abs() < 0.01);
    let spacing = lines[blocks[0].lines[0]].origin_baseline() - lines[blocks[0].lines[1]].origin_baseline();
    assert!((spacing - 12.0).abs() < 0.01, "{spacing}");
    // The next paragraph is untouched, and the new text is blue like the old.
    assert_eq!(blocks[1].text, "Next paragraph");
    assert_eq!(blocks[1].rect, next);
    let content = String::from_utf8_lossy(&page_content_bytes(&doc, 0)).into_owned();
    assert!(content.contains("0 0 1 rg"), "{content}");
    // Shorter text: fewer lines.
    let mut doc = doc;
    text::replace_block(&mut doc, 0, 0, "Short.").unwrap();
    let blocks = text::text_blocks(&doc, 0).unwrap();
    assert_eq!((blocks[0].text.as_str(), blocks[0].lines.len()), ("Short.", 1));
}

fn page_content_bytes(doc: &Document, page: usize) -> Vec<u8> {
    let p = kition_pdf_model::pages(doc).swap_remove(page);
    let c = p.dict.get(b"Contents").unwrap();
    match &*doc.resolve(c) {
        kition_pdf_cos::Object::Stream(s) => s.decoded().unwrap(),
        kition_pdf_cos::Object::Array(a) => a
            .iter()
            .flat_map(|x| match &*doc.resolve(x) {
                kition_pdf_cos::Object::Stream(s) => s.decoded().unwrap(),
                _ => Vec::new(),
            })
            .collect(),
        _ => Vec::new(),
    }
}

/// A page drawing image XObject /Im0 at 100,100 size 200 × 100 (pixels 4 × 2).
fn image_page() -> Document {
    let content = "q 200 0 0 100 100 100 cm /Im0 Do Q BT /F1 12 Tf 72 700 Td (Caption) Tj ET";
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> /XObject << /Im0 6 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{content}\nendstream", content.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /XObject /Subtype /Image /Width 4 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8 /Length 8 >>\nstream\n\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\u{0}\nendstream".into(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

fn close(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-6)
}

#[test]
fn page_images_move_turn_replace_and_delete() {
    let mut doc = image_page();
    let imgs = images::page_images(&doc, 0).unwrap();
    assert_eq!(imgs.len(), 1);
    assert!(close(imgs[0].rect, [100.0, 100.0, 300.0, 200.0]), "{:?}", imgs[0].rect);
    assert_eq!((imgs[0].width, imgs[0].height, imgs[0].name.as_str()), (4, 2, "Im0"));
    // Move and resize.
    let t = images::rect_to_rect(imgs[0].rect, [50.0, 400.0, 150.0, 450.0]);
    images::change_image(&mut doc, 0, 0, &images::ImageChange::Transform(t)).unwrap();
    let doc = reopen(&doc);
    let r = images::page_images(&doc, 0).unwrap()[0].rect;
    assert!(close(r, [50.0, 400.0, 150.0, 450.0]), "{r:?}");
    // A quarter turn about the centre: 100 × 50 becomes 50 × 100 around (100, 425).
    let mut doc = doc;
    let t = images::turn_about_centre(r, 1, false, false);
    images::change_image(&mut doc, 0, 0, &images::ImageChange::Transform(t)).unwrap();
    let r = images::page_images(&doc, 0).unwrap()[0].rect;
    assert!(close(r, [75.0, 375.0, 125.0, 475.0]), "{r:?}");
    // The text after it is untouched.
    assert_eq!(text::text_lines(&doc, 0).unwrap()[0].text, "Caption");
    // Replace with another image object, in the same place.
    let mut d = kition_pdf_cos::Dict::new();
    for (k, v) in [
        (&b"Type"[..], kition_pdf_cos::Object::name("XObject")),
        (b"Subtype", kition_pdf_cos::Object::name("Image")),
        (b"Width", kition_pdf_cos::Object::Int(1)),
        (b"Height", kition_pdf_cos::Object::Int(1)),
    ] {
        d.set(k.to_vec(), v);
    }
    let other = doc.add(kition_pdf_cos::Object::Stream(kition_pdf_cos::Stream::from_raw(d, vec![0])));
    images::change_image(&mut doc, 0, 0, &images::ImageChange::Replace(other)).unwrap();
    let imgs = images::page_images(&doc, 0).unwrap();
    assert_eq!((imgs[0].object, imgs[0].width), (Some(other), 1));
    assert!(close(imgs[0].rect, r));
    // Delete.
    images::change_image(&mut doc, 0, 0, &images::ImageChange::Delete).unwrap();
    assert!(images::page_images(&doc, 0).unwrap().is_empty());
    assert!(images::change_image(&mut doc, 0, 0, &images::ImageChange::Delete).is_err());
}

#[test]
fn form_artwork_edits_only_the_selected_placement() {
    let mut doc = fixture(); // three pages share resources; pages 0 and 1 also share contents
    let mut form = Dict::new();
    form.set(b"Subtype".to_vec(), Object::name("Form"));
    form.set(b"BBox".to_vec(), Object::Array([10, 20, 110, 70].map(Object::Int).to_vec()));
    form.set(b"Matrix".to_vec(), Object::Array([2, 0, 0, 3, -20, -60].map(Object::Int).to_vec()));
    let artwork = doc.add(Object::Stream(Stream::flate(form, b"1 0 0 rg 10 20 100 50 re f")));
    doc.update_dict(kition_pdf_cos::ObjRef::new(6, 0), |d| {
        let mut xo = Dict::new();
        xo.set(b"Figure".to_vec(), Object::Ref(artwork));
        d.set(b"XObject".to_vec(), Object::Dict(xo));
    })
    .unwrap();
    let content = b"q 1 0 0 1 40 80 cm /Figure Do Q q 1 0 0 1 300 400 cm /Figure Do Q BT /F1 9 Tf (Caption) Tj ET";
    doc.set(kition_pdf_cos::ObjRef::new(7, 0), Object::Stream(Stream::flate(Dict::new(), content)));
    let mut doc = reopen(&doc);
    let original = doc.get(artwork);
    let imgs = images::page_images(&doc, 0).unwrap();
    assert_eq!(imgs.len(), 2);
    assert!(imgs[0].is_form);
    assert_eq!((imgs[0].width, imgs[0].height), (0, 0));
    assert!(close(imgs[0].rect, [40.0, 80.0, 240.0, 230.0]));
    let target = [60.0, 100.0, 160.0, 175.0];
    images::change_image(&mut doc, 0, 0, &images::ImageChange::Transform(images::rect_to_rect(imgs[0].rect, target))).unwrap();
    let mut doc = reopen(&doc);
    let moved = images::page_images(&doc, 0).unwrap();
    assert!(close(moved[0].rect, target));
    assert_eq!(moved[1].rect, imgs[1].rect);
    assert_eq!(images::page_images(&doc, 1).unwrap()[0].rect, imgs[0].rect);
    assert_eq!(*doc.get(artwork), *original, "the shared Form and its unknown data are untouched");
    assert_eq!(text::text_lines(&doc, 0).unwrap()[0].text, "Caption");
    let t = images::turn_about_centre(target, 1, false, false);
    images::change_image(&mut doc, 0, 0, &images::ImageChange::Transform(t)).unwrap();
    assert!(close(images::page_images(&doc, 0).unwrap()[0].rect, [72.5, 87.5, 147.5, 187.5]));
    assert!(images::change_image(&mut doc, 0, 0, &images::ImageChange::Replace(artwork)).is_err());
    images::change_image(&mut doc, 0, 0, &images::ImageChange::Delete).unwrap();
    let doc = reopen(&doc);
    assert_eq!(images::page_images(&doc, 0).unwrap().len(), 1);
    assert_eq!(images::page_images(&doc, 1).unwrap().len(), 2);
    // Invalid bounds are skipped without interpreting the Form stream.
    let mut doc = doc;
    let mut broken = (*doc.get(artwork)).clone();
    if let Object::Stream(s) = &mut broken {
        s.dict.set(b"BBox".to_vec(), Object::Array(vec![Object::Int(0)]));
    }
    doc.set(artwork, broken);
    assert!(images::page_images(&doc, 0).unwrap().is_empty());
}

#[test]
fn paragraphs_take_new_formatting() {
    let mut doc = text_page("BT /F1 10 Tf 12 TL 100 700 Td (One two three four five six seven) Tj T* (eight nine ten eleven twelve) Tj ET");
    let before = text::text_blocks(&doc, 0).unwrap()[0].clone();
    let style = text::BlockStyle {
        family: Some((added::Family::Times, true, false)),
        size: Some(12.0),
        color: Some([1.0, 0.0, 0.0]),
        align: Some(added::Align::Center),
        ..Default::default()
    };
    text::rewrite_block(&mut doc, 0, 0, None, &style).unwrap();
    let doc = reopen(&doc);
    let blocks = text::text_blocks(&doc, 0).unwrap();
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(blocks[0].text, before.text, "same words");
    assert_eq!((blocks[0].base_font.as_str(), blocks[0].size), ("Times-Bold", 12.0));
    // Centred in the paragraph's width.
    let mid = (before.rect[0] + before.rect[2]) / 2.0;
    for i in &blocks[0].lines {
        let r = lines[*i].rect;
        assert!(((r[0] + r[2]) / 2.0 - mid).abs() < 2.0, "line {:?} centred on {mid}", lines[*i].text);
    }
    assert!(String::from_utf8_lossy(&page_content_bytes(&doc, 0)).contains("1 0 0 rg"));
    // Right alignment keeps lines flush with the right edge.
    let mut doc = text_page("BT /F1 10 Tf 12 TL 100 700 Td (One two three four five six seven) Tj T* (eight nine ten eleven twelve) Tj ET");
    let right = text::text_blocks(&doc, 0).unwrap()[0].rect[2];
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { align: Some(added::Align::Right), ..Default::default() }).unwrap();
    let lines = text::text_lines(&doc, 0).unwrap();
    for l in &lines {
        assert!((l.rect[2] - right).abs() < 1.0, "{:?} ends at {} not {right}", l.text, l.rect[2]);
    }
}

#[test]
fn a_new_paragraph_colour_does_not_spill_into_the_text_after_it() {
    let mut doc = text_page("BT /F1 10 Tf 72 700 Td (First paragraph) Tj 0 -40 Td (Second paragraph) Tj ET");
    let style = text::BlockStyle { color: Some([1.0, 0.0, 0.0]), ..Default::default() };
    text::rewrite_block(&mut doc, 0, 0, None, &style).unwrap();
    let doc = reopen(&doc);
    // The fill colour in force where the second paragraph is shown (q/Q nest it).
    let ops = kition_pdf_content::parse(&page_content_bytes(&doc, 0)).ops;
    let (mut fill, mut stack) = (String::from("0 g"), Vec::new());
    for op in &ops {
        match op.op.as_slice() {
            b"q" => stack.push(fill.clone()),
            b"Q" => fill = stack.pop().unwrap_or_default(),
            b"g" | b"rg" | b"k" => fill = String::from_utf8_lossy(&kition_pdf_content::serialize_ops(std::slice::from_ref(op))).trim().to_string(),
            b"Tj" if op.operands.first().and_then(|o| o.as_string()).is_some_and(|s| s.to_text() == "Second paragraph") => break,
            _ => {}
        }
    }
    assert_eq!(fill, "0 g", "{ops:?}");
    assert_eq!(text::text_blocks(&doc, 0).unwrap()[1].text, "Second paragraph");
}

#[test]
fn a_rewritten_paragraph_keeps_its_place_in_a_shared_text_object() {
    // Three paragraphs in one BT … ET: rewriting the second keeps the order (paragraph numbers
    // and reading order) and every paragraph's position.
    let src = "BT /F1 10 Tf 72 700 Td (First paragraph) Tj 0 -40 Td (Second paragraph) Tj 0 -40 Td (Third paragraph) Tj ET";
    let mut doc = text_page(src);
    let before = text::text_blocks(&doc, 0).unwrap();
    text::replace_block(&mut doc, 0, 1, "Edited second").unwrap();
    let doc = reopen(&doc);
    let after = text::text_blocks(&doc, 0).unwrap();
    let texts: Vec<&str> = after.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts, ["First paragraph", "Edited second", "Third paragraph"]);
    assert_eq!(after[0].rect, before[0].rect);
    assert_eq!(after[2].rect, before[2].rect);
    assert!((after[1].rect[0] - before[1].rect[0]).abs() < 0.01 && (after[1].rect[1] - before[1].rect[1]).abs() < 0.01, "{:?}", after[1].rect);
}

#[test]
fn recolouring_a_paragraph_in_a_shared_text_object_keeps_order_and_nesting() {
    // Splitting the text object (to keep the order) and q … Q (to keep the colour in) together:
    // q/Q stay outside text objects, and the paragraph after it keeps the original colour.
    let src = "BT /F1 10 Tf 72 700 Td (First paragraph) Tj 0 -40 Td (Second paragraph) Tj 0 -40 Td (Third paragraph) Tj ET";
    let mut doc = text_page(src);
    let style = text::BlockStyle { color: Some([1.0, 0.0, 0.0]), ..Default::default() };
    text::rewrite_block(&mut doc, 0, 1, None, &style).unwrap();
    let doc = reopen(&doc);
    let texts: Vec<String> = text::text_blocks(&doc, 0).unwrap().into_iter().map(|b| b.text).collect();
    assert_eq!(texts, ["First paragraph", "Second paragraph", "Third paragraph"]);
    let ops = kition_pdf_content::parse(&page_content_bytes(&doc, 0)).ops;
    let (mut in_text, mut depth, mut red) = (false, 0usize, Vec::new());
    for op in &ops {
        match op.op.as_slice() {
            b"BT" => in_text = true,
            b"ET" => in_text = false,
            b"q" | b"Q" => {
                assert!(!in_text, "q/Q inside a text object: {ops:?}");
                depth = if op.is("q") { depth + 1 } else { depth.saturating_sub(1) };
            }
            b"rg" => red.push(depth),
            b"Tj" if op.operands.first().and_then(|o| o.as_string()).is_some_and(|s| s.to_text() == "Third paragraph") => {
                assert!(red.iter().all(|d| *d > depth), "red still in force for the third paragraph: {ops:?}");
            }
            _ => {}
        }
    }
    assert!(!red.is_empty(), "{ops:?}");
}

#[test]
fn justify_underline_and_spacing() {
    let src = "BT /F1 10 Tf 12 TL 100 700 Td (One two three four five six seven) Tj T* (eight nine ten eleven twelve) Tj T* (end) Tj ET";
    // Justified: every line but the last reaches the right edge.
    let mut doc = text_page(src);
    let right = text::text_blocks(&doc, 0).unwrap()[0].rect[2];
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { align: Some(added::Align::Justify), ..Default::default() }).unwrap();
    let lines = text::text_lines(&doc, 0).unwrap();
    for l in &lines[..lines.len() - 1] {
        assert!((l.rect[2] - right).abs() < 1.0, "{:?} ends at {} not {right}", l.text, l.rect[2]);
    }
    // Double line spacing, underlined.
    let mut doc = text_page(src);
    let style = text::BlockStyle { line_spacing: Some(2.0), underline: Some(true), ..Default::default() };
    text::rewrite_block(&mut doc, 0, 0, None, &style).unwrap();
    let lines = text::text_lines(&doc, 0).unwrap();
    assert!((lines[0].origin_baseline() - lines[1].origin_baseline() - 20.0).abs() < 0.01);
    let content = String::from_utf8_lossy(&page_content_bytes(&doc, 0)).into_owned();
    assert!(content.contains(" l\nS\n") || content.contains(" l S"), "{content}");
    // Character spacing widens, horizontal scale narrows.
    let mut doc = text_page("BT /F1 10 Tf 100 700 Td (Wide text) Tj ET");
    let w0 = text::text_lines(&doc, 0).unwrap()[0].rect;
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { char_spacing: Some(2.0), ..Default::default() }).unwrap();
    let w1 = text::text_lines(&doc, 0).unwrap()[0].rect;
    assert!((w1[2] - w1[0]) - (w0[2] - w0[0]) > 15.0, "{w0:?} → {w1:?}");
    let mut doc = text_page("BT /F1 10 Tf 100 700 Td (Wide text) Tj ET");
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { scale: Some(50.0), ..Default::default() }).unwrap();
    let w2 = text::text_lines(&doc, 0).unwrap()[0].rect;
    assert!(((w2[2] - w2[0]) - (w0[2] - w0[0]) / 2.0).abs() < 1.0, "{w0:?} → {w2:?}");
}

#[test]
fn a_line_drawn_twice_is_replaced_everywhere() {
    // Fake bold: a line drawn twice at the same spot (each copy its own text object). The two
    // copies group apart, but editing one replaces both — a surviving copy would show the old
    // text under the new.
    let mut doc = text_page("BT /F1 12 Tf 72 700 Td (Hello) Tj ET BT /F1 12 Tf 72 700 Td (Hello) Tj ET");
    assert_eq!(text::text_blocks(&doc, 0).unwrap().len(), 2, "the copies group apart");
    text::replace_block(&mut doc, 0, 0, "Hello world").unwrap();
    let doc = reopen(&doc);
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hello world"], "one line, replaced");
    let content = String::from_utf8_lossy(&page_content_bytes(&doc, 0)).into_owned();
    assert_eq!(content.matches("(Hello").count(), 1, "the second copy's operators are gone: {content}");
    // Copies in one text object (the matrix re-issued at the same spot) go too.
    let mut doc = text_page("BT /F1 12 Tf 1 0 0 1 72 700 Tm (Hi) Tj 1 0 0 1 72.3 700 Tm (Hi) Tj ET");
    text::replace_line(&mut doc, 0, 0, "Hey").unwrap();
    let doc = reopen(&doc);
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hey"], "one line, replaced");
    // A neighbouring line is not coincident and stays (40 pt spacing groups apart at 12 pt).
    let mut doc = text_page("BT /F1 12 Tf 72 700 Td (Hello) Tj 0 -40 Td (world) Tj ET");
    text::replace_block(&mut doc, 0, 0, "Hello there").unwrap();
    let doc = reopen(&doc);
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.iter().map(|l| l.text.as_str()).collect::<Vec<_>>(), ["Hello there", "world"]);
}

#[test]
fn paragraphs_move_and_rewrap_to_a_new_width() {
    let para = "BT /F1 10 Tf 12 TL 100 700 Td (One two three four five six seven) Tj T* (eight nine ten eleven twelve) Tj ET";
    let close = |a: f64, b: f64| (a - b).abs() < 0.5;
    // Moved 50 right and 200 down, same words and wrapping.
    let mut doc = text_page(para);
    let before = text::text_blocks(&doc, 0).unwrap()[0].clone();
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { offset: Some([50.0, -200.0]), ..Default::default() }).unwrap();
    let doc = reopen(&doc);
    let after = text::text_blocks(&doc, 0).unwrap()[0].clone();
    assert_eq!((after.text.as_str(), after.lines.len()), (before.text.as_str(), before.lines.len()));
    assert!(close(after.rect[0], before.rect[0] + 50.0) && close(after.rect[1], before.rect[1] - 200.0), "{:?} → {:?}", before.rect, after.rect);
    // Drawn at half scale: the move is still in page space.
    let mut doc = text_page(&format!("q 0.5 0 0 0.5 0 0 cm {} Q", para.replace("100 700 Td", "200 1400 Td")));
    let before = text::text_blocks(&doc, 0).unwrap()[0].clone();
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { offset: Some([30.0, 40.0]), ..Default::default() }).unwrap();
    let after = text::text_blocks(&reopen(&doc), 0).unwrap()[0].clone();
    assert!(close(after.rect[0], before.rect[0] + 30.0) && close(after.rect[1], before.rect[1] + 40.0), "{:?} → {:?}", before.rect, after.rect);
    // A narrower box rewraps into more lines that fit it; a wider one into fewer.
    let mut doc = text_page(para);
    let left = text::text_blocks(&doc, 0).unwrap()[0].rect[0];
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { width: Some(80.0), ..Default::default() }).unwrap();
    let narrow = text::text_blocks(&reopen(&doc), 0).unwrap()[0].clone();
    assert!(narrow.lines.len() > 2, "{narrow:?}");
    assert!(narrow.rect[2] <= left + 80.5, "{narrow:?}");
    let mut doc = text_page(para);
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { width: Some(400.0), ..Default::default() }).unwrap();
    assert_eq!(text::text_blocks(&reopen(&doc), 0).unwrap()[0].lines.len(), 1);
    // Untrusted numbers (the automation tools pass them through) are refused, not drawn.
    let mut doc = text_page(para);
    for style in [
        text::BlockStyle { offset: Some([f64::NAN, 0.0]), ..Default::default() },
        text::BlockStyle { offset: Some([0.0, f64::INFINITY]), ..Default::default() },
        text::BlockStyle { width: Some(f64::NAN), ..Default::default() },
    ] {
        assert!(text::rewrite_block(&mut doc, 0, 0, None, &style).is_err(), "{style:?}");
    }
    // A zero width is clamped to one character's width rather than looping or vanishing.
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { width: Some(0.0), ..Default::default() }).unwrap();
    assert_eq!(text::text_blocks(&reopen(&doc), 0).unwrap().iter().map(|b| b.text.split_whitespace().count()).sum::<usize>(), 12);
}

/// A page split into several content streams, as AutoCAD writes them: the first scales the
/// page (`0.12 0 0 0.12 0 0 cm`, no `q`), the text comes in a later one.
fn split_page(first: &str, second: &str) -> Document {
    let objs: Vec<String> = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents [4 0 R 5 0 R] /Resources << /Font << /F1 6 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{first}\nendstream", first.len()),
        format!("<< /Length {} >>\nstream\n{second}\nendstream", second.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".into(),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

#[test]
fn the_graphics_state_carries_over_between_content_streams() {
    let close = |a: f64, b: f64| (a - b).abs() < 0.5;
    // Text at (1000, 2000) in a space scaled by 0.12: on the page at (120, 240), 12 pt.
    let mut doc = split_page("0.12 0 0 0.12 0 0 cm", "BT /F1 100 Tf 1000 2000 Td (Site plan) Tj ET");
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    let l = &lines[0];
    assert!(close(l.rect[0], 120.0) && l.rect[1] > 230.0 && l.rect[3] < 260.0, "{:?}", l.rect);
    assert!(close(l.size, 12.0), "{}", l.size);
    // Editing keeps the paragraph where it was, at its size; moving it moves it in page space.
    text::rewrite_block(&mut doc, 0, 0, Some("Site plan, rev. B"), &text::BlockStyle { offset: Some([10.0, -20.0]), ..Default::default() }).unwrap();
    let after = text::text_blocks(&reopen(&doc), 0).unwrap();
    assert_eq!(after[0].text, "Site plan, rev. B");
    assert!(close(after[0].rect[0], 130.0) && close(after[0].rect[1], l.rect[1] - 20.0), "{:?}", after[0].rect);
    assert!(close(after[0].size, 12.0), "{}", after[0].size);
    // A `q` left open in one stream and closed in the next still restores the state.
    let doc = split_page("q 0.5 0 0 0.5 0 0 cm", "Q BT /F1 10 Tf 100 100 Td (Footpath) Tj ET");
    let l = &text::text_lines(&doc, 0).unwrap()[0];
    assert!(close(l.rect[0], 100.0) && close(l.size, 10.0), "{l:?}");
}

/// Page-content tools refuse text the standard fonts can't draw instead of writing `?`,
/// and leave the document untouched.
#[test]
fn page_text_the_standard_fonts_cant_draw_is_refused() {
    let mut doc = fixture();
    let before: Vec<Vec<String>> = (0..3).map(|p| streams(&reopen(&doc), p)).collect();
    let text = AddedText { rect: [72.0, 600.0, 300.0, 700.0], text: "日本語のテキスト".into(), ..AddedText::default() };
    if kition_pdf_fonts::document_japanese_font().is_some() {
        // A build with a Japanese kition-resources face draws Japanese text (on a copy of the
        // fixture, so the refusals below still start from it).
        add_content(&mut fixture(), 0, &Content::Text(text)).unwrap();
    } else {
        let err = add_content(&mut doc, 0, &Content::Text(text)).unwrap_err().to_string();
        assert!(err.contains("\"日\" (U+65E5)"), "{err}");
    }
    let hf = HeaderFooter {
        text: ["Ελληνικά".into(), String::new(), String::new(), String::new(), String::new(), String::new()],
        ..HeaderFooter::default()
    };
    assert!(add_header_footer(&mut doc, &[0, 1], &hf, true, &cx()).unwrap_err().to_string().contains("U+0395"));
    let wm = Watermark { text: "机密".into(), ..Watermark::default() };
    assert!(add_watermark(&mut doc, &[0], &wm, true).unwrap_err().to_string().contains("U+673A"));
    let after: Vec<Vec<String>> = (0..3).map(|p| streams(&reopen(&doc), p)).collect();
    assert_eq!(before, after, "a refused edit changes nothing");
    // Western European text, including what only WinAnsi (not Latin-1) has, still works.
    let text = AddedText { rect: [72.0, 600.0, 300.0, 700.0], text: "Café — 5€ ™".into(), ..AddedText::default() };
    add_content(&mut doc, 0, &Content::Text(text.clone())).unwrap();
    // Retyping existing text is refused the same way, and the whole document is left as it was.
    let saved = write_incremental(&doc, &SaveOptions::default()).unwrap();
    let retyped = AddedText { text: "Café 中".into(), ..text.clone() };
    assert!(update_content(&mut doc, 0, 0, &Content::Text(retyped)).unwrap_err().to_string().contains("U+4E2D"));
    assert_eq!(write_incremental(&doc, &SaveOptions::default()).unwrap(), saved, "a refused update changes nothing");
    // A carriage return is checked where it would be drawn: added text splits on LF only, so
    // CRLF would leave a `?`; headers and watermarks split CRLF into lines, but not a lone CR.
    let crlf = AddedText { text: "A\r\nB".into(), ..text };
    assert!(add_content(&mut doc, 0, &Content::Text(crlf)).unwrap_err().to_string().contains("U+000D"));
    let hf = |t: &str| HeaderFooter {
        text: [t.into(), String::new(), String::new(), String::new(), String::new(), String::new()],
        ..HeaderFooter::default()
    };
    add_header_footer(&mut doc, &[0], &hf("Left\r\n<<Bates Number#6#1#ACME-#>>"), true, &cx()).unwrap();
    assert!(add_header_footer(&mut doc, &[0], &hf("A\rB"), true, &cx()).unwrap_err().to_string().contains("U+000D"));
    // Arabic is shaped with the kition-resources Arabic face: drawable when that face is built
    // in, refused (never written as `?`) when it isn't. Text left to the standard font still counts.
    let arabic = |text: &str| AddedText { rect: [72.0, 600.0, 300.0, 700.0], text: text.into(), ..AddedText::default() };
    // U+061C is in the Arabic block but is a direction mark that's dropped, not shaped: it never
    // makes text drawable, nor (with the face) undrawable.
    assert!(add_content(&mut doc, 0, &Content::Text(arabic("\u{061C}中"))).is_err());
    if kition_pdf_fonts::arabic_has('م') {
        add_content(&mut doc, 0, &Content::Text(arabic("مرحبا Hello"))).unwrap();
        add_content(&mut doc, 0, &Content::Text(arabic("\u{061C}Hello"))).unwrap();
        for text in ["مرحبا 中", "\u{061C}中"] {
            let err = add_content(&mut doc, 0, &Content::Text(arabic(text))).unwrap_err().to_string();
            assert!(err.contains("U+4E2D"), "{text:?}: {err}");
        }
    } else {
        // The refusal says what's missing; the Add-text editor still keeps the draft.
        let err = add_content(&mut doc, 0, &Content::Text(arabic("مرحبا Hello"))).unwrap_err().to_string();
        assert!(err.contains("KITION_RESOURCES_DIR"), "{err}");
        assert_eq!(first_undrawable(&arabic("مرحبا Hello")), Some('م'));
        // An existing item may still take Arabic (it stays movable), but nothing else that
        // the standard font would write as `?`.
        let n = list_added(&doc).iter().filter(|a| a.page == 0).count();
        add_content(&mut doc, 0, &Content::Text(arabic("x"))).unwrap();
        let err = update_content(&mut doc, 0, n, &Content::Text(arabic("ب中"))).unwrap_err().to_string();
        assert!(err.contains("U+4E2D"), "{err}");
        update_content(&mut doc, 0, n, &Content::Text(arabic("ب"))).unwrap();
    }
}

fn xobject(doc: &Document, page: usize, name: &[u8]) -> Option<kition_pdf_cos::ObjRef> {
    let p = &kition_pdf_model::pages(doc)[page];
    let res = doc.resolve(p.dict.get(b"Resources")?);
    let xo = doc.resolve(res.as_dict()?.get(b"XObject")?);
    xo.as_dict()?.get(name).and_then(Object::as_ref)
}

fn annot_at(doc: &Document, page: usize, index: usize) -> kition_pdf_cos::ObjRef {
    let p = &kition_pdf_model::pages(doc)[page];
    let list = doc.resolve(p.dict.get(b"Annots").unwrap());
    list.as_array().unwrap()[index].as_ref().unwrap()
}

#[test]
fn fill_sign_flatten_bakes_marks_keeps_other_comments_and_does_not_reuse_pcfl0() {
    use kition_pdf_annot::{FillMark, Markup, Meta, NewAnnotation, Shape, Style, add_annotation, summaries};
    let mut doc = fixture();
    assert_eq!(flatten_fill_sign(&mut doc, &[0]).unwrap(), 0);
    assert!(!doc.is_modified(), "nothing to flatten leaves the file alone");

    let meta = Meta { date: None, id: "x".into(), author_id: None };
    let add = |doc: &mut Document, shape: Shape, contents: &str| {
        let style = Style::default_for(&shape);
        add_annotation(doc, &NewAnnotation { page: 0, shape, style, contents: contents.into(), author: "a".into() }, &meta).unwrap()
    };
    add(&mut doc, Shape::Rectangle { rect: [10.0, 10.0, 80.0, 40.0] }, "box");
    assert_eq!(flatten(&mut doc, &[0], true, false).unwrap(), 1);
    let kept = xobject(&doc, 0, b"PCFl0").expect("the first flatten's XObject");

    add(&mut doc, Shape::Typewriter { rect: [20.0, 500.0, 140.0, 520.0], font_size: 10.0 }, "Hello");
    doc.update_dict(annot_at(&doc, 0, 0), |d| {
        d.remove(b"PCFillSign");
    })
    .unwrap();
    add(&mut doc, Shape::Mark { rect: [100.0, 100.0, 120.0, 120.0], mark: FillMark::Check }, "");
    add(&mut doc, Shape::Signature { strokes: vec![vec![[10.0, 50.0], [40.0, 80.0], [70.0, 50.0]]] }, "");
    doc.update_dict(annot_at(&doc, 0, 2), |d| d.set(b"Subj".to_vec(), kition_pdf_cos::PdfString::text("Pencil"))).unwrap();
    add(&mut doc, Shape::TypedSignature { rect: [20.0, 40.0, 90.0, 70.0], contours: vec![vec![[0.1, 0.2], [0.5, 0.9], [0.9, 0.2]]] }, "");
    add(&mut doc, Shape::TextMarkup { kind: Markup::Highlight, quads: vec![[20.0, 400.0, 80.0, 400.0, 20.0, 390.0, 80.0, 390.0]] }, "keep");
    add(&mut doc, Shape::TextBox { rect: [20.0, 300.0, 140.0, 340.0], font_size: 12.0 }, "Note");
    add(&mut doc, Shape::Ink { strokes: vec![vec![[200.0, 200.0], [220.0, 220.0], [240.0, 200.0]]] }, "pencil");
    let old = add(&mut doc, Shape::Signature { strokes: vec![vec![[300.0, 50.0], [330.0, 80.0], [360.0, 50.0]]] }, "");
    doc.update_dict(annot_at(&doc, 0, old), |d| {
        d.remove(b"PCFillSign");
    })
    .unwrap();
    let hidden = add(&mut doc, Shape::Typewriter { rect: [20.0, 600.0, 140.0, 620.0], font_size: 10.0 }, "secret");
    doc.update_dict(annot_at(&doc, 0, hidden), |d| d.set(b"F".to_vec(), Object::Int(2))).unwrap();

    let n = flatten_fill_sign(&mut doc, &[0]).unwrap();
    assert_eq!(n, 5, "text, check, both signatures and the typed signature; the hidden one stays");
    assert_eq!(xobject(&doc, 0, b"PCFl0"), Some(kept), "an existing PCFl0 is not replaced");
    let newest = streams(&doc, 0).last().unwrap().clone();
    assert!(newest.contains("/PCFl1 Do") && !newest.contains("/PCFl0 Do"), "{newest}");

    let doc = reopen(&doc);
    let mut left: Vec<String> = summaries(&doc).iter().map(|s| s.contents.clone().unwrap_or_default()).collect();
    left.sort();
    assert_eq!(left, ["Note", "keep", "pencil", "secret"]);
    assert!(summaries(&doc).iter().any(|s| s.intent.as_deref() == Some("FreeTextTypeWriter")), "the hidden typewriter stays");
    assert_eq!(summaries(&doc).iter().filter(|s| s.intent.as_deref() == Some("FreeTextTypeWriter")).count(), 1);
}

/// A one-page document from its objects (object 1 is the catalog).
fn build(objs: &[&str]) -> Document {
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offs = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offs.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{o}\nendobj\n", i + 1).as_bytes());
    }
    let x = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).as_bytes());
    for o in offs {
        out.extend_from_slice(format!("{o:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{x}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

fn stream(dict: &str, data: &str) -> String {
    format!("<< {dict} /Length {} >>\nstream\n{data}\nendstream", data.len())
}

/// Text and images drawn by (nested) form XObjects are read for export, placed through
/// every form matrix and set in each form's own fonts; editing still sees only the page's text.
#[test]
fn reading_follows_form_xobjects() {
    let page = stream("", "q 1 0 0 1 10 0 cm /Fm1 Do Q BT /F1 12 Tf 72 100 Td (Page text) Tj ET");
    let fm1 = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 600 800] /Matrix [1 0 0 1 0 50] /Resources << /Font << /F1 7 0 R >> /XObject << /Fm2 8 0 R >> >>",
        "BT /F1 18 Tf 72 700 Td (Hello from a test invoice) Tj ET /Fm2 Do",
    );
    let fm2 = stream(
        "/Type /XObject /Subtype /Form /BBox [0 0 300 400] /Matrix [2 0 0 2 0 0] /Resources << /Font << /F2 9 0 R >> /XObject << /Im1 10 0 R >> >>",
        "BT /F2 10 Tf 50 100 Td (Nested) Tj ET q 20 0 0 10 5 5 cm /Im1 Do Q",
    );
    let image = stream("/Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray /BitsPerComponent 8", "A");
    let doc = build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> /XObject << /Fm1 6 0 R >> >> /Contents 4 0 R >>",
        &page,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Courier >>",
        &fm1,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        &fm2,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Times-Bold >>",
        &image,
    ]);
    let close = |a: f64, b: f64| (a - b).abs() < 0.01;

    let blocks = text::reading_blocks(&doc, 0).unwrap();
    let texts: Vec<&str> = blocks.iter().map(|b| b.text.as_str()).collect();
    assert_eq!(texts, ["Hello from a test invoice", "Nested", "Page text"]);
    let (hello, nested, own) = (&blocks[0], &blocks[1], &blocks[2]);
    // Hello: (72, 700) moved by the form's (0, 50) and the page's (10, 0).
    assert_eq!(hello.base_font, "Helvetica", "the form's own /F1, not the page's");
    assert!(close(hello.rect[0], 82.0) && close(hello.size, 18.0), "{hello:?}");
    // Nested: (50, 100) doubled by Fm2, then Fm1 and the page: (110, 250), 20 pt.
    assert_eq!(nested.base_font, "Times-Bold");
    assert!(nested.bold);
    assert!(close(nested.rect[0], 110.0) && close(nested.size, 20.0), "{nested:?}");
    assert_eq!(own.base_font, "Courier");

    // The pieces that are exported say the same.
    let pieces = reading_pieces(&doc, 0).unwrap();
    let said: Vec<_> = pieces.iter().map(|piece| (piece.text.as_str(), piece.font.as_str(), piece.rect[0].round(), piece.size)).collect();
    assert_eq!(said[0], ("Hello from a test invoice", "Helvetica", 82.0, 18.0));
    assert_eq!(said[1], ("Nested", "Times-Bold", 110.0, 20.0));
    assert_eq!((said.len(), said[2].0, said[2].1), (3, "Page text", "Courier"));

    let images = images::reading_images(&doc, 0).unwrap();
    assert_eq!(images.len(), 1, "{images:?}");
    let r = images[0].rect;
    assert!(close(r[0], 20.0) && close(r[1], 60.0) && close(r[2], 60.0) && close(r[3], 80.0), "{r:?}");
    assert_eq!((images[0].width, images[0].height), (1, 1));

    // Editing works on the page's own streams only, unchanged.
    let editable: Vec<String> = text::text_blocks(&doc, 0).unwrap().into_iter().map(|b| b.text).collect();
    assert_eq!(editable, ["Page text"]);
    // The page draws one figure of its own (Fm1, edited as a whole); the image inside Fm2 is not
    // a page image.
    let own = images::page_images(&doc, 0).unwrap();
    assert_eq!(own.len(), 1, "{own:?}");
    assert!(own[0].is_form && own[0].object == Some(kition_pdf_cos::ObjRef::new(6, 0)), "{own:?}");
}

/// A chain of forms, each drawing the next twenty times, twelve deep: within the depth cap but
/// 20^11 visits without a budget. Reading stops at the page's visit budget instead of hanging.
#[test]
fn form_xobjects_that_fan_out_stop_at_the_visit_budget() {
    let font = "/Font << /F1 5 0 R >>";
    let levels = 12;
    let mut objs = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_string(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_string(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> /XObject << /N 6 0 R >> >> /Contents 4 0 R >>"
            .to_string(),
        stream("", "/N Do"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_string(),
    ];
    for level in 0..levels {
        let next = 7 + level;
        objs.push(if level + 1 == levels {
            stream(&format!("/Subtype /Form /BBox [0 0 9 9] /Resources << {font} >>"), "BT /F1 10 Tf 10 10 Td (leaf) Tj ET")
        } else {
            stream(&format!("/Subtype /Form /BBox [0 0 9 9] /Resources << {font} /XObject << /N {next} 0 R >> >>"), &"/N Do ".repeat(20))
        });
    }
    let refs: Vec<&str> = objs.iter().map(String::as_str).collect();
    let doc = build(&refs);
    let start = std::time::Instant::now();
    let _ = text::reading_blocks(&doc, 0).unwrap();
    let _ = reading_pieces(&doc, 0).unwrap();
    assert!(images::reading_images(&doc, 0).unwrap().is_empty());
    assert!(start.elapsed() < std::time::Duration::from_secs(30), "took {:?}", start.elapsed());
}

/// Forms that draw themselves or each other, have no resources, a malformed matrix, or are
/// missing are read once (or skipped) without panicking or looping.
#[test]
fn hostile_form_xobjects_are_read_once() {
    let page = stream("", "/Loop Do /A Do /NoRes Do /Bad Do /Missing Do /F1 Do");
    let font = "/Font << /F1 5 0 R >>";
    let lp = stream(
        &format!("/Subtype /Form /BBox [0 0 9 9] /Resources << {font} /XObject << /Loop 6 0 R >> >>"),
        "/Loop Do BT /F1 10 Tf 10 10 Td (once) Tj ET",
    );
    let a = stream(
        &format!("/Subtype /Form /BBox [0 0 9 9] /Resources << {font} /XObject << /B 8 0 R >> >>"),
        "/B Do BT /F1 10 Tf 10 100 Td (from a) Tj ET",
    );
    let b = stream(
        &format!("/Subtype /Form /BBox [0 0 9 9] /Resources << {font} /XObject << /A 7 0 R >> >>"),
        "/A Do BT /F1 10 Tf 10 200 Td (from b) Tj ET",
    );
    let nores = stream("/Subtype /Form /BBox [0 0 9 9]", "BT /F1 10 Tf 10 300 Td (inherited) Tj ET");
    let bad = stream(&format!("/Subtype /Form /BBox [0 0 9 9] /Matrix [1 0 0] /Resources << {font} >>"), "BT /F1 10 Tf 10 400 Td (bad matrix) Tj ET");
    let doc = build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> /XObject << /Loop 6 0 R /A 7 0 R /NoRes 9 0 R /Bad 10 0 R >> >> /Contents 4 0 R >>",
        &page,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        &lp,
        &a,
        &b,
        &nores,
        &bad,
    ]);
    let texts: Vec<String> = text::reading_blocks(&doc, 0).unwrap().into_iter().map(|b| b.text).collect();
    assert_eq!(texts, ["once", "from b", "from a", "inherited", "bad matrix"]);
    let pieces: Vec<String> = reading_pieces(&doc, 0).unwrap().into_iter().map(|piece| piece.text).collect();
    assert_eq!(pieces, texts, "the pieces that are exported");
    assert!(images::reading_images(&doc, 0).unwrap().is_empty());
}

#[test]
fn group_moves_preserve_glyph_bytes_and_unselected_text_state() {
    for content in [
        "BT /F1 12 Tf 1.3 Tc 2 Tw 80 Tz 14 TL 1 0.2 -0.1 1 50 600 Tm (A\\101) Tj 1 0 0 rg (Neighbour) Tj T* (Next) Tj ET",
        "BT /F1 12 Tf 14 TL 50 600 Td (Before) Tj 0 0 1 rg (Quoted) ' 1 0 0 rg (After) Tj ET",
        "BT /F1 12 Tf 14 TL 50 600 Td (Before) Tj 0 0 1 rg 2 1 (Quoted) \" 1 0 0 rg [(After) -120 (wards)] TJ T* (Last) Tj ET",
        "q 1.2 0.3 -0.1 0.9 20 30 cm BT /F1 12 Tf 50 600 Td [(A) -120 (B)] TJ 1 0 0 rg (After) Tj ET Q %keep-this-comment\n",
        "BT /F1 12.3456789 Tf 81.23456789 Tz 0.123456789 Ts 14 TL 50 600 Td (Before) Tj 0 0 1 rg 2.123456789 1.987654321 (Quoted) \" 1 0 0 rg (After) Tj ET",
    ] {
        let mut doc = text_page(content);
        let before = text::text_lines(&doc, 0).unwrap();
        let blocks = text::text_blocks(&doc, 0).unwrap();
        let index = blocks.iter().position(|b| b.text.contains("Quoted")).unwrap_or(0);
        let selected: Vec<_> = blocks[index].lines.iter().map(|i| before[*i].text.clone()).collect();
        let glyph_bytes = |doc: &Document| {
            kition_pdf_content::parse(&page_content_bytes(doc, 0))
                .ops
                .iter()
                .flat_map(|op| {
                    op.operands
                        .iter()
                        .flat_map(|o| match o {
                            Object::String(s) => vec![s.bytes.clone()],
                            Object::Array(a) => a.iter().filter_map(|v| v.as_string().map(|s| s.bytes.clone())).collect(),
                            _ => Vec::new(),
                        })
                        .collect::<Vec<_>>()
                })
                .collect::<Vec<_>>()
        };
        let original_bytes = glyph_bytes(&doc);
        let target = ObjectTarget { kind: ObjectKind::Text, index };
        move_objects(&mut doc, 0, &[target], [35.0, -27.0]).unwrap();
        let doc = reopen(&doc);
        assert_eq!(glyph_bytes(&doc), original_bytes, "original codes and kerning strings survive");
        let after = text::text_lines(&doc, 0).unwrap();
        assert_eq!(after.len(), before.len(), "{content}");
        for old in before {
            let new = after.iter().find(|l| l.text == old.text).unwrap();
            let expected = if selected.contains(&old.text) {
                [old.rect[0] + 35.0, old.rect[1] - 27.0, old.rect[2] + 35.0, old.rect[3] - 27.0]
            } else {
                old.rect
            };
            assert!(new.rect.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6), "{}: {:?} != {:?}", old.text, new.rect, expected);
            assert_eq!((new.font.clone(), new.color), (old.font, old.color));
        }
        if content.contains("%keep-this-comment") {
            assert!(String::from_utf8_lossy(&page_content_bytes(&doc, 0)).contains("%keep-this-comment"));
        }
    }
}

#[test]
fn group_moves_preserve_small_offsets_under_large_transforms() {
    let mut doc = image_page();
    let page = kition_pdf_model::pages(&doc)[0].obj;
    let content = doc.add(Object::Stream(Stream::flate(
        Dict::new(),
        b"q 100000 0 0 100000 100 100 cm /Im0 Do Q q 10000 0 0 10000 0 0 cm BT /F1 0.00123456789 Tf 0.02 0.06 Td (Small) Tj 1 0 0 rg (Neighbour) Tj ET Q",
    )));
    doc.update_dict(page, |d| d.set(b"Contents".to_vec(), Object::Ref(content))).unwrap();
    let before = editable_objects(&doc, 0).unwrap();
    let targets = before.iter().filter(|o| o.text.as_deref() != Some("Neighbour")).map(|o| o.target).collect::<Vec<_>>();
    assert_eq!(targets.len(), 2);
    let offset = [0.00123456789, -0.00987654321];
    move_objects(&mut doc, 0, &targets, offset).unwrap();
    let after = editable_objects(&reopen(&doc), 0).unwrap();
    for old in before {
        let new = after.iter().find(|o| o.target == old.target).unwrap();
        let [dx, dy] = if targets.contains(&old.target) { offset } else { [0.0, 0.0] };
        assert!(close(new.rect, [old.rect[0] + dx, old.rect[1] + dy, old.rect[2] + dx, old.rect[3] + dy]), "{old:?}: {new:?}");
    }
}

#[test]
fn mixed_object_inventory_does_not_select_added_content_twice() {
    let mut doc = image_page();
    add_content(&mut doc, 0, &Content::Text(AddedText { text: "Added label".into(), rect: [50.0, 350.0, 200.0, 380.0], ..AddedText::default() }))
        .unwrap();
    let before = editable_objects(&doc, 0).unwrap();
    assert_eq!(before.len(), 3, "one native paragraph, one native image, one added text");
    let targets = before.iter().map(|o| o.target).collect::<Vec<_>>();
    let image = images::page_images(&doc, 0).unwrap()[0].object.unwrap();
    let original_image = doc.get(image).clone();
    move_objects(&mut doc, 0, &targets, [20.0, -15.0]).unwrap();
    let doc = reopen(&doc);
    let after = editable_objects(&doc, 0).unwrap();
    assert_eq!(after.len(), before.len());
    for old in before {
        let new = after.iter().find(|o| o.target == old.target).unwrap();
        assert!(close(new.rect, [old.rect[0] + 20.0, old.rect[1] - 15.0, old.rect[2] + 20.0, old.rect[3] - 15.0]));
        assert_eq!(new.text, old.text);
    }
    assert_eq!(doc.get(image).clone(), original_image, "pixel data is shared, not recompressed");
}

#[test]
fn group_move_refusals_leave_the_object_graph_untouched() {
    let mut doc = image_page();
    let target = editable_objects(&doc, 0).unwrap()[0].target;
    let original = kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap();
    for (targets, offset) in [
        (vec![], [1.0, 2.0]),
        (vec![target, target], [1.0, 2.0]),
        (vec![target, ObjectTarget { kind: ObjectKind::Image, index: usize::MAX }], [1.0, 2.0]),
        (vec![target], [f64::NAN, 2.0]),
        (vec![target], [f64::INFINITY, 2.0]),
        (vec![target], [0.0, 0.0]),
        (vec![target], [1e300, 2.0]),
        (vec![target; MAX_MOVE_OBJECTS + 1], [1.0, 2.0]),
    ] {
        assert!(move_objects(&mut doc, 0, &targets, offset).is_err());
        assert_eq!(kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap(), original);
    }
    let mut clipped = text_page("BT /F1 12 Tf 50 600 Td (Ordinary) Tj ET BT /F1 12 Tf 4 Tr 50 400 Td (Clipping) Tj ET");
    let targets = editable_objects(&clipped, 0).unwrap().iter().map(|o| o.target).collect::<Vec<_>>();
    let original = kition_pdf_cos::write_full(&clipped, &SaveOptions::default()).unwrap();
    assert!(move_objects(&mut clipped, 0, &targets, [10.0, 5.0]).unwrap_err().to_string().contains("clipping"));
    assert_eq!(kition_pdf_cos::write_full(&clipped, &SaveOptions::default()).unwrap(), original);
}

#[test]
fn added_and_native_objects_move_together_on_cropped_rotated_user_unit_pages() {
    for rotation in [0, 90, 180, 270] {
        let mut doc = image_page();
        let page = kition_pdf_model::pages(&doc)[0].obj;
        doc.update_dict(page, |d| {
            d.set(b"CropBox".to_vec(), Object::Array([10, 20, 500, 750].map(Object::Int).to_vec()));
            d.set(b"Rotate".to_vec(), Object::Int(rotation));
            d.set(b"UserUnit".to_vec(), Object::Int(2));
        })
        .unwrap();
        add_content(&mut doc, 0, &Content::Text(AddedText { text: "Added".into(), rect: [60.0, 100.0, 180.0, 125.0], ..AddedText::default() }))
            .unwrap();
        let before = editable_objects(&doc, 0).unwrap();
        move_objects(&mut doc, 0, &before.iter().map(|o| o.target).collect::<Vec<_>>(), [12.0, -8.0]).unwrap();
        let after = editable_objects(&reopen(&doc), 0).unwrap();
        for (a, b) in before.iter().zip(after) {
            assert!(
                close(b.rect, [a.rect[0] + 12.0, a.rect[1] - 8.0, a.rect[2] + 12.0, a.rect[3] - 8.0]),
                "rotation {rotation}: {:?} -> {:?}",
                a.rect,
                b.rect
            );
        }
    }
}

#[test]
fn group_moves_keep_split_stream_tokens_and_shared_form_resources() {
    let mut doc = split_streams_page();
    let before = text::text_lines(&doc, 0).unwrap();
    let objects: Vec<_> = editable_objects(&doc, 0).unwrap().iter().map(|o| o.target).collect();
    move_objects(&mut doc, 0, &objects, [30.0, -20.0]).unwrap();
    let doc = reopen(&doc);
    let after = text::text_lines(&doc, 0).unwrap();
    assert_eq!(before.len(), after.len());
    for (a, b) in before.iter().zip(&after) {
        assert_eq!(a.text, b.text);
        assert!(close(b.rect, [a.rect[0] + 30.0, a.rect[1] - 20.0, a.rect[2] + 30.0, a.rect[3] - 20.0]));
    }
    let joined = page_content_bytes(&doc, 0);
    let ops = kition_pdf_content::parse(&joined).ops;
    assert_eq!(ops.iter().find(|o| o.is("BDC")).unwrap().operands.len(), 2);
    assert!(ops.iter().any(|o| o.is("EMC")));
    // Two pages share a content stream and a Form; only one placement on one page moves.
    let mut doc = fixture();
    let mut form = Dict::new();
    form.set(b"Subtype".to_vec(), Object::name("Form"));
    form.set(b"BBox".to_vec(), Object::Array([0, 0, 60, 30].map(Object::Int).to_vec()));
    form.set(b"PrivateData".to_vec(), Object::String(kition_pdf_cos::PdfString::literal(b"retain this".to_vec())));
    let artwork = doc.add(Object::Stream(Stream::flate(form, b"1 0 0 rg 0 0 60 30 re f")));
    doc.update_dict(kition_pdf_cos::ObjRef::new(6, 0), |d| {
        let mut xo = Dict::new();
        xo.set(b"Figure".to_vec(), Object::Ref(artwork));
        d.set(b"XObject".to_vec(), Object::Dict(xo));
    })
    .unwrap();
    doc.set(
        kition_pdf_cos::ObjRef::new(7, 0),
        Object::Stream(Stream::flate(
            Dict::new(),
            b"q 1 0 0 1 40 80 cm /Figure Do Q q 1 0 0 1 300 400 cm /Figure Do Q BT /F1 9 Tf 40 160 Td (Caption) Tj ET",
        )),
    );
    let original_form = doc.get(artwork);
    let source_page = page_content_bytes(&doc, 1);
    let images = images::page_images(&doc, 0).unwrap();
    move_objects(
        &mut doc,
        0,
        &[ObjectTarget { kind: ObjectKind::Image, index: 0 }, ObjectTarget { kind: ObjectKind::Text, index: 0 }],
        [15.0, -10.0],
    )
    .unwrap();
    let after = images::page_images(&doc, 0).unwrap();
    assert!(close(after[0].rect, [55.0, 70.0, 115.0, 100.0]));
    assert_eq!(after[1].rect, images[1].rect);
    assert_eq!(*doc.get(artwork), *original_form);
    assert_eq!(page_content_bytes(&doc, 1), source_page);
}

#[test]
fn group_moves_preserve_encoded_glyphs_and_refuse_vertical_cmaps() {
    let mut doc = text_page("BT /F1 12 Tf 40 400 Td <004100420043> Tj ET");
    let mut font = Dict::from_iter([
        (b"Type".to_vec(), Object::name("Font")),
        (b"Subtype".to_vec(), Object::name("Type0")),
        (b"BaseFont".to_vec(), Object::name("SyntheticCID")),
        (b"Encoding".to_vec(), Object::name("Identity-H")),
    ]);
    let unicode = doc.add(Object::Stream(Stream::flate(
        Dict::new(),
        b"1 begincodespacerange <0000> <ffff> endcodespacerange 3 beginbfchar <0041> <0041> <0042> <0042> <0043> <0043> endbfchar",
    )));
    font.set(b"ToUnicode".to_vec(), Object::Ref(unicode));
    font.set(
        b"DescendantFonts".to_vec(),
        Object::Array(vec![Object::Dict(Dict::from_iter([(b"Subtype".to_vec(), Object::name("CIDFontType2")), (b"DW".to_vec(), Object::Int(600))]))]),
    );
    // No external font asset: this synthetic font is enough to exercise raw CID bytes.
    let p = kition_pdf_model::pages(&doc)[0].obj;
    let mut resources = Dict::new();
    let mut fonts = Dict::new();
    fonts.set(b"F1".to_vec(), Object::Dict(font.clone()));
    resources.set(b"Font".to_vec(), Object::Dict(fonts));
    doc.update_dict(p, |d| d.set(b"Resources".to_vec(), Object::Dict(resources.clone()))).unwrap();
    let original = text::text_lines(&doc, 0).unwrap();
    assert!(!original.is_empty());
    move_objects(&mut doc, 0, &[ObjectTarget { kind: ObjectKind::Text, index: 0 }], [25.0, 15.0]).unwrap();
    let encoded =
        |doc: &Document| kition_pdf_content::parse(&page_content_bytes(doc, 0)).ops.into_iter().find(|o| o.is("Tj")).unwrap().operands[0].clone();
    assert_eq!(encoded(&doc).as_string().unwrap().bytes, [0, 65, 0, 66, 0, 67]);
    let after = text::text_lines(&doc, 0).unwrap();
    assert_eq!(original[0].text, after[0].text);
    for encoding in [
        Object::name("Identity-V"),
        Object::Stream(Stream::flate(Dict::new(), b"/WMode 1 def")),
        Object::Stream(Stream::flate(Dict::from_iter([(b"WMode".to_vec(), Object::Int(1))]), b"")),
    ] {
        let mut f = font.clone();
        f.set(b"Encoding".to_vec(), encoding);
        let mut fonts = Dict::new();
        fonts.set(b"F1".to_vec(), Object::Dict(f));
        resources.set(b"Font".to_vec(), Object::Dict(fonts));
        doc.update_dict(p, |d| d.set(b"Resources".to_vec(), Object::Dict(resources.clone()))).unwrap();
        let before = kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap();
        assert!(move_objects(&mut doc, 0, &[ObjectTarget { kind: ObjectKind::Text, index: 0 }], [5.0, 5.0]).is_err());
        assert_eq!(kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap(), before);
    }
}

#[test]
fn moving_added_content_after_page_rotation_preserves_streams_and_resources() {
    let mut doc = text_page("BT /F1 12 Tf 40 400 Td (Native) Tj ET");
    added::add_content(
        &mut doc,
        0,
        &Content::Text(added::AddedText { text: "Added label".into(), rect: [50.0, 300.0, 200.0, 330.0], ..Default::default() }),
    )
    .unwrap();
    let p = kition_pdf_model::pages(&doc)[0].obj;
    let resources = kition_pdf_model::pages(&doc)[0].dict.get(b"Resources").cloned();
    let item = added::list_added(&doc)[0].clone();
    let source = stream_bytes(&doc, &Object::Ref(item.obj)).unwrap();
    let content_after_cm = |bytes: &[u8]| {
        let ops = kition_pdf_content::parse(bytes).ops;
        bytes[ops[1].span.end..].to_vec()
    };
    for rotation in [90, 180, 270, 0] {
        doc.update_dict(p, |d| d.set(b"Rotate".to_vec(), Object::Int(rotation))).unwrap();
        let before_lines = text::text_lines(&doc, 0).unwrap();
        let before_objects = editable_objects(&doc, 0).unwrap();
        let a = before_objects.iter().find(|o| o.target.kind == ObjectKind::Added).unwrap();
        // The logical added box must contain the actual source glyph geometry after rotation.
        let label = before_lines.iter().find(|l| l.text == "Added label").unwrap();
        assert!(
            label.rect[0] >= a.rect[0] - 0.01
                && label.rect[2] <= a.rect[2] + 0.01
                && label.rect[1] >= a.rect[1] - 0.01
                && label.rect[3] <= a.rect[3] + 0.01
        );
        move_objects(&mut doc, 0, &[a.target], [13.0, -17.0]).unwrap();
        let after_lines = text::text_lines(&doc, 0).unwrap();
        for (old, new) in before_lines.iter().zip(&after_lines) {
            let delta = if old.text == "Added label" { [13.0, -17.0] } else { [0.0, 0.0] };
            assert_eq!(old.text, new.text);
            assert!(close(new.rect, [old.rect[0] + delta[0], old.rect[1] + delta[1], old.rect[2] + delta[0], old.rect[3] + delta[1]]));
        }
        let current = added::list_added(&doc)[0].clone();
        let bytes = stream_bytes(&doc, &Object::Ref(current.obj)).unwrap();
        assert_eq!(content_after_cm(&bytes), content_after_cm(&source), "all drawing bytes after the placement, including glyphs, remain identical");
        assert_eq!(kition_pdf_model::pages(&doc)[0].dict.get(b"Resources").cloned(), resources);
        doc = reopen(&doc);
    }
}

/// Turns, crops and gives a unit to the page of `doc`.
fn set_page(doc: &mut Document, rotation: i64, crop: Option<[i64; 4]>, unit: Option<i64>) {
    let page = kition_pdf_model::pages(doc)[0].obj;
    doc.update_dict(page, |d| {
        d.set(b"Rotate".to_vec(), Object::Int(rotation));
        if let Some(crop) = crop {
            d.set(b"CropBox".to_vec(), Object::Array(crop.map(Object::Int).to_vec()));
        }
        if let Some(unit) = unit {
            d.set(b"UserUnit".to_vec(), Object::Int(unit));
        }
    })
    .unwrap();
}

/// A box of user space on the page as it is shown.
fn as_shown(doc: &Document, rect: [f64; 4]) -> [f64; 4] {
    kition_pdf_content::Matrix(kition_pdf_model::pages(doc)[0].view_matrix(doc)).invert().unwrap().bbox(rect)
}

fn within(inner: [f64; 4], outer: [f64; 4]) -> bool {
    inner[0] >= outer[0] - 0.01 && inner[1] >= outer[1] - 0.01 && inner[2] <= outer[2] + 0.01 && inner[3] <= outer[3] + 0.01
}

/// Where the lines of the added text are really drawn, on the page as it is shown.
fn drawn_lines(doc: &Document, texts: &[&str]) -> Vec<[f64; 4]> {
    let lines = text::text_lines(doc, 0).unwrap();
    texts.iter().map(|t| as_shown(doc, lines.iter().find(|l| l.text == *t).unwrap_or_else(|| panic!("{t}: {lines:?}")).rect)).collect()
}

/// The states a page may be brought to after something was added to it: turned once or more, cropped,
/// and of another unit.
type PageState = (i64, Option<[i64; 4]>, Option<i64>);
const PAGE_STATES: [&[PageState]; 8] = [
    &[(90, None, None)],
    &[(180, None, None)],
    &[(270, None, None)],
    &[(90, None, None), (180, None, None), (270, None, None), (0, None, None), (90, None, None)],
    &[(0, Some([30, 40, 560, 760]), None)],
    &[(90, Some([30, 40, 560, 760]), None)],
    &[(270, None, Some(3))],
    &[(180, Some([30, 40, 560, 760]), Some(2)), (90, None, None)],
];

#[test]
fn added_text_is_read_and_retyped_where_it_is_seen_on_a_page_turned_later() {
    for states in PAGE_STATES {
        let mut doc = text_page("BT /F1 12 Tf 40 400 Td (Native) Tj ET");
        let width = 160.0;
        let text = AddedText { text: "ABC TEST 123 that wraps in its box".into(), rect: [72.0, 640.0, 72.0 + width, 722.0], ..Default::default() };
        let texts = lines_of(&text);
        assert_eq!(texts.len(), 2);
        add_content(&mut doc, 0, &Content::Text(text)).unwrap();
        for (rotation, crop, unit) in states {
            set_page(&mut doc, *rotation, *crop, *unit);
            doc = reopen(&doc);
            let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
            let seen = drawn_lines(&doc, &texts);
            let item = list_added(&doc).remove(0);
            for line in &seen {
                assert!(within(*line, item.rect().unwrap()), "{states:?}: drawn at {line:?}, read at {:?}", item.rect().unwrap());
            }
            let page = kition_pdf_model::pages(&doc)[0].clone();
            let (w, h) = page.display_size(&doc);
            assert_eq!(item.off_page(w, h), None, "{states:?}");
            // Written back as it was read, then twice with a change that moves nothing.
            let Content::Text(read) = item.content.clone() else { panic!() };
            update_content(&mut doc, 0, 0, &item.content).unwrap();
            assert!(drawn_lines(&doc, &texts).iter().zip(&seen).all(|(now, was)| close3(*now, *was)), "{states:?}: written back");
            for color in [[1.0, 0.0, 0.0], [0.0, 0.0, 1.0]] {
                let Content::Text(read) = list_added(&doc).remove(0).content else { panic!() };
                update_content(&mut doc, 0, 0, &Content::Text(AddedText { color, ..read })).unwrap();
                doc = reopen(&doc);
                assert!(drawn_lines(&doc, &texts).iter().zip(&seen).all(|(now, was)| close3(*now, *was)), "{states:?}: recoloured");
                assert!(close3(list_added(&doc)[0].rect().unwrap(), item.rect().unwrap()), "{states:?}");
            }
            // Another text starts where the first did, runs the same way and wraps in the same width.
            let retyped = AddedText { text: "EDITED ABC with other words, and one line more than before".into(), ..read.clone() };
            let lines = lines_of(&retyped);
            assert_eq!(lines.len(), 3, "{states:?}: {lines:?}");
            let mut edited = doc.clone();
            update_content(&mut edited, 0, 0, &Content::Text(retyped)).unwrap();
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let now = drawn_lines(&edited, &lines);
            let place = list_added(&edited)[0].rect().unwrap();
            assert!(now.iter().all(|line| within(*line, place) && within(*line, [0.0, 0.0, w, h])), "{states:?}: {now:?} in {place:?}");
            let first = |line: [f64; 4], turns: i64| match turns {
                0 => [line[0], line[3]],
                90 => [line[2], line[3]],
                180 => [line[2], line[1]],
                _ => [line[0], line[1]],
            };
            let (was, is) = (first(seen[0], *rotation), first(now[0], *rotation));
            assert!((was[0] - is[0]).abs() < 0.01 && (was[1] - is[1]).abs() < 0.01, "{states:?}: from {was:?} to {is:?}");
            // A place of its own keeps the direction, and what lies outside the page is told.
            let [x0, y0, x1, y1] = item.rect().unwrap();
            update_content(&mut edited, 0, 0, &item.with_rect([x0 - 20.0, y0 + 10.0, x1 - 20.0, y1 + 10.0]).unwrap()).unwrap();
            let moved = drawn_lines(&edited, &texts);
            assert!(
                moved.iter().zip(&seen).all(|(now, was)| close3(*now, [was[0] - 20.0, was[1] + 10.0, was[2] - 20.0, was[3] + 10.0])),
                "{states:?}"
            );
            update_content(&mut edited, 0, 0, &item.with_rect([x0 - w, y0, x1 - w, y1]).unwrap()).unwrap();
            assert!(list_added(&edited)[0].off_page(w, h).is_some_and(|past| past > 1.0), "{states:?}: outside the page");
        }
    }
}

/// The lines a text item wraps to.
fn lines_of(text: &AddedText) -> Vec<String> {
    added::lines(text)
}

fn close3(a: [f64; 4], b: [f64; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

#[test]
fn an_added_image_is_read_and_changed_where_it_is_seen_on_a_page_turned_later() {
    for states in PAGE_STATES {
        let mut doc = image_page();
        let image = images::page_images(&doc, 0).unwrap()[0].object.unwrap();
        // The corners of the picture as it is seen: they tell how it is turned and mirrored.
        let corners = |doc: &Document| {
            let ops = kition_pdf_content::parse(&page_content_bytes(doc, 0)).ops;
            let mut ctm = kition_pdf_content::Matrix::IDENTITY;
            let mut at = ctm;
            for op in &ops {
                match op.nums::<6>() {
                    Some(m) if op.is("cm") => ctm = kition_pdf_content::Matrix(m).then(&ctm),
                    _ if op.is("q") => ctm = kition_pdf_content::Matrix::IDENTITY,
                    _ if op.is("Do") => at = ctm,
                    _ => {}
                }
            }
            let view = kition_pdf_content::Matrix(kition_pdf_model::pages(doc)[0].view_matrix(doc)).invert().unwrap();
            let at = at.then(&view);
            [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0)].map(|(x, y)| at.apply(x, y))
        };
        let near = |a: [(f64, f64); 3], b: [(f64, f64); 3]| a.iter().zip(b).all(|(a, b)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
        let content = AddedImage { rotation: 1, flip_h: true, ..AddedImage::new([100.0, 300.0, 220.0, 360.0], image) };
        add_content(&mut doc, 0, &Content::Image(content)).unwrap();
        for (rotation, crop, unit) in states {
            set_page(&mut doc, *rotation, *crop, *unit);
            doc = reopen(&doc);
            let seen = corners(&doc);
            let item = list_added(&doc).remove(0);
            let Content::Image(read) = item.content.clone() else { panic!() };
            let bounds =
                seen.iter().fold([f64::MAX, f64::MAX, f64::MIN, f64::MIN], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]);
            assert!(close3(item.rect().unwrap(), bounds), "{states:?}: read at {:?}, drawn at {bounds:?}", item.rect().unwrap());
            assert_eq!(i64::from(read.rotation), (450 - rotation) % 360 / 90, "{states:?}: turned with the page");
            update_content(&mut doc, 0, 0, &item.content).unwrap();
            assert!(near(corners(&doc), seen), "{states:?}: {:?} is not {seen:?}", corners(&doc));
            // Upright, as it is seen, in the same box.
            let mut upright = doc.clone();
            update_content(&mut upright, 0, 0, &Content::Image(AddedImage { rotation: 0, flip_h: false, ..read })).unwrap();
            let [x0, y0, x1, y1] = item.rect().unwrap();
            assert!(near(corners(&upright), [(x0, y0), (x1, y0), (x0, y1)]), "{states:?}: {:?}", corners(&upright));
        }
    }
}

/// Another program may draw the whole page smaller, what was added with it: the item is read, and
/// written, where it is seen then too. One that can't be read whole still says where it is.
#[test]
fn added_text_is_read_where_it_is_seen_in_a_page_drawn_smaller() {
    let mut doc = text_page("BT /F1 12 Tf 40 400 Td (Native) Tj ET");
    add_content(&mut doc, 0, &Content::Text(AddedText { text: "Added".into(), rect: [100.0, 500.0, 300.0, 520.0], ..Default::default() })).unwrap();
    let p = kition_pdf_model::pages(&doc)[0].clone();
    let list = p.dict.get(b"Contents").and_then(|c| c.as_array().cloned()).unwrap();
    let smaller = doc.add(Object::Stream(Stream::from_raw(Dict::new(), b"0.5 0 0 0.5 30 40 cm\n".to_vec())));
    let list: Vec<Object> = std::iter::once(Object::Ref(smaller)).chain(list).collect();
    doc.update_dict(p.obj, |d| d.set(b"Contents".to_vec(), Object::Array(list.clone()))).unwrap();
    let seen = drawn_lines(&doc, &["Added"]);
    let item = list_added(&doc).remove(0);
    assert!(close3(item.rect().unwrap(), [80.0, 292.8, 180.0, 300.0]), "{:?}", item.rect().unwrap());
    assert!(within(seen[0], item.rect().unwrap()));
    update_content(&mut doc, 0, 0, &item.content).unwrap();
    assert!(close3(drawn_lines(&doc, &["Added"])[0], seen[0]));
    // The content before it is missing.
    let missing: Vec<Object> = std::iter::once(Object::Ref(kition_pdf_cos::ObjRef::new(999, 0))).chain(list.iter().skip(1).cloned()).collect();
    let whole = doc.clone();
    doc.update_dict(p.obj, |d| d.set(b"Contents".to_vec(), Object::Array(missing))).unwrap();
    set_page(&mut doc, 90, None, None);
    // Where the item is can't be told then: nothing says a place, and nothing is written at one.
    let item = list_added(&doc).remove(0);
    assert_eq!((item.rect(), item.off_page(1.0, 1.0)), (None, None));
    item.with_rect([0.0, 0.0, 10.0, 10.0]).unwrap_err();
    let before = kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap();
    let refused = update_content(&mut doc, 0, 0, &item.content).unwrap_err();
    assert!(matches!(&refused, EditError::Invalid(m) if m.contains("page 1") && m.contains("left as it is")), "{refused:?}");
    assert_eq!(kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap(), before);
    delete_content(&mut doc, 0, 0).unwrap();
    assert!(list_added(&doc).is_empty());
    // A page of very many marks is read all the same.
    let mut doc = whole;
    let dots = doc.add(Object::Stream(Stream::flate(Dict::new(), &b"0 0 m\n".repeat(100_001))));
    let long: Vec<Object> = list.iter().cloned().chain([Object::Ref(dots)]).collect();
    doc.update_dict(p.obj, |d| d.set(b"Contents".to_vec(), Object::Array(long))).unwrap();
    let item = list_added(&doc).remove(0);
    assert!(item.rect().is_some_and(|rect| close3(rect, [80.0, 292.8, 180.0, 300.0])), "{:?}", item.rect());
    update_content(&mut doc, 0, 0, &item.with_rect([120.0, 292.8, 220.0, 300.0]).unwrap()).unwrap();
    assert!((drawn_lines(&doc, &["Added"])[0][0] - seen[0][0] - 40.0).abs() < 0.01);
}

/// The stream `obj` with `from` written as `to`.
fn rewrite(doc: &mut Document, obj: kition_pdf_cos::ObjRef, from: &str, to: &str) {
    let Object::Stream(stream) = (*doc.get(obj)).clone() else { panic!() };
    let text = String::from_utf8(stream.decoded().unwrap()).unwrap();
    assert!(text.contains(from), "{from:?} in {text}");
    let mut dict = stream.dict.clone();
    dict.remove(b"Filter");
    dict.remove(b"Length");
    doc.set(obj, Object::Stream(Stream::flate(dict, text.replace(from, to).as_bytes())));
}

/// A placement written with three digits is a little larger or smaller than it says. How the picture is
/// turned is read all the same, and an upright one is upright.
#[test]
fn an_added_image_placed_with_three_digits_is_read_as_it_is_turned() {
    let mut doc = image_page();
    let image = images::page_images(&doc, 0).unwrap()[0].object.unwrap();
    set_page(&mut doc, 0, None, Some(3));
    add_content(&mut doc, 0, &Content::Image(AddedImage::new([300.0, 600.0, 600.0, 750.0], image))).unwrap();
    let obj = list_added(&doc)[0].obj;
    let placed = String::from_utf8(stream_bytes(&doc, &Object::Ref(obj)).unwrap()).unwrap();
    let written = placed.split_whitespace().find(|word| word.starts_with("0.333")).unwrap().to_string();
    rewrite(&mut doc, obj, &written, "0.333");
    for (rotation, turned) in [(0, 0), (90, 3), (180, 2), (270, 1)] {
        set_page(&mut doc, rotation, None, None);
        let item = list_added(&doc).remove(0);
        let Content::Image(read) = item.content.clone() else { panic!() };
        assert_eq!(read.rotation, turned, "the page is turned by {rotation}");
        let mut upright = doc.clone();
        update_content(&mut upright, 0, 0, &Content::Image(AddedImage { rotation: 0, ..read })).unwrap();
        let again = list_added(&upright).remove(0);
        let Content::Image(read) = &again.content else { panic!() };
        assert_eq!(read.rotation, 0, "the page is turned by {rotation}");
        assert!(close3(again.rect().unwrap(), item.rect().unwrap()), "{:?}, {:?}", again.rect(), item.rect());
    }
}

/// An item and its copy on the page are drawn in the same fonts of their own, also when one of the two was
/// moved and is a stream of its own by then: the fonts go with the last one that is drawn in them.
#[test]
fn the_fonts_of_an_item_stay_while_its_copy_is_drawn_in_them() {
    let item = |text: &str| Content::Text(AddedText { text: text.into(), rect: [40.0, 400.0, 240.0, 420.0], ..Default::default() });
    let mut doc = fixture();
    add_content(&mut doc, 0, &item("Words")).unwrap();
    let page = page_list(&doc)[0].clone();
    let obj = list_added(&doc)[0].obj;
    // The font as one of the item's own is named.
    rewrite(&mut doc, obj, "/PCFHelvetica", "/PCArOwn");
    let mut resources = doc.read_dict(&page.dict, b"Resources").unwrap();
    let mut fonts = doc.read_dict(&resources, b"Font").unwrap();
    let font = fonts.get(b"PCFHelvetica").cloned().unwrap();
    fonts.set(b"PCArOwn".to_vec(), font);
    resources.set(b"Font".to_vec(), Object::Dict(fonts));
    doc.update_dict(page.obj, |d| {
        d.set(b"Contents".to_vec(), Object::Array(vec![Object::Ref(obj), Object::Ref(obj)]));
        d.set(b"Resources".to_vec(), Object::Dict(resources));
    })
    .unwrap();
    let has_font = |doc: &Document| arabic_font_names(doc, 0) == ["PCArOwn"];
    assert!(has_font(&doc));
    for moved in [0, 1] {
        let mut doc = doc.clone();
        move_objects(&mut doc, 0, &[ObjectTarget { kind: ObjectKind::Added, index: moved }], [5.0, 5.0]).unwrap();
        for changed in [0, 1] {
            let mut deleted = doc.clone();
            delete_content(&mut deleted, 0, changed).unwrap();
            assert!(has_font(&reopen(&deleted)), "{moved} moved, {changed} deleted");
            delete_content(&mut deleted, 0, 0).unwrap();
            assert!(!has_font(&deleted), "nothing is drawn in it now");
            let mut retyped = doc.clone();
            update_content(&mut retyped, 0, changed, &item("Other")).unwrap();
            assert!(has_font(&reopen(&retyped)), "{moved} moved, {changed} retyped");
            update_content(&mut retyped, 0, 1 - changed, &item("Other")).unwrap();
            assert!(!has_font(&retyped), "nothing is drawn in it now");
            // A name needs no space before it, and its operator may be in the next stream.
            let kept = list_added(&doc)[1 - changed].obj;
            for (from, to) in [("BT /PCArOwn", "BT/PCArOwn"), ("BT /PCArOwn 12 Tf", "BT/PCArOwn 12%\nTf")] {
                let mut other = doc.clone();
                rewrite(&mut other, kept, from, to);
                delete_content(&mut other, 0, changed).unwrap();
                assert!(has_font(&reopen(&other)), "{moved} moved, {changed} deleted, {to:?}");
                delete_content(&mut other, 0, 0).unwrap();
                assert!(!has_font(&other), "nothing is drawn in it now");
            }
        }
    }
}

/// An item recorded with more trimmed off than was drawn is moved as it is seen: what is shown of the
/// picture stays, until another crop is asked for.
#[test]
fn an_added_image_moved_shows_the_part_it_showed() {
    let mut doc = image_page();
    let image = images::page_images(&doc, 0).unwrap()[0].object.unwrap();
    let cropped = |left: f64| AddedImage { crop: [left, 0.0, 0.0, 0.0], ..AddedImage::new([100.0, 300.0, 200.0, 400.0], image) };
    add_content(&mut doc, 0, &Content::Image(cropped(0.45))).unwrap();
    // From the picture to its box: the last placement before it is drawn.
    let shown = |doc: &Document| {
        let ops = kition_pdf_content::parse(&page_content_bytes(doc, 0)).ops;
        let at = ops.iter().rposition(|op| op.is("Do")).unwrap();
        ops[..at].iter().rfind(|op| op.is("cm")).and_then(|op| op.nums::<6>()).unwrap()
    };
    let before = shown(&doc);
    let obj = list_added(&doc)[0].obj;
    doc.update_dict(obj, |d| {
        let mut added = d.get(b"PCAdded").and_then(|a| a.as_dict().cloned()).unwrap();
        added.set(b"Crop".to_vec(), Object::Array([0.49, 0.0, 0.0, 0.0].map(Object::Real).to_vec()));
        d.set(b"PCAdded".to_vec(), Object::Dict(added));
    })
    .unwrap();
    let doc = reopen(&doc);
    let item = list_added(&doc).remove(0);
    let mut moved = doc.clone();
    update_content(&mut moved, 0, 0, &item.with_rect([110.0, 320.0, 210.0, 420.0]).unwrap()).unwrap();
    let [a, b, c, d, e, f] = before;
    let now = shown(&moved);
    assert!(now.iter().zip([a, b, c, d, e + 10.0, f + 20.0]).all(|(now, was)| (now - was).abs() < 0.001), "{now:?} after {before:?}");
    let mut whole = doc.clone();
    update_content(&mut whole, 0, 0, &Content::Image(cropped(0.0))).unwrap();
    assert_eq!(shown(&whole), [100.0, 0.0, 0.0, 100.0, 100.0, 300.0]);
}

/// What is drawn after an item says nothing about it: the item is read and changed on a page of very many
/// streams, and when one after it is missing.
#[test]
fn an_added_item_is_told_by_what_is_drawn_before_it() {
    let mut doc = fixture();
    let item = |text: &str| Content::Text(AddedText { text: text.into(), rect: [40.0, 400.0, 240.0, 420.0], ..Default::default() });
    add_content(&mut doc, 0, &item("Added")).unwrap();
    add_content(&mut doc, 0, &item("Last")).unwrap();
    let page = page_list(&doc)[0].clone();
    let list = added::drawn(&doc, &page);
    let nothing = Object::Ref(doc.add(Object::Stream(Stream::flate(Dict::new(), b"q Q\n"))));
    let missing = Object::Ref(kition_pdf_cos::ObjRef::new(9_999, 0));
    let last = list.len() - 1;
    let with = |doc: &Document, between: Vec<Object>| {
        let mut doc = doc.clone();
        let all: Vec<Object> = list[..last].iter().cloned().chain(between).chain([list[last].clone()]).collect();
        doc.update_dict(page.obj, |d| d.set(b"Contents".to_vec(), Object::Array(all))).unwrap();
        doc
    };
    let place = [40.0, 405.6, 240.0, 420.0];
    let mut many = with(&doc, vec![nothing; 10_000]);
    let items = list_added(&many);
    assert!(items.iter().all(|item| item.rect().is_some_and(|rect| close(rect, place))), "{:?}", items[0].rect());
    for index in [0, 1] {
        update_content(&mut many, 0, index, &item("Changed")).unwrap();
    }
    assert!(list_added(&many).iter().all(|item| matches!(&item.content, Content::Text(t) if t.text == "Changed")));
    let mut part = with(&doc, vec![missing]);
    let items = list_added(&part);
    assert!(items[0].rect().is_some_and(|rect| close(rect, place)), "{:?}", items[0].rect());
    assert_eq!(items[1].rect(), None, "a missing stream is drawn before it");
    update_content(&mut part, 0, 0, &item("Changed")).unwrap();
    update_content(&mut part, 0, 1, &item("Changed")).unwrap_err();
}

#[test]
fn group_moves_of_shared_added_streams_change_only_the_selected_page() {
    let mut doc = fixture();
    added::add_content(
        &mut doc,
        0,
        &Content::Text(added::AddedText { text: "Shared added label".into(), rect: [40.0, 400.0, 240.0, 420.0], ..Default::default() }),
    )
    .unwrap();
    let pages = kition_pdf_model::pages(&doc);
    let contents = pages[0].dict.get(b"Contents").cloned().unwrap();
    doc.update_dict(pages[1].obj, |d| d.set(b"Contents".to_vec(), contents)).unwrap();
    let doc = reopen(&doc);
    let mut doc = doc;
    let other = page_content_bytes(&doc, 1);
    let before = editable_objects(&doc, 0).unwrap();
    let target = before.iter().find(|o| o.target.kind == ObjectKind::Added).unwrap().target;
    move_objects(&mut doc, 0, &[target], [15.0, -20.0]).unwrap();
    assert_eq!(page_content_bytes(&doc, 1), other, "a shared stream is copied on write");
    assert_ne!(added::list_added(&doc).iter().find(|a| a.page == 0).unwrap().obj, added::list_added(&doc).iter().find(|a| a.page == 1).unwrap().obj);
}

/// Pages copied from each other draw the same streams. What is added, changed or taken away on one of
/// them, an item, a header or a watermark, is on that page alone; and of two items that are one stream on
/// one page, only the one that is meant.
#[test]
fn changes_to_shared_added_streams_are_on_one_page_alone() {
    let item = |text: &str| Content::Text(AddedText { text: text.into(), rect: [40.0, 400.0, 240.0, 420.0], ..Default::default() });
    // Arabic is drawn in fonts of the item's own, which go with it.
    kition_pdf_fonts::check_test_faces(&[Script("Arab")]).unwrap_or_else(|e| panic!("{e}"));
    let arabic = kition_pdf_fonts::document_arabic_font().is_some();
    if !arabic {
        eprintln!("the item is Latin: built without kition-resources (KITION_RESOURCES_DIR unset)");
    }
    let words = if arabic { "مرحبا" } else { "Shared" };
    let mut doc = fixture();
    let mut dict = Dict::new();
    for (k, v) in [("Width", 1), ("Height", 1), ("BitsPerComponent", 8)] {
        dict.set(k.as_bytes().to_vec(), Object::Int(v));
    }
    dict.set(b"ColorSpace".to_vec(), Object::name("DeviceGray"));
    dict.set(b"Subtype".to_vec(), Object::name("Image"));
    let image = doc.add(Object::Stream(Stream::flate(dict, &[128])));
    let picture = |rotation: u8| Content::Image(AddedImage { rotation, ..AddedImage::new([100.0, 100.0, 200.0, 200.0], image) });
    add_content(&mut doc, 0, &item(words)).unwrap();
    add_content(&mut doc, 0, &picture(0)).unwrap();
    add_header_footer(&mut doc, &[0], &HeaderFooter { text: std::array::from_fn(|_| "Top".into()), ..Default::default() }, true, &cx()).unwrap();
    // The first page twice, and on the last page the text twice.
    let pages = page_list(&doc);
    let (first, own) = (pages[0].dict.clone(), pages[0].dict.get(b"Contents").and_then(Object::as_array).unwrap().clone());
    let text = Object::Ref(list_added(&doc)[0].obj);
    let resources = first.get(b"Resources").cloned().unwrap();
    for (page, contents) in [(&pages[1], own), (&pages[2], vec![text.clone(), text])] {
        doc.update_dict(page.obj, |d| {
            d.remove(b"Rotate");
            d.set(b"Contents".to_vec(), Object::Array(contents));
            d.set(b"Resources".to_vec(), resources.clone());
        })
        .unwrap();
    }
    let doc = reopen(&doc);
    let shown = |doc: &Document, page: usize| (streams(doc, page), doc.read_dict(&page_list(doc)[page].dict, b"Resources").unwrap());
    let before: Vec<_> = (0..3).map(|page| shown(&doc, page)).collect();
    let hf = HeaderFooter { text: std::array::from_fn(|_| "Other".into()), ..Default::default() };
    let draft = Watermark { text: "Draft".into(), ..Default::default() };
    type Change<'a> = (&'a str, Box<dyn Fn(&mut Document, usize) + 'a>);
    let changes: [Change; 8] = [
        ("change a text", Box::new(|doc, page| update_content(doc, page, 0, &item("Changed")).unwrap())),
        ("change a picture", Box::new(|doc, page| update_content(doc, page, 1, &picture(1)).unwrap())),
        ("delete", Box::new(|doc, page| delete_content(doc, page, 0).unwrap())),
        ("add", Box::new(|doc, page| add_content(doc, page, &item("New")).map(drop).unwrap())),
        ("replace the header", Box::new(|doc, page| add_header_footer(doc, &[page], &hf, true, &cx()).unwrap())),
        ("remove the header", Box::new(|doc, page| assert_eq!(remove_marks(doc, &[page], MarkKind::HeaderFooter).unwrap(), 1))),
        ("add a watermark", Box::new(|doc, page| add_watermark(doc, &[page], &draft, true).unwrap())),
        ("move", Box::new(|doc, page| move_objects(doc, page, &[ObjectTarget { kind: ObjectKind::Added, index: 0 }], [5.0, 5.0]).unwrap())),
    ];
    for (what, change) in changes {
        for page in [0, 1] {
            let mut changed = doc.clone();
            change(&mut changed, page);
            let changed = reopen(&changed);
            for (other, before) in before.iter().enumerate() {
                assert_eq!(shown(&changed, other) == *before, other != page, "{what} on page {page}: page {other}");
            }
        }
    }
    let texts = |doc: &Document| -> Vec<String> {
        let items = list_added(doc).into_iter().filter(|item| item.page == 2);
        items.filter_map(|item| if let Content::Text(text) = item.content { Some(text.text) } else { None }).collect()
    };
    for (index, left) in [(0, ["Changed", words]), (1, [words, "Changed"])] {
        let mut changed = doc.clone();
        update_content(&mut changed, 2, index, &item("Changed")).unwrap();
        assert_eq!(texts(&reopen(&changed)), left);
        // The other one still has the fonts it is drawn in.
        let drawn = streams(&changed, 2)[1 - index].clone();
        let fonts = changed.read_dict(&shown(&changed, 2).1, b"Font").unwrap();
        let named: Vec<&str> = drawn.split_whitespace().filter_map(|word| word.strip_prefix("/PCAr")).collect();
        assert!(named.is_empty() != arabic && named.iter().all(|name| fonts.contains(format!("PCAr{name}").as_bytes())), "{named:?}: {fonts:?}");
        delete_content(&mut changed, 2, index).unwrap();
        assert_eq!(texts(&reopen(&changed)), [words]);
    }
}

#[test]
fn group_moves_handle_added_content_under_inherited_graphics_state() {
    let mut doc = text_page("2 0 0 2 10 20 cm BT /F1 12 Tf 40 250 Td (Native) Tj ET");
    added::add_content(
        &mut doc,
        0,
        &Content::Text(added::AddedText { text: "Added label".into(), rect: [50.0, 100.0, 200.0, 130.0], ..Default::default() }),
    )
    .unwrap();
    let before = text::text_lines(&doc, 0).unwrap();
    let target = editable_objects(&doc, 0).unwrap().iter().find(|o| o.target.kind == ObjectKind::Added).unwrap().target;
    move_objects(&mut doc, 0, &[target], [30.0, -20.0]).unwrap();
    let after = text::text_lines(&doc, 0).unwrap();
    for (old, new) in before.iter().zip(&after) {
        let delta = if old.text == "Added label" { [30.0, -20.0] } else { [0.0, 0.0] };
        assert!(close(new.rect, [old.rect[0] + delta[0], old.rect[1] + delta[1], old.rect[2] + delta[0], old.rect[3] + delta[1]]));
    }
}

#[test]
fn group_selection_refuses_incomplete_content_and_resource_budget_overruns() {
    for data in [
        format!("{} BT /F1 12 Tf 40 400 Td (Target) Tj ET", "q ".repeat(1025)),
        format!("{} BT /F1 12 Tf 40 400 Td (Target) Tj ET", "n ".repeat(100001)),
    ] {
        let mut doc = text_page(&data);
        let before = kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap();
        assert!(editable_objects(&doc, 0).is_err());
        assert!(move_objects(&mut doc, 0, &[ObjectTarget { kind: ObjectKind::Text, index: 0 }], [10.0, 10.0]).is_err());
        assert_eq!(kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap(), before);
    }
    let mut doc = text_page("BT /F1 12 Tf 40 400 Td (Target) Tj ET");
    let page = kition_pdf_model::pages(&doc)[0].obj;
    doc.update_dict(page, |d| d.set(b"Contents".to_vec(), Object::Ref(kition_pdf_cos::ObjRef::new(999999, 0)))).unwrap();
    assert!(editable_objects(&doc, 0).is_err(), "a missing stream cannot produce a partial inventory");
    let mut filter = Dict::new();
    filter.set(b"Filter".to_vec(), Object::name("NotAFilter"));
    let broken = doc.add(Object::Stream(Stream::from_raw(filter, vec![1, 2, 3])));
    doc.update_dict(page, |d| d.set(b"Contents".to_vec(), Object::Ref(broken))).unwrap();
    assert!(editable_objects(&doc, 0).is_err(), "an undecodable stream is refused");
}

#[test]
fn group_move_budget_refusals_keep_the_original_page_selectable() {
    let text = text_page(&format!("{} BT /F1 12 Tf 40 400 Td (Target) Tj ET", "n ".repeat(99_995)));
    assert_eq!(kition_pdf_content::parse(&page_content_bytes(&text, 0)).ops.len(), 100_000);
    let mut image = image_page();
    let page = kition_pdf_model::pages(&image)[0].obj;
    let bytes = format!("{} /Im0 Do {}", "q ".repeat(1024), "Q ".repeat(1024));
    let content = image.add(Object::Stream(Stream::flate(Dict::new(), bytes.as_bytes())));
    image.update_dict(page, |d| d.set(b"Contents".to_vec(), Object::Ref(content))).unwrap();
    for mut doc in [text, image] {
        let objects = editable_objects(&doc, 0).unwrap();
        assert_eq!(objects.len(), 1);
        let before = kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap();
        let error = move_objects(&mut doc, 0, &[objects[0].target], [10.0, 5.0]).unwrap_err();
        assert!(error.to_string().contains("too many content operations") || error.to_string().contains("nested too deeply"), "{error}");
        assert_eq!(kition_pdf_cos::write_full(&doc, &SaveOptions::default()).unwrap(), before);
        assert_eq!(editable_objects(&doc, 0).unwrap(), objects, "refusal retains a usable inventory");
    }
}

#[test]
fn an_edit_cannot_replace_a_stream_whose_newest_row_is_missing() {
    let old = image_page();
    let mut bytes = old.bytes().as_ref().clone();
    let prev = old.revisions().last().unwrap().xref_offset;
    let newer = stream("", "q 200 0 0 100 100 100 cm /Im0 Do Q BT /F1 12 Tf 72 700 Td (Caption) Tj 0 -12 Td (New line) Tj ET");
    bytes.extend(format!("4 0 obj\n{newer}\nendobj\n").bytes());
    let at = bytes.len();
    let [high, low] = u16::try_from(at).unwrap().to_be_bytes();
    bytes.extend(format!("7 0 obj\n<< /Type /XRef /Root 1 0 R /Size 8 /Prev {prev} /W [1 2 1] /Index [7 1 4 1] /Length 4 >>\nstream\n").bytes());
    bytes.extend([1, high, low, 0]);
    bytes.extend(format!("\nendstream\nendobj\nstartxref\n{at}\n%%EOF\n").bytes());
    let mut doc = Document::open(Arc::new(bytes)).unwrap();
    assert_eq!(text::text_lines(&doc, 0).unwrap().len(), 1);
    for result in [text::replace_line(&mut doc, 0, 0, "B"), text::replace_block(&mut doc, 0, 0, "B")] {
        let why = result.unwrap_err().to_string();
        assert!(why.contains("object 4") && why.contains("complete copy"), "{why}");
    }
    assert!(text::translate_blocks(&mut doc, 0, &[0], [1.0, 1.0]).is_err());
    assert_eq!(images::page_images(&doc, 0).unwrap().len(), 1);
    assert!(images::change_image(&mut doc, 0, 0, &images::ImageChange::Delete).is_err());
    assert!(!doc.is_modified());
}

/// A page of text in a font with two codes for a bullet (1 and 2), one for "fi" (43) and one whose
/// meaning the file does not say (3).
fn signs_page(content: &str) -> Document {
    own_font_page(content, "1 /bullet 2 /bullet 65 /A /B", "<43> <00660069>", &[500; 67])
}

/// A page of text in a font with these `differences` from the standard encoding, a map from its codes to
/// the characters they stand for, and the widths of its codes from 1 on.
fn own_font_page(content: &str, differences: &str, map: &str, widths: &[u32]) -> Document {
    let map = format!("1 begincodespacerange <00> <FF> endcodespacerange {} beginbfchar {map} endbfchar", map.split_whitespace().count() / 2);
    build(&[
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
        &stream("", content),
        &format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /ABCDEF+Signs /FirstChar 1 /LastChar {} /Widths [{}] /ToUnicode 6 0 R /Encoding << /Type /Encoding /Differences [{differences}] >> >>",
            widths.len(),
            widths.iter().map(|width| format!("{width} ")).collect::<String>()
        ),
        &stream("", &map),
    ])
}

/// The strings the page's text operators show.
fn shown(doc: &Document) -> Vec<Vec<u8>> {
    let ops = kition_pdf_content::parse(&page_content_bytes(doc, 0)).ops;
    let strings = ops.iter().filter(|op| op.op == b"Tj").filter_map(|op| match op.operands.first() {
        Some(Object::String(s)) => Some(s.bytes.to_vec()),
        _ => None,
    });
    strings.collect()
}

#[test]
fn what_an_edit_leaves_alone_keeps_its_own_codes() {
    const LINE: &str = "BT /F1 10 Tf 20 100 Td <02410343204201> Tj ET";
    let page = || signs_page(LINE);
    assert_eq!(text::text_lines(&page(), 0).unwrap()[0].text, "•Afi B•");
    // The second letter is written anew; the bullets, the ligature and the sign without a meaning stay.
    let mut line = page();
    assert_eq!(text::replace_line(&mut line, 0, 0, "•Afi A•").unwrap().substituted, None);
    assert_eq!(shown(&line), [b"\x02A\x03C A\x01".to_vec()]);
    let mut block = page();
    assert_eq!(text::replace_block(&mut block, 0, 0, "•Afi A•").unwrap().substituted, None);
    assert_eq!(shown(&block), [b"\x02A\x03C A\x01".to_vec()]);
    // Another size of the same text changes none of its codes.
    let mut style = page();
    text::rewrite_block(&mut style, 0, 0, None, &text::BlockStyle { size: Some(8.0), ..Default::default() }).unwrap();
    assert_eq!(shown(&style), [b"\x02A\x03C B\x01".to_vec()]);
    // A ligature that is cut is spelled out when the font can, and here it can't: another font takes the line,
    // unless a sign only this one has would be lost with it.
    assert!(matches!(text::replace_line(&mut page(), 0, 0, "•Af B•"), Err(EditError::Invalid(why)) if why.contains("no meaning")));
    let mut without = signs_page("BT /F1 10 Tf 20 100 Td <024143204201> Tj ET");
    assert_eq!(text::replace_line(&mut without, 0, 0, "•Af B•").unwrap().substituted.as_deref(), Some("Helvetica"));
    // New text at both ends and between leaves the rest alone.
    let mut grown = page();
    text::replace_line(&mut grown, 0, 0, "B •AfiA B• A").unwrap();
    assert_eq!(shown(&grown), [b"B \x02A\x03CA B\x01 A".to_vec()]);
    // Signs without a meaning stay on their side of a space, and those at the ends of the line at its ends.
    for (text, codes) in [("B BA", b"\x03B \x03BA\x03".to_vec()), ("A B", b"\x03A \x03B\x03".to_vec())] {
        let mut ends = signs_page("BT /F1 10 Tf 20 100 Td <03412003424103> Tj ET");
        assert_eq!(text::text_lines(&ends, 0).unwrap()[0].text, "A BA");
        text::replace_line(&mut ends, 0, 0, text).unwrap();
        assert_eq!(shown(&ends), [codes], "{text}");
    }
}

#[test]
fn a_line_with_an_unmapped_sign_is_not_a_duplicate() {
    let mut doc = signs_page("BT /F1 10 Tf 20 100 Td (A) Tj ET BT /F1 10 Tf 20 100 Td <4103> Tj ET");
    let lines = text::text_lines(&doc, 0).unwrap();
    assert_eq!((&*lines[0].text, &*lines[1].text), ("A", "A"));
    assert!(lines[0].decodable && !lines[1].decodable);
    text::replace_line(&mut doc, 0, 0, "B").unwrap();
    assert_eq!(shown(&doc), [b"B".to_vec(), b"A\x03".to_vec()]);
}

/// The text of a paragraph is its lines without the hyphens that end them, and each word keeps its codes.
#[test]
fn a_paragraph_keeps_its_own_codes_over_its_lines() {
    let mut doc = signs_page("BT /F1 10 Tf 20 100 Td <4143204202> Tj 0 -12 Td <4203014143> Tj ET");
    text::rewrite_block(&mut doc, 0, 0, None, &text::BlockStyle { width: Some(400.0), ..Default::default() }).unwrap();
    assert_eq!(shown(&doc), [b"AC B\x02 B\x03\x01AC".to_vec()]);
}

/// A letter pair the font shows with one sign is parted where the change parts it, and a sign without a meaning
/// stays though the letters on both its sides are changed.
#[test]
fn split_ligature_and_replace_neighbours() {
    let page = |content: &str| own_font_page(content, "1 /bullet 2 /bullet 65 /A /B 102 /f 105 /i", "<43> <00660069>", &[500; 105]);
    type Edit = fn(&mut Document, &str) -> Result<text::LineEdit, EditError>;
    let edits: [Edit; 2] = [|doc, text| text::replace_line(doc, 0, 0, text), |doc, text| text::replace_block(doc, 0, 0, text)];
    for edit in edits {
        for (content, was, text, codes) in [
            ("<43>", "fi", "f i", b"f i".to_vec()),
            ("<414342>", "AfiB", "Af iB", b"Af iB".to_vec()),
            ("<414342>", "AfiB", "BfiB", b"BCB".to_vec()),
            ("<410341>", "AA", "BB", b"B\x03B".to_vec()),
            ("<410341>", "AA", "ABA", b"A\x03BA".to_vec()),
        ] {
            let mut doc = page(&format!("BT /F1 10 Tf 20 100 Td {content} Tj ET"));
            assert_eq!(text::text_lines(&doc, 0).unwrap()[0].text, was);
            assert_eq!(edit(&mut doc, text).unwrap().substituted, None, "{was} to {text}");
            assert_eq!(shown(&doc), [codes], "{was} to {text}");
        }
        // Which of two bullets that look different went is not said.
        let mut doc = page("BT /F1 10 Tf 20 100 Td <41010242> Tj ET");
        let before = page_content_bytes(&doc, 0);
        assert!(matches!(edit(&mut doc, "A\u{2022}B"), Err(EditError::Invalid(_))));
        assert_eq!(page_content_bytes(&doc, 0), before);
        // Of two that are one sign it does not matter.
        let mut doc = page("BT /F1 10 Tf 20 100 Td <41010142> Tj ET");
        edit(&mut doc, "A\u{2022}B").unwrap();
        assert_eq!(shown(&doc), [b"A\x01B".to_vec()]);
    }
}

/// However long a line is, what stays between two changes keeps its codes, and each is as wide as it is.
#[test]
fn long_line_preserves_aliases() {
    let mut widths = [500; 67];
    widths[1] = 1000;
    let page = |content: &str| own_font_page(content, "1 /bullet 2 /bullet 65 /A /B", "<43> <00660069>", &widths);
    let inside: Vec<u8> = (0..1100).map(|n| if n % 2 == 0 { 1 } else { 2 }).collect();
    let hex: String = inside.iter().map(|code| format!("{code:02x}")).collect();
    let bullets = "\u{2022}".repeat(1100);
    let content = format!("BT /F1 10 Tf 20 100 Td <41{hex}42> Tj ET");
    let codes = [b"B".as_slice(), &inside, b"A"].concat();
    let mut line = page(&content);
    let width = |doc: &Document| text::text_lines(doc, 0).unwrap()[0].rect[2];
    let before = width(&line);
    assert_eq!(text::replace_line(&mut line, 0, 0, &format!("B{bullets}A")).unwrap().substituted, None);
    assert_eq!(shown(&line), std::slice::from_ref(&codes));
    assert!((width(&line) - before).abs() < 1e-6);
    let mut block = page(&content);
    assert_eq!(text::replace_block(&mut block, 0, 0, &format!("B{bullets}A")).unwrap().substituted, None);
    assert_eq!(shown(&block), [codes]);
    // Two words that read alike: the second is twice as wide, and has no room beside the first.
    let mut words = page("BT /F1 10 Tf 20 100 Td <4120010120020220> Tj ET");
    text::rewrite_block(&mut words, 0, 0, None, &text::BlockStyle { width: Some(40.0), ..Default::default() }).unwrap();
    assert_eq!(shown(&words), [b"A \x01\x01".to_vec(), b"\x02\x02".to_vec()]);
}

#[test]
fn a_long_line_cannot_lose_its_rendering_or_spacing() {
    let middle = "A".repeat(4100);
    let change = format!("B{middle}B");
    for runs in [format!("3 Tr (A) Tj 0 Tr ({middle}A) Tj"), format!("[(A) -100 ({middle}A)] TJ")] {
        let mut doc = signs_page(&format!("BT /F1 10 Tf 20 100 Td {runs} ET"));
        assert_eq!(text::text_lines(&doc, 0).unwrap()[0].text, format!("A{middle}A"));
        let before = page_content_bytes(&doc, 0);
        assert!(matches!(text::replace_line(&mut doc, 0, 0, &change), Err(EditError::Invalid(why)) if why.contains("two steps")));
        assert_eq!(page_content_bytes(&doc, 0), before);
    }
    let mut plain = signs_page(&format!("BT /F1 10 Tf 20 100 Td (A{middle}A) Tj ET"));
    text::replace_line(&mut plain, 0, 0, &change).unwrap();
    assert_eq!(text::text_lines(&plain, 0).unwrap()[0].text, change);
}

/// Text in another font that stands in a line or after it is neither part of the line nor a copy of it, and
/// stays where it is.
#[test]
fn mixed_fonts_keep_symbols_and_positions() {
    let others = |doc: &Document| -> Vec<(String, [f64; 4])> {
        text::text_lines(doc, 0).unwrap().into_iter().filter(|l| l.font == "F2").map(|l| (l.text, l.rect)).collect()
    };
    let same = |doc: &Document, before: &[(String, [f64; 4])], what: &str| {
        let after = others(doc);
        assert_eq!(after.len(), before.len(), "{what}: {after:?}");
        for ((was, at), (is, now)) in before.iter().zip(&after) {
            assert_eq!(was, is, "{what}");
            assert!(at.iter().zip(now).all(|(a, b)| (a - b).abs() < 0.01), "{what}: {is} was at {at:?} and is at {now:?}");
        }
    };
    for (what, content, line, text, others_there) in [
        ("kerned, then another font", "BT /F1 10 Tf 20 100 Td [(A) 120 (B)] TJ /F2 10 Tf (a) Tj ET BT /F2 10 Tf 22 100 Td (b) Tj ET", 0, "BB", 2),
        ("in the middle of a text object", "BT /F2 10 Tf 20 100 Td (a) Tj /F1 10 Tf [(A) 120 (B)] TJ /F2 10 Tf (b) Tj ET", 1, "BA", 2),
        ("lines that move down by themselves", "BT /F1 10 Tf 12 TL 20 100 Td (AB) ' /F2 10 Tf (a) ' ET", 0, "BA", 1),
        ("a line that sets its spacing", "BT /F1 10 Tf 12 TL 20 100 Td 0 2 (AB) \" /F2 10 Tf (ab) ' ET", 0, "BA", 1),
    ] {
        let before = others(&text_page(content));
        assert_eq!(before.len(), others_there, "{what}");
        let mut doc = text_page(content);
        text::replace_line(&mut doc, 0, line, text).unwrap();
        same(&doc, &before, what);
        assert!(text::text_lines(&doc, 0).unwrap().iter().any(|l| l.text == text), "{what}");
        let mut doc = text_page(content);
        text::replace_block(&mut doc, 0, line, text).unwrap();
        same(&doc, &before, what);
        assert!(text::text_blocks(&doc, 0).unwrap().iter().any(|b| b.text == text), "{what}");
    }
    // What stays of the line keeps the distances the file gives its letters.
    let mut doc = text_page("BT /F1 10 Tf 20 100 Td [(A) 120 (V) -300 (AB)] TJ ET");
    assert_eq!(text::text_lines(&doc, 0).unwrap()[0].text, "AV AB");
    text::replace_line(&mut doc, 0, 0, "AV AC").unwrap();
    let ops = kition_pdf_content::parse(&page_content_bytes(&doc, 0)).ops;
    let numbers = ops.iter().find(|op| op.is("TJ")).and_then(|op| op.operands.first()).and_then(Object::as_array).unwrap();
    assert_eq!(numbers.iter().filter_map(Object::as_f64).collect::<Vec<_>>(), [120.0, -300.0]);
    assert_eq!(text::text_lines(&doc, 0).unwrap()[0].text, "AV AC");
}

/// Text written from right to left is in the page in the order it is seen, and is read in the other. An edit in
/// place says so and changes nothing; its size and colour can be changed.
#[test]
fn rtl_edit_round_trip() {
    let page = || own_font_page("BT /F1 10 Tf 20 100 Td <0102> Tj ET", "1 /aleph 2 /bet", "<01> <05D0> <02> <05D1>", &[500; 67]);
    let before = page_content_bytes(&page(), 0);
    for text in ["\u{5D0}\u{5D1}\u{5D0}", "\u{5D1}\u{5D0}", "AB"] {
        let mut doc = page();
        for done in [text::replace_line(&mut doc, 0, 0, text), text::replace_block(&mut doc, 0, 0, text)] {
            let Err(EditError::Invalid(why)) = done else { panic!("{text} was written") };
            assert!(why.contains("right to left"), "{why}");
        }
        assert_eq!(page_content_bytes(&doc, 0), before);
    }
    // Into a line that has none it can't be written either.
    assert!(text::replace_line(&mut signs_page("BT /F1 10 Tf 20 100 Td <41> Tj ET"), 0, 0, "\u{5D0}").is_err());
    let mut style = page();
    text::rewrite_block(&mut style, 0, 0, None, &text::BlockStyle { size: Some(8.0), ..Default::default() }).unwrap();
    assert_eq!(shown(&style), [vec![1, 2]]);
    // It can be taken away.
    let mut gone = page();
    text::replace_line(&mut gone, 0, 0, "").unwrap();
    assert!(text::text_lines(&reopen(&gone), 0).unwrap().iter().all(|l| l.text.is_empty()));
}
