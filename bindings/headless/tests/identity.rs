//! `file.identity` and `file.fork` (Kit Process Protocol section 5.6, KitModel M7a)
//! through the real `kition-pdf` process. A `.pdf` embeds no KDM state, only its document id: the
//! kit's first save of a file writes it into the information dictionary (`/KitionDocId`,
//! `kdm_model::identity`), and opening the file again makes the KDM state under that id. So a PDF
//! the kit saved carries its identity and a byte copy carries the same one; a fork writes a new
//! id into the copy (one incremental update) and leaves the source alone. A PDF another program
//! wrote carries none and forks as the same bytes; a fork never replaces a file.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use kition_kit::KitDocument;
use kition_kit_host::{HeadlessKit, LaunchOptions};
use kition_pdf_kit::PdfDocument;
use serde_json::json;

const LIMIT: Duration = Duration::from_secs(30);

fn workspace(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kition-pdf-identity-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::canonicalize(dir).unwrap()
}

async fn launch(dir: &Path) -> HeadlessKit {
    let mut options = LaunchOptions::new(env!("CARGO_BIN_EXE_kition-pdf"));
    options.workspace = Some(dir.to_path_buf());
    HeadlessKit::launch(options).await.unwrap()
}

/// A PDF the kit made and edited: saved, opened again, a comment added and saved incrementally,
/// as the kit saves a person's or an agent's edits.
fn report() -> Vec<u8> {
    let mut doc = PdfDocument::create("Report.pdf", 612, 792).unwrap();
    doc.execute("page.insertBlank", json!({ "at": 2 })).unwrap();
    let first = doc.save(None).unwrap();
    let mut doc = PdfDocument::open("Report.pdf", &first).unwrap();
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [100, 100], "body": "Kept" })).unwrap();
    doc.save(None).unwrap()
}

#[tokio::test]
async fn a_pdf_carries_its_identity_and_forks_under_a_new_one() {
    let dir = workspace("doc-id");
    let bytes = report();
    std::fs::write(dir.join("Report.pdf"), &bytes).unwrap();
    let kit = launch(&dir).await;
    assert!(kit.serves("file.identity"), "{}", kit.capabilities());

    // The file carries the identity the kit's save wrote, and a byte copy carries the same one.
    let id = kit.identity("Report.pdf", LIMIT).await.unwrap().doc_id;
    assert!(id.is_some(), "a .pdf the kit saved carries its document id");
    let mut opened = PdfDocument::open("Report.pdf", &bytes).unwrap();
    opened.version().unwrap();
    assert_eq!(opened.doc_id(), id, "opening the file makes its KDM state under that id");
    std::fs::copy(dir.join("Report.pdf"), dir.join("Copy.pdf")).unwrap();
    assert_eq!(kit.identity("Copy.pdf", LIMIT).await.unwrap().doc_id, id);

    // A fork writes the source's bytes with a new document id to a new file.
    let fork = kit.fork("Report.pdf", "Fork.pdf", LIMIT).await.unwrap();
    assert!(fork.doc_id.is_some() && fork.doc_id != id, "a fork is a new document");
    assert_eq!(fork.name, "Fork.pdf");
    assert!(!fork.version.is_empty());
    assert!(std::fs::read(dir.join("Fork.pdf")).unwrap().starts_with(&bytes), "the fork keeps the source's bytes and appends its id");
    assert_eq!(std::fs::read(dir.join("Report.pdf")).unwrap(), bytes, "the source is unchanged");
    assert_eq!(kit.identity("Fork.pdf", LIMIT).await.unwrap().doc_id, fork.doc_id);

    // The fork opens as any PDF, with the source's pages and comment.
    let mut forked = PdfDocument::open("Fork.pdf", &std::fs::read(dir.join("Fork.pdf")).unwrap()).unwrap();
    let listed = forked.execute("comment.list", json!({})).unwrap();
    let comments: Vec<&str> = listed["threads"].as_array().unwrap().iter().filter_map(|thread| thread["comments"][0]["body"].as_str()).collect();
    assert_eq!(comments, ["Kept"]);

    // A fork never replaces a file.
    std::fs::write(dir.join("Taken.pdf"), b"a file already there").unwrap();
    let taken = kit.fork("Report.pdf", "Taken.pdf", LIMIT).await.unwrap_err();
    assert_eq!(taken.reason(), Some("file_conflict"), "{taken}");
    assert_eq!(std::fs::read(dir.join("Taken.pdf")).unwrap(), b"a file already there", "the file there is kept");
    kit.shutdown(Duration::from_secs(5)).await;
    let _ = std::fs::remove_dir_all(dir);
}

/// A PDF another program wrote: two pages, no information dictionary.
fn outside() -> Vec<u8> {
    let objs =
        ["<< /Type /Catalog /Pages 2 0 R >>", "<< /Type /Pages /Kids [3 0 R] /Count 1 >>", "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] >>"];
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, o) in objs.iter().enumerate() {
        offsets.push(out.len());
        out.extend(format!("{} 0 obj\n{o}\nendobj\n", i + 1).bytes());
    }
    let xref = out.len();
    out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objs.len() + 1).bytes());
    for o in offsets {
        out.extend(format!("{o:010} 00000 n \n").bytes());
    }
    out.extend(format!("trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n", objs.len() + 1).bytes());
    out
}

#[tokio::test]
async fn a_pdf_another_program_wrote_carries_none_until_the_kit_saves_it() {
    let dir = workspace("outside");
    let bytes = outside();
    std::fs::write(dir.join("Plain.pdf"), &bytes).unwrap();
    let kit = launch(&dir).await;
    assert_eq!(kit.identity("Plain.pdf", LIMIT).await.unwrap().doc_id, None);
    let fork = kit.fork("Plain.pdf", "Fork.pdf", LIMIT).await.unwrap();
    assert_eq!(fork.doc_id, None);
    assert_eq!(std::fs::read(dir.join("Fork.pdf")).unwrap(), bytes, "a file without an id forks unchanged");

    // Opening and saving it unchanged writes nothing; the first save with an edit writes its id.
    let mut doc = PdfDocument::open("Plain.pdf", &bytes).unwrap();
    assert_eq!(doc.save(None).unwrap(), bytes, "an unchanged save leaves the file alone");
    doc.execute("comment.add", json!({ "page": 1, "kind": "note", "at": [50, 50], "body": "First" })).unwrap();
    let saved = doc.save(None).unwrap();
    assert!(saved.starts_with(&bytes));
    std::fs::write(dir.join("Plain.pdf"), &saved).unwrap();
    assert_eq!(kit.identity("Plain.pdf", LIMIT).await.unwrap().doc_id, doc.doc_id());
    kit.shutdown(Duration::from_secs(5)).await;
    let _ = std::fs::remove_dir_all(dir);
}
