//! `kition-pdf`: the PDF kit for Kition's agent. The same document the in-page editor runs
//! (`kition-pdf-kit`), served headless over the Kit Protocol by `kition-headless`, as the kit's
//! `kit.json` declares it, with the object model
//! (`model.describe`, `model.batch`) over the document's change exchange, and the identity a file
//! carries (`file.identity`, `file.fork`): the document id the kit's first save writes into the
//! PDF's information dictionary ([`identity`]); a fork writes a new one. The host owns every file
//! (KHP A29): the kit reaches none by path, starts no program and opens no connection.

mod identity;

use std::sync::Arc;

use kition_headless::{FileIdentity, Headless, KitInfo};

const SANDBOXED: &[&str] = &[];
/// `inspect()` keys about the editing session rather than the file.
const VOLATILE: &[&str] = kition_pdf_kit::EDITOR_STATE;

fn main() -> std::process::ExitCode {
    let kit = match KitInfo::from_manifest(include_str!("../../../kit.json"), SANDBOXED, VOLATILE) {
        Ok(kit) => kit,
        Err(error) => {
            eprintln!("kit: {error}");
            return std::process::ExitCode::from(2);
        }
    };
    // Every call this process serves is an agent's: its catalogue and answers name objects by id.
    kition_pdf_kit::serve_agents_only();
    let backend = Headless::<kition_pdf_kit::PdfDocument>::with_kdm_state_port(kit.clone())
        .with_file_identity(FileIdentity::Embedded(Arc::new(identity::InfoDocId)));
    kition_headless::serve_backend(&kit, backend)
}
