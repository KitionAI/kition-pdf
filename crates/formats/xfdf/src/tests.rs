use std::sync::Arc;

use kition_pdf_annot::{Markup, Meta, NewAnnotation, Shape, StampKind, Style, add_annotation, add_reply, summaries};
use kition_pdf_cos::{SaveOptions, write_full};
use kition_pdf_forms::{NewField, add_field, fields, set_value};

use super::*;

/// Two blank pages with three fields (text, check box, list).
fn blank() -> Document {
    let mut doc = Document::new_empty();
    let pages = doc.get(doc.root().unwrap()).as_dict().unwrap().reference(b"Pages").unwrap();
    let mut kids = Vec::new();
    for _ in 0..2 {
        let mut p = Dict::new();
        p.set(b"Type".to_vec(), Object::name("Page"));
        p.set(b"Parent".to_vec(), Object::Ref(pages));
        p.set(b"MediaBox".to_vec(), Object::Array(vec![0.into(), 0.into(), 600.into(), 800.into()]));
        kids.push(Object::Ref(doc.add(p)));
    }
    doc.update_dict(pages, |d| {
        d.set(b"Count".to_vec(), Object::Int(kids.len() as i64));
        d.set(b"Kids".to_vec(), Object::Array(kids));
    })
    .unwrap();
    add_field(&mut doc, 0, [50.0, 700.0, 250.0, 720.0], &NewField::Text { multiline: false }, Some("Name")).unwrap();
    add_field(&mut doc, 0, [50.0, 650.0, 64.0, 664.0], &NewField::CheckBox, Some("Agree")).unwrap();
    add_field(
        &mut doc,
        1,
        [50.0, 600.0, 250.0, 660.0],
        &NewField::List { options: vec![("A".into(), "A".into()), ("B".into(), "B".into()), ("C".into(), "C".into())], multi: true },
        Some("Pick"),
    )
    .unwrap();
    Document::open(Arc::new(write_full(&doc, &SaveOptions::default()).unwrap())).unwrap()
}

/// The blank document with comments and values.
fn filled() -> Document {
    let mut doc = blank();
    let meta = |id: &str| Meta { date: Some("D:20261002120000Z".into()), id: id.into(), author_id: None };
    let note = Shape::Note { at: [100.0, 500.0], icon: kition_pdf_annot::NoteIcon::Comment };
    add_annotation(
        &mut doc,
        &NewAnnotation {
            page: 0,
            style: Style::default_for(&note),
            shape: note,
            contents: "Check this <now> & \"later\"".into(),
            author: "Ada".into(),
        },
        &meta("n1"),
    )
    .unwrap();
    let hl = Shape::TextMarkup { kind: Markup::Highlight, quads: vec![[10.0, 110.0, 90.0, 110.0, 10.0, 100.0, 90.0, 100.0]] };
    add_annotation(
        &mut doc,
        &NewAnnotation { page: 1, style: Style::default_for(&hl), shape: hl, contents: String::new(), author: "Bob".into() },
        &meta("h1"),
    )
    .unwrap();
    let ink = Shape::Ink { strokes: vec![vec![[10.0, 10.0], [20.0, 30.0], [40.0, 20.0]]] };
    add_annotation(
        &mut doc,
        &NewAnnotation { page: 1, style: Style::default_for(&ink), shape: ink, contents: "scribble".into(), author: "Bob".into() },
        &meta("i1"),
    )
    .unwrap();
    let note_index = summaries(&doc).iter().find(|s| s.subtype == "Text").map(|s| s.index).unwrap();
    add_reply(&mut doc, 0, note_index, "Agreed", "Bob", &meta("r1")).unwrap();
    set_value(&mut doc, "Name", &FieldValue::Text("Ada Lovelace".into())).unwrap();
    set_value(&mut doc, "Agree", &FieldValue::Check(true)).unwrap();
    set_value(&mut doc, "Pick", &FieldValue::Choice(vec!["A".into(), "C".into()])).unwrap();
    doc
}

fn comment_view(doc: &Document) -> Vec<String> {
    summaries(doc)
        .iter()
        .map(|s| {
            format!(
                "{} p{} {:?} by {:?}: {:?} reply_to={:?}",
                s.subtype,
                s.page,
                s.rect.map(|v| v.round()),
                s.author,
                s.contents,
                s.in_reply_to.is_some()
            )
        })
        .collect()
}

fn values(doc: &Document) -> Vec<(String, Vec<String>)> {
    fields(doc).into_iter().map(|f| (f.name, f.value)).collect()
}

#[test]
fn xfdf_round_trips_comments_and_values() {
    let src = filled();
    let xfdf = export_xfdf(&src, true, true, "form.pdf");
    assert!(xfdf.contains("<text page=\"0\"") && xfdf.contains("&lt;now&gt; &amp; &quot;later&quot;"), "{xfdf}");
    assert!(xfdf.contains("<highlight page=\"1\"") && xfdf.contains("coords=\"10,110,90,110,10,100,90,100\""));
    assert!(xfdf.contains("<gesture>10,10;20,30;40,20</gesture>"));
    assert!(xfdf.contains("inreplyto=\""), "replies keep their thread");
    assert!(xfdf.contains("<field name=\"Pick\"><value>A</value><value>C</value></field>"));
    let mut dst = blank();
    let r = import(&mut dst, xfdf.as_bytes()).unwrap();
    assert_eq!((r.comments, r.fields), (4, 3), "{r:?}");
    assert_eq!(comment_view(&dst), comment_view(&src));
    assert_eq!(values(&dst), values(&src));
    // Importing again replaces (same names) instead of duplicating.
    import(&mut dst, xfdf.as_bytes()).unwrap();
    assert_eq!(summaries(&dst).len(), summaries(&src).len());
    // Comments only.
    let only = export_xfdf(&src, true, false, "form.pdf");
    assert!(!only.contains("<fields>"));
}

#[test]
fn fdf_round_trips_values_and_comments() {
    let src = filled();
    let fdf = export_fdf(&src, true, true, "form.pdf");
    assert!(fdf.starts_with(b"%FDF-1.2"));
    let mut dst = blank();
    let r = import(&mut dst, &fdf).unwrap();
    assert_eq!(r.fields, 3);
    assert_eq!(values(&dst), values(&src));
    assert!(r.comments >= 3, "{r:?}");
    assert!(summaries(&dst).iter().any(|s| s.contents.as_deref() == Some("scribble")));
    assert_eq!(comment_view(&dst), comment_view(&src), "replies keep their thread");
}

/// One page with a check box whose on state is the Shift-JIS name 「はい」 (`/#82#CD#82#A2`).
fn shift_jis_check_box() -> Document {
    let objs = [
        "<< /Type /Catalog /Pages 2 0 R /AcroForm 4 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 600 800] >>",
        "<< /Type /Page /Parent 2 0 R /Annots [5 0 R] >>",
        "<< /Fields [5 0 R] >>",
        "<< /Type /Annot /Subtype /Widget /FT /Btn /T (agree) /V /Off /AS /Off /Rect [50 700 64 714] /P 3 0 R /AP << /N << /Off 6 0 R /#82#CD#82#A2 6 0 R >> >> >>",
        "<< /Length 0 >>\nstream\n\nendstream",
    ];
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
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).as_bytes());
    Document::open(Arc::new(out)).unwrap()
}

#[test]
fn non_utf8_check_box_states_round_trip() {
    let sjis_hai: &[u8] = b"\x82\xcd\x82\xa2";
    let mut src = shift_jis_check_box();
    set_value(&mut src, "agree", &FieldValue::Check(true)).unwrap();
    // FDF writes the state's own bytes, not its #XX text.
    let fdf = export_fdf(&src, false, true, "form.pdf");
    let name: &[u8] = b"/#82#CD#82#A2";
    assert!(fdf.windows(name.len()).any(|w| w == name), "{}", String::from_utf8_lossy(&fdf));
    for data in [fdf, export_xfdf(&src, false, true, "form.pdf").into_bytes()] {
        let mut dst = shift_jis_check_box();
        assert_eq!(import(&mut dst, &data).unwrap().fields, 1);
        assert_eq!(values(&dst), values(&src));
        let w = fields(&dst).into_iter().next().unwrap().widgets[0].obj;
        assert_eq!(dst.get(w).as_dict().unwrap().name(b"AS"), Some(sjis_hai));
    }
}

/// Who each comment replies to, by name, with its review state.
fn threads(doc: &Document) -> Vec<(Option<String>, Option<String>, Option<String>)> {
    summaries(doc).into_iter().map(|s| (s.name, s.in_reply_to, s.state)).collect()
}

/// A note with two replies and an Accepted review status keeps its thread through FDF.
#[test]
fn fdf_keeps_replies_and_review_status_on_their_note() {
    let mut src = blank();
    let meta = |id: &str| Meta { date: Some("D:20261002120000Z".into()), id: id.into(), author_id: None };
    let note = Shape::Note { at: [100.0, 100.0], icon: kition_pdf_annot::NoteIcon::Comment };
    add_annotation(
        &mut src,
        &NewAnnotation { page: 1, style: Style::default_for(&note), shape: note, contents: "Literal Note".into(), author: "Alpha".into() },
        &meta("note"),
    )
    .unwrap();
    let index = summaries(&src).iter().find(|s| s.subtype == "Text").map(|s| s.index).unwrap();
    add_reply(&mut src, 1, index, "Reply One", "Beta", &meta("one")).unwrap();
    add_reply(&mut src, 1, index, "Reply Two", "Gamma", &meta("two")).unwrap();
    kition_pdf_annot::set_review_state(&mut src, 1, index, kition_pdf_annot::ReviewState::Accepted, "Review", &meta("status")).unwrap();
    let want = threads(&src);
    assert_eq!(want.iter().filter(|t| t.1.as_deref() == Some("note")).count(), 3, "{want:?}");

    let fdf = export_fdf(&src, true, false, "notes.pdf");
    // Every cross-reference entry points at its object (other readers trust the table).
    let tail = std::str::from_utf8(&fdf[fdf.windows(5).position(|w| w == b"xref\n").unwrap()..]).unwrap();
    let xref: usize = tail.lines().skip_while(|l| *l != "startxref").nth(1).unwrap().parse().unwrap();
    assert!(fdf[xref..].starts_with(b"xref\n0 6\n"), "{tail}");
    for (num, line) in tail.lines().skip(3).take(5).enumerate() {
        let at: usize = line[..10].parse().unwrap();
        assert!(fdf[at..].starts_with(format!("{} 0 obj\n", num + 1).as_bytes()), "object {}: {line}", num + 1);
    }
    let mut dst = blank();
    assert_eq!(import(&mut dst, &fdf).unwrap().comments, 4);
    assert_eq!(threads(&dst), want);
    assert_eq!(comment_view(&dst), comment_view(&src));
    // Importing again replaces the thread instead of duplicating or detaching it.
    import(&mut dst, &fdf).unwrap();
    assert_eq!(threads(&dst), want);
}

/// FDFs with direct comment dictionaries and no /IRT import too.
#[test]
fn fdf_with_direct_comments_still_imports() {
    let fdf = b"%FDF-1.2\n1 0 obj\n<< /FDF << /Annots [<< /Type /Annot /Subtype /Text /Rect [10 10 30 30] /Contents (old) /NM (a) /Page 0 >>] >> >>\nendobj\ntrailer\n<< /Root 1 0 R >>\n%%EOF\n";
    let mut dst = blank();
    assert_eq!(import(&mut dst, fdf).unwrap().comments, 1);
    assert_eq!(threads(&dst), vec![(Some("a".into()), None, None)]);
}

/// /IRT pointing at itself, at a missing object, at a non-comment or in a cycle neither panics
/// nor loops; only a real parent is linked.
#[test]
fn hostile_fdf_reply_parents_are_ignored() {
    let fdf = b"%FDF-1.2\n1 0 obj\n<< /FDF << /Annots [2 0 R 3 0 R 4 0 R 5 0 R 6 0 R] >> >>\nendobj\n\
2 0 obj\n<< /Subtype /Text /Rect [0 0 9 9] /NM (self) /IRT 2 0 R /Page 0 >>\nendobj\n\
3 0 obj\n<< /Subtype /Text /Rect [0 0 9 9] /NM (missing) /IRT 99 0 R /Page 0 >>\nendobj\n\
4 0 obj\n<< /Subtype /Text /Rect [0 0 9 9] /NM (cycle-a) /IRT 5 0 R /Page 0 >>\nendobj\n\
5 0 obj\n<< /Subtype /Text /Rect [0 0 9 9] /NM (cycle-b) /IRT 4 0 R /Page 0 >>\nendobj\n\
6 0 obj\n<< /Subtype /Text /Rect [0 0 9 9] /NM (number) /IRT 42 /Page 99 >>\nendobj\n\
trailer\n<< /Root 1 0 R >>\n%%EOF\n";
    let mut dst = blank();
    assert_eq!(import(&mut dst, fdf).unwrap().comments, 4);
    let t = threads(&dst);
    let parent = |nm: &str| t.iter().find(|x| x.0.as_deref() == Some(nm)).and_then(|x| x.1.clone());
    assert_eq!(parent("self"), None);
    assert_eq!(parent("missing"), None);
    assert_eq!((parent("cycle-a").as_deref(), parent("cycle-b").as_deref()), (Some("cycle-b"), Some("cycle-a")));
}

#[test]
fn form_data_as_xml_csv_and_text() {
    let src = filled();
    let xml = export_data(&src, Format::Xml);
    assert!(xml.contains("<Name>Ada Lovelace</Name>") && xml.contains("<Agree>Yes</Agree>"), "{xml}");
    let txt = export_data(&src, Format::Txt);
    assert_eq!(txt, "Name\tAgree\tPick\nAda Lovelace\tYes\tA, C\n");
    let csv_text = export_data(&src, Format::Csv);
    assert_eq!(csv_text, "Name,Agree,Pick\nAda Lovelace,Yes,\"A, C\"\n");
    for data in [xml, txt] {
        let mut dst = blank();
        let r = import(&mut dst, data.as_bytes()).unwrap();
        assert!(r.fields >= 2, "{r:?}");
        assert_eq!(values(&dst)[0].1, ["Ada Lovelace"]);
        assert_eq!(values(&dst)[1].1, ["Yes"]);
    }
    let mut dst = blank();
    import(&mut dst, b"Name,Agree\n\"Lovelace, Ada\",Off\n").unwrap();
    assert_eq!(values(&dst)[0].1, ["Lovelace, Ada"]);
}

#[test]
fn csv_values_may_span_lines() {
    // A quoted CSV value may hold line breaks (export_data writes multiline text that way): the
    // record goes on to the closing quote, so later columns still import.
    let mut dst = blank();
    let r = import(&mut dst, b"Name,Agree\r\n\"Ada \"\"the\"\"\r\nCountess\",Yes\r\n").unwrap();
    assert_eq!(r.fields, 2, "{r:?}");
    assert!(values(&dst)[0].1[0].starts_with("Ada \"the\"") && values(&dst)[0].1[0].ends_with("Countess"), "{:?}", values(&dst));
    assert_eq!(values(&dst)[1].1, ["Yes"]);
    // A header without a record is still not a data file.
    assert!(import(&mut blank(), b"Name,Agree\r\n").is_err());
    // An unterminated quote runs to the end of the file and is read leniently, as before.
    assert!(import(&mut blank(), b"Name,Agree\r\n\"Ada, Yes\r\n").is_ok());
}

#[test]
fn multi_select_lists_round_trip_through_xml_csv_and_text() {
    let src = filled();
    for format in [Format::Xml, Format::Csv, Format::Txt] {
        let mut dst = blank();
        let r = import(&mut dst, export_data(&src, format).as_bytes()).unwrap();
        assert!(r.rejected.is_empty(), "{format:?}: {r:?}");
        assert_eq!(values(&dst)[2].1, ["A", "C"], "{format:?}");
    }
}

#[test]
fn bad_data_is_refused_with_a_reason() {
    let mut dst = blank();
    assert!(matches!(import(&mut dst, b"<xfdf><annots>"), Err(DataError::Malformed(_))));
    assert_eq!(import(&mut dst, b"Unknown\nvalue\n"), Err(DataError::NothingImported));
    assert_eq!(Format::from_extension("XFDF"), Some(Format::Xfdf));
    assert_eq!(Format::from_extension("docx"), None);
}

#[test]
fn data_files_merge_into_a_spreadsheet() {
    let src = filled();
    let xfdf = export_xfdf(&src, false, true, "form.pdf");
    let fdf = export_fdf(&src, false, true, "form.pdf");
    let mut other = blank();
    set_value(&mut other, "Name", &FieldValue::Text("Grace \"Amazing\" Hopper, RADM".into())).unwrap();
    let pdf = kition_pdf_cos::write_full(&other, &Default::default()).unwrap();
    let rows: Vec<_> = [xfdf.as_bytes(), &fdf[..], &pdf[..]].iter().map(|b| data_values(b).unwrap()).collect();
    assert_eq!(rows[0], rows[1], "XFDF and FDF carry the same values");
    let csv = merge_csv(&rows);
    let lines: Vec<&str> = csv.lines().collect();
    assert_eq!(lines[0], "Name,Agree,Pick");
    assert_eq!(lines[1], "Ada Lovelace,Yes,\"A, C\"");
    assert!(lines[3].starts_with("\"Grace \"\"Amazing\"\" Hopper, RADM\",Off,"), "{csv}");
    assert_eq!(data_values(b"not data"), Err(DataError::UnknownFormat));
}

#[test]
fn unicode_annotation_colours_are_ignored_without_panicking() {
    for attr in ["color", "interior-color"] {
        let mut doc = blank();
        let xml = format!(
            r##"<xfdf xmlns="http://ns.adobe.com/xfdf/"><annots><square page="0" rect="10,10,50,50" name="unicode-colour" {attr}="#€€" /></annots></xfdf>"##
        );
        let report = import(&mut doc, xml.as_bytes()).unwrap();
        assert_eq!(report.comments, 1);
    }
}

/// Importing the same note again must not leave the earlier pop-up on the page.
#[test]
fn reimporting_a_note_replaces_its_popup() {
    let xfdf = concat!(
        r#"<xfdf xmlns="http://ns.adobe.com/xfdf/"><annots><text page="0" name="n1" rect="10,10,30,30"><contents>body</contents>"#,
        r#"<popup page="0" rect="40,10,140,60" open="no"/></text></annots></xfdf>"#,
    );
    let mut doc = blank();
    for _ in 0..3 {
        import(&mut doc, xfdf.as_bytes()).unwrap();
    }
    let page = kition_pdf_model::pages(&doc)[0].obj;
    let annots = doc.get(page).as_dict().and_then(|p| p.get(b"Annots").cloned()).and_then(|a| doc.resolve(&a).as_array().cloned()).unwrap();
    let refs: Vec<ObjRef> = annots.iter().filter_map(|a| a.as_ref()).collect();
    let is_popup = |r: &ObjRef| doc.get(*r).as_dict().and_then(|d| d.name(b"Subtype")) == Some(b"Popup".as_slice());
    let popups: Vec<ObjRef> = refs.iter().copied().filter(is_popup).collect();
    assert_eq!(popups.len(), 1, "one current pop-up, not one per import");
    let parent = doc.get(popups[0]).as_dict().and_then(|d| d.reference(b"Parent")).unwrap();
    assert!(refs.contains(&parent), "the pop-up belongs to a note that is still on the page");
}

/// The `/Vertices` of every annotation on the document's pages, by subtype.
fn vertices(doc: &Document) -> Vec<(String, Vec<f64>)> {
    let mut out = Vec::new();
    for p in kition_pdf_model::pages(doc) {
        for a in p.dict.get(b"Annots").map(|a| doc.resolve(a)).and_then(|a| a.as_array().cloned()).unwrap_or_default() {
            let Some(d) = doc.resolve(&a).as_dict().cloned() else { continue };
            let sub = String::from_utf8_lossy(d.name(b"Subtype").unwrap_or_default()).into_owned();
            let v = nums_of(doc, d.get(b"Vertices"));
            if !v.is_empty() {
                out.push((sub, v));
            }
        }
    }
    out
}

/// XFDF exchange dropped polygon and polyline vertices, so the
/// imported comments had no shape (and no appearance).
#[test]
fn xfdf_keeps_polygon_and_polyline_vertices() {
    let mut src = blank();
    let meta = |id: &str| Meta { date: Some("D:20261002120000Z".into()), id: id.into(), author_id: None };
    let polygon = Shape::Polygon { vertices: vec![[100.0, 100.0], [200.0, 120.0], [150.0, 220.5]], cloud: false };
    let polyline = Shape::PolyLine {
        vertices: vec![[50.0, 300.0], [120.0, 380.0], [200.0, 310.0]],
        start: kition_pdf_annot::LineEnding::None,
        end: kition_pdf_annot::LineEnding::ClosedArrow,
    };
    for (page, shape, id) in [(0, polygon, "pg"), (1, polyline, "pl")] {
        let new = NewAnnotation { page, style: Style::default_for(&shape), shape, contents: id.into(), author: "Ada".into() };
        add_annotation(&mut src, &new, &meta(id)).unwrap();
    }
    let xfdf = export_xfdf(&src, true, false, "shapes.pdf");
    assert!(xfdf.contains("<vertices>100,100;200,120;150,220.5</vertices>"), "{xfdf}");
    assert!(xfdf.contains("<vertices>50,300;120,380;200,310</vertices>"), "{xfdf}");
    let mut dst = blank();
    let r = import(&mut dst, xfdf.as_bytes()).unwrap();
    assert_eq!(r.comments, 2, "{r:?}");
    assert_eq!(vertices(&dst), vertices(&src));
    // The imported shapes are drawn again.
    for p in kition_pdf_model::pages(&dst) {
        for a in p.dict.get(b"Annots").map(|a| dst.resolve(a)).and_then(|a| a.as_array().cloned()).unwrap_or_default() {
            let d = dst.resolve(&a).as_dict().cloned().unwrap();
            assert!(d.get(b"AP").is_some(), "{d:?}");
        }
    }
    // Loose input: a stray trailing number is dropped and only whole points are kept.
    let odd = r#"<?xml version="1.0"?><xfdf xmlns="http://ns.adobe.com/xfdf/"><annots>
        <polygon page="0" rect="0,0,50,50" name="odd"><vertices>1,2;3,4;5,6;7</vertices></polygon>
        <polygon page="0" rect="0,0,50,50" name="none"><vertices>junk</vertices></polygon>
        </annots></xfdf>"#;
    let mut dst = blank();
    import(&mut dst, odd.as_bytes()).unwrap();
    assert_eq!(vertices(&dst), vec![("Polygon".to_string(), vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0])]);
}

#[test]
fn xfdf_keeps_callout_leader_inset_and_ending() {
    let mut src = blank();
    let shape = Shape::Callout {
        rect: [40.0, 300.0, 180.0, 360.0],
        knee: [260.0, 330.0],
        point: [320.0, 200.0],
        font_size: 12.0,
        ending: kition_pdf_annot::LineEnding::ClosedArrow,
    };
    let meta = Meta { date: Some("D:20261002120000Z".into()), id: "c1".into(), author_id: None };
    add_annotation(
        &mut src,
        &NewAnnotation { page: 0, style: Style::default_for(&shape), shape, contents: "leader".into(), author: "Ada".into() },
        &meta,
    )
    .unwrap();
    let xfdf = export_xfdf(&src, true, false, "form.pdf");
    let mut dst = blank();
    import(&mut dst, xfdf.as_bytes()).unwrap();
    let callout_keys = |doc: &Document| {
        let page = kition_pdf_model::pages(doc).remove(0);
        let annots = page.dict.get(b"Annots").map(|a| doc.resolve(a)).and_then(|a| a.as_array().cloned()).unwrap_or_default();
        let d = annots.iter().filter_map(|a| doc.resolve(a).as_dict().cloned()).find(|d| d.name(b"Subtype") == Some(b"FreeText")).unwrap();
        (
            nums_of(doc, d.get(b"Rect")),
            nums_of(doc, d.get(b"CL")),
            nums_of(doc, d.get(b"RD")),
            d.name(b"IT").map(<[u8]>::to_vec),
            d.get(b"LE").and_then(|o| o.as_name()).map(<[u8]>::to_vec),
        )
    };
    let want = callout_keys(&src);
    assert_eq!(want.1.len(), 6, "{want:?}");
    assert_eq!(callout_keys(&dst), want, "{xfdf}");
}

/// The drawing of the first annotation of the kind `subtype` on the first page.
fn drawn(doc: &Document, subtype: &[u8]) -> String {
    let page = kition_pdf_model::pages(doc).remove(0);
    let annots = page.dict.get(b"Annots").map(|a| doc.resolve(a)).and_then(|a| a.as_array().cloned()).unwrap_or_default();
    let d = annots.iter().filter_map(|a| doc.resolve(a).as_dict().cloned()).find(|d| d.name(b"Subtype") == Some(subtype)).unwrap();
    let normal = d.get(b"AP").and_then(Object::as_dict).and_then(|ap| ap.reference(b"N")).expect("a look");
    let Object::Stream(normal) = doc.get(normal).as_ref().clone() else { panic!("no appearance") };
    String::from_utf8_lossy(&normal.decoded().unwrap()).into_owned()
}

/// `shape` on a page turned by 90 degrees, and the same page and annotation taken over by XFDF.
fn taken_over(shape: Shape) -> (Document, Document, String) {
    let mut src = blank();
    let page = kition_pdf_model::pages(&src)[0].obj;
    src.update_dict(page, |d| d.set(b"Rotate".to_vec(), Object::Int(90))).unwrap();
    let meta = Meta { date: Some("D:20261002120000Z".into()), id: "t1".into(), author_id: None };
    // A colour XFDF writes exactly.
    let style = Style { color: [0.2, 0.6, 0.2].into(), ..Style::default_for(&shape) };
    let new = NewAnnotation { page: 0, style, shape, contents: "upright".into(), author: "Ada".into() };
    add_annotation(&mut src, &new, &meta).unwrap();
    let xfdf = export_xfdf(&src, true, false, "form.pdf");
    let mut dst = blank();
    import(&mut dst, xfdf.as_bytes()).unwrap();
    (src, dst, xfdf)
}

#[test]
fn xfdf_keeps_how_far_a_text_box_is_turned() {
    let (src, dst, xfdf) = taken_over(Shape::TextBox { rect: [40.0, 300.0, 60.0, 420.0], font_size: 12.0 });
    assert!(xfdf.contains(" rotation=\"90\""), "{xfdf}");
    let look = drawn(&src, b"FreeText");
    assert!(look.contains("0 1 -1 0 60 300 cm"), "{look}");
    assert_eq!(drawn(&dst, b"FreeText"), look);
}

/// XFDF names a stamp and does not draw it. A stamp taken over had no look at all, turned or not.
#[test]
fn xfdf_keeps_the_look_of_a_stamp() {
    for (stamp, by) in [(StampKind::Approved, None), (StampKind::DynReviewed, Some("By Ada at 12:00 <2 Oct>".to_owned()))] {
        let (src, dst, xfdf) = taken_over(Shape::Stamp { rect: [40.0, 300.0, 90.0, 470.0], stamp, by });
        assert_eq!(drawn(&dst, b"Stamp"), drawn(&src, b"Stamp"), "{xfdf}");
        assert!(drawn(&src, b"Stamp").contains("0 1 -1 0 90 300 cm"), "{xfdf}");
    }
}

/// A comments file with one stamp of the name `icon` and what stands in it.
fn stamp_file(icon: &str, inside: &str) -> String {
    format!(
        r#"<xfdf xmlns="http://ns.adobe.com/xfdf/"><annots><stamp page="0" rect="10,10,110,60" name="s1" icon="{icon}">{inside}</stamp></annots></xfdf>"#
    )
}

/// The `<appearance>` of the XML of a drawing.
fn appearance_of(xml: &str) -> String {
    use base64::Engine as _;
    format!("<appearance>\n{}\n</appearance>", base64::engine::general_purpose::STANDARD.encode(xml))
}

/// The normal appearance of the only stamp of `doc`.
fn stamp_form(doc: &Document) -> Option<kition_pdf_cos::Stream> {
    let page = kition_pdf_model::pages(doc)[0].dict.clone();
    let annots = doc.resolve(page.get(b"Annots")?).as_array()?.clone();
    let stamp = annots.iter().map(|a| doc.resolve(a)).find(|a| a.as_dict().is_some_and(|d| d.name(b"Subtype") == Some(b"Stamp")))?;
    let ap = doc.resolve(stamp.as_dict()?.get(b"AP")?);
    match doc.resolve(ap.as_dict()?.get(b"N")?).as_ref() {
        Object::Stream(form) => Some(form.clone()),
        _ => None,
    }
}

#[test]
fn a_stamp_is_read_with_the_drawing_another_program_gave_it() {
    // The bytes of a stream as in a file (hexadecimal), as text, and as what its filters give.
    let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <DICT KEY="AP"><STREAM KEY="N">
          <ARRAY KEY="BBox"><FIXED VAL="0.0"/><INT VAL="0"/><FIXED VAL="100.0"/><INT VAL="50"/></ARRAY>
          <ARRAY KEY="Matrix"><INT VAL="1"/><INT VAL="0"/><INT VAL="0"/><INT VAL="1"/><INT VAL="0"/><INT VAL="0"/></ARRAY>
          <DICT KEY="Resources"><DICT KEY="XObject"><STREAM KEY="Fm#C4">
            <NAME KEY="Subtype" VAL="Form"/><NAME KEY="Filter" VAL="FlateDecode"/>
            <ARRAY KEY="BBox"><INT VAL="0"/><INT VAL="0"/><INT VAL="1"/><INT VAL="1"/></ARRAY>
            <DATA MODE="FILTERED" ENCODING="HEX">30 20 67</DATA>
          </STREAM></DICT><UNKNOWN KEY="X"/></DICT>
          <INT KEY="StructParent" VAL="4"/>
          <NAME KEY="Filter" VAL="ASCIIHexDecode"/>
          <DATA MODE="RAW" ENCODING="HEX">33313230
            36373e</DATA>
        </STREAM></DICT>"#;
    // `Approved` is a name we have a look for: the file's own goes before it.
    for icon in ["Approved", "Other"] {
        let mut doc = blank();
        assert_eq!(import(&mut doc, stamp_file(icon, &appearance_of(xml)).as_bytes()).unwrap().comments, 1);
        let form = stamp_form(&doc).unwrap();
        assert_eq!(form.decoded().unwrap(), b"1 g", "{icon}");
        assert!(!form.dict.contains(b"StructParent"));
        let resources = form.dict.get(b"Resources").and_then(Object::as_dict).unwrap();
        assert_eq!(resources.len(), 1, "what is of no known type is passed over");
        let inner = resources.get(b"XObject").and_then(Object::as_dict).unwrap().get(b"Fm\xC4").unwrap();
        let Object::Stream(inner) = doc.resolve(inner).as_ref().clone() else { panic!("no stream") };
        assert_eq!(inner.decoded().unwrap(), b"0 g");
    }
    let text = r#"<DICT KEY="AP"><STREAM KEY="N"><ARRAY KEY="BBox"><INT VAL="0"/><INT VAL="0"/><INT VAL="9"/><INT VAL="9"/></ARRAY>
        <NAME KEY="Filter" VAL="LZWDecode"/><DATA MODE="FILTERED" ENCODING="ASCII">0 0 9 9 re f</DATA></STREAM></DICT>"#;
    let mut doc = blank();
    import(&mut doc, stamp_file("Other", &appearance_of(text)).as_bytes()).unwrap();
    assert_eq!(stamp_form(&doc).unwrap().decoded().unwrap(), b"0 0 9 9 re f");
}

#[test]
fn a_stamp_whose_drawing_can_not_be_read_is_there_without_it() {
    let form = |inside: &str| format!(r#"<DICT KEY="AP"><STREAM KEY="N">{inside}<DATA MODE="RAW" ENCODING="HEX">30</DATA></STREAM></DICT>"#);
    let bounds = r#"<ARRAY KEY="BBox"><INT VAL="0"/><INT VAL="0"/><INT VAL="9"/><INT VAL="9"/></ARRAY>"#;
    let damaged = [
        "<appearance>not base64!</appearance>".to_owned(),
        appearance_of("no XML"),
        appearance_of("<DICT KEY=\"AP\"/>"),
        // No box; a box of three sides; one of no numbers.
        appearance_of(&form("")),
        appearance_of(&form(r#"<ARRAY KEY="BBox"><INT VAL="0"/><INT VAL="0"/><INT VAL="9"/></ARRAY>"#)),
        appearance_of(&form(r#"<ARRAY KEY="BBox"><INT VAL="0"/><INT VAL="0"/><INT VAL="x"/><INT VAL="9"/></ARRAY>"#)),
        // Boxes that show nothing: one of no width, and one the matrix folds to a line.
        appearance_of(&form(&bounds.replacen("VAL=\"9\"", "VAL=\"0\"", 1))),
        appearance_of(&form(&format!(
            "{bounds}<ARRAY KEY=\"Matrix\">{}</ARRAY>",
            [1, 1, 1, 1, 0, 0].map(|n| format!("<INT VAL=\"{n}\"/>")).concat()
        ))),
        appearance_of(&form(&format!("{bounds}<ARRAY KEY=\"Matrix\">{}<NULL/></ARRAY>", "<INT VAL=\"0\"/>".repeat(6)))),
        // Half a byte.
        appearance_of(&form(bounds).replace(">30<", ">3<")),
        // Nested deeper, and in more parts, than a drawing is.
        appearance_of(&form(&format!("{bounds}<DICT KEY=\"A\">{}{}</DICT>", "<DICT KEY=\"A\">".repeat(60), "</DICT>".repeat(60)))),
        appearance_of(&form(&format!("{bounds}<DICT KEY=\"A\">{}{}</DICT>", "<DICT KEY=\"A\">".repeat(50_000), "</DICT>".repeat(50_000)))),
        appearance_of(&form(&format!("{bounds}<ARRAY KEY=\"A\">{}</ARRAY>", "<INT VAL=\"1\"/>".repeat(60_000)))),
        // More XML, and more bytes, than those take.
        appearance_of(&form(&format!("{bounds}{}", "<!---->".repeat(200_000)))),
        appearance_of(&form(bounds).replace("\"HEX\">30<", &format!("\"ASCII\">{}<", "0".repeat((32 << 20) + 1)))),
    ];
    for appearance in &damaged {
        let mut doc = blank();
        assert_eq!(import(&mut doc, stamp_file("Other", appearance).as_bytes()).unwrap().comments, 1);
        assert!(stamp_form(&doc).is_none(), "{}", appearance.get(..60).unwrap_or(appearance));
        // One we have a look for has that.
        let mut doc = blank();
        import(&mut doc, stamp_file("Approved", appearance).as_bytes()).unwrap();
        assert!(stamp_form(&doc).is_some());
    }
    // The form they are made of is one.
    let mut doc = blank();
    import(&mut doc, stamp_file("Other", &appearance_of(&form(bounds))).as_bytes()).unwrap();
    assert_eq!(stamp_form(&doc).unwrap().decoded().unwrap(), b"0");
}

/// XFDF has no way to say that two parts are one, or that a part is in itself; FDF has.
#[test]
fn what_a_drawing_uses_twice_is_once_in_fdf() {
    let mut doc = blank();
    let page = kition_pdf_model::pages(&doc)[0].obj;
    let bounds = || Object::Array(vec![0.into(), 0.into(), 9.into(), 9.into()]);
    let mut font = Dict::new();
    font.set(b"Type".to_vec(), Object::name("Font"));
    font.set(b"Alternate".to_vec(), Object::Array(vec![Object::Null, 7.into()]));
    let font_said = Object::Dict(font.clone());
    let font = doc.add(font);
    let resources = doc.add(Object::Null);
    // Names a program may give them, which in a stream would name its page and its layer.
    let mut fonts = Dict::new();
    fonts.set(b"P".to_vec(), Object::Ref(font));
    fonts.set(b"OC".to_vec(), Object::Ref(font));
    let mut held = Dict::new();
    held.set(b"Font".to_vec(), Object::Dict(fonts));
    doc.set(resources, held.clone());
    let mut form = Dict::new();
    form.set(b"BBox".to_vec(), bounds());
    form.set(b"Resources".to_vec(), Object::Ref(resources));
    form.set(b"StructParents".to_vec(), Object::Int(3));
    let form = doc.add(Object::Stream(kition_pdf_cos::Stream::flate(form, b"0 g")));
    // One of the two states of the stamp shows.
    let mut states = Dict::new();
    states.set(b"Off".to_vec(), Object::Ref(font));
    states.set(b"On".to_vec(), Object::Ref(form));
    let mut ap = Dict::new();
    ap.set(b"N".to_vec(), Object::Dict(states));
    let mut stamp = Dict::new();
    stamp.set(b"AS".to_vec(), Object::name("On"));
    stamp.set(b"Type".to_vec(), Object::name("Annot"));
    stamp.set(b"Subtype".to_vec(), Object::name("Stamp"));
    stamp.set(b"Name".to_vec(), Object::name("Other"));
    stamp.set(b"NM".to_vec(), PdfString::text("s1"));
    stamp.set(b"Rect".to_vec(), bounds());
    stamp.set(b"AP".to_vec(), Object::Dict(ap));
    let stamp = doc.add(stamp);
    let widgets = doc.read_array(doc.get(page).as_dict().unwrap(), b"Annots").unwrap();
    let list: Vec<Object> = widgets.into_iter().chain([Object::Ref(stamp)]).collect();
    doc.update_dict(page, |d| d.set(b"Annots".to_vec(), Object::Array(list))).unwrap();

    // Whether the two fonts of the stamp taken over are one.
    let fonts = |data: &[u8]| {
        let mut to = blank();
        import(&mut to, data).unwrap();
        let form = stamp_form(&to)?;
        assert_eq!(form.decoded().unwrap(), b"0 g");
        assert!(!form.dict.contains(b"StructParents"));
        let resources = to.resolve(form.dict.get(b"Resources").unwrap());
        let fonts = to.resolve(resources.as_dict().unwrap().get(b"Font").unwrap()).as_dict().unwrap().clone();
        let [a, b] = [&b"P"[..], b"OC"].map(|name| (fonts.reference(name), to.resolve(fonts.get(name).unwrap()).as_ref().clone()));
        assert_eq!(a.1, font_said, "nothing in a list keeps its place");
        assert_eq!(a.1, b.1);
        Some(a.0.is_some() && a.0 == b.0)
    };
    assert_eq!(fonts(export_xfdf(&doc, true, false, "a.pdf").as_bytes()), Some(false));
    assert_eq!(fonts(&export_fdf(&doc, true, false, "a.pdf")), Some(true));
    // The form is one of its own resources.
    let mut forms = Dict::new();
    forms.set(b"Itself".to_vec(), Object::Ref(form));
    held.set(b"XObject".to_vec(), Object::Dict(forms));
    doc.set(resources, held);
    assert_eq!(fonts(export_xfdf(&doc, true, false, "a.pdf").as_bytes()), None);
    assert_eq!(fonts(&export_fdf(&doc, true, false, "a.pdf")), Some(true));
    // One of more bytes than a drawing has.
    let Object::Stream(mut large) = doc.get(form).as_ref().clone() else { panic!("no stream") };
    large.raw = vec![0; (32 << 20) + 1].into();
    doc.set(form, large);
    assert_eq!(fonts(&export_fdf(&doc, true, false, "a.pdf")), None);
}

/// The parser goes a call deeper with each element in another: enough of them ended the program.
#[test]
fn elements_nested_without_end_are_refused() {
    let nested = format!("<xfdf>{}{}</xfdf>", "<a>".repeat(200_000), "</a>".repeat(200_000));
    assert!(matches!(import(&mut blank(), nested.as_bytes()), Err(DataError::Malformed(_))));
    assert_eq!(data_values(nested.as_bytes()), Err(DataError::UnknownFormat));
    for (xml, depth) in [
        ("<a><b/><b></b><b c='/>' d=\"it's>\"><c/></b></a>", 2),
        ("<?xml version='1.0'?><a><!--></a><b>--><b><![CDATA[</b></a><c>]]></b></a>", 2),
        ("<a><b", 1),
        ("no element > at all", 0),
    ] {
        assert!(!nests_deeper(xml, depth), "{xml}");
        assert!(depth == 0 || nests_deeper(xml, depth - 1), "{xml}");
    }
}
