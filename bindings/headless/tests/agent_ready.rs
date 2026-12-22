//! The KHP Agent-ready phases (KHP `spec/conformance.md`) through kition-sdk's shared check
//! (`kition_headless::agent_ready`), against the backend `kition-pdf` serves, on the fixtures in
//! `conformance/`. The kit claims `basic`: with undo history it refuses to read a file another
//! program wrote anew (`reread.rs`), where KHP A56 has the next read say so. The claim is therefore
//! the one thing the shared check may report; everything else it checks passes.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::path::Path;

use kition_headless::{FileIdentity, Headless, KitInfo};
use kition_pdf_kit::PdfDocument;

const MANIFEST: &str = include_str!("../../../kit.json");

#[test]
fn passes_the_shared_agent_ready_check_but_for_the_claim() {
    // As the executable: every call it serves is an agent's.
    kition_pdf_kit::serve_agents_only();
    let repo = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."));
    let kit = KitInfo::from_manifest(MANIFEST, &[], kition_pdf_kit::EDITOR_STATE).unwrap();
    let backend = || Headless::<PdfDocument>::with_kdm_state_port(kit.clone()).with_comment_members().with_file_identity(FileIdentity::NotEmbedded);
    let failures = kition_headless::agent_ready::check(MANIFEST, repo, backend).err().unwrap_or_default();
    assert_eq!(failures, ["package: level is \"basic\", not agent-ready (K19)"]);
}
