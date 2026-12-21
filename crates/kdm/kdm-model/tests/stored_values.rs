//! What a `kit.pdf` KDM state stores has the shapes its schema describes (KitModel M31), and the
//! values follow M28 and M29: a document using every feature the KDM state stores (pages with
//! boxes, labels and a rotation; comments with replies, states and colours; links; text, choice
//! and check box fields; nested bookmarks) and an overlay holding every form of PDF object, a
//! freed object, an added object a list leaves out and the trailer; and every PDF the repository
//! commits, opened. Each is checked with `kition_kdm::testing::conformance`: the schema describes
//! every value, every type it names resolves, and the content holds what it describes. The
//! minimal file `docs/format.md` shows is what the kit stores for a one-page PDF.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;

use common::{add_note, edit, fill, first, repo_pdfs};
use kdm_model::PdfSession;
use kition_kit::kdm::KdmState;
use kition_kit::kdm::testing::conformance;
use kition_pdf_cos::{Dict, Document, ObjRef, Object, PdfString, Stream};
use serde_json::{Map, Value};

/// A PDF written by hand from numbered object bodies, its cross-reference table counted.
fn hand_written(objects: &[(u32, &str)]) -> Vec<u8> {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    let size = objects.iter().map(|(num, _)| *num).max().unwrap_or(0) + 1;
    let mut offsets = vec![None; size as usize];
    for (num, body) in objects {
        offsets[*num as usize] = Some(bytes.len());
        bytes.extend_from_slice(format!("{num} 0 obj\n{body}\nendobj\n").as_bytes());
    }
    let xref = bytes.len();
    bytes.extend_from_slice(format!("xref\n0 {size}\n").as_bytes());
    for offset in &offsets {
        match offset {
            Some(at) => bytes.extend_from_slice(format!("{at:010} 00000 n \n").as_bytes()),
            None => bytes.extend_from_slice(b"0000000000 65535 f \n"),
        }
    }
    bytes.extend_from_slice(format!("trailer\n<< /Size {size} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes());
    bytes
}

fn open(bytes: Vec<u8>) -> Document {
    Document::open(Arc::new(bytes)).unwrap_or_else(|error| panic!("open: {error}"))
}

/// Two labelled pages (the first with a crop box, the second 600 × 400 and turned a quarter); a
/// highlight with a reply, a reply to that reply and an `Accepted` state reply; a grey note with a
/// check reply; a CMYK square with an RGB fill and no name, author or date; a link to a web
/// address and one to a page; a text field with a value, default, label and maximum length; a
/// combo box with choices whose widget is turned; a check box that is on; a bookmark that goes to
/// a page with a child that goes to another; and a spare object nothing references.
fn every_feature() -> Document {
    let mut doc = open(hand_written(&[
        (
            1,
            "<< /Type /Catalog /Pages 2 0 R /Outlines 5 0 R /PageLabels << /Nums [0 << /S /r >>] >> \
             /AcroForm << /Fields [40 0 R 41 0 R 42 0 R] /DA (/Helv 0 Tf 0 g) >> >>",
        ),
        (2, "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>"),
        (
            3,
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /CropBox [10 10 602 782.5] \
             /Annots [10 0 R 11 0 R 12 0 R 13 0 R 14 0 R 15 0 R 16 0 R 20 0 R 21 0 R 40 0 R 41 0 R 42 0 R] >>",
        ),
        (4, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 400] /Rotate 90 /Annots [17 0 R] >>"),
        (5, "<< /Type /Outlines /First 30 0 R /Last 30 0 R /Count 2 >>"),
        (
            10,
            "<< /Type /Annot /Subtype /Highlight /NM (hl) /T (Ada) /Contents (Check this) /M (D:20261120100000+01'00') \
             /Rect [72 700 200 720] /QuadPoints [72 720 200 720 72 700 200 700] /C [1 1 0] /CA 0.5 >>",
        ),
        (11, "<< /Type /Annot /Subtype /Text /NM (r1) /IRT 10 0 R /T (Bob) /Contents (Agreed) /M (D:20261120113000Z) /Rect [72 700 92 720] >>"),
        (
            12,
            "<< /Type /Annot /Subtype /Text /NM (s1) /IRT 10 0 R /T (Bob) /Contents (Accepted set by Bob) /State (Accepted) /StateModel (Review) \
             /M (D:20261120113500Z) /Rect [72 700 92 720] >>",
        ),
        (13, "<< /Type /Annot /Subtype /Text /NM (r2) /IRT 11 0 R /T (Ada) /Contents (Thanks) /M (D:20261121) /Rect [72 700 92 720] >>"),
        (14, "<< /Type /Annot /Subtype /Text /NM (n1) /T (Cy) /Contents (A note) /M (D:20261121083000-05'00') /Rect [300 500 320 520] /C [0.5] >>"),
        (15, "<< /Type /Annot /Subtype /Text /NM (m1) /IRT 14 0 R /T (Cy) /State (Marked) /StateModel (Marked) /Rect [300 500 320 520] >>"),
        (16, "<< /Type /Annot /Subtype /Square /Rect [100 100 200 150.25] /C [0 0 0 1] /IC [0 1 0] /F 128 /BS << /W 2 >> >>"),
        (17, "<< /Type /Annot /Subtype /Text /NM (p2) /Contents (Turned) /M (D:2026) /Rect [100 50 140 70] >>"),
        (20, "<< /Type /Annot /Subtype /Link /NM (l1) /Rect [10 10 50 30] /A << /S /URI /URI (https://example.com) >> /C [0.25] >>"),
        (21, "<< /Type /Annot /Subtype /Link /NM (l2) /Rect [10 40 50 60] /Dest [4 0 R /Fit] /C [0 0 1] /Border [0 0 1.5] >>"),
        (30, "<< /Title (Chapter) /Parent 5 0 R /Dest [3 0 R /XYZ null null 0] /First 31 0 R /Last 31 0 R /Count 1 >>"),
        (31, "<< /Title (Section) /Parent 30 0 R /Dest [4 0 R /Fit] >>"),
        (
            40,
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /TU (Your name) /MaxLen 40 /V (Ada) /DV (Nobody) /Q 1 \
             /Rect [72 600 300 624] /P 3 0 R >>",
        ),
        (
            41,
            "<< /Type /Annot /Subtype /Widget /FT /Ch /Ff 131072 /T (Size) /Opt [[(S) (Small)] [(L) (Large)]] /V (L) /DV (S) \
             /Rect [72 500 200 520] /P 3 0 R /MK << /R 90 >> >>",
        ),
        (
            42,
            "<< /Type /Annot /Subtype /Widget /FT /Btn /T (Agree) /V /Yes /AS /Yes /AP << /N << /Yes 43 0 R /Off 43 0 R >> >> \
             /Rect [72 450 90 468] /P 3 0 R >>",
        ),
        (43, "<< /Type /XObject /Subtype /Form /BBox [0 0 18 18] /Length 0 >>\nstream\n\nendstream"),
        (50, "<< /Spare true >>"),
    ]));
    // The highlight's author's identity, as the session writes it while the document is open (a
    // file holds none).
    doc.update_dict(ObjRef::new(10, 0), |d| d.set(b"KitionAuthor".to_vec(), Object::String(PdfString::literal(b"user:ada".to_vec())))).unwrap();
    doc
}

/// A dictionary of every form of PDF object the overlay stores: null, a boolean, integers within
/// and beyond ±2^53, reals (one not finite), strings (UTF-8, hexadecimal, not UTF-8), names (UTF-8
/// and not), an array, a dictionary with a key that is not UTF-8, a reference, and streams small
/// enough to be inline and large enough to be an asset.
fn every_object_form(doc: &mut Document) -> ObjRef {
    let mut inner = Dict::new();
    inner.set(b"Inner".to_vec(), Object::Bool(false));
    inner.set(vec![0xff, 0xfe], Object::Int(1));
    let mut small = Dict::new();
    small.set(b"Length".to_vec(), Object::Int(5));
    let small = doc.add(Object::Stream(Stream::from_raw(small, b"hello".to_vec())));
    let mut large = Dict::new();
    large.set(b"Length".to_vec(), Object::Int(300));
    let large = doc.add(Object::Stream(Stream::from_raw(large, vec![b'x'; 300])));
    let mut d = Dict::new();
    d.set(b"Null".to_vec(), Object::Null);
    d.set(b"Bool".to_vec(), Object::Bool(true));
    d.set(b"Int".to_vec(), Object::Int(-42));
    d.set(b"Huge".to_vec(), Object::Int(1 << 60));
    d.set(b"Real".to_vec(), Object::Real(0.25));
    d.set(b"Infinite".to_vec(), Object::Real(f64::INFINITY));
    d.set(b"Text".to_vec(), Object::String(PdfString { bytes: "Grüße".as_bytes().to_vec(), hex: false }));
    d.set(b"Hex".to_vec(), Object::String(PdfString { bytes: b"AB".to_vec(), hex: true }));
    d.set(b"Binary".to_vec(), Object::String(PdfString { bytes: vec![0xfe, 0xff, 0x00], hex: false }));
    d.set(b"Name".to_vec(), Object::Name(b"Value".to_vec()));
    d.set(b"NameBin".to_vec(), Object::Name(vec![0xc3, 0x28]));
    d.set(b"Array".to_vec(), Object::Array(vec![Object::Null, Object::Int(1), Object::Real(1.5), Object::Ref(small)]));
    d.set(b"Dict".to_vec(), Object::Dict(inner));
    d.set(b"Small".to_vec(), Object::Ref(small));
    d.set(b"Large".to_vec(), Object::Ref(large));
    doc.add(Object::Dict(d))
}

/// The every-feature document in a KDM state, edited so that its overlay holds every kind of entry:
/// a note and a filled field (objects added and changed), every form of object (the trailer
/// changed to reference it), a freed object, and an added annotation its page does not list.
fn every_feature_session() -> PdfSession {
    let mut session = first(&every_feature());
    edit(&mut session, |doc| {
        add_note(doc, 0, "Added");
        fill(doc, "Grace");
    });
    edit(&mut session, |doc| {
        let all = every_object_form(doc);
        doc.trailer_mut().set(b"KitionTest".to_vec(), Object::Ref(all));
    });
    edit(&mut session, |doc| doc.free(ObjRef::new(50, 0)));
    edit(&mut session, |doc| {
        let mut annot = Dict::new();
        annot.set(b"Type".to_vec(), Object::name("Annot"));
        annot.set(b"Subtype".to_vec(), Object::name("Text"));
        annot.set(b"P".to_vec(), Object::Ref(ObjRef::new(3, 0)));
        annot.set(b"Rect".to_vec(), Object::Array(vec![Object::Int(0), Object::Int(0), Object::Int(20), Object::Int(20)]));
        doc.add(Object::Dict(annot));
    });
    session
}

/// The KDM state's content, as its file would hold it.
fn content(kdm_state: &KdmState) -> Value {
    let bytes = kdm_state.content_snapshot().unwrap_or_else(|error| panic!("content: {error}"));
    serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("content.json: {error}"))
}

/// The objects of `content` of type `ty`.
fn of_type<'a>(content: &'a Value, ty: &str) -> Vec<&'a Map<String, Value>> {
    content["objects"].as_object().into_iter().flatten().filter_map(|(_, object)| object.as_object()).filter(|object| object["$type"] == ty).collect()
}

/// Asserts that `kdm_state`'s content conforms: the schema describes every value, every type it
/// names resolves, and the content holds what it describes.
fn assert_conforms(what: &str, kdm_state: &KdmState) {
    let report = conformance(kdm_state).unwrap_or_else(|error| panic!("{what}: {error}"));
    assert!(report.is_clean(), "{what}:\n{report}");
}

#[test]
fn a_document_with_every_feature_conforms_to_the_schema() {
    let session = every_feature_session();
    let kdm_state = session.kdm_state();
    assert_conforms("every feature", kdm_state);
    // The document holds what the test means it to: every type, and every kind of overlay entry.
    let stored = content(kdm_state);
    for ty in ["Pdf", "Page", "Annotation", "Link", "Field", "Bookmark", "CommentThread", "Comment"] {
        assert!(!of_type(&stored, ty).is_empty(), "no {ty} object: {stored}");
    }
    let overlay = of_type(&stored, "Pdf")[0]["overlay"].as_object().cloned().unwrap_or_default();
    let text = Value::Object(overlay.clone()).to_string();
    assert!(overlay.contains_key("trailer"), "a trailer entry: {text}");
    assert!(overlay.values().any(|entry| entry.get("freed").is_some()), "a freed entry: {text}");
    assert!(overlay.values().any(|entry| entry.get("detached").is_some()), "an entry a list leaves out: {text}");
    for form in ["\"null\":true", "\"int\":", "\"real\":", "\"realBits\":", "\"str\":", "\"bin\":", "\"hex\":true", "\"name\":", "\"nameBin\":"] {
        assert!(text.contains(form), "an object written {form}: {text}");
    }
    for form in ["\"keyBin\":", "\"stream\":", "\"inline\":", "\"data\":", "\"ref\":"] {
        assert!(text.contains(form), "an object written {form}: {text}");
    }
    // A widget's rotation is clockwise (`/MK /R 90` turns it counterclockwise), and a choice is an
    // object of its export value and its text (KitModel M28(e), M29).
    let size = of_type(&stored, "Field").into_iter().find(|field| field["name"] == "Size").unwrap_or_else(|| panic!("no field Size: {stored}"));
    assert_eq!(size["widgets"][0]["rotation"], 270, "{size:?}");
    assert_eq!(size["options"], serde_json::json!([{ "value": "S", "label": "Small" }, { "value": "L", "label": "Large" }]));
}

#[test]
fn a_peer_opened_from_a_snapshot_reads_the_same_conforming_content() {
    let session = every_feature_session();
    let peer = common::peer(&session);
    assert_conforms("a peer", peer.kdm_state());
    assert!(peer.document().trailer().get(b"KitionTest").is_some(), "the peer reads the overlay back");
}

/// The PDFs under `conformance/`.
fn conformance_pdfs() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../conformance");
    let mut out: Vec<PathBuf> = std::fs::read_dir(&dir)
        .unwrap_or_else(|error| panic!("{}: {error}", dir.display()))
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "pdf"))
        .collect();
    out.sort();
    out
}

#[test]
fn every_committed_pdf_opens_as_content_that_conforms_to_the_schema() {
    let committed = repo_pdfs();
    assert!(!committed.is_empty(), "the repository commits PDFs");
    for path in &committed {
        let doc = open(std::fs::read(path).unwrap_or_else(|error| panic!("{}: {error}", path.display())));
        let session = first(&doc);
        assert_conforms(&path.display().to_string(), session.kdm_state());
    }
    // The conformance checker's inputs include files damaged on purpose: each one this kit opens
    // is checked.
    let mut opened = 0;
    for path in conformance_pdfs() {
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
        let Ok(doc) = Document::open(Arc::new(bytes)) else { continue };
        let Ok(session) = PdfSession::create(&doc, None) else { continue };
        assert_conforms(&path.display().to_string(), session.kdm_state());
        opened += 1;
    }
    assert!(opened > 0, "no PDF of conformance/ opened");
}

/// The JSON block of `docs/format.md`'s "A minimal file" section.
fn minimal_file_on_the_format_page() -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../docs/format.md");
    let page = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let section = page.split_once("## A minimal file").map_or("", |(_, rest)| rest);
    let block = section.split_once("```json\n").and_then(|(_, rest)| rest.split_once("\n```")).map(|(block, _)| block);
    let block = block.unwrap_or_else(|| panic!("docs/format.md: no ```json block under \"A minimal file\""));
    serde_json::from_str(block).unwrap_or_else(|error| panic!("docs/format.md: the minimal file is not JSON: {error}"))
}

/// The ids of `content`'s objects by type, for the types that have exactly one object.
fn ids_by_type(content: &Value) -> std::collections::BTreeMap<String, Option<String>> {
    let mut out = std::collections::BTreeMap::new();
    for (id, object) in content.get("objects").and_then(Value::as_object).into_iter().flatten() {
        let ty = object.get("$type").and_then(Value::as_str).unwrap_or_default().to_owned();
        out.entry(ty).and_modify(|seen| *seen = None).or_insert_with(|| Some(id.clone()));
    }
    out
}

/// The one-page PDF of the format page's minimal file.
fn one_page() -> Document {
    open(hand_written(&[
        (1, "<< /Type /Catalog /Pages 2 0 R >>"),
        (2, "<< /Type /Pages /Kids [3 0 R] /Count 1 >>"),
        (3, "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] >>"),
    ]))
}

#[test]
fn the_minimal_file_on_the_format_page_is_what_the_kit_stores() {
    let session = first(&one_page());
    let stored = content(session.kdm_state());
    let page = minimal_file_on_the_format_page();
    // The kit mints new object ids and a new epoch for every KDM state: the page's stand for them,
    // matched by type (each type has one object here) and the epoch by its member.
    let mut text = stored.to_string();
    let theirs = ids_by_type(&page);
    for (ty, ours) in ids_by_type(&stored) {
        if let (Some(ours), Some(Some(theirs))) = (ours, theirs.get(&ty))
            && ours != *theirs
        {
            text = text.replace(&ours, theirs);
        }
    }
    let epoch = |content: &Value| content["objects"]["pdf"]["epoch"].as_str().map(str::to_owned);
    if let (Some(ours), Some(theirs)) = (epoch(&stored), epoch(&page)) {
        text = text.replace(&ours, &theirs);
    }
    let stored: Value = serde_json::from_str(&text).unwrap_or_else(|error| panic!("{error}"));
    let pretty = serde_json::to_string_pretty(&stored).unwrap_or_default();
    assert!(stored == page, "docs/format.md's minimal file is not what the kit stores; the kit stores:\n{pretty}");
    assert_conforms("the minimal file", session.kdm_state());
}
