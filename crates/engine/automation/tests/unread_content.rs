//! Regression `issue-export-says-what-it-lacks`: a file made of a page that is damaged in part holds what can be read of it,
//! as it always did, and the answer says which page that is, and why.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::PathBuf;

use kition_pdf_automation::{Automation, Content};
use serde_json::{Value, json};

/// A zlib stream that says it holds eight bytes as they are and holds four.
const CUT: &[u8] = &[0x78, 0x9c, 0x01, 0x08, 0x00, 0xf7, 0xff, 0x00, 0x00, 0xff, 0xff];
const FIRST: &str = "BT /F1 12 Tf 72 700 Td (First part) Tj ET";
const SECOND: &str = "BT /F1 12 Tf 72 600 Td (Second part) Tj ET";
/// What a form draws.
const IN_A_FORM: &str = "BT /F1 12 Tf 72 500 Td (In a form) Tj ET";

fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

fn form(dict: &str, data: &[u8]) -> Vec<u8> {
    stream(&format!("/Type /XObject /BBox [0 0 600 800] /Resources << /Font << /F1 9 0 R >> >> {dict}"), data)
}

/// A whole zlib stream of `data`, held as they are in one block.
fn stored(data: &[u8]) -> Vec<u8> {
    let length = u16::try_from(data.len()).unwrap().to_le_bytes();
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), byte| ((a + u32::from(*byte)) % 65521, (a + u32::from(*byte) + b) % 65521));
    [&[0x78, 0x01, 0x01][..], &length[..], &length.map(|byte| !byte), data, &((b << 16) | a).to_be_bytes()].concat()
}

/// A file with the objects `objects` and its catalog (1), and the font Helvetica (9).
fn pdf(objects: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let font = b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>".to_vec();
    let mut objects = [&[(1, b"<< /Type /Catalog /Pages 2 0 R >>".to_vec()), (9, font)][..], objects].concat();
    objects.sort_by_key(|(num, _)| *num);
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut rows = String::from("xref\n0 1\n0000000000 65535 f \n");
    for (num, object) in &objects {
        rows.push_str(&format!("{num} 1\n{:010} 00000 n \n", out.len()));
        out.extend(format!("{num} 0 obj\n").bytes());
        out.extend_from_slice(object);
        out.extend_from_slice(b"\nendobj\n");
    }
    let (size, at) = (objects.last().unwrap().0 + 1, out.len());
    out.extend(format!("{rows}trailer\n<< /Root 1 0 R /Size {size} >>\nstartxref\n{at}\n%%EOF\n").bytes());
    out
}

/// A file of one page with the content stream `content`.
fn one_page(content: &[u8]) -> Vec<u8> {
    let page = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 5 0 R >>".to_vec();
    pdf(&[(2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec()), (3, page), (5, content.to_vec())])
}

/// A file whose first page has two content streams, [`FIRST`] and `second`, and whose second one shows `Another page`. The
/// objects `more` go with them: 20 is the form that is drawn as `/Fm`, 21 the one drawn as `/No`.
fn damaged(second: &[u8], more: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let page = |contents: &str, more: &str| {
        let resources = "/Resources << /Font << /F1 9 0 R >> /XObject << /Fm 20 0 R /No 21 0 R >> >>";
        format!("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents {contents} {resources} {more} >>").into_bytes()
    };
    let mut objects = vec![
        (2, b"<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>".to_vec()),
        (3, page("[5 0 R 6 0 R]", if more.iter().any(|(num, _)| *num == 30) { "/Annots [30 0 R]" } else { "" })),
        (4, page("7 0 R", "")),
        (5, stream("", FIRST.as_bytes())),
        (6, second.to_vec()),
        (7, stream("", b"BT /F1 12 Tf 72 700 Td (Another page) Tj ET")),
    ];
    objects.extend_from_slice(more);
    pdf(&objects)
}

/// An open document in a folder of its own.
struct Open {
    tools: Automation,
    dir: PathBuf,
    doc: u64,
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Open {
    fn new(name: &str, file: &[u8]) -> Self {
        let dir = std::env::temp_dir().join(format!("kition-pdf-unread-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("page.pdf"), file).unwrap();
        let mut tools = Automation::new().with_root(&dir).unwrap();
        let opened = tools.call("doc_open", &json!({ "path": "page.pdf" })).unwrap();
        let Some(Content::Json(opened)) = opened.into_iter().next() else { panic!("no answer") };
        Self { tools, dir, doc: opened["doc"].as_u64().unwrap() }
    }

    fn call(&mut self, name: &str, mut args: Value) -> Result<Value, String> {
        args["doc"] = json!(self.doc);
        match self.tools.call(name, &args).map_err(|e| e.to_string())?.into_iter().next() {
            Some(Content::Json(answer)) => Ok(answer),
            other => panic!("expected JSON: {other:?}"),
        }
    }

    /// The text of the file exported as `ext`, and what the answer says with it.
    fn export(&mut self, ext: &str) -> Result<(String, Vec<String>), String> {
        let name = format!("out.{ext}");
        let tool = if ext == "txt" { "doc_export_text" } else { "doc_export_office" };
        let answer = self.call(tool, json!({ "path": name }))?;
        let file = std::fs::read(self.dir.join(&name)).unwrap();
        let text = if ext == "docx" { part(&file, "word/document.xml") } else { String::from_utf8(file).unwrap() };
        let warnings = answer.get("warnings").map(|all| all.as_array().unwrap().iter().map(|one| one.as_str().unwrap().to_owned()).collect());
        assert_ne!(warnings, Some(Vec::new()), "nothing to say is not said");
        Ok((text, warnings.unwrap_or_default()))
    }
}

/// The part `name` of a Word file.
fn part(zip: &[u8], name: &str) -> String {
    let at = |i: usize, n: usize| zip[i..i + n].iter().rev().fold(0usize, |v, b| v << 8 | *b as usize);
    let mut i = 0;
    while zip[i..].starts_with(b"PK\x03\x04") {
        let (size, name_len) = (at(i + 18, 4), at(i + 26, 2));
        let data = i + 30 + name_len;
        if &zip[i + 30..data] == name.as_bytes() {
            let mut s = String::new();
            std::io::Read::read_to_string(&mut flate2::read::DeflateDecoder::new(&zip[data..data + size]), &mut s).unwrap();
            return s;
        }
        i = data + size;
    }
    panic!("{name} missing")
}

struct Row {
    name: &'static str,
    file: Vec<u8>,
    /// What the files show besides the first content stream and the second page.
    shows: &'static [&'static str],
    /// What the answer says of page 1; nothing when it was read in full.
    says: Option<&'static str>,
}

/// The second content stream, or what it draws, damaged in the ways that earlier passed for whole, and files that are
/// whole although their dictionaries point to what is not.
fn rows() -> Vec<Row> {
    let name = |name: &str| name.as_bytes().to_vec();
    let no_end = {
        // One block that is not the last, and neither the last one nor the checksum.
        let length = u16::try_from(SECOND.len()).unwrap().to_le_bytes();
        [&[0x78, 0x01, 0x00][..], &length[..], &length.map(|byte| !byte), SECOND.as_bytes()].concat()
    };
    let hex: String = SECOND.bytes().map(|byte| format!("{byte:02x}")).collect();
    let unreadable = b"<< /Token (kept) /Key <48ZZ> >>".to_vec();
    let then_the_form = |times: usize| stream("", format!("{} /Fm Do", "/No Do ".repeat(times)).as_bytes());
    let (flate, whole) = ("/Filter /FlateDecode", form("/Subtype /Form", IN_A_FORM.as_bytes()));
    let row = |name, file, shows, says| Row { name, file, shows, says };
    vec![
        row("flate", damaged(&stream(flate, CUT), &[]), &[], Some("content stream 2 (object 6): FlateDecode")),
        row("filter", damaged(&stream("/Filter 11 0 R", b"4254zz"), &[(11, name("/ASCIIHexDecode"))]), &[], Some("ASCIIHexDecode")),
        row(
            "filter-in-list",
            damaged(&stream("/Filter [11 0 R]", b"4254zz"), &[(11, name("/ASCIIHexDecode"))]),
            &[],
            Some("content stream 2 (object 6): ASCIIHexDecode"),
        ),
        row("run", damaged(&stream("/Filter /RunLengthDecode", &[0x20]), &[]), &[], Some("RunLengthDecode")),
        row("lzw", damaged(&stream("/Filter /LZWDecode", &[0x20]), &[]), &[], Some("LZWDecode")),
        row("hex-not-ended", damaged(&stream("/Filter /ASCIIHexDecode", hex.as_bytes()), &[]), &["Second part"], Some("ASCIIHexDecode")),
        row(
            "form",
            damaged(&then_the_form(0), &[(12, name("/Form")), (20, form("/Subtype 12 0 R /Filter /FlateDecode", CUT))]),
            &[],
            Some("a form it draws (object 20): FlateDecode"),
        ),
        row("form-direct", damaged(&then_the_form(0), &[(20, form("/Subtype /Form /Filter /FlateDecode", CUT))]), &[], Some("object 20")),
        row("end-block", damaged(&stream(flate, &no_end), &[]), &["Second part"], Some("FlateDecode")),
        row(
            "empty-forms",
            damaged(&then_the_form(4096), &[(12, name("/Form")), (20, whole.clone()), (21, form("/Subtype 12 0 R", b""))]),
            &["In a form"],
            None,
        ),
        row("empty-forms-direct", damaged(&then_the_form(4096), &[(20, whole.clone()), (21, form("/Subtype /Form", b""))]), &["In a form"], None),
        row(
            "encoded-empty-forms",
            damaged(&then_the_form(4096), &[(20, whole.clone()), (21, form("/Subtype /Form /Filter /FlateDecode", &stored(b"")))]),
            &["In a form"],
            None,
        ),
        row(
            "forms-by-reference",
            damaged(&then_the_form(4096), &[(12, name("/Form")), (20, whole.clone()), (21, form("/Subtype 12 0 R", b"q Q"))]),
            &["In a form"],
            None,
        ),
        row(
            "many-forms",
            damaged(&then_the_form(4096), &[(20, whole.clone()), (21, form("/Subtype /Form", b"q Q"))]),
            &[],
            Some("more than 4096 times"),
        ),
        row(
            "whole-form",
            damaged(&then_the_form(0), &[(12, name("/Form")), (20, form("/Subtype 12 0 R", IN_A_FORM.as_bytes()))]),
            &["In a form"],
            None,
        ),
        row("empty", damaged(&stream("/Filter 11 0 R", b""), &[(11, unreadable.clone())]), &[], None),
        row(
            "unreadable-filter",
            damaged(&stream("/Filter 11 0 R", SECOND.as_bytes()), &[(11, unreadable.clone())]),
            &["Second part"],
            Some("object 11"),
        ),
        row(
            "other-parameters",
            damaged(
                &stream(
                    &format!("{flate} /DecodeParms << /Predictor 1 /Other [{}] /Lost 13 0 R >>", "11 0 R ".repeat(4096)),
                    &stored(SECOND.as_bytes()),
                ),
                &[(11, [&b"("[..], &vec![b'x'; 1 << 20], b")"].concat()), (13, unreadable.clone())],
            ),
            &["Second part"],
            None,
        ),
        row("unreadable", damaged(&unreadable, &[]), &[], Some("content stream 2 (object 6)")),
        row("no-stream", damaged(b"<< /Length 4 >>", &[]), &[], Some("it is not a stream")),
        row("nothing-there", damaged(b"null", &[]), &[], None),
        row("whole", damaged(&stream(flate, &stored(SECOND.as_bytes())), &[]), &["Second part"], None),
    ]
}

#[test]
fn an_export_holds_what_can_be_read_and_says_which_page_is_not_whole() {
    for Row { name, file, shows, says } in rows() {
        let mut open = Open::new(name, &file);
        for ext in ["docx", "html", "rtf"] {
            let (text, warnings) = open.export(ext).unwrap_or_else(|why| panic!("{name} {ext}: {why}"));
            for shown in ["First part", "Another page"].iter().chain(shows) {
                assert!(text.contains(shown), "{name} {ext}: no {shown:?}: {warnings:?}");
            }
            match says {
                None => assert_eq!(warnings, [""; 0], "{name} {ext}"),
                Some(why) => {
                    assert_eq!(warnings.len(), 1, "{name} {ext}: {warnings:?}");
                    assert!(warnings[0].starts_with("page 1 could not be read in full") && warnings[0].contains(why), "{name} {ext}: {warnings:?}");
                }
            }
        }
    }
}

/// Data that decode to their end with a checksum that is not theirs are told of where they are not the content that was
/// written, and only there: some writers write a wrong checksum after data that are whole, and words that are no operators
/// with a right one were written so.
#[test]
fn an_export_says_which_content_has_neither_its_checksum_nor_its_words() {
    const GARBLED: &[u8] = b"BT /F1 12 Tf 72 600 Td (Second part) Tj 0 -1\x8f\x02d (Lost)) Tq ET";
    let wrong = |data: &[u8]| {
        let mut data = stored(data);
        *data.last_mut().unwrap() ^= 1;
        data
    };
    let flate = "/Filter /FlateDecode";
    let in_a_form = |data: &[u8]| damaged(&stream("", b"/Fm Do"), &[(20, form("/Subtype /Form /Filter /FlateDecode", data))]);
    let page = "content stream 2 (object 6): FlateDecode: the checksum is not that of the data";
    for (name, file, shows, says) in [
        ("sum-page", damaged(&stream(flate, &wrong(GARBLED)), &[]), "Second part", Some(page)),
        (
            "sum-form",
            in_a_form(&wrong(GARBLED)),
            "Second part",
            Some("a form it draws (object 20): FlateDecode: the checksum is not that of the data"),
        ),
        ("sum-whole", damaged(&stream(flate, &wrong(SECOND.as_bytes())), &[]), "Second part", None),
        ("sum-whole-form", in_a_form(&wrong(IN_A_FORM.as_bytes())), "In a form", None),
        ("words-only", damaged(&stream(flate, &stored(GARBLED)), &[]), "Second part", None),
        ("no-sum", damaged(&stream(flate, &stored(GARBLED)[..GARBLED.len() + 7]), &[]), "Second part", None),
    ] {
        for ext in ["docx", "html", "rtf", "txt"] {
            let (text, warnings) = Open::new(&format!("{name}-{ext}"), &file).export(ext).unwrap_or_else(|why| panic!("{name} {ext}: {why}"));
            for shown in ["First part", "Another page", shows] {
                assert!(text.contains(shown), "{name} {ext}: no {shown:?}: {warnings:?}");
            }
            assert_eq!(warnings.len(), usize::from(says.is_some()), "{name} {ext}: {warnings:?}");
            if let Some(why) = says {
                assert!(warnings[0].starts_with("page 1 could not be read in full") && warnings[0].contains(why), "{name} {ext}: {warnings:?}");
            }
        }
    }
}

/// Damage can make an end in the middle of compressed data, and what comes before it is content like any: the many bytes after
/// it, and the checksum that is not its own, say that the rest is lost. A line end after whole data says nothing.
#[test]
fn an_export_says_which_content_ends_early() {
    let after = |bytes: &[u8]| {
        let mut data = stored(SECOND.as_bytes());
        *data.last_mut().unwrap() ^= 1;
        stream("/Filter /FlateDecode", &[&data, bytes].concat())
    };
    for (name, bytes, lost) in [("early", &[0x5a; 200][..], true), ("whole", b"\r\n", false)] {
        for ext in ["docx", "html", "rtf", "txt"] {
            let (text, warnings) = Open::new(&format!("{name}-{ext}"), &damaged(&after(bytes), &[])).export(ext).unwrap();
            assert!(text.contains("Second part"), "{name} {ext}");
            assert_eq!(warnings.len(), usize::from(lost), "{name} {ext}: {warnings:?}");
            if lost {
                let why = "content stream 2 (object 6): FlateDecode: the data end early";
                assert!(warnings[0].starts_with("page 1 could not be read in full") && warnings[0].contains(why), "{name} {ext}: {warnings:?}");
            }
        }
    }
}

/// The text of a page is read by what draws it, which follows forms further than the other exports: what it says is the same.
#[test]
fn a_text_export_says_which_page_is_not_whole() {
    for Row { name, file, shows, says } in rows() {
        let (text, warnings) = Open::new(&format!("txt-{name}"), &file).export("txt").unwrap_or_else(|why| panic!("{name}: {why}"));
        assert!(text.contains("First part") && text.contains("Another page"), "{name}: {text}");
        let says = says.filter(|why| !why.contains("4096"));
        assert_eq!(warnings.len(), usize::from(says.is_some()), "{name}: {warnings:?}");
        match says {
            // A filter that reads nothing of a damaged stream leaves its text out; the answer says so.
            Some(why) => assert!(warnings[0].starts_with("page 1 could not be read in full") && warnings[0].contains(why), "{name}: {warnings:?}"),
            None => assert!(shows.iter().all(|shown| text.contains(shown)), "{name}: {text}"),
        }
    }
}

/// Of a file that is only shown, as its page tree lists a page twice, it is not known whether a page was read in full: the
/// answer says that and why, and not that a page could not be read.
#[test]
fn a_text_export_of_a_file_that_is_only_shown_says_what_is_not_known() {
    let page = b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 5 0 R /Resources << /Font << /F1 9 0 R >> >> >>";
    let twice = (2, b"<< /Type /Pages /Kids [3 0 R 3 0 R] /Count 2 >>".to_vec());
    let file = pdf(&[twice, (3, page.to_vec()), (5, stream("", FIRST.as_bytes()))]);
    let (text, warnings) = Open::new("only-shown", &file).export("txt").unwrap();
    assert!(text.contains("First part"), "{text}");
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].starts_with("whether the pages could be read in full is not known: its page tree is damaged"), "{warnings:?}");
}

/// The text of comments and fields is in a text file as they show it: what cannot be read of that is told of too, and not
/// of a comment that is not shown.
#[test]
fn a_text_export_says_what_it_lacks_of_a_comment() {
    let of = |flags: u32, state: &str, picture: &str| {
        let comment = format!(
            "<< /Type /Annot /Subtype /FreeText /Rect [100 100 200 120] /F {flags} /Contents (Look) /NM (c1) /AP << /N {picture} >> {state} >>"
        );
        vec![(30, comment.into_bytes()), (31, stream("/Type /XObject /Subtype /Form /BBox [0 0 100 20] /Filter /FlateDecode", CUT))]
    };
    let whole = stream("", SECOND.as_bytes());
    for (name, more, told) in [
        ("shown", of(4, "", "31 0 R"), true),
        ("state", of(4, "/AS /On", "<< /On 31 0 R >>"), true),
        ("other-state", of(4, "/AS /Off", "<< /On 31 0 R >>"), false),
        ("hidden", of(2, "", "31 0 R"), false),
    ] {
        let mut open = Open::new(&format!("comment-{name}"), &damaged(&whole, &more));
        let (_, warnings) = open.export("txt").unwrap();
        assert_eq!(warnings.len(), usize::from(told), "{name}: {warnings:?}");
        assert!(!told || warnings[0].contains("a comment or a field (object 30): FlateDecode"), "{name}: {warnings:?}");
        // The other files hold no comments.
        assert_eq!(open.export("html").unwrap().1, [""; 0], "{name}");
    }
}

/// A page of another file that is damaged in part is used as far as it can be read, and the answer says which file and page.
#[test]
fn a_page_used_as_a_mark_says_what_it_lacks() {
    let (flate, form_cut) = ("/Filter /FlateDecode", vec![(20, form("/Subtype /Form /Filter /FlateDecode", CUT))]);
    let by_reference = [(11, b"/ASCIIHexDecode".to_vec())];
    let hex = SECOND.bytes().map(|byte| format!("{byte:02x}")).collect::<String>() + ">";
    let marks = [
        ("file.setWatermark", json!({ "file": "mark.pdf", "rotation": 0 })),
        ("file.setBackground", json!({ "file": "mark.pdf" })),
        ("stamp_custom", json!({ "page": 1, "path": "mark.pdf", "at": [300, 300] })),
    ];
    for (name, mark, page, shows, says) in [
        ("cut", damaged(&stream(flate, CUT), &[]), 1, "First part", Some("FlateDecode")),
        ("form", damaged(&stream("", b"/Fm Do"), &form_cut), 1, "First part", Some("a form it draws (object 20)")),
        ("unknown", damaged(&stream("/Filter /Nonsense", b"x"), &[]), 1, "First part", Some("Nonsense")),
        ("whole-page", damaged(&stream(flate, CUT), &[]), 2, "Another page", None),
        ("reference", damaged(&stream("/Filter 11 0 R", hex.as_bytes()), &by_reference), 1, "Second part", None),
    ] {
        for (tool, args) in &marks {
            let mut open = Open::new(&format!("mark-{name}-{tool}"), &one_page(&stream("", b"")));
            std::fs::write(open.dir.join("mark.pdf"), &mark).unwrap();
            let mut args = args.clone();
            args["filePage"] = json!(page);
            let answer = open.call(tool, args).unwrap_or_else(|why| panic!("{name} {tool}: {why}"));
            match says {
                None => assert_eq!(answer.get("warnings"), None, "{name} {tool}: {answer}"),
                Some(why) => {
                    let told = answer["warnings"][0].as_str().unwrap_or_else(|| panic!("{name} {tool}: {answer}"));
                    assert!(told.starts_with("page 1 of mark.pdf could not be read in full") && told.contains(why), "{name} {tool}: {told}");
                }
            }
            let (text, _) = open.export("txt").unwrap();
            assert!(text.contains(shows), "{name} {tool}: {text}");
        }
    }
    // A mark that would show nothing is none.
    let nothing = one_page(&stream(flate, &[0x78, 0x9c, 0xff]));
    for (tool, args) in &marks {
        let mut open = Open::new(&format!("mark-nothing-{tool}"), &one_page(&stream("", b"")));
        std::fs::write(open.dir.join("mark.pdf"), &nothing).unwrap();
        let why = open.call(tool, args.clone()).unwrap_err();
        assert!(why.contains("nothing of page 1 of mark.pdf could be read"), "{tool}: {why}");
    }
}

/// A page that draws `forms` forms, each of a megabyte of spaces that is a kilobyte in the file, and then [`FIRST`].
fn many_forms(forms: u32) -> Vec<u8> {
    let mut packed = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    std::io::Write::write_all(&mut packed, &vec![b' '; 1 << 20]).unwrap();
    let spaces = form("/Subtype /Form /Filter /FlateDecode", &packed.finish().unwrap());
    let (names, draws): (String, String) = (20..20 + forms).map(|num| (format!("/F{num} {num} 0 R "), format!("/F{num} Do "))).unzip();
    let page = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 600 800] /Contents 5 0 R /Resources << /Font << /F1 9 0 R >> /XObject << {names} >> >> >>"
    );
    let mut objects =
        vec![(2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".to_vec()), (3, page.into_bytes()), (5, stream("", (draws + FIRST).as_bytes()))];
    objects.extend((20..20 + forms).map(|num| (num, spaces.clone())));
    pdf(&objects)
}

/// Regression `issue-export-memory-of-a-page`: a small file may hold any amount of content. What an export looks into has an
/// end, and the answer says when it is reached; the file holds what it always did.
#[test]
fn a_page_of_too_much_content_is_told_of() {
    let why = "its content takes more than 512 MiB to read";
    for (forms, all) in [(100, true), (600, false)] {
        let file = many_forms(forms);
        assert!(file.len() < 1 << 20, "{}", file.len());
        let (text, warnings) = Open::new(&format!("much-{forms}"), &file).export("txt").unwrap();
        assert!(text.contains("First part"), "{forms}: {text}");
        let told = format!("page 1 could not be checked in full, so the file may lack some of it: {why}");
        assert_eq!(warnings, if all { vec![] } else { vec![told] }, "{forms}");
        let mut open = Open::new(&format!("much-mark-{forms}"), &one_page(&stream("", b"")));
        std::fs::write(open.dir.join("mark.pdf"), &file).unwrap();
        let answer = open.call("file.setBackground", json!({ "file": "mark.pdf" })).unwrap();
        let told = json!([format!("page 1 of mark.pdf could not be checked in full, so its picture here may lack some of it: {why}")]);
        assert_eq!(answer.get("warnings"), (!all).then_some(&told), "{forms}");
    }
}

/// Forms in forms deeper than an export follows them.
#[test]
fn an_export_says_when_it_stops_at_forms_in_forms() {
    let nested = |last: u32| -> Vec<(u32, Vec<u8>)> {
        let draws = |next: u32| {
            let resources = format!("/Resources << /Font << /F1 9 0 R >> /XObject << /Next {next} 0 R >> >>");
            stream(&format!("/Type /XObject /Subtype /Form /BBox [0 0 600 800] {resources}"), b"/Next Do")
        };
        (20..last).map(|num| (num, draws(num + 1))).chain([(last, form("/Subtype /Form", IN_A_FORM.as_bytes()))]).collect()
    };
    for (last, shown) in [(31, true), (32, false)] {
        let (text, warnings) = Open::new(&format!("deep-{last}"), &damaged(&stream("", b"/Fm Do"), &nested(last))).export("docx").unwrap();
        assert_eq!((text.contains("In a form"), warnings.is_empty()), (shown, shown), "{last}: {warnings:?}");
        assert!(shown || warnings[0].contains("more than 12 deep"), "{warnings:?}");
    }
}

/// Nothing is there to export: the answer is why, and no file.
#[test]
fn an_export_of_which_nothing_can_be_read_is_refused() {
    let mut open = Open::new("nothing", &one_page(&stream("/Filter /FlateDecode", &[0x78, 0x9c, 0xff])));
    for ext in ["docx", "html", "rtf", "txt"] {
        let why = open.export(ext).unwrap_err();
        assert!(why.contains("nothing of page 1 could be read") && why.contains("FlateDecode"), "{ext}: {why}");
        assert!(!open.dir.join(format!("out.{ext}")).exists(), "{ext}");
    }
}

/// How a stream is read elsewhere is as it was: a comment whose picture shows its border and is cut before the text stays
/// a comment when the page is flattened, and a page is shown and changed beside one that is damaged.
#[test]
fn only_what_is_made_of_a_page_is_told_of() {
    // The data up to a flush: an empty block that is not the last.
    let border = b"1 0 0 RG 1 1 98 18 re S ";
    let length = u16::try_from(border.len()).unwrap().to_le_bytes();
    let flushed = [&[0x78, 0x01, 0x00][..], &length[..], &length.map(|byte| !byte), border, &[0x00, 0x00, 0x00, 0xff, 0xff]].concat();
    let comment = b"<< /Type /Annot /Subtype /FreeText /Rect [100 100 200 120] /F 4 /DA (/Helv 12 Tf 0 g) /Contents (Look here) /NM (c1) /AP << /N 31 0 R >> >>";
    let picture = stream("/Type /XObject /Subtype /Form /BBox [0 0 100 20] /Filter /FlateDecode", &flushed);
    let mut open = Open::new("flatten", &damaged(&stream("/Filter /FlateDecode", CUT), &[(30, comment.to_vec()), (31, picture)]));
    let listed = |open: &mut Open| open.call("comment.list", json!({})).unwrap().to_string().contains("Look here");
    assert!(listed(&mut open));
    let _ = open.call("file.flatten", json!({}));
    assert!(listed(&mut open), "the comment is still there");
    open.call("page.addText", json!({ "page": 2, "at": [72, 72], "text": "Added here" })).unwrap();
    let text = open.call("text.extract", json!({})).unwrap().to_string();
    for shown in ["First part", "Another page", "Added here"] {
        assert!(text.contains(shown), "{shown}: {text}");
    }
}
