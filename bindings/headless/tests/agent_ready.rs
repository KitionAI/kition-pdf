//! The KHP Agent-ready phases (KHP `spec/conformance.md`) through kition-sdk's shared check
//! (`kition_headless::agent_ready`), against the backend `kition-pdf` serves, on the fixtures in
//! `conformance/`.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use kition_headless::{FileIdentity, Headless, KitInfo};
use kition_pdf_kit::PdfDocument;

const MANIFEST: &str = include_str!("../../../kit.json");

/// Nothing is reported, the claim included (the name is the one the case runs).
#[test]
fn passes_the_shared_agent_ready_check_but_for_the_claim() {
    // As the executable: every call it serves is an agent's.
    kition_pdf_kit::serve_agents_only();
    let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let kit = KitInfo::from_manifest(MANIFEST, kition_pdf_kit::SANDBOXED, kition_pdf_kit::EDITOR_STATE).unwrap();
    let backend = || Headless::<PdfDocument>::with_kdm_state_port(kit.clone()).with_comment_members().with_file_identity(FileIdentity::NotEmbedded);
    let failures = kition_headless::agent_ready::check(MANIFEST, repo, backend).err().unwrap_or_default();
    assert_eq!(failures, Vec::<String>::new());
}
