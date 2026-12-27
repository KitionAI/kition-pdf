//! A PDF that opens only with a password (engine contract E25): it says so, opens with the password, keeps it over
//! edits, saves and a file read again, and is never written open to anybody unless `file.unprotect` took it away.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use kition_kit::testing::check_password;
use kition_kit::{KitDocument, OpenError};
use kition_pdf_kit::PdfDocument;
use serde_json::json;

const NAME: &str = "Contract.pdf";
const PASSWORD: &str = "open sesame 7";
const OWNER: &str = "may change 9";

/// A PDF of one page whose drawing is most of the file, so half of the file holds no page.
fn source() -> Vec<u8> {
    let drawing = format!("{}72 72 200 100 re f\n", "% nothing drawn, only long\n".repeat(400));
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 /MediaBox [0 0 420 300] >>".to_owned(),
        "<< /Type /Page /Parent 2 0 R /Contents 4 0 R >>".to_owned(),
        format!("<< /Length {} >>\nstream\n{drawing}\nendstream", drawing.len()),
    ];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes());
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objects.len() + 1).as_bytes());
    out
}

/// The file `file.protect` with `params` makes of [`source`].
fn protected(params: serde_json::Value) -> Vec<u8> {
    let mut doc = PdfDocument::open(NAME, &source()).unwrap();
    assert!(!doc.encrypted());
    let answer = doc.execute("file.protect", params.clone()).unwrap().to_string();
    for secret in [PASSWORD, OWNER] {
        assert!(!answer.contains(secret), "the answer names a password");
    }
    assert_eq!(doc.encrypted(), params.get("openPassword").is_some(), "told as soon as the command ran, before a save");
    doc.save(None).unwrap()
}

fn opened(file: &[u8], password: &str) -> PdfDocument {
    PdfDocument::open_with_password(NAME, file, Some(password)).unwrap()
}

/// The file opens with [`PASSWORD`], and without it says that it wants one.
fn stays_locked(file: &[u8]) -> PdfDocument {
    assert!(PdfDocument::file_encrypted(NAME, file));
    assert!(matches!(PdfDocument::open_with_password(NAME, file, None), Err(OpenError::PasswordRequired)));
    opened(file, PASSWORD)
}

#[test]
fn a_file_asks_for_its_password_and_opens_with_it() {
    check_password::<PdfDocument>(NAME, &protected(json!({ "openPassword": PASSWORD })), PASSWORD).unwrap();
    // The password that lifts its restrictions opens it too.
    check_password::<PdfDocument>(NAME, &protected(json!({ "openPassword": PASSWORD, "permissionsPassword": OWNER })), OWNER).unwrap();
}

#[test]
fn a_file_whose_password_only_restricts_it_opens_for_anybody() {
    let file = protected(json!({ "permissionsPassword": OWNER, "printing": "none" }));
    assert!(!PdfDocument::file_encrypted(NAME, &file));
    // A password it does not need is no reason not to open it; it lifts nothing.
    for password in [None, Some("another"), Some("")] {
        let mut doc = PdfDocument::open_with_password(NAME, &file, password).unwrap();
        assert!(!doc.encrypted() && !doc.dirty());
        assert!(doc.execute("file.unprotect", json!({})).is_err(), "{password:?} is not its permissions password");
    }
    let mut owner = opened(&file, OWNER);
    assert!(!owner.encrypted());
    owner.execute("file.unprotect", json!({})).unwrap();
    assert!(PdfDocument::open(NAME, &owner.save(None).unwrap()).unwrap().execute("file.protect", json!({ "openPassword": PASSWORD })).is_ok());
}

#[test]
fn an_edited_document_is_saved_under_its_password() {
    let file = protected(json!({ "openPassword": PASSWORD, "permissionsPassword": OWNER, "changes": "commentFillSign" }));
    let mut doc = stays_locked(&file);
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [24, 24], "body": "Clause four" })).unwrap();
    let saved = doc.save(None).unwrap();
    doc.mark_saved();
    assert!(doc.encrypted() && !doc.dirty());
    assert!(!saved.windows(6).any(|at| at == b"Clause"), "the comment is not in the clear");
    let mut again = stays_locked(&saved);
    assert_eq!(again.execute("comment.list", json!({})).unwrap()["threads"].as_array().unwrap().len(), 1);
    for secret in [PASSWORD, OWNER] {
        assert!(!format!("{}{}", again.inspect().unwrap(), again.execute("file.inspect", json!({})).unwrap()).contains(secret));
    }

    // Another program saved the file: read again, it is still under its password, and what was allowed still is.
    again.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [60, 24], "body": "Clause five" })).unwrap();
    let theirs = again.save(None).unwrap();
    assert!(doc.reconcile_reread(&opened(&theirs, PASSWORD)).unwrap());
    assert!(doc.encrypted() && !doc.dirty());
    stays_locked(&doc.save(None).unwrap());
    assert!(doc.execute("file.unprotect", json!({})).is_err(), "the password that opens it does not lift its restrictions");
    let mut owner = opened(&file, OWNER);
    owner.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [24, 24], "body": "Clause six" })).unwrap();
    owner.save(None).unwrap();
    owner.mark_saved();
    assert!(owner.reconcile_reread(&opened(&theirs, OWNER)).unwrap());
    owner.execute("file.unprotect", json!({})).unwrap();
    assert!(!owner.encrypted());
    let open = owner.save(None).unwrap();
    assert!(!PdfDocument::file_encrypted(NAME, &open) && PdfDocument::open(NAME, &open).is_ok());
}

/// What a host stored of the document would hold its content in the clear (document data D21): the engine takes none for a
/// file that opens only with a password.
#[test]
fn a_stored_state_opens_no_encrypted_file() {
    let file = protected(json!({ "openPassword": PASSWORD }));
    let mut doc = opened(&file, PASSWORD);
    let (snapshot, blobs) = (doc.snapshot().unwrap(), doc.blobs().unwrap());
    assert!(PdfDocument::open_with_kdm_state(NAME, &file, &snapshot, &blobs).is_err());
    assert!(PdfDocument::open_with_kdm_state(NAME, &[], &snapshot, &blobs).is_err());
}

/// A name in a PDF may be written with its letters as numbers (`#63` is `c`): the file is protected all the same. And what
/// the engine writes of its own settings, for a log or a report, says that there is a password and not what it is.
#[test]
fn escaped_encrypt_and_redacted_credentials() {
    let file = protected(json!({ "openPassword": PASSWORD, "permissionsPassword": OWNER }));
    let at = file.windows(8).rposition(|part| part == b"/Encrypt").unwrap();
    let escaped = [&file[..at], b"/En#63rypt", &file[at + 8..]].concat();
    let doc = stays_locked(&escaped);
    assert!(doc.encrypted());

    let config = kition_pdf_render::RenderConfig { password: Some(PASSWORD.into()), ..Default::default() };
    let said = format!("{config:?}");
    assert!(said.contains("password: true") && !said.contains(PASSWORD), "{said}");
}
